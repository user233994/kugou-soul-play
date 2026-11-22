//! Exclusive preference is distinct from actual endpoint ownership.
use soul_playback::PlaybackState;
use std::time::{Duration, Instant};
#[derive(Debug)]
pub struct ExclusiveLifecycle {
    pub suspended: bool,
    idle_since: Option<Instant>,
}
impl Default for ExclusiveLifecycle {
    fn default() -> Self {
        Self {
            suspended: false,
            idle_since: None,
        }
    }
}
impl ExclusiveLifecycle {
    pub fn activity(&mut self) {
        self.idle_since = None;
    }
    /// Loading and queued commands cancel release, including gapless transitions.
    pub fn should_release(
        &mut self,
        now: Instant,
        state: PlaybackState,
        loading: bool,
        commands_pending: bool,
    ) -> bool {
        if state == PlaybackState::Playing || loading || commands_pending {
            self.activity();
            return false;
        }
        let since = *self.idle_since.get_or_insert(now);
        now.duration_since(since) >= Duration::from_secs(1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_release_and_quick_resume() {
        let mut p = ExclusiveLifecycle::default();
        let t = Instant::now();
        assert!(!p.should_release(t, PlaybackState::Paused, false, false));
        assert!(!p.should_release(
            t + Duration::from_millis(900),
            PlaybackState::Paused,
            false,
            false
        ));
        assert!(p.should_release(
            t + Duration::from_secs(1),
            PlaybackState::Paused,
            false,
            false
        ));
        assert!(!p.should_release(
            t + Duration::from_secs(2),
            PlaybackState::Playing,
            false,
            false
        ));
        assert!(!p.should_release(
            t + Duration::from_secs(3),
            PlaybackState::Paused,
            false,
            false
        ));
    }
    #[test]
    fn loading_and_queued_resume_never_release() {
        let mut p = ExclusiveLifecycle::default();
        let t = Instant::now();
        assert!(!p.should_release(t, PlaybackState::Stopped, false, false));
        assert!(!p.should_release(
            t + Duration::from_secs(3),
            PlaybackState::Stopped,
            true,
            false
        ));
        assert!(!p.should_release(
            t + Duration::from_secs(6),
            PlaybackState::Paused,
            false,
            true
        ));
        assert!(!p.should_release(
            t + Duration::from_secs(9),
            PlaybackState::Stopped,
            false,
            false
        ));
        assert!(p.should_release(
            t + Duration::from_secs(10),
            PlaybackState::Stopped,
            false,
            false
        ));
    }
}
