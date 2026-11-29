//! CPU inference for onnx-community/Nemotron-3-Diarization-ONNX (pinned quantized model or FP32).
//! Public references: the community graph/config.json and Hugging Face Transformers
//! modeling_nemotron3_diarization.py, Nemotron3DiarizationSpeakerCache (Apache-2.0, Copyright 2026
//! HuggingFace Inc.). Follows the offline 340/40 chunk policy, 40-frame FIFO, 300-frame update and
//! 264-frame arrival-order speaker cache. Model weights are separately licensed OpenMDW-1.1.
//!
//! Speaker IDs are recording-local arrival-order channels 1..8, not identities. Independent 0.5
//! thresholding retains simultaneous speakers; output has 10 ms granularity.
use crate::nemotron_frontend::{NemotronFrontend, HOP, MELS, WINDOW};
use crate::{environment, Cancel, PcmSource, Turn};
use anyhow::{anyhow, bail, Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;
use std::time::Duration;

const HIDDEN: usize = 512;
const SPEAKERS: usize = 8;
const FACTOR: i64 = 8;
const CHUNK: i64 = 340;
const RIGHT: i64 = 40;
const FIFO: usize = 40;
const CACHE: usize = 264;
const UPDATE: usize = 300;
// 2.56 s commit stride and 640 ms lookahead.
const LIVE_CHUNK: i64 = 32;
const LIVE_RIGHT: i64 = 8;

pub struct NemotronDiarizer {
    session: Session,
    frontend: NemotronFrontend,
}

impl NemotronDiarizer {
    pub fn new(model_dir: &Path) -> Result<Self> {
        let name = if model_dir.join("model_quantized.onnx").is_file() { "model_quantized.onnx" } else { "model.onnx" };
        let (graph, data) = (model_dir.join(name), model_dir.join(format!("{name}_data")));
        if !graph.is_file() || !data.is_file() { bail!("Nemotron requires {name} and {name}_data in {}", model_dir.display()) }
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 4);
        let session = Session::builder(environment()?)?
            .with_intra_threads(threads).map_err(|e| anyhow!("{e}"))?
            .with_inter_threads(1).map_err(|e| anyhow!("{e}"))?
            .with_memory_pattern(false).map_err(|e| anyhow!("{e}"))?
            .commit_from_file(&graph).with_context(|| format!("Cannot load {}", graph.display()))?;
        for input in ["input_features", "cached_embeds", "attention_mask"] {
            if !session.inputs().iter().any(|o| o.name() == input) { bail!("Missing Nemotron tensor {input}") }
        }
        for output in ["logits", "chunk_embeds", "silence_embeds"] {
            if !session.outputs().iter().any(|o| o.name() == output) { bail!("Missing Nemotron tensor {output}") }
        }
        Ok(Self { session, frontend: NemotronFrontend::new() })
    }

    /// Diarize finished audio; progress receives 0..=100.
    pub fn diarize(&mut self, pcm: &dyn PcmSource, cancel: &Cancel, progress: &mut dyn FnMut(u32)) -> Result<Vec<Turn>> {
        let samples = pcm.len() as i64;
        let valid = samples / HOP;
        let mut stream = Stream::new();
        let mut start = 0;
        while start * FACTOR < valid {
            cancel.check()?;
            progress((start * FACTOR * 100 / valid) as u32);
            self.step(&mut stream, start, CHUNK, RIGHT, samples, pcm, (start + CHUNK) * FACTOR < valid, cancel)?;
            start += CHUNK;
        }
        progress(100);
        Ok(stream.snapshot(samples / 16))
    }

    /// Follow a recording in progress. The listener receives a sorted cumulative snapshot after every step.
    pub fn follow(&mut self, pcm: &dyn PcmSource, cancel: &Cancel, listener: &mut dyn FnMut(Vec<Turn>)) -> Result<()> {
        let (chunk, right) = (LIVE_CHUNK, LIVE_RIGHT);
        let mut stream = Stream::new();
        let mut start = 0i64;
        loop {
            cancel.check()?;
            let done = pcm.finished();
            let samples = pcm.len() as i64;
            // Don't pad a temporary end: even the last lookahead mel needs its full STFT window.
            let needed = ((start + chunk + right) * FACTOR - 1) * HOP + WINDOW / 2;
            if !done && samples < needed { std::thread::sleep(Duration::from_millis(50)); continue }
            let valid = samples / HOP;
            let last = done && (start + chunk) * FACTOR >= valid;
            if start * FACTOR < valid { self.step(&mut stream, start, chunk, right, samples, pcm, !last, cancel)? }
            start += chunk;
            listener(stream.snapshot(if last { samples / 16 } else { start * FACTOR * 10 }));
            if last { return Ok(()) }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, stream: &mut Stream, start: i64, chunk: i64, right: i64, samples: i64,
            pcm: &dyn PcmSource, need_cache: bool, cancel: &Cancel) -> Result<()> {
        let duration_ms = samples / 16;
        let valid_features = samples / HOP;
        let total_features = valid_features + 1;
        let total_embeds = (total_features + FACTOR - 1) / FACTOR;
        let count = chunk.min(total_embeds - start) as usize;
        let input_embeds = (count as i64 + right).min(total_embeds - start) as usize;
        let feature_count = (input_embeds as i64 * FACTOR).min(total_features - start * FACTOR) as usize;
        let features = stream.features(&self.frontend, pcm, samples, start * FACTOR, feature_count, cancel)?;
        let mut cached = stream.state.embeds.clone();
        cached.extend_from_slice(&stream.state.fifo);
        let cached_frames = cached.len() / HIDDEN;
        let mut mask = vec![1i64; cached_frames + input_embeds];
        for i in 0..input_embeds {
            mask[cached_frames + i] = ((start + i as i64) * FACTOR < valid_features) as i64;
        }
        cancel.check()?;
        let outputs = self.session.run(ort::inputs![
            "input_features" => Tensor::from_array(([1usize, feature_count, MELS], features))?,
            "cached_embeds" => Tensor::from_array(([1usize, cached_frames, HIDDEN], cached))?,
            "attention_mask" => Tensor::from_array(([1usize, mask.len()], mask.clone()))?
        ])?;
        cancel.check()?;
        let tensor = |name: &str, expected: usize| -> Result<Vec<f32>> {
            let (_, values) = outputs[name].try_extract_tensor::<f32>()?;
            if values.len() != expected { bail!("Unexpected output size for {name}") }
            Ok(values.to_vec())
        };
        let logits = tensor("logits", (cached_frames + input_embeds) * FACTOR as usize * SPEAKERS)?;
        let mut f = 0usize;
        while f < count * FACTOR as usize && start * FACTOR + (f as i64) < valid_features {
            let time = (start * FACTOR + f as i64) * 10;
            for s in 0..SPEAKERS {
                let logit = logits[(cached_frames * FACTOR as usize + f) * SPEAKERS + s];
                if !logit.is_finite() { bail!("Non-finite Nemotron logits") }
                let on = logit > 0.0; // sigmoid(logit) > .5
                if on && stream.starts[s] < 0 { stream.starts[s] = time }
                if !on && stream.starts[s] >= 0 {
                    stream.turns.push(Turn { start_ms: stream.starts[s], end_ms: time.min(duration_ms), speaker: s as u32 + 1 });
                    stream.starts[s] = -1;
                }
            }
            f += 1;
        }
        if need_cache {
            let chunk_embeds = tensor("chunk_embeds", input_embeds * HIDDEN)?;
            let silence = tensor("silence_embeds", HIDDEN)?;
            stream.state.update(&chunk_embeds, &logits, &silence, &mask, count, cached_frames);
        }
        Ok(())
    }
}

struct Stream {
    state: State,
    turns: Vec<Turn>,
    starts: [i64; SPEAKERS],
    lookahead: Vec<f32>,
    lookahead_frame: i64,
}

impl Stream {
    fn new() -> Self { Self { state: State::default(), turns: Vec::new(), starts: [-1; SPEAKERS], lookahead: Vec::new(), lookahead_frame: 0 } }

    // A frame depends only on its absolute position, so the previous step's lookahead is reused as is.
    fn features(&mut self, frontend: &NemotronFrontend, pcm: &dyn PcmSource, samples: i64, first: i64, count: usize, cancel: &Cancel) -> Result<Vec<f32>> {
        let kept = if self.lookahead.is_empty() { 0 } else { self.lookahead_frame + (self.lookahead.len() / MELS) as i64 - first };
        let reused = if kept <= 0 || first < self.lookahead_frame { 0 } else { (count as i64).min(kept) as usize };
        let features = if reused == 0 { frontend.extract(pcm, samples, first, count, cancel)? } else {
            let offset = (first - self.lookahead_frame) as usize * MELS;
            let mut out = self.lookahead[offset..offset + reused * MELS].to_vec();
            if reused < count { out.extend(frontend.extract(pcm, samples, first + reused as i64, count - reused, cancel)?) }
            out
        };
        self.lookahead = features.clone();
        self.lookahead_frame = first;
        Ok(features)
    }

    fn snapshot(&self, duration_ms: i64) -> Vec<Turn> {
        let mut out = self.turns.clone();
        for s in 0..SPEAKERS {
            if self.starts[s] >= 0 { out.push(Turn { start_ms: self.starts[s], end_ms: duration_ms, speaker: s as u32 + 1 }) }
        }
        out.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then(a.speaker.cmp(&b.speaker)));
        out
    }
}

/// AOSC uses pre-transformer embeddings, not transformer output or averaged speaker vectors.
#[derive(Default)]
struct State {
    embeds: Vec<f32>,
    probs: Vec<f32>,
    fifo: Vec<f32>,
    compressed: bool,
}

impl State {
    fn update(&mut self, chunk: &[f32], logits: &[f32], silence: &[f32], mask: &[i64], count: usize, cached_frames: usize) {
        let (old_cache, old_fifo) = (self.embeds.len() / HIDDEN, self.fifo.len() / HIDDEN);
        let factor = FACTOR as usize;
        let mut pooled = vec![0f32; mask.len() * SPEAKERS];
        for f in 0..mask.len() {
            for s in 0..SPEAKERS {
                let mut sum = 0f64;
                for k in 0..factor { sum += 1.0 / (1.0 + (-(logits[(f * factor + k) * SPEAKERS + s] as f64)).exp()) }
                pooled[f * SPEAKERS + s] = if mask[f] == 0 { 0.0 } else { (sum / factor as f64) as f32 };
            }
        }
        let mut next_fifo = self.fifo.clone();
        next_fifo.extend_from_slice(&chunk[..count * HIDDEN]);
        let fifo_frames = old_fifo + count;
        if fifo_frames > FIFO {
            let popped = fifo_frames.min(UPDATE.max(fifo_frames - FIFO));
            let mut fifo_probs = pooled[old_cache * SPEAKERS..(old_cache + old_fifo) * SPEAKERS].to_vec();
            fifo_probs.extend_from_slice(&pooled[cached_frames * SPEAKERS..(cached_frames + count) * SPEAKERS]);
            let mut prior = if self.compressed { std::mem::take(&mut self.probs) } else { pooled[..old_cache * SPEAKERS].to_vec() };
            self.embeds.extend_from_slice(&next_fifo[..popped * HIDDEN]);
            prior.extend_from_slice(&fifo_probs[..popped * SPEAKERS]);
            self.probs = prior;
            next_fifo.drain(..popped * HIDDEN);
            if self.embeds.len() / HIDDEN > CACHE { self.compress(silence); self.compressed = true }
        }
        self.fifo = next_fifo;
    }

    fn compress(&mut self, silence: &[f32]) {
        let frames = self.embeds.len() / HIDDEN;
        let width = frames + 1;
        let mut scores = vec![vec![0f64; width]; SPEAKERS];
        for s in 0..SPEAKERS {
            let mut positives = 0;
            for f in 0..frames {
                let p = self.probs[f * SPEAKERS + s] as f64;
                let complements: f64 = (0..SPEAKERS).map(|k| (1.0 - self.probs[f * SPEAKERS + k] as f64).max(0.25).ln()).sum();
                let score = p.max(0.25).ln() - (1.0 - p).max(0.25).ln() + complements - 0.5f64.ln();
                scores[s][f] = if p > 0.5 { score } else { f64::NEG_INFINITY };
                if scores[s][f] > 0.0 { positives += 1 }
            }
            // (264/8 - 1) * .5 = 16 positive frames per speaker.
            for f in 0..frames {
                if positives >= 16 && scores[s][f] <= 0.0 { scores[s][f] = f64::NEG_INFINITY }
                if f >= CACHE { scores[s][f] += 0.05 }
            }
            boost(&mut scores[s], frames, 24, -2.0 * 0.5f64.ln());
            boost(&mut scores[s], frames, 48, -0.5f64.ln());
            scores[s][frames] = f64::INFINITY; // one learned silence slot per speaker
        }
        let score = |i: usize| scores[i / width][i % width];
        let mut ranked: Vec<usize> = (0..SPEAKERS * width).collect();
        ranked.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
        let none = ranked.len();
        let mut selected: Vec<usize> = ranked[..CACHE].iter().map(|&i| if score(i) == f64::NEG_INFINITY { none } else { i }).collect();
        selected.sort(); // speaker-major, chronological within each speaker
        let (mut embeds, mut probs) = (vec![0f32; CACHE * HIDDEN], vec![0f32; CACHE * SPEAKERS]);
        for (i, &index) in selected.iter().enumerate() {
            let frame = if index == none { frames } else { index % width };
            if frame == frames { embeds[i * HIDDEN..(i + 1) * HIDDEN].copy_from_slice(silence) } else {
                embeds[i * HIDDEN..(i + 1) * HIDDEN].copy_from_slice(&self.embeds[frame * HIDDEN..(frame + 1) * HIDDEN]);
                probs[i * SPEAKERS..(i + 1) * SPEAKERS].copy_from_slice(&self.probs[frame * SPEAKERS..(frame + 1) * SPEAKERS]);
            }
        }
        self.embeds = embeds;
        self.probs = probs;
    }
}

fn boost(scores: &mut [f64], frames: usize, top: usize, amount: f64) {
    let mut indices: Vec<usize> = (0..frames).collect();
    indices.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    for &i in indices.iter().take(top.min(frames)) { scores[i] += amount }
}
