//! GigaAM v3 FP32 log-mel frontend, independently implemented from public contracts.
//! Reference: github.com/istupakov/onnx-asr (preprocessors/gigaam.py, fbanks.py, numpy_preprocessor.py),
//! revision a2fd7530c01a78727422e592bc67ab98d96a9697 (MIT License, Copyright (c) 2025 Ilya Stupakov).
//! 16 kHz; periodic Hann 320; hop 160; center=false; power spectrum; 64 HTK triangles over 0..8000 Hz;
//! no normalization/preemphasis; ln(clamp(1e-9,1e9)). The reference's v3 window and filter coefficients
//! are rounded to bfloat16, then used in FP32. This is intentional, even for the FP32 encoder export.
use crate::Cancel;
use anyhow::{bail, Result};
use std::f64::consts::PI;

pub const WINDOW: usize = 320;
pub const HOP: usize = 160;
pub const MELS: usize = 64;
const BINS: usize = WINDOW / 2 + 1;

pub struct GigaAmFrontend {
    window: [f32; WINDOW],
    filters: Vec<[f32; BINS]>,
    first_bin: [usize; MELS],
    end_bin: [usize; MELS],
    cos: Vec<[f64; 5]>,
    sin: Vec<[f64; 5]>,
    fft_real: [f64; 64],
    fft_imag: [f64; 64],
}

fn bfloat(value: f32) -> f32 {
    let bits = value.to_bits();
    f32::from_bits(bits.wrapping_add(0x7fff + ((bits >> 16) & 1)) & 0xffff_0000)
}

impl Default for GigaAmFrontend {
    fn default() -> Self { Self::new() }
}

impl GigaAmFrontend {
    pub fn new() -> Self {
        let mut window = [0f32; WINDOW];
        for (i, w) in window.iter_mut().enumerate() {
            *w = bfloat((0.5 - 0.5 * (2.0 * PI * i as f64 / WINDOW as f64).cos()) as f32);
        }
        let max_mel = 2595.0 * (1.0 + 8000.0 / 700.0f64).log10();
        let hz: Vec<f64> = (0..MELS + 2)
            .map(|i| 700.0 * (10f64.powf(max_mel * i as f64 / (MELS + 1) as f64 / 2595.0) - 1.0)).collect();
        let mut filters = vec![[0f32; BINS]; MELS];
        let (mut first_bin, mut end_bin) = ([BINS; MELS], [0usize; MELS]);
        for m in 0..MELS {
            for k in 0..BINS {
                let f = k as f64 * crate::RATE as f64 / WINDOW as f64;
                let value = ((f - hz[m]) / (hz[m + 1] - hz[m])).min((hz[m + 2] - f) / (hz[m + 2] - hz[m + 1])).max(0.0);
                filters[m][k] = bfloat(value as f32);
                if filters[m][k] != 0.0 { first_bin[m] = first_bin[m].min(k); end_bin[m] = k + 1 }
            }
        }
        let (mut cos, mut sin) = (vec![[0f64; 5]; BINS], vec![[0f64; 5]; BINS]);
        for k in 0..BINS {
            for r in 0..5 {
                let angle = -2.0 * PI * k as f64 * r as f64 / WINDOW as f64;
                cos[k][r] = angle.cos();
                sin[k][r] = angle.sin();
            }
        }
        let (mut fft_real, mut fft_imag) = ([0f64; 64], [0f64; 64]);
        let mut half = 1;
        while half < 64 {
            let (wr, wi) = ((-PI / half as f64).cos(), (-PI / half as f64).sin());
            let (mut ar, mut ai) = (1f64, 0f64);
            for j in 0..half {
                fft_real[half + j] = ar;
                fft_imag[half + j] = ai;
                let next = ar * wr - ai * wi;
                ai = ar * wi + ai * wr;
                ar = next;
            }
            half *= 2;
        }
        Self { window, filters, first_bin, end_bin, cos, sin, fft_real, fft_imag }
    }

    /// Returns contiguous [mel, frame] FP32 features. No implicit padding.
    pub fn extract(&self, audio: &[f32], cancel: &Cancel) -> Result<Vec<f32>> {
        if audio.len() < WINDOW { bail!("Need at least 320 valid 16 kHz samples") }
        let frames = 1 + (audio.len() - WINDOW) / HOP;
        let mut result = vec![0f32; MELS * frames];
        let (mut re, mut im) = ([[0f64; 64]; 5], [[0f64; 64]; 5]);
        let mut power = [0f32; BINS];
        for t in 0..frames {
            if t & 255 == 0 { cancel.check()? }
            for r in 0..5 {
                for n in 0..64 {
                    // Float multiplication matches the reference's windowed FP32 input.
                    re[r][n] = (audio[t * HOP + 5 * n + r] * self.window[5 * n + r]) as f64;
                    im[r][n] = 0.0;
                }
                self.fft64(&mut re[r], &mut im[r]);
            }
            // Exact 320-point DFT: five interleaved 64-point FFTs, not a padded FFT512.
            for k in 0..BINS {
                let (mut real, mut imaginary) = (0f64, 0f64);
                let q = k & 63;
                for r in 0..5 {
                    real += re[r][q] * self.cos[k][r] - im[r][q] * self.sin[k][r];
                    imaginary += re[r][q] * self.sin[k][r] + im[r][q] * self.cos[k][r];
                }
                let magnitude = (real * real + imaginary * imaginary).sqrt() as f32;
                power[k] = magnitude * magnitude;
            }
            for m in 0..MELS {
                let mut energy = 0f32;
                for k in self.first_bin[m]..self.end_bin[m] { energy += power[k] * self.filters[m][k] }
                result[m * frames + t] = (energy.min(1e9).max(1e-9) as f64).ln() as f32;
            }
        }
        Ok(result)
    }

    fn fft64(&self, re: &mut [f64; 64], im: &mut [f64; 64]) {
        let mut j = 0usize;
        for i in 1..64 {
            let mut bit = 32;
            while j & bit != 0 { j ^= bit; bit >>= 1 }
            j ^= bit;
            if i < j { re.swap(i, j); im.swap(i, j) }
        }
        let mut size = 2;
        while size <= 64 {
            let mut start = 0;
            while start < 64 {
                for j in 0..size / 2 {
                    let (ar, ai) = (self.fft_real[size / 2 + j], self.fft_imag[size / 2 + j]);
                    let (a, b) = (start + j, start + j + size / 2);
                    let (br, bi) = (re[b] * ar - im[b] * ai, re[b] * ai + im[b] * ar);
                    re[b] = re[a] - br;
                    im[b] = im[a] - bi;
                    re[a] += br;
                    im[a] += bi;
                }
                start += size;
            }
            size <<= 1;
        }
    }
}
