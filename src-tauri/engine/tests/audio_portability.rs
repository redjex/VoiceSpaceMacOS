//! CoreAudio commonly supplies 44.1/48 kHz; these checks need no model downloads.
use voicespace_engine::resample::{to_i16, Resampler};

#[test]
fn coreaudio_rates_preserve_duration_and_streaming_output() {
    for rate in [44_100, 48_000] {
        let input: Vec<f32> = (0..rate).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5).collect();
        let mut whole = Resampler::new(rate, 16_000);
        let mut expected = whole.process(&input);
        expected.extend(whole.finish());
        let mut streaming = Resampler::new(rate, 16_000);
        let mut actual = Vec::new();
        for chunk in input.chunks(512) { actual.extend(streaming.process(chunk)); }
        actual.extend(streaming.finish());
        assert_eq!(actual.len(), 16_000);
        assert_eq!(actual, expected);
        assert!(actual.iter().all(|x| x.is_finite()));
    }
}

#[test]
fn native_rate_is_unchanged_and_pcm_clips_safely() {
    let input = [-1.0, -0.5, 0.0, 0.5, 1.0];
    let mut resampler = Resampler::new(16_000, 16_000);
    assert_eq!(resampler.process(&input), input);
    assert!(resampler.finish().is_empty());
    assert_eq!(to_i16(-2.0), -32767);
    assert_eq!(to_i16(2.0), 32767);
    assert_eq!(to_i16(0.0), 0);
}
