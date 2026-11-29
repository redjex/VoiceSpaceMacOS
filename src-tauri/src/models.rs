//! Pinned model files: resumable download, SHA-256 verification, import from a local folder.
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use voicespace_engine::Cancel;

const ASR: &str = "https://huggingface.co/istupakov/gigaam-v3-onnx/resolve/322c3b29492673eb7d0b434bfa9dfb8653e34d02/";
const DIAR: &str = "https://huggingface.co/onnx-community/Nemotron-3-Diarization-ONNX/resolve/353b6f8ad2cac3580e982d7fbdf0a010786b0406/onnx/";
pub const MIRROR: &str = "https://voice.uneed.bond/models/";

pub struct Spec { pub name: &'static str, pub size: u64, pub sha256: &'static str, pub source: &'static str }

pub const FILES: [Spec; 6] = [
    Spec { name: "v3_e2e_rnnt_encoder.int8.onnx", size: 224570477, sha256: "4e0e076a6076cd110277e529b8ac8f32cd5297f7fbebad5341ae8ddb7d00817b", source: ASR },
    Spec { name: "v3_e2e_rnnt_decoder.onnx", size: 4599910, sha256: "7b0a16d67fd2cb37061decc93c69e364a9ab27afee3c57495d55b1c974cf7231", source: ASR },
    Spec { name: "v3_e2e_rnnt_joint.onnx", size: 2712896, sha256: "602ff7017a93311aad34df1437c8d7f49911353c13d6eae7a6ee7b041339465c", source: ASR },
    Spec { name: "v3_e2e_rnnt_vocab.txt", size: 13354, sha256: "39abae20e692998290c574e606f11a9edef2902a1995463fcff63d1490cf22b7", source: ASR },
    Spec { name: "model_quantized.onnx", size: 364375, sha256: "fff7d18c7439c9fdc1c6c4dfec924cb42d3344264ca879780dfaf7ee886e6c1e", source: DIAR },
    Spec { name: "model_quantized.onnx_data", size: 120479872, sha256: "002d7483e1c865c35c82220fdb378f185ff213c6d35922b38ae421c8ec72c338", source: DIAR },
];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status { pub ready: bool, pub total_bytes: u64, pub remaining_bytes: u64, pub directory: String }

fn size(path: &Path) -> u64 { fs::metadata(path).map(|m| m.len()).unwrap_or(0) }

fn stamp() -> String {
    let mut digest = Sha256::new();
    for spec in &FILES { digest.update(format!("{}|{}|{}|{}", spec.name, spec.size, spec.sha256, spec.source)) }
    hex(&digest.finalize())
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

pub fn total() -> u64 { FILES.iter().map(|s| s.size).sum() }

pub fn ready(dir: &Path) -> bool {
    fs::read_to_string(dir.join(".verified")).is_ok_and(|s| s == stamp()) && FILES.iter().all(|s| size(&dir.join(s.name)) == s.size)
}

pub fn status(dir: &Path) -> Status {
    let remaining = FILES.iter().filter(|s| size(&dir.join(s.name)) != s.size)
        .map(|s| s.size - s.size.min(size(&dir.join(format!("{}.part", s.name))))).sum();
    let ready = ready(dir);
    Status { ready, total_bytes: total(), remaining_bytes: if ready { 0 } else { remaining }, directory: dir.display().to_string() }
}

fn hash_into(path: &Path, digest: &mut Sha256, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        cancel.check()?;
        let n = file.read(&mut buffer)?;
        if n == 0 { return Ok(()) }
        digest.update(&buffer[..n]);
        done += n as u64;
        progress(done);
    }
}

fn hash(path: &Path, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<String> {
    let mut digest = Sha256::new();
    hash_into(path, &mut digest, cancel, progress)?;
    Ok(hex(&digest.finalize()))
}

fn mark_verified(dir: &Path) -> Result<()> {
    let tmp = dir.join(".verified.tmp");
    fs::write(&tmp, stamp())?;
    fs::rename(tmp, dir.join(".verified"))?;
    Ok(())
}

/// Progress receives (completed bytes, total bytes, current file).
pub fn download(dir: &Path, cancel: &Cancel, progress: &mut dyn FnMut(u64, u64, &str)) -> Result<()> {
    fs::create_dir_all(dir)?;
    let total = total();
    let mut completed = 0u64;
    for spec in &FILES {
        cancel.check()?;
        let target = dir.join(spec.name);
        if size(&target) == spec.size && hash(&target, cancel, &mut |b| progress(completed + b, total, spec.name))? == spec.sha256 {
            completed += spec.size;
            progress(completed, total, spec.name);
            continue;
        }
        let partial = dir.join(format!("{}.part", spec.name));
        if size(&partial) > spec.size { fs::remove_file(&partial)? }
        download_verified(spec, &partial, cancel, &mut |bytes| progress(completed + bytes, total, spec.name))?;
        cancel.check()?;
        fs::rename(&partial, &target)?;
        completed += spec.size;
        progress(completed, total, spec.name);
    }
    mark_verified(dir)
}

fn download_verified(spec: &Spec, partial: &Path, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let mut last = anyhow!("download failed");
    for attempt in -1..3 {
        cancel.check()?;
        let address = if attempt < 0 { format!("{MIRROR}{}", spec.name) } else { format!("{}{}?download=true", spec.source, spec.name) };
        let result = (|| -> Result<()> {
            let actual = if size(partial) == spec.size { hash(partial, cancel, &mut |_| {})? } else { transfer(&address, spec.size, partial, cancel, progress)? };
            if actual == spec.sha256 { return Ok(()) }
            let _ = fs::remove_file(partial);
            bail!("Контрольная сумма файла {} не совпала", spec.name)
        })();
        match result {
            Ok(()) => return Ok(()),
            Err(error) if voicespace_engine::is_cancelled(&error) => return Err(error),
            Err(error) => last = error,
        }
    }
    Err(last.context(format!("Не удалось скачать {}", spec.name)))
}

fn transfer(address: &str, expected: u64, partial: &Path, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<String> {
    if !address.starts_with("https://") { bail!("HTTPS required") }
    let mut offset = size(partial);
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(30)).redirects(8).build();
    let mut request = agent.get(address).set("Accept-Encoding", "identity");
    if offset > 0 { request = request.set("Range", &format!("bytes={offset}-")) }
    let response = request.call().map_err(|e| match e {
        ureq::Error::Status(code, _) => anyhow!("HTTP {code}"),
        other => anyhow!("{other}"),
    })?;
    if !response.get_url().starts_with("https://") { bail!("HTTPS required") }
    match response.status() {
        206 => {
            let expected_range = format!("bytes {offset}-{}/{expected}", expected - 1);
            if response.header("Content-Range") != Some(expected_range.as_str()) { bail!("Сервер вернул неверный диапазон") }
        }
        200 => offset = 0, // Ignored Range: truncate, never append a second full file.
        code => bail!("HTTP {code}"),
    }
    let mut digest = Sha256::new();
    if offset > 0 { hash_into(partial, &mut digest, cancel, &mut |_| {})? }
    let mut output = OpenOptions::new().create(true).write(true).append(offset > 0).truncate(offset == 0).open(partial)?;
    let mut input = response.into_reader();
    let mut buffer = vec![0u8; 1 << 16];
    let (mut received, mut updated) = (offset, Instant::now());
    progress(received);
    loop {
        cancel.check()?;
        let n = input.read(&mut buffer).context("Соединение прервано")?;
        if n == 0 { break }
        if received + n as u64 > expected { bail!("Файл больше ожидаемого") }
        output.write_all(&buffer[..n])?;
        digest.update(&buffer[..n]);
        received += n as u64;
        if updated.elapsed() >= Duration::from_millis(100) { progress(received); updated = Instant::now() }
    }
    if received != expected { bail!("Соединение прервано") }
    output.sync_all()?;
    Ok(hex(&digest.finalize()))
}

fn find(root: &Path, name: &str, wanted: u64, depth: u32) -> Option<PathBuf> {
    let direct = root.join(name);
    if direct.is_file() && size(&direct) == wanted { return Some(direct) }
    if depth == 0 { return None }
    fs::read_dir(root).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .find_map(|e| find(&e.path(), name, wanted, depth - 1))
}

/// Copies already downloaded model files found in `source` (searched three levels deep) after verifying them.
pub fn import(dir: &Path, source: &Path, cancel: &Cancel, progress: &mut dyn FnMut(u64, u64, &str)) -> Result<()> {
    fs::create_dir_all(dir)?;
    let total = total();
    let mut completed = 0u64;
    let mut missing = Vec::new();
    for spec in &FILES {
        cancel.check()?;
        let target = dir.join(spec.name);
        let source_file = if size(&target) == spec.size { target.clone() } else {
            match find(source, spec.name, spec.size, 3) { Some(found) => found, None => { missing.push(spec.name); continue } }
        };
        if hash(&source_file, cancel, &mut |b| progress(completed + b, total, spec.name))? != spec.sha256 {
            bail!("Файл {} отличается от ожидаемой версии", spec.name)
        }
        if source_file != target {
            let partial = dir.join(format!("{}.part", spec.name));
            fs::copy(&source_file, &partial)?;
            fs::rename(&partial, &target)?;
        }
        completed += spec.size;
        progress(completed, total, spec.name);
    }
    if !missing.is_empty() { bail!("В папке не найдены файлы: {}", missing.join(", ")) }
    mark_verified(dir)
}
