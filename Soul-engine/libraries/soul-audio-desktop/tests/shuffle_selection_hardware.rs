//! Opt-in end-to-end decoder/output regression for manual selection under shuffle.
use soul_audio_desktop::{DesktopPlayback, PlaybackCommand};
use soul_playback::{PlaybackConfig, QueueTrack, ShuffleMode, TrackSource};
use std::time::{Duration, Instant};
fn wait_for(p: &mut DesktopPlayback, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while p.try_recv_event().is_some() {}
        if p.get_current_track().is_some_and(|t| t.id == expected)
            && p.get_state() == soul_playback::PlaybackState::Playing
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "wanted {expected}, got {:?}",
            p.get_current_track().map(|t| t.id)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
#[ignore = "Requires real audio hardware; creates and plays a temporary silent WAV"]
fn manual_selection_reaches_the_real_decoder_without_shuffle_redirection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silence.wav");
    let mut w = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..48000 * 2 * 8 {
        w.write_sample(0i16).unwrap();
    }
    w.finalize().unwrap();
    let tracks: Vec<_> = (0..8)
        .map(|i| QueueTrack {
            id: i.to_string(),
            path: path.clone(),
            title: format!("Track {i}"),
            artist: format!("Artist {}", i % 3),
            album: None,
            duration: Duration::from_secs(8),
            track_number: Some(i + 1),
            source: TrackSource::Single,
        })
        .collect();
    let mut p = DesktopPlayback::new(PlaybackConfig::default()).unwrap();
    for mode in [ShuffleMode::Random, ShuffleMode::Smart] {
        for selected in [0, 3, 7] {
            // Same ordered command sequence as the fixed context endpoint.
            p.send_command_with_output(PlaybackCommand::Stop).unwrap();
            p.send_command_with_output(PlaybackCommand::SetShuffle(mode))
                .unwrap();
            p.send_command_with_output(PlaybackCommand::LoadPlaylist {
                tracks: tracks.clone(),
                start_index: selected,
            })
            .unwrap();
            p.send_command_with_output(PlaybackCommand::Play).unwrap();
            wait_for(&mut p, &selected.to_string());
            assert_eq!(p.get_shuffle_mode(), mode);
            assert_eq!(p.get_queue().len(), 7);
        }
    }
    // Clicking an entry in the already-displayed shuffled queue is different:
    // its index refers to that remaining queue, and must keep working as before.
    let target = p.get_queue()[2].id.clone();
    p.send_command_with_output(PlaybackCommand::SkipToQueueIndex(2))
        .unwrap();
    wait_for(&mut p, &target);
    p.send_command_with_output(PlaybackCommand::Stop).unwrap();
}
