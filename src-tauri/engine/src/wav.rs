//! 16 kHz mono PCM16 WAV files: what the recorder writes and what the engine reads fastest.
use anyhow::{bail, Result};
use std::io::Write;
use std::path::Path;

pub fn header(data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(data_bytes + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&16000u32.to_le_bytes());
    h[28..32].copy_from_slice(&32000u32.to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

pub fn write(path: &Path, samples: &[i16]) -> Result<()> {
    let tmp = path.with_extension("wav.part");
    {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        file.write_all(&header((samples.len() * 2) as u32))?;
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        file.write_all(&bytes)?;
        file.flush()?;
    }
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Reads a WAV exactly in the recorder's format; anything else goes through `decode`.
pub fn read_recorder(path: &Path) -> Result<Option<Vec<f32>>> {
    let bytes = std::fs::read(path)?;
    if bytes.len() < 44 || bytes[..44] != header((bytes.len() - 44) as u32)[..] { return Ok(None) }
    if (bytes.len() - 44) % 2 != 0 { bail!("Incomplete PCM16 sample") }
    Ok(Some(bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()))
}
