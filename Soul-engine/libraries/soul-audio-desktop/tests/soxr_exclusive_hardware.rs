//! Opt-in Windows hardware test. Writes silence only; does not touch the user's library.
#![cfg(all(target_os = "windows", feature = "wasapi-exclusive"))]
use cpal::traits::{DeviceTrait, HostTrait};
use soul_audio_desktop::wasapi_exclusive::{ExclusiveRequest, ExclusiveStream};
use soul_audio_desktop::{DesktopPlayback, ExclusiveConfig, PlaybackCommand};
use soul_playback::{PlaybackConfig, PlaybackState, QueueTrack, TrackSource};
use std::time::{Duration, Instant};
fn pump(p: &mut DesktopPlayback, millis: u64) {
    let until = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < until {
        while p.try_recv_event().is_some() {}
        p.maintain_exclusive_output();
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn acquire_device() -> ExclusiveStream {
    let device = cpal::default_host()
        .default_output_device()
        .expect("hardware test requires an audio endpoint");
    let stream = ExclusiveStream::open(
        ExclusiveRequest {
            device_id: device.id().unwrap().1,
            rates: vec![48000, 44100],
            preferred_encoding: None,
            period_frames: None,
            period_ms: None,
        },
        Box::new(|e| panic!("probe error: {e}")),
    )
    .expect("a second audio client must be able to acquire the released endpoint");
    stream
}
fn assert_device_available() {
    drop(acquire_device());
}
#[test]
#[ignore = "Requires a real Windows audio endpoint; plays silence and briefly claims exclusive access"]
fn soxr_minimum_survives_exclusive_release_resume_and_queue_end() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("silence.wav");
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
    for _ in 0..44100 * 2 * 10 {
        wav.write_sample(0i16).unwrap();
    }
    wav.finalize().unwrap();
    let mut p = DesktopPlayback::new(PlaybackConfig::default()).unwrap();
    p.set_resampling_backend("soxr").unwrap();
    soul_audio_desktop::sources::local::set_soxr_phase("minimum");
    p.set_exclusive_mode(ExclusiveConfig {
        sample_rate: 96000,
        ..ExclusiveConfig::default()
    })
    .unwrap();
    assert!(p.exclusive_status().enabled && p.exclusive_status().released);
    assert!(!p.is_exclusive_mode());
    assert_device_available();
    let track = QueueTrack {
        id: "silence-test".into(),
        path,
        title: "Silence".into(),
        artist: "Test".into(),
        album: None,
        duration: Duration::from_secs(10),
        track_number: Some(1),
        source: TrackSource::Single,
    };
    p.send_command_with_output(PlaybackCommand::AddToQueue(track.clone()))
        .unwrap();
    p.send_command_with_output(PlaybackCommand::Play).unwrap();
    pump(&mut p, 700);
    assert_eq!(p.get_state(), PlaybackState::Playing);
    assert_eq!(
        p.get_current_sample_rate(),
        96000,
        "hardware must actually run at the requested 96 kHz"
    );
    let signal = p.get_signal_path();
    let stream = signal.stream.expect("active signal path");
    assert!(stream.resampled);
    assert_eq!(stream.resampler.as_deref(), Some("soxr"));

    assert!(
        p.is_exclusive_mode(),
        "test endpoint must support WASAPI exclusive"
    );
    p.send_command_with_output(PlaybackCommand::Pause).unwrap();
    pump(&mut p, 200);
    assert!(
        p.is_exclusive_mode(),
        "short pauses should retain the endpoint"
    );
    let position = p.get_position();
    pump(&mut p, 1200);
    assert!(p.exclusive_status().released && p.exclusive_status().enabled);
    assert!(!p.is_exclusive_mode());
    assert_device_available();
    assert_eq!(p.get_state(), PlaybackState::Paused);
    assert_eq!(position, p.get_position(), "paused position must not drift");
    // A competing client must not silently turn a failed resume into 'playing'.
    let other_client = acquire_device();
    assert!(p.send_command_with_output(PlaybackCommand::Play).is_err());
    assert!(p.exclusive_status().enabled && !p.is_exclusive_mode());
    assert_eq!(p.get_state(), PlaybackState::Paused);
    drop(other_client);
    p.send_command_with_output(PlaybackCommand::Play).unwrap();
    pump(&mut p, 350);
    assert!(p.is_exclusive_mode());
    assert_eq!(p.get_state(), PlaybackState::Playing);
    assert!(p.get_position() >= position && p.get_position() < position + Duration::from_secs(2));
    p.disable_exclusive_mode().unwrap();
    pump(&mut p, 100);
    assert!(!p.exclusive_status().enabled && !p.is_exclusive_mode());
    p.set_exclusive_mode(ExclusiveConfig {
        sample_rate: 96000,
        ..ExclusiveConfig::default()
    })
    .unwrap();
    pump(&mut p, 100);
    assert!(p.is_exclusive_mode());
    p.send_command_with_output(PlaybackCommand::Stop).unwrap();
    pump(&mut p, 1400);
    assert!(p.exclusive_status().released && p.exclusive_status().enabled);
    assert_device_available();
    // A natural queue end releases too; do not depend exclusively on the Stop button.
    p.send_command_with_output(PlaybackCommand::LoadPlaylist {
        tracks: vec![track],
        start_index: 0,
    })
    .unwrap();
    pump(&mut p, 300);
    p.send_command_with_output(PlaybackCommand::Seek(9.8))
        .unwrap();
    pump(&mut p, 1800);
    assert_eq!(p.get_state(), PlaybackState::Stopped);
    assert!(p.exclusive_status().released);
    assert_device_available();
}
