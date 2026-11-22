use soul_r8brain::{Phase, PrecisionProfile, Resampler};
fn render(src: f64, dst: f64, phase: Phase, block: usize, input: &[f64]) -> Vec<f64> {
    let mut r = Resampler::with_phase(src, dst, block, 2.0, PrecisionProfile::Bits24, phase);
    let mut buf = vec![0.0; r.max_output_len()];
    let mut out = Vec::new();
    for chunk in input.chunks(block) {
        let n = r.process(chunk, &mut buf);
        out.extend_from_slice(&buf[..n]);
    }
    let count = (input.len() as f64 * dst / src).round() as usize;
    for _ in 0..1024 {
        if out.len() >= count {
            break;
        }
        let n = r.process(&vec![0.0; block], &mut buf);
        out.extend_from_slice(&buf[..n]);
    }
    assert!(out.len() >= count, "tail never drained");
    out.truncate(count);
    out
}
#[test]
fn both_phases_are_finite_and_chunk_invariant() {
    for phase in [Phase::Linear, Phase::Intermediate] {
        for (src, dst) in [
            (44100., 48000.),
            (96000., 44100.),
            (192000., 48000.),
            (48000., 48000.),
        ] {
            let x: Vec<_> = (0..16384).map(|i| (i as f64 * 0.13).sin() * 0.5).collect();
            let a = render(src, dst, phase, 1024, &x);
            let b = render(src, dst, phase, 257, &x);
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(&b) {
                assert!(
                    a.is_finite() && (a - b).abs() < 1e-9,
                    "{src}->{dst} {phase:?}: {a} vs {b}"
                );
            }
        }
    }
}
#[test]
fn phase_setting_really_changes_impulse_response() {
    let mut input = vec![0.0; 32768];
    input[8192] = 1.0;
    let a = render(44100., 48000., Phase::Linear, 1024, &input);
    let b = render(44100., 48000., Phase::Intermediate, 1024, &input);
    let error: f64 = a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum();
    assert!(error > 0.01, "phase selection must reach the C++ filter");
    for v in [&a, &b] {
        assert!((v.iter().sum::<f64>() - 48000. / 44100.).abs() < 0.01);
    }
}
#[test]
fn passband_and_alias_rejection() {
    for phase in [Phase::Linear, Phase::Intermediate] {
        for (freq, pass) in [(1000., true), (30000., false)] {
            let x: Vec<_> = (0..96000)
                .map(|i| (std::f64::consts::TAU * freq * i as f64 / 96000.).sin() * 0.5)
                .collect();
            let y = render(96000., 44100., phase, 1024, &x);
            let v = &y[4096..y.len() - 4096];
            let rms = (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
            if pass {
                assert!(
                    (rms - 0.5 / 2f64.sqrt()).abs() < 0.001,
                    "{phase:?} passband {rms}"
                );
            } else {
                assert!(rms < 1e-6, "{phase:?} alias {rms}");
            }
        }
    }
}
#[test]
fn reset_and_empty_input_are_safe() {
    let mut r = Resampler::with_phase(
        44100.,
        48000.,
        1024,
        2.,
        PrecisionProfile::Bits24,
        Phase::Intermediate,
    );
    let mut out = vec![0.; r.max_output_len()];
    assert_eq!(r.process(&[], &mut out), 0);
    let x = vec![0.5; 1024];
    let n = r.process(&x, &mut out);
    let before = out[..n].to_vec();
    r.clear();
    let n = r.process(&x, &mut out);
    assert_eq!(before, &out[..n]);
}

#[test]
fn cache_initialization_is_thread_safe_and_idempotent() {
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(soul_r8brain::initialize_caches))
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    soul_r8brain::initialize_caches();
}

#[test]
fn native_minimum_mode_is_backward_compatible_and_handles_target_rates() {
    let mut x = vec![0.; 32768];
    x[8192] = 1.;
    for (src, dst) in [(44100., 96000.), (192000., 96000.)] {
        let linear = render(src, dst, Phase::Linear, 1024, &x);
        let minimum = render(src, dst, Phase::Minimum, 1024, &x);
        let legacy = render(src, dst, Phase::Intermediate, 1024, &x);
        assert_eq!(minimum, legacy, "legacy setting must retain the same DSP");
        assert!(
            linear
                .iter()
                .zip(&minimum)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                > 0.001
        );
    }
}
