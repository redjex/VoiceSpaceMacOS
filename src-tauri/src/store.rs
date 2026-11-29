//! Per-account recordings: 16 kHz WAV plus atomic JSON metadata. Never synced.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use voicespace_engine::Segment;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub id: String,
    pub title: String,
    /// "chat", "dictation" or "import".
    pub kind: String,
    /// "completed", "no_speech", "speaker_error", "saved" or "processing".
    pub status: String,
    pub created_at: u64,
    pub duration_ms: u64,
    pub speaker_count: u32,
    pub segments: Vec<Segment>,
}

pub struct Store { directory: PathBuf }

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

impl Store {
    pub fn open(root: &Path, owner: &str) -> Result<Self> {
        let key: String = Sha256::digest(owner.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let directory = root.join("recordings").join(key);
        fs::create_dir_all(&directory)?;
        Ok(Self { directory })
    }

    pub fn create(&self, kind: &str, title: &str) -> Entry {
        Entry { id: uuid::Uuid::new_v4().to_string(), title: title.to_string(), kind: kind.to_string(), status: "processing".into(), created_at: now(), ..Default::default() }
    }

    fn valid(id: &str) -> Result<()> {
        if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') { bail!("Invalid recording id") }
        Ok(())
    }

    pub fn audio_path(&self, id: &str) -> PathBuf { self.directory.join(format!("{id}.wav")) }

    pub fn save(&self, entry: &Entry) -> Result<()> {
        Self::valid(&entry.id)?;
        let tmp = self.directory.join(format!("{}.json.tmp", entry.id));
        fs::write(&tmp, serde_json::to_vec(entry)?)?;
        fs::rename(tmp, self.directory.join(format!("{}.json", entry.id)))?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Entry> {
        Self::valid(id)?;
        Ok(serde_json::from_slice(&fs::read(self.directory.join(format!("{id}.json")))?)?)
    }

    pub fn list(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = fs::read_dir(&self.directory).into_iter().flatten().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            // One damaged record must not hide the remaining files.
            .filter_map(|e| serde_json::from_slice::<Entry>(&fs::read(e.path()).ok()?).ok())
            .filter(|e| Self::valid(&e.id).is_ok() && self.audio_path(&e.id).is_file())
            .collect();
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        entries
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        Self::valid(id)?;
        for extension in ["json", "wav"] {
            let path = self.directory.join(format!("{id}.{extension}"));
            if path.exists() { fs::remove_file(path)? }
        }
        Ok(())
    }

    /// An entry left in "processing" by a crash keeps its audio and can be transcribed again.
    pub fn recover(&self) {
        for mut entry in self.list() {
            if entry.status == "processing" {
                entry.status = "saved".into();
                let _ = self.save(&entry);
            }
        }
    }
}

pub fn title_from(segments: &[Segment]) -> String {
    let words: Vec<&str> = segments.iter().flat_map(|s| s.text.split_whitespace()).take(7).collect();
    let mut title = words.iter().take(6).copied().collect::<Vec<_>>().join(" ");
    if words.len() > 6 { title.push('…') }
    title
}
