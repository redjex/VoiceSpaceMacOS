//! Any supported audio file to 16 kHz mono normalized PCM (Symphonia, no ffmpeg).
use crate::resample::Resampler;
use crate::{wav, Cancel, RATE};
use anyhow::{anyhow, bail, Context, Result};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const MAX_SECONDS: u64 = 3 * 60 * 60;

/// Decodes, mixes to mono and resamples; progress receives 0.0..=1.0 when the length is known.
pub fn decode_file(path: &Path, cancel: &Cancel, progress: &mut dyn FnMut(f32)) -> Result<Vec<f32>> {
    if let Some(samples) = wav::read_recorder(path)? { return Ok(samples) }
    let file = std::fs::File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) { hint.with_extension(ext); }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| anyhow!("Unsupported audio format: {e}"))?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No audio track"))?;
    let track_id = track.id;
    let frames = track.codec_params.n_frames.unwrap_or(0);
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Unsupported audio codec: {e}"))?;
    let mut resampler: Option<Resampler> = None;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let (mut out, mut decoded) = (Vec::new(), 0u64);
    loop {
        cancel.check()?;
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(anyhow!("Cannot read audio: {e}")),
        };
        if packet.track_id() != track_id { continue }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => continue,
            Err(e) => return Err(anyhow!("Cannot decode audio: {e}")),
        };
        let spec = *audio.spec();
        let channels = spec.channels.count().max(1);
        if buffer.as_ref().is_none_or(|b| b.capacity() < audio.capacity() * channels) {
            buffer = Some(SampleBuffer::new(audio.capacity() as u64, spec));
        }
        let samples = buffer.as_mut().unwrap();
        samples.copy_interleaved_ref(audio);
        let mono: Vec<f32> = samples.samples().chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
        decoded += mono.len() as u64;
        out.extend(resampler.get_or_insert_with(|| Resampler::new(spec.rate, RATE as u32)).process(&mono));
        if out.len() as u64 > MAX_SECONDS * RATE as u64 { bail!("Audio is longer than {} hours", MAX_SECONDS / 3600) }
        if frames > 0 { progress((decoded as f32 / frames as f32).min(1.0)) }
    }
    if let Some(r) = resampler.as_mut() { out.extend(r.finish()) }
    if out.len() < 3200 { bail!("Audio is too short or empty") }
    for s in out.iter_mut() { *s = s.clamp(-1.0, 1.0) }
    Ok(out)
}
