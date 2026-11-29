//! Independent implementation of the public NemotronAsrStreamingFeatureExtractor.
//! Reference (Apache-2.0, Copyright 2026 HuggingFace Inc.): transformers/models/nemotron_asr_streaming/
//! feature_extraction_nemotron_asr_streaming.py. No normalization, dither, AGC, or per-chunk preemphasis resets.
use crate::{Cancel, PcmSource};
use anyhow::{bail, Result};
use std::f64::consts::PI;

pub const MELS: usize = 128;
pub const HOP: i64 = 160;
pub const FFT: usize = 512;
pub const WINDOW: i64 = 400;

pub struct NemotronFrontend {
    window: [f64; FFT],
    first_bin: [usize; MELS],
    end_bin: [usize; MELS],
    weights: Vec<f64>,
    cos: [f64; FFT],
    sin: [f64; FFT],
    reverse: [usize; FFT],
}

fn hz_to_mel(hz: f64) -> f64 { if hz < 1000.0 { hz / (200.0 / 3.0) } else { 15.0 + (hz / 1000.0).ln() / (6.4f64.ln() / 27.0) } }
fn mel_to_hz(mel: f64) -> f64 { if mel < 15.0 { mel * (200.0 / 3.0) } else { 1000.0 * ((mel - 15.0) * (6.4f64.ln() / 27.0)).exp() } }

impl Default for NemotronFrontend {
    fn default() -> Self { Self::new() }
}

impl NemotronFrontend {
    pub fn new() -> Self {
        let (mut cos, mut sin) = ([0f64; FFT], [0f64; FFT]);
        // Store each stage's original recurrence once (preserves butterfly rounding).
        let mut half = 1;
        while half < FFT {
            let angle = -PI / half as f64;
            let (cr, ci) = (angle.cos(), angle.sin());
            let (mut wr, mut wi) = (1f64, 0f64);
            for j in half..2 * half {
                cos[j] = wr;
                sin[j] = wi;
                let next = wr * cr - wi * ci;
                wi = wr * ci + wi * cr;
                wr = next;
            }
            half <<= 1;
        }
        let bits = FFT.trailing_zeros();
        let mut reverse = [0usize; FFT];
        for (i, r) in reverse.iter_mut().enumerate() { *r = (i as u32).reverse_bits() as usize >> (32 - bits) }
        // torch.hann_window(400, periodic=False), centered in the FFT window.
        let mut window = [0f64; FFT];
        for i in 0..WINDOW as usize {
            window[(FFT - WINDOW as usize) / 2 + i] = (0.5 - 0.5 * (2.0 * PI * i as f64 / (WINDOW - 1) as f64).cos()) as f32 as f64;
        }
        let max_mel = hz_to_mel(8000.0);
        let edges: Vec<f64> = (0..MELS + 2).map(|i| mel_to_hz(i as f64 * max_mel / (MELS + 1) as f64)).collect();
        let (mut first_bin, mut end_bin) = ([FFT / 2 + 1; MELS], [0usize; MELS]);
        let mut filters = vec![[0f64; FFT / 2 + 1]; MELS];
        for m in 0..MELS {
            let scale = 2.0 / (edges[m + 2] - edges[m]);
            for k in 0..=FFT / 2 {
                let hz = k as f64 * 16000.0 / FFT as f64;
                let value = ((hz - edges[m]) / (edges[m + 1] - edges[m])).min((edges[m + 2] - hz) / (edges[m + 2] - edges[m + 1])).max(0.0);
                filters[m][k] = (value * scale) as f32 as f64;
                if filters[m][k] != 0.0 { first_bin[m] = first_bin[m].min(k); end_bin[m] = k + 1 }
            }
        }
        let mut weights = Vec::new();
        for m in 0..MELS { for k in first_bin[m]..end_bin[m].max(first_bin[m]) { weights.push(filters[m][k]) } }
        Self { window, first_bin, end_bin, weights, cos, sin, reverse }
    }

    /// [frame, mel] features for an absolute frame range of the first `samples` samples of `pcm`.
    /// Reads only the requested STFT windows, including the preceding preemphasis sample.
    pub fn extract(&self, pcm: &dyn PcmSource, samples: i64, first_frame: i64, frames: usize, cancel: &Cancel) -> Result<Vec<f32>> {
        let first = (first_frame * HOP - WINDOW / 2 - 1).max(0);
        let end = samples.min((first_frame + frames as i64 - 1) * HOP + WINDOW / 2);
        let audio = if end > first { pcm.read(first as u64, end as u64) } else { Vec::new() };
        self.extract_from(&audio, first, samples, first_frame, frames, cancel)
    }

    fn extract_from(&self, audio: &[f32], first_sample: i64, samples: i64, first_frame: i64, frames: usize, cancel: &Cancel) -> Result<Vec<f32>> {
        let mut result = vec![0f32; frames * MELS];
        let valid = (samples / HOP - first_frame).min(frames as i64).max(0) as usize;
        if valid == 0 { return Ok(result) }
        // Preemphasis happens before constant padding, including at recording boundaries. Once per sample.
        let from = (first_frame * HOP - WINDOW / 2).max(0);
        let to = samples.min((first_frame + valid as i64 - 1) * HOP + WINDOW / 2);
        let mut emphasized = vec![0f32; (to - from).max(0) as usize];
        for (n, value) in emphasized.iter_mut().enumerate() {
            let i = (from - first_sample) as usize + n;
            let sample = if from + n as i64 == 0 { audio[0] } else { audio[i] - 0.97f32 * audio[i - 1] };
            if !sample.is_finite() { bail!("Non-finite audio sample") }
            *value = sample;
        }
        let (mut re, mut im) = ([0f64; FFT], [0f64; FFT]);
        let mut power = [0f64; FFT / 2 + 1];
        for f in 0..valid {
            if f & 31 == 0 { cancel.check()? }
            re.fill(0.0);
            im.fill(0.0);
            let start = (first_frame + f as i64) * HOP - FFT as i64 / 2 - from;
            let lo = ((FFT as i64 - WINDOW) / 2).max(-start);
            let hi = ((FFT as i64 + WINDOW) / 2).min(emphasized.len() as i64 - start);
            for j in lo.max(0)..hi.max(lo.max(0)) {
                let j = j as usize;
                re[self.reverse[j]] = emphasized[(start + j as i64) as usize] as f64 * self.window[j];
            }
            self.fft(&mut re, &mut im);
            for k in 0..power.len() { power[k] = re[k] * re[k] + im[k] * im[k] }
            let mut w = 0;
            for m in 0..MELS {
                let mut sum = 0f64;
                for k in self.first_bin[m]..self.end_bin[m].max(self.first_bin[m]) { sum += self.weights[w] * power[k]; w += 1 }
                result[f * MELS + m] = (sum + f64::powi(2.0, -24)).ln() as f32;
            }
        }
        Ok(result)
    }

    // Real input: the first stage and each stage's first butterfly rotate by exactly (1, 0).
    fn fft(&self, re: &mut [f64; FFT], im: &mut [f64; FFT]) {
        let mut a = 0;
        while a < FFT {
            let t = re[a + 1];
            re[a + 1] = re[a] - t;
            re[a] += t;
            a += 2;
        }
        let mut half = 2;
        while half < FFT {
            let mut i = 0;
            while i < FFT {
                let (tr, ti) = (re[i + half], im[i + half]);
                re[i + half] = re[i] - tr;
                im[i + half] = im[i] - ti;
                re[i] += tr;
                im[i] += ti;
                for j in 1..half {
                    let (wr, wi) = (self.cos[half + j], self.sin[half + j]);
                    let (a, b) = (i + j, i + j + half);
                    let tr = wr * re[b] - wi * im[b];
                    let ti = wr * im[b] + wi * re[b];
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
                i += 2 * half;
            }
            half <<= 1;
        }
    }
}
