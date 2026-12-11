mod auth;
mod models;
mod platform;
mod protect;
mod recorder;
mod session;
mod store;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use voicespace_engine::gigaam::GigaAmRecognizer;
use voicespace_engine::Cancel;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub light: bool,
    pub accent: u8,
    pub tone: u8,
    pub text: u8,
    pub animations: bool,
    pub language: String,
    /// Speaker separation in Live chat and as the default for imports.
    pub speakers: bool,
    /// Global dictation shortcut, empty to disable.
    pub hotkey: String,
    /// Paste dictated text into the window that had focus.
    pub auto_insert: bool,
    pub microphone: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { light: false, accent: 0, tone: 0, text: 1, animations: true, language: "ru".into(), speakers: false,
            hotkey: if cfg!(target_os = "macos") { "Super+Shift+Space" } else { "Ctrl+Shift+Space" }.into(), auto_insert: true, microphone: String::new() }
    }
}

pub struct AppState {
    pub dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub auth: auth::Auth,
    /// Loaded once and shared; whoever holds the lock owns the model for a whole pass.
    pub recognizer: Arc<Mutex<Option<GigaAmRecognizer>>>,
    pub session: Mutex<Option<session::Active>>,
    pub jobs: Mutex<HashMap<String, Cancel>>,
    pub models_job: Mutex<Option<Cancel>>,
}

impl AppState {
    pub fn models_dir(&self) -> PathBuf { self.dir.join("models") }
    pub fn store(&self) -> Result<store::Store, String> { store::Store::open(&self.dir, &self.auth.owner()?).map_err(text) }
    pub fn settings(&self) -> Settings { self.settings.lock().unwrap().clone() }
}

pub fn text(error: impl std::fmt::Display) -> String { format!("{error:#}") }

fn save_settings(state: &AppState, settings: &Settings) -> Result<(), String> {
    let tmp = state.dir.join("settings.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(settings).map_err(text)?).map_err(text)?;
    std::fs::rename(tmp, state.dir.join("settings.json")).map_err(text)
}

fn apply_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    shortcuts.unregister_all().map_err(text)?;
    if hotkey.trim().is_empty() { return Ok(()) }
    shortcuts.register(hotkey).map_err(|e| format!("hotkey: {e}"))
}

/// Loads the recognizer ahead of the first recording so that it starts without a pause.
pub fn preload(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        if !models::ready(&state.models_dir()) { return }
        let mut guard = state.recognizer.lock().unwrap();
        if guard.is_none() { *guard = GigaAmRecognizer::new(&state.models_dir()).ok() }
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap { settings: Settings, models: models::Status, session: session::Info, version: String, hotkey_error: Option<String> }

#[tauri::command]
fn bootstrap(app: AppHandle, state: State<AppState>) -> Bootstrap {
    let settings = state.settings();
    let hotkey_error = (!settings.hotkey.is_empty() && !app.global_shortcut().is_registered(settings.hotkey.as_str())).then(|| settings.hotkey.clone());
    Bootstrap { models: models::status(&state.models_dir()), session: session::info(&state), version: app.package_info().version.to_string(), hotkey_error, settings }
}

#[tauri::command]
fn settings_set(app: AppHandle, state: State<AppState>, settings: Settings) -> Result<(), String> {
    let previous = state.settings();
    if previous.hotkey != settings.hotkey || (!settings.hotkey.is_empty() && !app.global_shortcut().is_registered(settings.hotkey.as_str())) {
        if let Err(error) = apply_hotkey(&app, &settings.hotkey) {
            let _ = apply_hotkey(&app, &previous.hotkey);
            return Err(error);
        }
    }
    save_settings(&state, &settings)?;
    *state.settings.lock().unwrap() = settings.clone();
    let _ = app.emit("settings", settings);
    Ok(())
}

#[tauri::command]
fn hotkey_capture(app: AppHandle, state: State<AppState>, active: bool) -> Result<(), String> {
    if active { app.global_shortcut().unregister_all().map_err(text) }
    else { apply_hotkey(&app, &state.settings().hotkey) }
}

#[tauri::command]
fn microphones() -> Vec<String> { recorder::devices() }

#[tauri::command]
async fn privacy_settings(app: AppHandle, kind: String) -> Result<(), String> {
    blocking(move || {
        match kind.as_str() {
            "accessibility" => {
                if !platform::request_accessibility() { platform::open_privacy(&app, &kind)?; }
            }
            "microphone" => {
                if platform::microphone().is_err() { platform::open_privacy(&app, &kind)?; }
            }
            _ => return Err("invalid_request".into()),
        }
        Ok(())
    }).await
}

#[tauri::command]
fn permissions_status() -> platform::Permissions { platform::permissions() }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelsEvent { state: &'static str, completed: u64, total: u64, file: String, error: Option<String>, status: Option<models::Status> }

fn models_job(app: AppHandle, source: Option<PathBuf>) -> Result<(), String> {
    let state = app.state::<AppState>();
    let cancel = Cancel::new();
    {
        let mut job = state.models_job.lock().unwrap();
        if job.is_some() { return Err("busy".into()) }
        *job = Some(cancel.clone());
    }
    let dir = state.models_dir();
    let app = app.clone();
    std::thread::spawn(move || {
        let mut progress = |completed: u64, total: u64, file: &str| {
            let _ = app.emit("models", ModelsEvent { state: "running", completed, total, file: file.into(), error: None, status: None });
        };
        let result = match &source {
            Some(folder) => models::import(&dir, folder, &cancel, &mut progress),
            None => models::download(&dir, &cancel, &mut progress),
        };
        let state = app.state::<AppState>();
        *state.models_job.lock().unwrap() = None;
        let status = Some(models::status(&dir));
        let (name, error) = match result {
            Ok(()) => ("done", None),
            Err(error) if voicespace_engine::is_cancelled(&error) => ("cancelled", None),
            Err(error) => ("error", Some(text(error))),
        };
        let _ = app.emit("models", ModelsEvent { state: name, completed: 0, total: models::total(), file: String::new(), error, status });
        preload(&app);
    });
    Ok(())
}

#[tauri::command]
fn models_status(state: State<AppState>) -> models::Status { models::status(&state.models_dir()) }
#[tauri::command]
fn models_download(app: AppHandle) -> Result<(), String> { models_job(app, None) }
#[tauri::command]
fn models_import(app: AppHandle, folder: String) -> Result<(), String> { models_job(app, Some(PathBuf::from(folder))) }
#[tauri::command]
fn models_cancel(state: State<AppState>) {
    if let Some(cancel) = state.models_job.lock().unwrap().as_ref() { cancel.cancel() }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(text)?
}

#[tauri::command]
async fn auth_begin(app: AppHandle, provider: String) -> Result<(), String> {
    if provider != "google" && provider != "telegram" { return Err("invalid_request".into()) }
    blocking(move || {
        let url = app.state::<AppState>().auth.begin(&provider)?;
        tauri_plugin_opener::OpenerExt::opener(&app).open_url(url, None::<&str>).map_err(|_| "browser_error".to_string())
    }).await
}

#[tauri::command]
async fn auth_restore(app: AppHandle) -> Result<auth::State, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let result = state.auth.restore()?;
        if let Ok(store) = state.store() { store.recover() }
        Ok(result)
    }).await
}

#[tauri::command]
async fn avatar(url: String) -> Result<String, String> { blocking(move || auth::avatar(&url)).await }

#[tauri::command]
async fn auth_logout(app: AppHandle) -> Result<(), String> {
    blocking(move || { app.state::<AppState>().auth.logout(); Ok(()) }).await
}

#[tauri::command]
fn recordings_list(state: State<AppState>) -> Result<Vec<store::Entry>, String> { Ok(state.store()?.list()) }

#[tauri::command]
fn recordings_delete(state: State<AppState>, id: String) -> Result<(), String> { state.store()?.delete(&id).map_err(text) }

#[tauri::command]
fn recordings_rename(state: State<AppState>, id: String, title: String) -> Result<(), String> {
    let store = state.store()?;
    let mut entry = store.get(&id).map_err(text)?;
    entry.title = title.trim().chars().take(120).collect();
    store.save(&entry).map_err(text)
}

#[tauri::command]
fn recordings_audio(state: State<AppState>, id: String) -> Result<String, String> {
    let store = state.store()?;
    store.get(&id).map_err(text)?;
    Ok(store.audio_path(&id).display().to_string())
}

#[tauri::command]
fn export_text(path: String, contents: String) -> Result<(), String> { std::fs::write(path, contents).map_err(text) }

#[tauri::command]
fn copy_text(contents: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(contents)).map_err(text)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, _, event| {
            if event.state() == ShortcutState::Pressed {
                let app = app.clone();
                std::thread::spawn(move || session::toggle_dictation(&app));
            }
        }).build())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let settings: Settings = std::fs::read(dir.join("settings.json")).ok()
                .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let hotkey = settings.hotkey.clone();
            app.manage(AppState { auth: auth::Auth::new(&dir), dir, settings: Mutex::new(settings), recognizer: Arc::default(),
                session: Mutex::new(None), jobs: Mutex::default(), models_job: Mutex::new(None) });
            let _ = apply_hotkey(app.handle(), &hotkey);
            session::create_overlay(app.handle());
            preload(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            // The hidden overlay must not keep the process alive after the main window closes.
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) { window.app_handle().exit(0) }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap, settings_set, hotkey_capture, microphones, privacy_settings, permissions_status, models_status, models_download, models_import, models_cancel,
            auth_begin, auth_restore, auth_logout, avatar,
            recordings_list, recordings_delete, recordings_rename, recordings_audio, export_text, copy_text,
            session::session_start, session::session_stop, session::session_cancel,
            session::import_start, session::retranscribe, session::job_cancel
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoiceSpace");
}
