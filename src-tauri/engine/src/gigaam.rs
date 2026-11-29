//! Offline CPU RNNT (greedy) for istupakov/gigaam-v3-onnx.
//! Public contract: onnx-asr/models/gigaam.py and asr.py at a2fd7530c01a78727422e592bc67ab98d96a9697;
//! HF v3_e2e_rnnt.yaml/vocab at 322c3b29492673eb7d0b434bfa9dfb8653e34d02. See gigaam_frontend for the MIT notice.
//!
//! Word spans are EMISSION estimates: first subword's encoder frame * 40 ms through last subword's
//! frame + 40 ms, clamped to the real chunk duration. Long inputs use independent <=20 s chunks,
//! preferring the lowest-energy 100 ms region in the last 3 s. Input must be finite normalized mono
//! PCM at 16 kHz.
use crate::gigaam_frontend::{GigaAmFrontend, HOP, WINDOW};
use crate::{boundary, environment, Cancel, Segment, RATE};
use anyhow::{anyhow, bail, Context, Result};
use ort::session::Session;
use ort::value::{Tensor, TensorElementType, TensorRef, ValueType};
use std::path::Path;

const HIDDEN: usize = 320;
const ENCODED: usize = 768;

pub struct GigaAmRecognizer {
    frontend: GigaAmFrontend,
    vocab: Vec<String>,
    blank: usize,
    encoder: Session,
    decoder: Session,
    joint: Session,
    length_i64: bool,
    token_i64: bool,
}

struct Prediction { dec: Vec<f32>, h: Vec<f32>, c: Vec<f32> }
struct Emission { token: usize, frame: usize }

/// Encoder workers: about the physical core count, leaving room for the UI and the speaker pass.
pub fn encoder_threads() -> usize {
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (logical / 2).clamp(2, 8)
}

fn session(path: &Path, threads: usize) -> Result<Session> {
    if !path.is_file() { bail!("Missing model file: {}", path.display()) }
    Session::builder(environment()?)?
        .with_intra_threads(threads).map_err(|e| anyhow!("{e}"))?
        .with_inter_threads(1).map_err(|e| anyhow!("{e}"))?
        .commit_from_file(path).with_context(|| format!("Cannot load {}", path.display()))
}

fn require(session: &Session, inputs: &[&str], outputs: &[&str]) -> Result<()> {
    let has = |list: &[ort::value::Outlet], name: &str| list.iter().any(|o| o.name() == name);
    if inputs.iter().all(|n| has(session.inputs(), n)) && outputs.iter().all(|n| has(session.outputs(), n)) { return Ok(()) }
    bail!("Incompatible GigaAM graph inputs/outputs")
}

fn is_i64(session: &Session, input: &str) -> Result<bool> {
    let outlet = session.inputs().iter().find(|o| o.name() == input).ok_or_else(|| anyhow!("Missing tensor input {input}"))?;
    match outlet.dtype() {
        ValueType::Tensor { ty: TensorElementType::Int64, .. } => Ok(true),
        ValueType::Tensor { ty: TensorElementType::Int32, .. } => Ok(false),
        other => bail!("Expected integer input {input}, found {other:?}"),
    }
}

fn argmax(values: &[f32]) -> usize {
    let mut best = 0;
    for i in 1..values.len() { if values[i] > values[best] { best = i } }
    best
}

/// Greedy only. Inside running speech (a token in the last 200 ms) on windows over the live cap,
/// prefer advancing over one more uncertain token. The first token after a pause is never biased:
/// that deleted whole short utterances between other speech.
fn blank_bias(samples: usize, frame: usize, last_emission: Option<usize>) -> f32 {
    match last_emission {
        Some(last) if samples > boundary::LIVE_MAX && frame - last < 5 => 0.75,
        _ => 0.0,
    }
}

impl GigaAmRecognizer {
    pub fn new(model_dir: &Path) -> Result<Self> {
        let (vocab, blank) = read_vocabulary(&model_dir.join("v3_e2e_rnnt_vocab.txt"))?;
        let int8 = model_dir.join("v3_e2e_rnnt_encoder.int8.onnx");
        let encoder = session(&if int8.is_file() { int8 } else { model_dir.join("v3_e2e_rnnt_encoder.onnx") }, encoder_threads())?;
        // Predictor and joint are tiny and called per step: extra workers only add wake-ups and spinning.
        let decoder = session(&model_dir.join("v3_e2e_rnnt_decoder.onnx"), 1)?;
        let joint = session(&model_dir.join("v3_e2e_rnnt_joint.onnx"), 1)?;
        require(&encoder, &["audio_signal", "length"], &["encoded", "encoded_len"])?;
        require(&decoder, &["x", "h.1", "c.1"], &["dec", "h", "c"])?;
        require(&joint, &["enc", "dec"], &["joint"])?;
        let (length_i64, token_i64) = (is_i64(&encoder, "length")?, is_i64(&decoder, "x")?);
        Ok(Self { frontend: GigaAmFrontend::new(), vocab, blank, encoder, decoder, joint, length_i64, token_i64 })
    }

    /// Word-level segments with empty speakers, times relative to the start of `mono16k`.
    pub fn recognize(&mut self, mono16k: &[f32], cancel: &Cancel) -> Result<Vec<Segment>> {
        if mono16k.iter().any(|s| !s.is_finite() || s.abs() > 1.001) {
            bail!("Expected finite normalized [-1,1] mono PCM at 16 kHz")
        }
        let mut result = Vec::new();
        let mut start = 0;
        while start < mono16k.len() {
            cancel.check()?;
            let end = boundary::offline_end(mono16k, start);
            let chunk = &mono16k[start..end];
            // Conservative measured-signal guard only: below ~-100 dBFS RMS AND ~-90 dBFS peak.
            // Not a speech detector, no synthetic transcript.
            let square: f64 = chunk.iter().map(|&s| s as f64 * s as f64).sum();
            let peak = chunk.iter().fold(0f32, |p, s| p.max(s.abs()));
            if square / chunk.len() as f64 > 1e-10 || peak > 3.1623e-5 {
                let padded;
                let analysis = if chunk.len() < WINDOW {
                    padded = { let mut v = chunk.to_vec(); v.resize(WINDOW, 0.0); v };
                    &padded[..]
                } else { chunk };
                let features = self.frontend.extract(analysis, cancel)?;
                self.decode_chunk(features, 1 + (analysis.len() - WINDOW) / HOP, start, chunk.len(), &mut result, cancel)?;
            }
            start = end;
        }
        cancel.check()?;
        Ok(result)
    }

    fn decode_chunk(&mut self, features: Vec<f32>, frames: usize, offset: usize, samples: usize,
                    output: &mut Vec<Segment>, cancel: &Cancel) -> Result<()> {
        cancel.check()?;
        let audio = Tensor::from_array(([1usize, 64, frames], features))?;
        let (values, steps, valid) = {
            let outputs = if self.length_i64 {
                self.encoder.run(ort::inputs!["audio_signal" => audio, "length" => Tensor::from_array(([1usize], vec![frames as i64]))?])?
            } else {
                self.encoder.run(ort::inputs!["audio_signal" => audio, "length" => Tensor::from_array(([1usize], vec![frames as i32]))?])?
            };
            let (shape, values) = outputs["encoded"].try_extract_tensor::<f32>()?;
            if shape.len() != 3 || shape[0] != 1 || shape[1] != ENCODED as i64 || shape[2] < 1 || shape[2] > 501 {
                bail!("Unexpected GigaAM encoded shape {shape:?}")
            }
            let steps = shape[2] as usize;
            let length = &outputs["encoded_len"];
            let valid = match length.try_extract_tensor::<i64>() {
                Ok((_, v)) if v.len() == 1 => v[0],
                _ => match length.try_extract_tensor::<i32>() {
                    Ok((_, v)) if v.len() == 1 => v[0] as i64,
                    _ => bail!("Expected integer length vector [1]"),
                },
            };
            if valid < 0 || valid > steps as i64 { bail!("Invalid encoded_len {valid}") }
            (values.to_vec(), steps, valid as usize)
        };
        cancel.check()?;
        let mut prediction = self.predict(self.blank, &[0.0; HIDDEN], &[0.0; HIDDEN])?;
        let mut emissions = Vec::new();
        let mut frame = [0f32; ENCODED];
        let mut last = None;
        for t in 0..valid {
            cancel.check()?;
            for (c, value) in frame.iter_mut().enumerate() { *value = values[c * steps + t] }
            // Public adapter default: at most three nonblank tokens per frame.
            for _ in 0..3 {
                let token = argmax(&self.logits(&frame, &prediction.dec, blank_bias(samples, t, last))?);
                if token == self.blank { break } // Keep prediction + recurrent state cached on blank.
                emissions.push(Emission { token, frame: t });
                last = Some(t);
                // Commit h/c only on emission, and consume the emitted token.
                prediction = self.predict(token, &prediction.h, &prediction.c)?;
            }
        }
        self.words(&emissions, offset, samples, output);
        Ok(())
    }

    fn predict(&mut self, token: usize, h: &[f32], c: &[f32]) -> Result<Prediction> {
        let h = TensorRef::from_array_view(([1usize, 1, HIDDEN], h))?;
        let c = TensorRef::from_array_view(([1usize, 1, HIDDEN], c))?;
        let outputs = if self.token_i64 {
            self.decoder.run(ort::inputs!["x" => Tensor::from_array(([1usize, 1], vec![token as i64]))?, "h.1" => h, "c.1" => c])?
        } else {
            self.decoder.run(ort::inputs!["x" => Tensor::from_array(([1usize, 1], vec![token as i32]))?, "h.1" => h, "c.1" => c])?
        };
        let take = |name: &str| -> Result<Vec<f32>> {
            let (_, values) = outputs[name].try_extract_tensor::<f32>()?;
            if values.len() != HIDDEN { bail!("Unexpected GigaAM decoder output {name}") }
            Ok(values.to_vec())
        };
        Ok(Prediction { dec: take("dec")?, h: take("h")?, c: take("c")? })
    }

    fn logits(&mut self, enc: &[f32], dec: &[f32], blank_bias: f32) -> Result<Vec<f32>> {
        // Decoder dec is [1,1,320]; transpose to [1,320,1] leaves flattened data unchanged.
        let outputs = self.joint.run(ort::inputs![
            "enc" => TensorRef::from_array_view(([1usize, ENCODED, 1], enc))?,
            "dec" => TensorRef::from_array_view(([1usize, HIDDEN, 1], dec))?
        ])?;
        let (_, values) = outputs["joint"].try_extract_tensor::<f32>()?;
        if values.len() != self.vocab.len() { bail!("Unexpected GigaAM joint output size {}", values.len()) }
        let mut logits = values.to_vec();
        // Modest preference for advancing the frame without emitting; see blank_bias.
        logits[self.blank] += blank_bias;
        if logits.iter().any(|v| !v.is_finite()) { bail!("Nonfinite RNNT logits") }
        Ok(logits)
    }

    fn words(&self, emissions: &[Emission], offset: usize, samples: usize, output: &mut Vec<Segment>) {
        let mut word = String::new();
        let (mut first, mut last) = (0usize, 0usize);
        let mut flush = |word: &mut String, first: usize, last: usize| {
            if word.is_empty() { return }
            let (start, end) = (samples.min(first * 640), samples.min((last + 1) * 640));
            output.push(Segment {
                start_ms: ((offset + start) * 1000 / RATE) as i64, end_ms: ((offset + end) * 1000 / RATE) as i64,
                speaker: String::new(), text: std::mem::take(word),
            });
        };
        for emission in emissions {
            let token = &self.vocab[emission.token];
            // Treat unknowns as the explicit replacement character, never an invented word.
            let token = if token == "<unk>" { "\u{fffd}".to_string() } else { token.replace('\u{2581}', " ") };
            for ch in token.chars() {
                if ch.is_whitespace() { flush(&mut word, first, last) } else {
                    if word.is_empty() { first = emission.frame }
                    last = emission.frame;
                    word.push(ch);
                }
            }
        }
        flush(&mut word, first, last);
    }
}

fn read_vocabulary(path: &Path) -> Result<(Vec<String>, usize)> {
    let text = std::fs::read_to_string(path).with_context(|| format!("Missing model file: {}", path.display()))?;
    let mut vocab: Vec<Option<String>> = vec![None; 1025];
    let mut blank = usize::MAX;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() { continue }
        let split = line.rfind(' ').filter(|&i| i >= 1).ok_or_else(|| anyhow!("Malformed GigaAM vocabulary line"))?;
        let id: usize = line[split + 1..].parse().context("Malformed GigaAM vocabulary id")?;
        if id >= vocab.len() || vocab[id].is_some() { bail!("Invalid vocabulary id {id}") }
        if &line[..split] == "<blk>" { blank = id }
        vocab[id] = Some(line[..split].to_string());
    }
    let vocab: Vec<String> = vocab.into_iter().collect::<Option<_>>().ok_or_else(|| anyhow!("Incomplete GigaAM vocabulary"))?;
    if blank != vocab.len() - 1 { bail!("Expected final <blk> class in GigaAM vocabulary") }
    Ok((vocab, blank))
}
