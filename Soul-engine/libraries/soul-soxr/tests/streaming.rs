use soul_soxr::{Phase, Resampler};
fn render(
    src: u32,
    dst: u32,
    channels: usize,
    phase: Phase,
    block: usize,
    input: &[f64],
) -> Vec<f64> {
    let mut r = Resampler::new(src, dst, channels, 3, phase).unwrap();
    let mut out = Vec::new();
    for chunk in input.chunks(block * channels) {
        out.extend(r.process(chunk).unwrap());
    }
    out.extend(r.finish().unwrap());
    assert!(r.finish().unwrap().is_empty());
    out
}
#[test]
fn requested_rates_and_phases_have_exact_duration_and_stereo_sync() {
    for (src, dst) in [
        (44100, 96000),
        (192000, 96000),
        (96000, 44100),
        (48000, 48000),
    ] {
        for phase in [Phase::Linear, Phase::Intermediate, Phase::Minimum] {
            let x: Vec<_> = (0..src / 4)
                .flat_map(|i| {
                    let s = (i as f64 * 0.13).sin() * 0.5;
                    [s, s]
                })
                .collect();
            let a = render(src, dst, 2, phase, 1024, &x);
            let b = render(src, dst, 2, phase, 257, &x);
            assert_eq!(
                a.len(),
                (x.len() as f64 * dst as f64 / src as f64).round() as usize
            );
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(&b) {
                assert!(a.is_finite() && (a - b).abs() < 1e-10);
            }
            for f in a.chunks_exact(2) {
                assert_eq!(f[0], f[1]);
            }
        }
    }
}
#[test]
fn three_phases_actually_produce_different_impulse_responses() {
    let mut x = vec![0.; 44100];
    x[11025] = 1.;
    let a = render(44100, 96000, 1, Phase::Linear, 1024, &x);
    let b = render(44100, 96000, 1, Phase::Intermediate, 1024, &x);
    let c = render(44100, 96000, 1, Phase::Minimum, 1024, &x);
    for (u, v) in [(&a, &b), (&a, &c), (&b, &c)] {
        assert!(u.iter().zip(v).map(|(a, b)| (a - b).powi(2)).sum::<f64>() > 0.001);
    }
    for u in [&a, &b, &c] {
        assert!((u.iter().sum::<f64>() - 96000. / 44100.).abs() < 0.001);
    }
}
#[test]
fn passband_amplitude_and_out_of_band_alias_rejection() {
    for phase in [Phase::Linear, Phase::Intermediate, Phase::Minimum] {
        for (freq, pass) in [(1000., true), (70000., false)] {
            let x: Vec<_> = (0..192000)
                .map(|i| (std::f64::consts::TAU * freq * i as f64 / 192000.).sin() * 0.5)
                .collect();
            let y = render(192000, 96000, 1, phase, 1024, &x);
            let mid = &y[10000..y.len() - 10000];
            let rms = (mid.iter().map(|s| s * s).sum::<f64>() / mid.len() as f64).sqrt();
            if pass {
                assert!((rms - 0.5 / 2f64.sqrt()).abs() < 0.0001);
            } else {
                assert!(rms < 1e-6, "alias {phase:?}: {rms}");
            }
        }
    }
}
#[test]
fn empty_input_is_not_eof_and_reset_restarts_cleanly() {
    let mut r = Resampler::new(44100, 96000, 2, 3, Phase::Minimum).unwrap();
    assert!(r.process(&[]).unwrap().is_empty());
    let x = vec![0.1; 10000];
    let mut a = r.process(&x).unwrap();
    a.extend(r.finish().unwrap());
    assert!(r.process(&x).is_err());
    r.clear().unwrap();
    let mut b = r.process(&x).unwrap();
    b.extend(r.finish().unwrap());
    assert_eq!(a, b);
}
#[test]
fn validates_config_and_multichannel_frames() {
    for channels in [1, 2, 6, 8] {
        let x = vec![0.2; 4410 * channels];
        assert_eq!(
            render(44100, 96000, channels, Phase::Minimum, 31, &x).len(),
            9600 * channels
        );
    }
    assert!(Resampler::new(0, 96000, 2, 3, Phase::Minimum).is_err());
    assert!(Resampler::new(44100, 96000, 0, 3, Phase::Minimum).is_err());
    let mut r = Resampler::new(44100, 96000, 2, 3, Phase::Minimum).unwrap();
    assert!(r.process(&[0.]).is_err());
    assert!(Resampler::version().contains("0.1.3"));
}
