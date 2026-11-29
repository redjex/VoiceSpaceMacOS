//! VoiceSpace speech engine: GigaAM v3 RNNT recognition and Nemotron speaker diarization.
//! Rust port of the Android/JVM classes from the VoiceSpace repository; keep both in step.
pub mod alignment;
pub mod boundary;
pub mod decode;
pub mod resample;
pub mod gigaam;
pub mod gigaam_frontend;
pub mod live;
pub mod nemotron;
pub mod nemotron_frontend;
pub mod wav;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

pub const RATE: usize = 16000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub speaker: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub start_ms: i64,
    pub end_ms: i64,
    pub speaker: u32,
}

/// Cooperative cancellation, checked between native calls.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("cancelled") }
}
impl std::error::Error for Cancelled {}

impl Cancel {
    pub fn new() -> Self { Self::default() }
    pub fn cancel(&self) { self.0.store(true, Ordering::SeqCst) }
    pub fn is_cancelled(&self) -> bool { self.0.load(Ordering::SeqCst) }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { bail!(Cancelled) }
        Ok(())
    }
}

/// Read-only view over 16 kHz mono PCM, either a finished array or a recording in progress.
pub trait PcmSource: Send + Sync {
    /// Samples published so far.
    fn len(&self) -> u64;
    /// Normalized samples in `[start, end)`; the range must be within `len()`.
    fn read(&self, start: u64, end: u64) -> Vec<f32>;
    /// True once no more samples will be appended.
    fn finished(&self) -> bool { true }
}

impl PcmSource for Vec<f32> {
    fn len(&self) -> u64 { self.as_slice().len() as u64 }
    fn read(&self, start: u64, end: u64) -> Vec<f32> { self[start as usize..end as usize].to_vec() }
}

/// Growing PCM16 buffer shared by the microphone writer and the model readers.
#[derive(Default)]
pub struct LivePcm {
    samples: RwLock<Vec<i16>>,
    done: AtomicBool,
}

impl LivePcm {
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }
    pub fn push(&self, samples: &[i16]) { self.samples.write().unwrap().extend_from_slice(samples) }
    pub fn finish(&self) { self.done.store(true, Ordering::SeqCst) }
    pub fn snapshot(&self) -> Vec<i16> { self.samples.read().unwrap().clone() }
    pub fn to_f32(&self) -> Vec<f32> { self.samples.read().unwrap().iter().map(|&s| s as f32 / 32768.0).collect() }
}

impl PcmSource for LivePcm {
    fn len(&self) -> u64 { self.samples.read().unwrap().len() as u64 }
    fn read(&self, start: u64, end: u64) -> Vec<f32> {
        self.samples.read().unwrap()[start as usize..end as usize].iter().map(|&s| s as f32 / 32768.0).collect()
    }
    // Read finish before len, so the final sample publication is visible.
    fn finished(&self) -> bool { self.done.load(Ordering::SeqCst) }
}

pub fn is_cancelled(error: &anyhow::Error) -> bool { error.downcast_ref::<Cancelled>().is_some() }

pub(crate) fn environment() -> Result<&'static ort::environment::Environment> {
    static ENV: OnceLock<std::result::Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| ort::init().with_name("voicespace").build().map_err(|e| e.to_string()))
        .as_ref().map_err(|e| anyhow::anyhow!("ONNX Runtime: {e}"))
}

/// Words with the same speaker become phrases: split on a 900 ms gap, 6 s length or sentence end.
pub fn group(words: &[Segment]) -> Vec<Segment> {
    let mut result: Vec<Segment> = Vec::new();
    for word in words {
        let text = word.text.trim();
        if text.is_empty() { continue }
        let split = match result.last() {
            None => true,
            Some(current) => current.speaker != word.speaker || word.start_ms - current.end_ms > 900
                || word.end_ms - current.start_ms > 6000
                || current.text.chars().last().is_some_and(|c| ".!?…".contains(c)),
        };
        if split {
            result.push(Segment { start_ms: word.start_ms, end_ms: word.end_ms, speaker: word.speaker.clone(), text: text.to_string() });
        } else {
            let current = result.last_mut().unwrap();
            current.end_ms = current.end_ms.max(word.end_ms);
            if !text.chars().next().is_some_and(|c| ",.:;!?…".contains(c)) { current.text.push(' ') }
            current.text.push_str(text);
        }
    }
    result
}

/// Plain text of a transcript, one paragraph per speaker change when speakers are known.
pub fn plain_text(words: &[Segment]) -> String {
    let mut out = String::new();
    for word in words {
        let text = word.text.trim();
        if text.is_empty() { continue }
        if !out.is_empty() && !text.chars().next().is_some_and(|c| ",.:;!?…".contains(c)) { out.push(' ') }
        out.push_str(text);
    }
    out
}
