//! Manual selection is an original-list index, never a shuffled queue index.
use soul_playback::{PlaybackEvent, PlaybackManager, QueueTrack, ShuffleMode, TrackSource};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};
fn tracks(count: usize) -> Vec<QueueTrack> {
    (0..count)
        .map(|i| QueueTrack {
            id: i.to_string(),
            path: PathBuf::from(format!("{i}.wav")),
            title: format!("Track {i}"),
            artist: format!("Artist {}", i % 4),
            album: None,
            duration: Duration::from_secs(60),
            track_number: Some(i as u32 + 1),
            source: TrackSource::Single,
        })
        .collect()
}
fn loaded(manager: &mut PlaybackManager) -> QueueTrack {
    manager
        .drain_events()
        .into_iter()
        .find_map(|e| match e {
            PlaybackEvent::LoadNext(t) => Some(t),
            _ => None,
        })
        .expect("must request the selected track")
}
#[test]
fn selecting_first_middle_last_always_plays_that_track_in_both_shuffle_modes() {
    for mode in [ShuffleMode::Random, ShuffleMode::Smart] {
        for selected in [0, 1, 9, 19] {
            for _ in 0..12 {
                let mut m = PlaybackManager::default();
                m.set_shuffle(mode);
                m.load_playlist(tracks(20), selected);
                m.play().unwrap();
                assert_eq!(
                    loaded(&mut m).id,
                    selected.to_string(),
                    "{mode:?}, original index {selected}"
                );
                assert_eq!(m.get_shuffle_mode(), mode);
                let remaining: BTreeSet<_> = m.get_queue().iter().map(|t| t.id.clone()).collect();
                let expected: BTreeSet<_> = (0..20)
                    .filter(|i| *i != selected)
                    .map(|i| i.to_string())
                    .collect();
                assert_eq!(
                    remaining, expected,
                    "shuffle must retain every unselected track exactly once"
                );
            }
        }
    }
}
#[test]
fn turning_shuffle_off_after_manual_selection_restores_original_successor() {
    for mode in [ShuffleMode::Random, ShuffleMode::Smart] {
        let mut m = PlaybackManager::default();
        m.set_shuffle(mode);
        m.load_playlist(tracks(10), 5);
        m.play().unwrap();
        assert_eq!(loaded(&mut m).id, "5");
        m.set_shuffle(ShuffleMode::Off);
        let ids: Vec<_> = m.get_queue().iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, vec!["6", "7", "8", "9"]);
    }
}
#[test]
fn sequential_selection_is_unchanged() {
    let mut m = PlaybackManager::default();
    m.load_playlist(tracks(10), 5);
    m.play().unwrap();
    assert_eq!(loaded(&mut m).id, "5");
    assert_eq!(
        m.get_queue()
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["6", "7", "8", "9"]
    );
}
#[test]
fn deduplicating_before_selected_row_does_not_move_selection() {
    for mode in [ShuffleMode::Off, ShuffleMode::Random, ShuffleMode::Smart] {
        let base = tracks(4);
        let list = vec![
            base[0].clone(),
            base[0].clone(),
            base[1].clone(),
            base[2].clone(),
            base[3].clone(),
        ];
        let mut m = PlaybackManager::default();
        m.set_shuffle(mode);
        m.load_playlist(list, 3);
        m.play().unwrap();
        assert_eq!(loaded(&mut m).id, "2");
    }
}
#[test]
fn another_click_supersedes_a_pending_load_without_randomizing_selection() {
    let mut m = PlaybackManager::default();
    m.set_shuffle(ShuffleMode::Smart);
    m.load_playlist(tracks(12), 3);
    m.play().unwrap();
    m.drain_events();
    m.stop();
    m.load_playlist(tracks(12), 10);
    m.play().unwrap();
    assert_eq!(loaded(&mut m).id, "10");
}
