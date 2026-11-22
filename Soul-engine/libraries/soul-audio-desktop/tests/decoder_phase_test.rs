#![cfg(feature = "r8brain")]
use soul_audio_desktop::sources::local::{
    set_resampler_backend, set_resampler_phase, LocalAudioSource,
};
use soul_playback::AudioSource;
use std::time::{Duration, Instant};
fn read(path: &std::path::Path, phase: &str) -> Vec<f32> {
    set_resampler_phase(phase);
    let mut source = LocalAudioSource::new(path, 48000).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !source.is_ready() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut out = Vec::new();
    let mut buf = vec![0.; 512];
    let mut empty = 0;
    while Instant::now() < until {
        let n = source.read_samples(&mut buf).unwrap();
        if n == 0 {
            empty += 1;
            if empty > 20 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        } else {
            empty = 0;
            out.extend_from_slice(&buf[..n]);
        }
    }
    out
}
#[test]
fn desktop_decoder_uses_selected_phase_and_keeps_stereo_aligned() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("impulse.wav");
    let mut wav = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..22050 {
        let value = if i == 8192 { 16384i16 } else { 0 };
        wav.write_sample(value).unwrap();
        wav.write_sample(value).unwrap();
    }
    wav.finalize().unwrap();
    set_resampler_backend("r8brain");
    let a = read(&path, "linear");
    let b = read(&path, "intermediate");
    assert_eq!(a.len(), 48000, "half-second stereo output length");
    assert_eq!(a.len(), b.len());
    for x in [&a, &b] {
        for frame in x.chunks_exact(2) {
            assert_eq!(frame[0], frame[1]);
            assert!(frame[0].is_finite());
        }
    }
    assert!(a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f32>() > 0.001);
    set_resampler_phase("linear");
    set_resampler_backend("auto");
}
