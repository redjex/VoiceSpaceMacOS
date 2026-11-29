//! Browser sign-in against the VoiceSpace auth server (S256 challenge, polling exchange).
//! Provider secrets never enter the application; the session token is kept DPAPI-protected.
use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const BASE: &str = "https://voice.uneed.bond";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct User {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    request_id: Option<String>,
    verifier: Option<String>,
    expires: u64,
    token: Option<String>,
    user: Option<User>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum State {
    SignedOut,
    Waiting,
    /// `offline` means the saved session could not be re-checked and is trusted for now.
    SignedIn { user: User, offline: bool },
}

/// The lock keeps overlapping polls from racing: the exchange is single-use, and the loser of a race
/// would otherwise see an error and wipe the session the winner has just saved.
pub struct Auth { file: PathBuf, lock: std::sync::Mutex<()> }

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| anyhow!("random: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Errors are server codes ("unauthorized", "rate_limited", ...) or "network_error".
fn request(path: &str, body: Option<Value>, token: Option<&str>) -> std::result::Result<Value, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).redirects(0).build();
    let url = format!("{BASE}{path}");
    let mut call = if body.is_some() { agent.post(&url) } else { agent.get(&url) }.set("Accept", "application/json");
    if let Some(token) = token { call = call.set("Authorization", &format!("Bearer {token}")) }
    let response = match body { Some(body) => call.send_json(body), None => call.call() };
    match response {
        Ok(response) if response.status() < 300 => response.into_json::<Value>().map_err(|_| "invalid_response".to_string()),
        Ok(_) => Err("network_error".into()),
        Err(ureq::Error::Status(_, response)) => Err(response.into_json::<Value>().ok()
            .and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or_else(|| "network_error".into())),
        Err(_) => Err("network_error".into()),
    }
}

impl Auth {
    pub fn new(root: &Path) -> Self { Self { file: root.join("session.bin"), lock: std::sync::Mutex::new(()) } }

    fn load(&self) -> Saved {
        std::fs::read(&self.file).ok().and_then(|b| crate::protect::unprotect(&b).ok())
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, saved: &Saved) -> std::result::Result<(), String> {
        let write = || -> Result<()> {
            let tmp = self.file.with_extension("tmp");
            std::fs::write(&tmp, crate::protect::protect(&serde_json::to_vec(saved)?)?)?;
            std::fs::rename(tmp, &self.file)?;
            Ok(())
        };
        write().map_err(|_| "storage_error".to_string())
    }

    fn clear(&self) { let _ = std::fs::remove_file(&self.file); }

    /// Storage owner: the signed-in account id. Nothing is recorded or stored without an account.
    pub fn owner(&self) -> std::result::Result<String, String> {
        self.load().user.filter(|u| !u.id.is_empty()).map(|u| u.id).ok_or_else(|| "unauthorized".to_string())
    }

    /// Returns the URL to open in the system browser.
    pub fn begin(&self, provider: &str) -> std::result::Result<String, String> {
        let _guard = self.lock.lock().unwrap();
        let verifier = random().map_err(|_| "storage_error".to_string())?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let response = request("/auth/start", Some(json!({ "provider": provider, "challenge": challenge })), None)?;
        let (Some(id), Some(url)) = (response["requestId"].as_str(), response["authorizationUrl"].as_str()) else { return Err("invalid_response".into()) };
        if !url.starts_with("https://") { return Err("invalid_response".into()) }
        self.save(&Saved { request_id: Some(id.into()), verifier: Some(verifier), expires: now() + 600_000, ..Default::default() })?;
        Ok(url.to_string())
    }

    /// Advances a pending sign-in or re-checks the saved session.
    pub fn restore(&self) -> std::result::Result<State, String> {
        let _guard = self.lock.lock().unwrap();
        let mut saved = self.load();
        if let (Some(id), Some(verifier)) = (saved.request_id.clone(), saved.verifier.clone()) {
            if saved.expires <= now() { self.clear(); return Err("expired".into()) }
            let result = request("/auth/exchange", Some(json!({ "requestId": id, "verifier": verifier })), None)
                .inspect_err(|code| if code != "rate_limited" && code != "network_error" { self.clear() })?;
            let Some(token) = result["token"].as_str() else { return Ok(State::Waiting) };
            let user = serde_json::from_value::<User>(result["user"].clone()).ok().filter(|u| !u.id.is_empty());
            saved = Saved { token: Some(token.into()), user: user.clone(), ..Default::default() };
            self.save(&saved)?;
            if let Some(user) = user { return Ok(State::SignedIn { user, offline: false }) }
        }
        let Some(token) = saved.token.clone() else { return Ok(State::SignedOut) };
        match request("/me", None, Some(&token)) {
            Ok(response) => {
                let user: User = serde_json::from_value(response["user"].clone()).map_err(|_| "invalid_response".to_string())?;
                saved.user = Some(user.clone());
                let _ = self.save(&saved);
                Ok(State::SignedIn { user, offline: false })
            }
            Err(code) if code == "unauthorized" => { self.clear(); Ok(State::SignedOut) }
            // Recordings stay reachable offline; the server is asked again on the next start.
            Err(code) => saved.user.map(|user| State::SignedIn { user, offline: true }).ok_or(code),
        }
    }

    /// Cancels a pending attempt or revokes the session; local cleanup works offline.
    pub fn logout(&self) {
        let _guard = self.lock.lock().unwrap();
        let saved = self.load();
        if let (Some(id), Some(verifier)) = (saved.request_id, saved.verifier) {
            let _ = request("/auth/cancel", Some(json!({ "requestId": id, "verifier": verifier })), None);
        }
        if let Some(token) = saved.token { let _ = request("/auth/logout", Some(json!({})), Some(&token)); }
        self.clear();
    }
}

fn checked(url: &str) -> std::result::Result<(), String> {
    let rest = url.strip_prefix("https://").ok_or("invalid_image")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if url.len() > 4096 || host.is_empty() || host.contains('@') || host.contains(':') { return Err("invalid_image".into()) }
    Ok(())
}

/// Anonymous HTTPS download of an account photo as a data URL, with the same limits as the Android app.
pub fn avatar(address: &str) -> std::result::Result<String, String> {
    use std::io::Read;
    const MAX: u64 = 2 * 1024 * 1024;
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).redirects(0).build();
    let mut url = address.to_string();
    for _ in 0..=3 {
        checked(&url)?;
        let response = match agent.get(&url).set("Accept", "image/*").call() {
            Ok(response) => response,
            Err(ureq::Error::Status(code, _)) => return Err(format!("image_http_{code}")),
            Err(_) => return Err("network_error".into()),
        };
        if matches!(response.status(), 301 | 302 | 303 | 307 | 308) {
            let location = response.header("Location").ok_or("invalid_image")?;
            url = if location.starts_with("https://") { location.to_string() }
                else if let Some(path) = location.strip_prefix('/').filter(|p| !p.starts_with('/')) {
                    format!("https://{}/{path}", url["https://".len()..].split('/').next().unwrap_or(""))
                } else { return Err("invalid_image".into()) };
            continue;
        }
        let kind = response.content_type().to_ascii_lowercase();
        if response.status() != 200 || !kind.starts_with("image/") { return Err("invalid_image".into()) }
        let mut bytes = Vec::new();
        response.into_reader().take(MAX + 1).read_to_end(&mut bytes).map_err(|_| "network_error".to_string())?;
        if bytes.is_empty() || bytes.len() as u64 > MAX { return Err("invalid_image".into()) }
        return Ok(format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)));
    }
    Err("invalid_image".into())
}
