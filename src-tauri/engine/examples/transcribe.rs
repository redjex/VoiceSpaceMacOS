//! cargo run --release -p voicespace-engine --example transcribe -- <models dir> <audio> [--speakers]
use voicespace_engine::{decode, gigaam::GigaAmRecognizer, live, Cancel};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (models, audio) = (std::path::Path::new(&args[1]), std::path::Path::new(&args[2]));
    let speakers = args.iter().any(|a| a == "--speakers");
    let cancel = Cancel::new();
    let started = std::time::Instant::now();
    let pcm = decode::decode_file(audio, &cancel, &mut |_| {})?;
    eprintln!("decoded {:.1}s audio in {:?}", pcm.len() as f32 / 16000.0, started.elapsed());
    if let Some(i) = args.iter().position(|a| a == "--dump") {
        let pcm16: Vec<i16> = pcm.iter().map(|&s| voicespace_engine::resample::to_i16(s)).collect();
        voicespace_engine::wav::write(std::path::Path::new(&args[i + 1]), &pcm16)?;
        let pcm: Vec<f32> = pcm16.iter().map(|&s| s as f32 / 32768.0).collect();
        return run(models, &pcm, speakers, &cancel);
    }
    run(models, &pcm, speakers, &cancel)
}

fn run(models: &std::path::Path, pcm: &Vec<f32>, speakers: bool, cancel: &Cancel) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    let mut recognizer = GigaAmRecognizer::new(models)?;
    eprintln!("loaded in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let transcript = live::transcribe(&mut recognizer, models, pcm, speakers, cancel, &mut |stage, _| eprintln!("{stage:?}"))?;
    eprintln!("transcribed in {:?}, speakers {}", started.elapsed(), transcript.speakers);
    for s in &transcript.segments { println!("[{:>7} {:>7}] {:>6} {}", s.start_ms, s.end_ms, s.speaker, s.text) }
    for w in &transcript.words { eprintln!("W {} {} [{}] {}", w.start_ms, w.end_ms, w.speaker, w.text) }
    Ok(())
}
