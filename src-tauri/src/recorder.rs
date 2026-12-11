//! Microphone capture: any device format to 16 kHz mono PCM16 in a shared buffer.
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use voicespace_engine::resample::{to_i16, Resampler};
use voicespace_engine::{LivePcm, PcmSource, RATE};

pub const MAX_SAMPLES: u64 = RATE as u64 * 60 * 60 * 2;

pub struct Recorder {
    pub pcm: Arc<LivePcm>,
    level: Arc<AtomicU32>,
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn devices() -> Vec<String> {
    cpal::default_host().input_devices().map(|list| list.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

impl Recorder {
    pub fn start(device: Option<String>) -> Result<Self> {
        crate::platform::microphone()?;
        let pcm = LivePcm::new();
        let level = Arc::new(AtomicU32::new(0));
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, started) = mpsc::channel::<Result<()>>();
        let (sink, meter) = (pcm.clone(), level.clone());
        // The stream is not Send: it lives and dies on its own thread.
        let thread = std::thread::Builder::new().name("voicespace-microphone".into()).spawn(move || {
            let stream = match open(device, sink, meter) {
                Ok(stream) => { let _ = ready.send(Ok(())); stream }
                Err(error) => { let _ = ready.send(Err(error)); return }
            };
            let _ = stopped.recv();
            drop(stream);
        })?;
        started.recv().map_err(|_| anyhow!("Микрофон недоступен"))??;
        Ok(Self { pcm, level, stop, thread: Some(thread) })
    }

    /// Peak of the latest buffer, 0..1.
    pub fn level(&self) -> f32 { f32::from_bits(self.level.load(Ordering::Relaxed)) }

    /// Stops capture and publishes the final samples.
    pub fn stop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
        self.pcm.finish();
    }
}

impl Drop for Recorder {
    fn drop(&mut self) { self.stop() }
}

fn open(name: Option<String>, pcm: Arc<LivePcm>, level: Arc<AtomicU32>) -> Result<cpal::Stream> {
    let host = cpal::default_host();
    let device = name.filter(|n| !n.is_empty())
        .and_then(|n| host.input_devices().ok()?.find(|d| d.name().is_ok_and(|x| x == n)))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| anyhow!("Микрофон не найден"))?;
    let config = device.default_input_config().map_err(|e| anyhow!("Микрофон недоступен: {e}"))?;
    let channels = config.channels() as usize;
    let mut resampler = Resampler::new(config.sample_rate().0, RATE as u32);
    let mut mono = Vec::new();
    let mut sink = move |samples: &mut dyn Iterator<Item = f32>| {
        mono.clear();
        let (mut sum, mut count, mut peak) = (0f32, 0usize, 0f32);
        for sample in samples {
            sum += sample;
            count += 1;
            if count == channels {
                let value = sum / channels as f32;
                peak = peak.max(value.abs());
                mono.push(value);
                (sum, count) = (0.0, 0);
            }
        }
        level.store(peak.min(1.0).to_bits(), Ordering::Relaxed);
        if pcm.len() >= MAX_SAMPLES { return }
        let out: Vec<i16> = resampler.process(&mono).into_iter().map(to_i16).collect();
        pcm.push(&out);
    };
    let failed = |error| eprintln!("microphone: {error}");
    let stream_config = config.config();
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(&stream_config, move |d: &[f32], _: &_| sink(&mut d.iter().copied()), failed, None),
        SampleFormat::I16 => device.build_input_stream(&stream_config, move |d: &[i16], _: &_| sink(&mut d.iter().map(|&s| s as f32 / 32768.0)), failed, None),
        SampleFormat::U16 => device.build_input_stream(&stream_config, move |d: &[u16], _: &_| sink(&mut d.iter().map(|&s| (s as f32 - 32768.0) / 32768.0)), failed, None),
        SampleFormat::I32 => device.build_input_stream(&stream_config, move |d: &[i32], _: &_| sink(&mut d.iter().map(|&s| s as f32 / 2147483648.0)), failed, None),
        other => return Err(anyhow!("Формат микрофона не поддерживается: {other:?}")),
    }.map_err(|e| anyhow!("Микрофон недоступен: {e}"))?;
    stream.play().map_err(|e| anyhow!("Микрофон недоступен: {e}"))?;
    Ok(stream)
}
