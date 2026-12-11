//! Live recording sessions (chat and dictation) and file transcription jobs.
use crate::recorder::Recorder;
use crate::store::{self, Entry};
use crate::{models, text, AppState};
use anyhow::Result;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use voicespace_engine::gigaam::GigaAmRecognizer;
use voicespace_engine::live::{self, Stage, Transcript};
use voicespace_engine::resample::to_i16;
use voicespace_engine::{decode, is_cancelled, plain_text, wav, Cancel, LivePcm, PcmSource, RATE};

const OVERLAY: (f64, f64) = (230.0, 56.0);
// Dictation looks for a pause after 2 s instead of 4 s, so text reaches the target window sooner.
const DICTATION_WINDOW: usize = RATE * 2;
const FINAL_PASS_SAMPLES: u64 = RATE as u64 * 60 * 10;

pub struct Active {
    mode: String,
    speakers: bool,
    from_hotkey: bool,
    recorder: Option<Recorder>,
    cancel: Cancel,
    started: Instant,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    /// "idle", "recording" or "processing".
    state: String,
    mode: String,
    speakers: bool,
    from_hotkey: bool,
    error: Option<String>,
}

pub fn info(state: &AppState) -> Info {
    match state.session.lock().unwrap().as_ref() {
        Some(active) => Info { state: if active.recorder.is_some() { "recording" } else { "processing" }.into(),
            mode: active.mode.clone(), speakers: active.speakers, from_hotkey: active.from_hotkey, error: None },
        None => Info { state: "idle".into(), ..Default::default() },
    }
}

fn announce(app: &AppHandle, error: Option<String>) {
    let mut info = info(&app.state::<AppState>());
    info.error = error;
    let _ = app.emit("session", info);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Level { level: f32, elapsed_ms: u64 }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Done { entry: Option<Entry>, mode: String, text: String, pasted: bool }

pub fn create_overlay(app: &AppHandle) {
    let _ = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("index.html".into()))
        .title("VoiceSpace").inner_size(OVERLAY.0, OVERLAY.1).decorations(false).transparent(true).shadow(false)
        .always_on_top(true).skip_taskbar(true).resizable(false).focused(false).focusable(false).visible(false)
        .build();
}

fn overlay(app: &AppHandle, visible: bool) {
    let Some(window) = app.get_webview_window("overlay") else { return };
    if !visible { let _ = window.hide(); return }
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let (size, origin, scale) = (monitor.size(), monitor.position(), monitor.scale_factor());
        let (width, height) = ((OVERLAY.0 * scale) as i32, (OVERLAY.1 * scale) as i32);
        let _ = window.set_position(tauri::PhysicalPosition::new(
            origin.x + (size.width as i32 - width) / 2, origin.y + size.height as i32 - height - (96.0 * scale) as i32));
    }
    let _ = window.show();
}

fn main_focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false))
}

fn release_modifiers(enigo: &mut enigo::Enigo) {
    use enigo::{Direction, Key, Keyboard};
    // Whatever is still held from the shortcut would turn the input into Ctrl+Shift+something.
    for key in [Key::Shift, Key::Control, Key::Alt, Key::Meta] { let _ = enigo.key(key, Direction::Release); }
}

fn paste(contents: &str) -> Result<()> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    arboard::Clipboard::new()?.set_text(contents)?;
    std::thread::sleep(Duration::from_millis(120));
    let mut enigo = Enigo::new(&Settings::default())?;
    release_modifiers(&mut enigo);
    let modifier = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };
    enigo.key(modifier, Direction::Press)?;
    // Physical ANSI V on macOS: Unicode lookup depends on the active (often Russian) layout.
    #[cfg(target_os = "macos")]
    let pressed = enigo.raw(9, Direction::Click);
    #[cfg(windows)]
    let pressed = enigo.key(Key::V, Direction::Click);
    #[cfg(not(any(target_os = "macos", windows)))]
    let pressed = enigo.key(Key::Unicode('v'), Direction::Click);
    enigo.key(modifier, Direction::Release)?;
    Ok(pressed?)
}

/// Types text into the focused window as Unicode input, leaving the clipboard alone.
fn type_text(contents: &str) -> Result<()> {
    use enigo::{Enigo, Keyboard, Settings};
    let mut enigo = Enigo::new(&Settings::default())?;
    release_modifiers(&mut enigo);
    std::thread::sleep(Duration::from_millis(60));
    Ok(enigo.text(contents)?)
}

pub fn start(app: &AppHandle, mode: &str, speakers: bool, from_hotkey: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    if mode != "chat" && mode != "dictation" { return Err("invalid_request".into()) }
    state.auth.owner()?;
    if !models::ready(&state.models_dir()) { return Err("models_missing".into()) }
    if mode == "dictation" && state.settings().auto_insert && !crate::platform::accessibility() {
        if !crate::platform::request_accessibility() {
            let _ = crate::platform::open_privacy(app, "accessibility");
            return Err("accessibility_permission".into());
        }
    }
    if let Err(error) = crate::platform::microphone() {
        let _ = crate::platform::open_privacy(app, "microphone");
        return Err(text(error));
    }
    let pcm = {
        let mut session = state.session.lock().unwrap();
        if session.is_some() { return Err("busy".into()) }
        let microphone = state.settings().microphone;
        let recorder = Recorder::start(Some(microphone)).map_err(text)?;
        let pcm = recorder.pcm.clone();
        *session = Some(Active { mode: mode.into(), speakers, from_hotkey, recorder: Some(recorder), cancel: Cancel::new(), started: Instant::now() });
        pcm
    };
    announce(app, None);
    if from_hotkey && !main_focused(app) { overlay(app, true) }
    let ticker = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(50));
        let state = ticker.state::<AppState>();
        let level = match state.session.lock().unwrap().as_ref() {
            Some(Active { recorder: Some(recorder), started, .. }) => Level { level: recorder.level(), elapsed_ms: started.elapsed().as_millis() as u64 },
            _ => return,
        };
        let _ = ticker.emit("session-level", level);
    });
    let worker = app.clone();
    std::thread::spawn(move || run(worker, pcm));
    Ok(())
}

fn run(app: AppHandle, pcm: Arc<LivePcm>) {
    let state = app.state::<AppState>();
    let (mode, speakers, cancel) = match state.session.lock().unwrap().as_ref() {
        Some(active) => (active.mode.clone(), active.speakers, active.cancel.clone()),
        None => return,
    };
    let models = state.models_dir();
    let typed = std::sync::Mutex::new(String::new());
    let result = (|| -> Result<Transcript> {
        let mut guard = state.recognizer.lock().unwrap();
        if guard.is_none() { *guard = Some(GigaAmRecognizer::new(&models)?) }
        let source: Arc<dyn PcmSource> = pcm.clone();
        let recognizer = guard.as_mut().unwrap();
        let window = if mode == "dictation" { DICTATION_WINDOW } else { voicespace_engine::boundary::LIVE_MIN };
        let transcript = live::run_live(recognizer, &models, source, speakers, window, &cancel, &|transcript| {
            // Recognized words are only ever appended, so the part not yet typed is a plain suffix.
            if mode == "dictation" && state.settings().auto_insert && !main_focused(&app) {
                let full = plain_text(&transcript.words);
                let mut typed = typed.lock().unwrap();
                if full.len() > typed.len() && full.starts_with(typed.as_str()) && type_text(&full[typed.len()..]).is_ok() { *typed = full }
            }
            let _ = app.emit("session-update", transcript);
        })?;
        // Live windows are cut every few seconds and each cut can damage a word or the casing after it.
        // A short dictation that was not typed along the way is cheap to recognize once more as a whole.
        if mode != "dictation" || transcript.words.is_empty() || pcm.len() > FINAL_PASS_SAMPLES || !typed.lock().unwrap().is_empty() { return Ok(transcript) }
        live::transcribe(recognizer, &models, &pcm.to_f32(), false, &cancel, &mut |_, _| {})
    })();
    // Dropping the session stops the microphone if recognition failed while it was still recording.
    let active = state.session.lock().unwrap().take();
    let from_hotkey = active.as_ref().is_some_and(|a| a.from_hotkey);
    drop(active);
    let samples = pcm.snapshot();
    let mut error = None;
    let outcome = match result {
        Err(failure) if is_cancelled(&failure) => None,
        Err(failure) => { error = Some(text(failure)); Some(Transcript::default()) }
        Ok(transcript) => Some(transcript),
    };
    if let Some(transcript) = outcome.filter(|_| samples.len() >= RATE / 5) {
        let contents = plain_text(&transcript.words);
        let keep = error.is_some() || !(mode == "dictation" && contents.is_empty());
        let saved = (|| -> Result<Entry, String> {
            let store = state.store()?;
            let mut entry = store.create(&mode, &store::title_from(&transcript.segments));
            wav::write(&store.audio_path(&entry.id), &samples).map_err(text)?;
            entry.duration_ms = samples.len() as u64 * 1000 / RATE as u64;
            entry.speaker_count = transcript.speakers;
            entry.status = if error.is_some() { "saved" } else if transcript.segments.is_empty() { "no_speech" }
                else if transcript.speaker_failed { "speaker_error" } else { "completed" }.into();
            entry.segments = transcript.segments.clone();
            store.save(&entry).map_err(text)?;
            Ok(entry)
        })();
        let entry = if keep { saved.map_err(|e| error.get_or_insert(e).clone()).ok() } else { None };
        let typed = typed.into_inner().unwrap();
        let mut pasted = !typed.is_empty();
        if mode == "dictation" && contents.len() > typed.len() && state.settings().auto_insert {
            // With our own window in front the text is already on screen: only fill the clipboard.
            if main_focused(&app) { let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(contents.clone())); }
            else if contents.starts_with(&typed) { pasted = if typed.is_empty() { paste(&contents) } else { type_text(&contents[typed.len()..]) }.is_ok() }
        }
        let _ = app.emit("session-done", Done { entry, mode, text: contents, pasted });
    }
    announce(&app, error.clone());
    if from_hotkey && error.is_some() { std::thread::sleep(Duration::from_millis(2500)) }
    if state.session.lock().unwrap().is_none() { overlay(&app, false) }
}

fn stop(app: &AppHandle, cancel: bool) {
    let state = app.state::<AppState>();
    let recorder = {
        let mut session = state.session.lock().unwrap();
        let Some(active) = session.as_mut() else { return };
        if cancel { active.cancel.cancel() }
        active.recorder.take()
    };
    // Joining the capture thread happens outside the lock; the level ticker takes it every 50 ms.
    drop(recorder);
    announce(app, None);
}

pub fn toggle_dictation(app: &AppHandle) {
    let current = info(&app.state::<AppState>());
    match current.state.as_str() {
        "idle" => if let Err(error) = start(app, "dictation", false, true) {
            // Signed out, the shortcut does nothing at all: no overlay, no message.
            if error == "unauthorized" { return }
            let _ = app.emit("session", Info { state: "idle".into(), from_hotkey: true, error: Some(error), ..Default::default() });
            if !main_focused(app) {
                overlay(app, true);
                let app = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    if app.state::<AppState>().session.lock().unwrap().is_none() { overlay(&app, false) }
                });
            }
        },
        "recording" => stop(app, false),
        _ => {}
    }
}

#[tauri::command]
pub async fn session_start(app: AppHandle, mode: String, speakers: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || start(&app, &mode, speakers, false)).await.map_err(text)?
}
#[tauri::command]
pub fn session_stop(app: AppHandle) { stop(&app, false) }
#[tauri::command]
pub fn session_cancel(app: AppHandle) { stop(&app, true) }

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    id: String,
    title: String,
    /// "waiting", "decoding", "recognizing", "speakers", "done", "error" or "cancelled".
    stage: String,
    percent: u32,
    transcript: Option<Transcript>,
    entry: Option<Entry>,
    error: Option<String>,
}

fn job(app: AppHandle, mut entry: Entry, source: PathBuf, speakers: bool, imported: bool) {
    let state = app.state::<AppState>();
    let cancel = Cancel::new();
    state.jobs.lock().unwrap().insert(entry.id.clone(), cancel.clone());
    let (id, title) = (entry.id.clone(), entry.title.clone());
    let emit = |stage: &str, percent: u32, transcript: Option<&Transcript>| {
        let _ = app.emit("job", Job { id: id.clone(), title: title.clone(), stage: stage.into(), percent, transcript: transcript.cloned(), ..Default::default() });
    };
    emit("decoding", 0, None);
    let result = (|| -> Result<Transcript> {
        let store = state.store().map_err(anyhow::Error::msg)?;
        let audio = decode::decode_file(&source, &cancel, &mut |fraction| emit("decoding", (fraction * 100.0) as u32, None))?;
        if imported {
            let samples: Vec<i16> = audio.iter().map(|&s| to_i16(s)).collect();
            wav::write(&store.audio_path(&entry.id), &samples)?;
        }
        entry.duration_ms = audio.len() as u64 * 1000 / RATE as u64;
        if imported {
            entry.status = "saved".into();
            store.save(&entry)?;
        }
        emit("waiting", 0, None);
        let models = state.models_dir();
        let mut guard = state.recognizer.lock().unwrap();
        cancel.check()?;
        if guard.is_none() { *guard = Some(GigaAmRecognizer::new(&models)?) }
        live::transcribe(guard.as_mut().unwrap(), &models, &audio, speakers, &cancel, &mut |stage, partial| match stage {
            Stage::Recognizing(percent) => emit("recognizing", percent, partial),
            Stage::Speakers(percent) => emit("speakers", percent, None),
        })
    })();
    state.jobs.lock().unwrap().remove(&entry.id);
    let mut done = Job { id: entry.id.clone(), title: entry.title.clone(), percent: 100, ..Default::default() };
    match result {
        Ok(transcript) => {
            entry.speaker_count = transcript.speakers;
            entry.status = if transcript.segments.is_empty() { "no_speech" } else if transcript.speaker_failed { "speaker_error" } else { "completed" }.into();
            entry.segments = transcript.segments;
            match state.store().and_then(|store| store.save(&entry).map_err(text)) {
                Ok(()) => { done.stage = "done".into(); done.entry = Some(entry) }
                Err(error) => { done.stage = "error".into(); done.error = Some(error) }
            }
        }
        Err(error) if is_cancelled(&error) => {
            // A cancelled import leaves nothing behind; a cancelled repeat keeps the previous text.
            if imported { if let Ok(store) = state.store() { let _ = store.delete(&entry.id); } }
            done.stage = "cancelled".into();
        }
        Err(error) => { done.stage = "error".into(); done.error = Some(text(error)) }
    }
    let _ = app.emit("job", done);
}

#[tauri::command]
pub fn import_start(app: AppHandle, state: State<AppState>, path: String, speakers: bool) -> Result<String, String> {
    if !models::ready(&state.models_dir()) { return Err("models_missing".into()) }
    let source = PathBuf::from(&path);
    if !source.is_file() { return Err("file_missing".into()) }
    let title = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let entry = state.store()?.create("import", &title);
    let id = entry.id.clone();
    std::thread::spawn(move || job(app, entry, source, speakers, true));
    Ok(id)
}

#[tauri::command]
pub fn retranscribe(app: AppHandle, state: State<AppState>, id: String, speakers: bool) -> Result<(), String> {
    if !models::ready(&state.models_dir()) { return Err("models_missing".into()) }
    if state.jobs.lock().unwrap().contains_key(&id) { return Err("busy".into()) }
    let store = state.store()?;
    let entry = store.get(&id).map_err(text)?;
    let source = store.audio_path(&id);
    std::thread::spawn(move || job(app, entry, source, speakers, false));
    Ok(())
}

#[tauri::command]
pub fn job_cancel(state: State<AppState>, id: String) {
    if let Some(cancel) = state.jobs.lock().unwrap().get(&id) { cancel.cancel() }
}
