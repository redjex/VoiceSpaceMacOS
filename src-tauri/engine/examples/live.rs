//! Simulated live recording: cargo run --release -p voicespace-engine --example live -- <models dir> <audio> [seconds] [speed] [min window, samples]
use std::sync::Arc;
use voicespace_engine::{decode, gigaam::GigaAmRecognizer, live, resample::to_i16, Cancel, LivePcm, PcmSource};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let models = std::path::Path::new(&args[1]);
    let seconds: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(40);
    let speed: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
    let window: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(voicespace_engine::boundary::LIVE_MIN);
    let cancel = Cancel::new();
    let audio: Vec<i16> = decode::decode_file(std::path::Path::new(&args[2]), &cancel, &mut |_| {})?.iter().take(seconds * 16000).map(|&s| to_i16(s)).collect();
    let mut recognizer = GigaAmRecognizer::new(models)?;
    let pcm = LivePcm::new();
    let feed = pcm.clone();
    let started = std::time::Instant::now();
    std::thread::spawn(move || {
        for block in audio.chunks(1600) {
            feed.push(block);
            std::thread::sleep(std::time::Duration::from_millis(100 / speed));
        }
        feed.finish();
    });
    let source: Arc<dyn PcmSource> = pcm;
    let transcript = live::run_live(&mut recognizer, models, source, true, window, &cancel, &|t| {
        eprintln!("{:>5.1}s  {} phrases, {} speakers, last: {}", started.elapsed().as_secs_f32(), t.segments.len(), t.speakers, t.segments.last().map(|s| s.text.as_str()).unwrap_or(""));
    })?;
    for s in &transcript.segments { println!("[{:>6} {:>6}] {:>5} {}", s.start_ms, s.end_ms, s.speaker, s.text) }
    Ok(())
}
