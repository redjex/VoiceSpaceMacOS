//! Live (recording in progress) and offline transcription pipelines built on the two models.
use crate::gigaam::GigaAmRecognizer;
use crate::nemotron::NemotronDiarizer;
use crate::{alignment, boundary, group, is_cancelled, Cancel, PcmSource, Segment, Turn, RATE};
use anyhow::Result;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    /// Phrases grouped by speaker and pauses.
    pub segments: Vec<Segment>,
    /// Word-level output (speakers assigned when known).
    #[serde(skip)]
    pub words: Vec<Segment>,
    pub speakers: u32,
    pub speaker_failed: bool,
}

#[derive(Default)]
struct Shared { words: Vec<Segment>, turns: Vec<Turn>, failed: bool, diarized: bool }

impl Shared {
    fn transcript(&self) -> Transcript {
        let mut words = self.words.clone();
        let speakers = if self.diarized { alignment::assign(&mut words, &self.turns) } else { 0 };
        Transcript { segments: group(&words), words, speakers, speaker_failed: self.failed }
    }
}

/// Reads only published samples, one reusable ASR session, bounded latency (4..6 s windows).
/// Returns when `pcm` is finished and fully consumed, or on cancellation.
/// `min_window` is how much audio must be waiting before a quiet cut is looked for (`boundary::LIVE_MIN` on Android).
pub fn run_live(recognizer: &mut GigaAmRecognizer, models: &Path, pcm: Arc<dyn PcmSource>, speakers: bool, min_window: usize,
                cancel: &Cancel, output: &(dyn Fn(Transcript) + Sync)) -> Result<Transcript> {
    let shared = Mutex::new(Shared::default());
    let publish = |change: &dyn Fn(&mut Shared)| {
        let transcript = {
            let mut state = shared.lock().unwrap();
            change(&mut state);
            state.transcript()
        };
        output(transcript);
    };
    std::thread::scope(|scope| -> Result<()> {
        let speaker_cancel = cancel.clone();
        let publish = &publish;
        let speaker_pcm = pcm.clone();
        let speaker = speakers.then(|| scope.spawn(move || {
            let result = NemotronDiarizer::new(models).and_then(|mut diarizer| diarizer.follow(speaker_pcm.as_ref(), &speaker_cancel,
                &mut |turns| publish(&|s: &mut Shared| { s.turns = turns.clone(); s.diarized = true })));
            if let Err(error) = result {
                if !is_cancelled(&error) { publish(&|s: &mut Shared| s.failed = true) }
            }
        }));
        let asr = run_asr(recognizer, pcm.as_ref(), min_window as u64, cancel, &mut |words| publish(&|s: &mut Shared| s.words.extend(words.iter().cloned())));
        if asr.is_err() { cancel.cancel() }
        if let Some(handle) = speaker { let _ = handle.join(); }
        asr
    })?;
    let transcript = shared.into_inner().unwrap().transcript();
    Ok(transcript)
}

fn run_asr(recognizer: &mut GigaAmRecognizer, pcm: &dyn PcmSource, min_window: u64, cancel: &Cancel, output: &mut dyn FnMut(Vec<Segment>)) -> Result<()> {
    let mut cursor = 0u64;
    let mut next_check = min_window;
    loop {
        cancel.check()?;
        let ending = pcm.finished();
        let remaining = pcm.len() - cursor;
        if remaining < next_check && !ending { std::thread::sleep(Duration::from_millis(100)); continue }
        if remaining == 0 && ending { return Ok(()) }
        let length = remaining.min(boundary::LIVE_MAX as u64);
        let mut chunk = pcm.read(cursor, cursor + length);
        // Prefer a quiet boundary near the end; consume every sample exactly once.
        let cut = boundary::live_end(&chunk, remaining, ending);
        if cut == 0 { next_check = (boundary::LIVE_MAX as u64).min(length + RATE as u64 / 2); continue }
        next_check = min_window;
        chunk.truncate(cut);
        let mut words = recognizer.recognize(&chunk, cancel)?;
        let shift = (cursor * 1000 / RATE as u64) as i64;
        for word in words.iter_mut() { word.start_ms += shift; word.end_ms += shift }
        if !words.is_empty() { output(words) }
        cursor += cut as u64;
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "stage", content = "percent")]
pub enum Stage { Recognizing(u32), Speakers(u32) }

/// Finished audio: ASR over <=20 s windows, then optional speaker pass. Partial results stream out.
pub fn transcribe(recognizer: &mut GigaAmRecognizer, models: &Path, audio: &Vec<f32>, speakers: bool, cancel: &Cancel,
                  progress: &mut dyn FnMut(Stage, Option<&Transcript>)) -> Result<Transcript> {
    let mut words = Vec::new();
    let mut start = 0;
    progress(Stage::Recognizing(0), None);
    while start < audio.len() {
        cancel.check()?;
        let end = boundary::offline_end(audio, start);
        let mut chunk = recognizer.recognize(&audio[start..end], cancel)?;
        let shift = (start * 1000 / RATE) as i64;
        for word in chunk.iter_mut() { word.start_ms += shift; word.end_ms += shift }
        words.extend(chunk);
        start = end;
        let partial = Transcript { segments: group(&words), ..Default::default() };
        progress(Stage::Recognizing((start * 100 / audio.len()) as u32), Some(&partial));
    }
    let mut shared = Shared { words, ..Default::default() };
    if speakers && !shared.words.is_empty() {
        let result = NemotronDiarizer::new(models)
            .and_then(|mut d| d.diarize(audio, cancel, &mut |p| progress(Stage::Speakers(p), None)));
        match result {
            Ok(turns) => { shared.turns = turns; shared.diarized = true }
            Err(error) if is_cancelled(&error) => return Err(error),
            Err(_) => shared.failed = true,
        }
    }
    Ok(shared.transcript())
}
