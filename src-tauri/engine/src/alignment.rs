//! Aligns RNNT word intervals with recording-local diarization channels (1..8).
use crate::{Segment, Turn};

const CHANNELS: usize = 8;
// Two ASR emission frames. Bridge only a bounded dropout with the same sole speaker on both sides.
const MAX_DROPOUT_MS: i64 = 80;

/// Labels every word with "N" or "N + M" and returns the number of distinct speakers seen.
pub fn assign(words: &mut [Segment], turns: &[Turn]) -> u32 {
    let mut edges: Vec<(i64, usize, i32)> = Vec::new();
    for turn in turns {
        if turn.speaker < 1 || turn.speaker as usize > CHANNELS || turn.start_ms < 0 || turn.end_ms <= turn.start_ms { continue }
        edges.push((turn.start_ms, turn.speaker as usize - 1, 1));
        edges.push((turn.end_ms, turn.speaker as usize - 1, -1));
    }
    edges.sort_by_key(|e| e.0);
    let (mut times, mut masks) = (Vec::new(), Vec::<u32>::new());
    let mut depth = [0i32; CHANNELS];
    let mut mask = 0u32;
    let mut i = 0;
    while i < edges.len() {
        let time = edges[i].0;
        while i < edges.len() && edges[i].0 == time {
            let (_, channel, delta) = edges[i];
            depth[channel] += delta;
            if depth[channel] == 0 { mask &= !(1 << channel) } else { mask |= 1 << channel }
            i += 1;
        }
        if masks.last() != Some(&mask) { times.push(time); masks.push(mask) }
    }
    let n = times.len();
    let mut seen = 0u32;
    let mut cursor: isize = -1;
    for word in words.iter_mut() {
        let (start, end) = (word.start_ms, word.end_ms);
        if start < 0 || end <= start { word.speaker.clear(); continue }
        if cursor >= 0 && times[cursor as usize] > start {
            cursor = times.partition_point(|&t| t <= start) as isize - 1;
        } else {
            while cursor + 1 < n as isize && times[(cursor + 1) as usize] <= start { cursor += 1 }
        }
        let first = cursor.max(0) as usize;
        let mut coverage = [0i64; CHANNELS];
        accumulate(&times, &masks, first, start, end, 0, &mut coverage);
        let mut best = 0;
        for c in 1..CHANNELS { if coverage[c] > coverage[best] { best = c } }
        let mut mask = 0u32;
        if coverage[best] > 0 {
            mask = 1 << best;
            // Independent speakers straddling a hand-off may have similar total coverage,
            // but a secondary label requires sustained activity *together* with the primary.
            let threshold = 0.6 * coverage[best] as f64;
            if (0..CHANNELS).any(|c| c != best && coverage[c] as f64 >= threshold) {
                let mut shared = [0i64; CHANNELS];
                accumulate(&times, &masks, first, start, end, mask, &mut shared);
                for s in 0..CHANNELS { if shared[s] as f64 >= threshold { mask |= 1 << s } }
            }
        } else if cursor > 0 && (cursor as usize) + 1 < n {
            let c = cursor as usize;
            if masks[c] == 0 && times[c + 1] - times[c] <= MAX_DROPOUT_MS && masks[c - 1] == masks[c + 1] && masks[c - 1].count_ones() == 1 {
                mask = masks[c - 1];
            }
        }
        word.speaker = label(mask);
        seen |= mask;
    }
    seen.count_ones()
}

fn accumulate(times: &[i64], masks: &[u32], first: usize, start: i64, end: i64, required: u32, totals: &mut [i64; CHANNELS]) {
    let mut i = first;
    while i + 1 < times.len() && times[i] < end {
        if masks[i] & required == required {
            let duration = times[i + 1].min(end) - times[i].max(start);
            let mut bits = masks[i];
            while bits != 0 { totals[bits.trailing_zeros() as usize] += duration; bits &= bits - 1 }
        }
        i += 1;
    }
}

fn label(mask: u32) -> String {
    (0..CHANNELS as u32).filter(|c| mask & (1 << c) != 0).map(|c| (c + 1).to_string()).collect::<Vec<_>>().join(" + ")
}
