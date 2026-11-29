//! Streaming windowed-sinc resampler to 16 kHz with an anti-aliasing low-pass.
use std::f64::consts::PI;

const TAPS: f64 = 16.0;
const PHASES: usize = 256;

pub struct Resampler {
    from: u64,
    to: u64,
    reach: f64,
    table: Vec<f32>,
    buffer: Vec<f32>,
    base: u64,
    produced: u64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.95;
        let reach = TAPS / cutoff;
        let size = (reach * PHASES as f64).ceil() as usize + 2;
        let table = (0..size).map(|k| {
            let x = k as f64 / PHASES as f64;
            if x >= reach { return 0.0 }
            let sinc = if x == 0.0 { 1.0 } else { (PI * cutoff * x).sin() / (PI * cutoff * x) };
            let window = 0.5 + 0.5 * (PI * x / reach).cos();
            (cutoff * sinc * window) as f32
        }).collect();
        Self { from: from as u64, to: to as u64, reach, table, buffer: Vec::new(), base: 0, produced: 0 }
    }

    fn kernel(&self, distance: f64) -> f32 {
        let x = distance.abs() * PHASES as f64;
        let i = x as usize;
        if i + 1 >= self.table.len() { return 0.0 }
        let frac = (x - i as f64) as f32;
        self.table[i] + (self.table[i + 1] - self.table[i]) * frac
    }

    /// Appends input samples and returns every output sample that is now fully determined.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.from == self.to { return input.to_vec() }
        self.buffer.extend_from_slice(input);
        self.drain()
    }

    /// Flushes the tail with zero padding, stopping at the true end of the input.
    pub fn finish(&mut self) -> Vec<f32> {
        if self.from == self.to { return Vec::new() }
        let total = self.base + self.buffer.len() as u64;
        let allowed = (total * self.to).div_ceil(self.from).saturating_sub(self.produced) as usize;
        self.buffer.extend(std::iter::repeat_n(0.0, self.reach.ceil() as usize + 2));
        let mut out = self.drain();
        out.truncate(allowed);
        out
    }

    fn drain(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        let end = (self.base + self.buffer.len() as u64) as i64;
        loop {
            let t = (self.produced * self.from) as f64 / self.to as f64;
            let hi = (t + self.reach).floor() as i64;
            if hi >= end { break }
            let lo = ((t - self.reach).ceil() as i64).max(self.base as i64);
            let mut sum = 0f32;
            for i in lo..=hi { sum += self.buffer[(i as u64 - self.base) as usize] * self.kernel(t - i as f64) }
            out.push(sum);
            self.produced += 1;
        }
        let t = (self.produced * self.from) as f64 / self.to as f64;
        let keep_from = ((t - self.reach).floor() as i64 - 1).max(self.base as i64) as u64;
        let drop = (keep_from - self.base) as usize;
        if drop > 0 { self.buffer.drain(..drop); self.base = keep_from }
        out
    }
}

pub fn to_i16(sample: f32) -> i16 { (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16 }
