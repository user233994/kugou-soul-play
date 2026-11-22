use soul_audio_desktop::sources::local::{
    in_use_resampler, set_read_ahead_ms, set_resampler_backend, set_resampler_quality,
    set_soxr_phase, LocalAudioSource,
};
use soul_playback::AudioSource;
use std::{
    path::Path,
    time::{Duration, Instant},
};
fn read(path: &Path, phase: &str) -> Vec<f32> {
    set_soxr_phase(phase);
    let mut s = LocalAudioSource::new(path, 96000).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut output = Vec::new();
    let mut buf = vec![0.; 1024];
    loop {
        assert!(Instant::now() < deadline, "decoder stalled");
        if s.is_finished() {
            break;
        }
        if !s.is_ready() {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        let n = s.read_samples(&mut buf).unwrap();
        output.extend_from_slice(&buf[..n]);
    }
    output
}
#[test]
fn soxr_runs_in_actual_decoder_and_flushes_under_backpressure() {
    let temp = tempfile::tempdir().unwrap();
    set_resampler_backend("soxr");
    set_resampler_quality("maximum");
    set_read_ahead_ms(500);
    for rate in [44100u32, 192000] {
        let path = temp.path().join(format!("{rate}.wav"));
        let mut w = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 2,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..rate {
            let v = if i == rate / 4 { 16000i16 } else { 0 };
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
        let a = read(&path, "linear");
        let b = read(&path, "minimum");
        let c = read(&path, "intermediate");
        assert_eq!(a.len(), 192000);
        assert_eq!(a.len(), b.len());
        assert_eq!(a.len(), c.len());
        assert!(a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f32>() > 0.001);
        for v in [&a, &b, &c] {
            for f in v.chunks_exact(2) {
                assert!(f[0].is_finite());
                assert_eq!(f[0], f[1]);
            }
        }
        assert_eq!(in_use_resampler().unwrap().0, "soxr");
        // A seek must reset the native EOF state and discard queued pre-seek output.
        let mut source = LocalAudioSource::new(&path, 96000).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source.is_ready() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut buf = vec![0.; 1024];
        source.read_samples(&mut buf).unwrap();
        source.seek(Duration::ZERO).unwrap();
        while !source.is_ready() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut resumed = Vec::new();
        while !source.is_finished() {
            assert!(Instant::now() < deadline);
            if !source.is_ready() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let n = source.read_samples(&mut buf).unwrap();
            resumed.extend_from_slice(&buf[..n]);
        }
        assert_eq!(resumed.len(), c.len());
        for (a, b) in resumed.iter().zip(&c) {
            assert!((a - b).abs() < 1e-6, "seek changed decoded signal");
        }
    }
    set_resampler_backend("auto");
    set_soxr_phase("linear");
    set_read_ahead_ms(5000);
}
