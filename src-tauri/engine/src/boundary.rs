//! 16 kHz PCM endpoint selection. A low-energy interval is a cut hint, never a deletion.
use crate::RATE;

pub const LIVE_MIN: usize = 4 * RATE;
pub const LIVE_MAX: usize = 6 * RATE;
pub const OFFLINE_MAX: usize = 20 * RATE;

pub fn offline_end(audio: &[f32], start: usize) -> usize {
    if audio.len() - start <= OFFLINE_MAX { return audio.len() }
    // A reset just before EOF gives the decoder almost no context to recognize the tail.
    let limit = (start + OFFLINE_MAX).min(audio.len() - RATE);
    select(audio, limit as i64 - 3 * RATE as i64, limit, true)
}

/// Returns zero to request more context while recording, up to the bounded latency cap.
pub fn live_end(pcm: &[f32], available: u64, finished: bool) -> usize {
    if finished && available <= LIVE_MAX as u64 { return pcm.len() }
    let mut limit = pcm.len();
    if finished { limit = limit.min((available - RATE as u64) as usize) }
    select(pcm, limit as i64 - RATE as i64, limit, limit == LIVE_MAX || finished)
}

fn select(pcm: &[f32], from: i64, limit: usize, forced: bool) -> usize {
    const BLOCK: usize = 160;
    const BLOCKS: usize = 10;
    let from = from.max(0) as usize;
    let from = from - from % BLOCK;
    let mut history = [0f64; BLOCKS];
    let (mut sum, mut total, mut lowest) = (0f64, 0f64, f64::INFINITY);
    let (mut best, mut count) = (limit, 0usize);
    let mut p = from;
    while p + BLOCK <= limit {
        let energy: f64 = pcm[p..p + BLOCK].iter().map(|&s| s as f64 * s as f64).sum();
        let slot = count % BLOCKS;
        count += 1;
        sum += energy - history[slot];
        history[slot] = energy;
        total += energy;
        if count >= BLOCKS && sum <= lowest { lowest = sum; best = p + BLOCK - BLOCK * BLOCKS / 2 }
        p += BLOCK;
    }
    // At least a 10 dB power dip relative to the search region (or digital silence).
    // Uniform low-level speech alone is not evidence of a pause.
    if forced || lowest <= 1e-10 * (BLOCK * BLOCKS) as f64 || (count > 0 && lowest <= total / count as f64 * BLOCKS as f64 * 0.1) { best } else { 0 }
}
