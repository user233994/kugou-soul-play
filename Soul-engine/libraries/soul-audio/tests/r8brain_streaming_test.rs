#![cfg(feature = "r8brain")]
use soul_audio::resampling::{Resampler, ResamplerBackend, ResamplingQuality};
#[test]
fn large_input_and_tail_are_not_lost() {
    for channels in [1, 2, 6] {
        for (src, dst) in [(44100, 48000), (96000, 44100)] {
            let mut r = Resampler::new(
                ResamplerBackend::R8Brain,
                src,
                dst,
                channels,
                ResamplingQuality::Maximum,
            )
            .unwrap();
            let input = vec![0.1; 4410 * channels];
            let mut output = r.process(&input).unwrap();
            output.extend(r.flush().unwrap());
            assert_eq!(
                output.len(),
                (4410f64 * dst as f64 / src as f64).round() as usize * channels
            );
            assert!(r.flush().unwrap().is_empty());
            assert!(output.iter().all(|s| s.is_finite()));
        }
    }
}
