//! What Last.fm and ListenBrainz share: the play they are told about, when it counts as
//! listened to, and the listens that wait in a file for a service that couldn't be
//! reached. Both go by these, so the two never disagree about what was listened to.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A play, as the services are told about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    pub artist: String,
    pub track: String,
    pub album: Option<String>,
    /// Seconds.
    pub duration: Option<u32>,
    /// Unix seconds when the song started playing.
    pub timestamp: i64,
}

/// Whether a song `duration` long that has reached `position` counts as listened to:
/// at half its length or 4 minutes, whichever comes first, and never when it is under
/// 30 s (Last.fm's rule; ListenBrainz asks for the same half or 4 minutes).
pub fn counts(duration: Duration, position: Duration) -> bool {
    duration >= Duration::from_secs(30) && position >= (duration / 2).min(Duration::from_secs(240))
}

/// What a service is to be told next about the play going on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tell {
    Nothing,
    /// The song just started: it is what's playing now.
    NowPlaying,
    /// The song has played long enough: it was listened to.
    Listened,
}

/// What one service has been told about the play going on: which play (its
/// generation), and whether it was counted yet. Each service keeps its own, so
/// connecting one mid-song doesn't make the other count that song twice.
#[derive(Default)]
pub struct Told(Option<(u64, bool)>);

impl Told {
    /// The play `generation` is at `position` of `duration`: what to say now. Each
    /// answer is given once per play.
    pub fn next(&mut self, generation: u64, duration: Duration, position: Duration) -> Tell {
        match self.0 {
            Some((g, counted)) if g == generation => {
                if counted || !counts(duration, position) {
                    return Tell::Nothing;
                }
                self.0 = Some((generation, true));
                Tell::Listened
            }
            _ => {
                self.0 = Some((generation, false));
                Tell::NowPlaying
            }
        }
    }

    /// Start over, so the song playing is announced again (a new account).
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// Listens a service couldn't be given, in the order they were heard. They are kept in
/// a file, so they outlive the app, and go out with the next listen.
#[derive(Default)]
pub struct Outbox {
    path: PathBuf,
    waiting: Vec<Listen>,
}

impl Outbox {
    /// The listens left in `path`. No file, or one that can't be read: none.
    pub fn open(path: PathBuf) -> Self {
        let waiting = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, waiting }
    }

    pub fn push(&mut self, listen: Listen) {
        self.waiting.push(listen);
        self.save();
    }

    /// The `n` longest-waiting listens.
    pub fn first(&self, n: usize) -> Vec<Listen> {
        self.waiting.iter().take(n).cloned().collect()
    }

    /// The `n` longest-waiting listens are done with (sent, or refused for good).
    pub fn done(&mut self, n: usize) {
        self.waiting.drain(..n.min(self.waiting.len()));
        self.save();
    }

    /// Forget them all: they belonged to an account that is gone.
    pub fn clear(&mut self) {
        self.waiting.clear();
        self.save();
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// An outbox made before the data folder is known has no file.
    fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        if self.waiting.is_empty() {
            let _ = std::fs::remove_file(&self.path);
        } else if let Ok(json) = serde_json::to_vec(&self.waiting) {
            let _ = std::fs::write(&self.path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn listen(track: &str) -> Listen {
        Listen { artist: "Nina Simone".into(), track: track.into(), album: Some("Pastel Blues".into()), duration: Some(200), timestamp: 1_700_000_000 }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aoto-test-scrobble-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_song_counts_at_half_its_length() {
        assert!(!counts(secs(200), secs(99)));
        assert!(counts(secs(200), secs(100)));
        assert!(counts(secs(200), secs(180)));
    }

    #[test]
    fn a_long_song_counts_after_four_minutes() {
        assert!(!counts(secs(3600), secs(239)));
        assert!(counts(secs(3600), secs(240)));
    }

    #[test]
    fn a_song_under_thirty_seconds_never_counts() {
        assert!(!counts(secs(29), secs(29)));
        assert!(counts(secs(30), secs(15)));
    }

    #[test]
    fn a_song_of_unknown_length_does_not_count() {
        assert!(!counts(Duration::ZERO, secs(500)));
    }

    #[test]
    fn a_play_is_announced_once_and_counted_once() {
        let mut told = Told::default();
        assert_eq!(told.next(7, secs(200), secs(0)), Tell::NowPlaying);
        assert_eq!(told.next(7, secs(200), secs(50)), Tell::Nothing);
        assert_eq!(told.next(7, secs(200), secs(100)), Tell::Listened);
        assert_eq!(told.next(7, secs(200), secs(150)), Tell::Nothing);
    }

    #[test]
    fn the_next_play_starts_over_even_of_the_same_length() {
        let mut told = Told::default();
        told.next(7, secs(200), secs(0));
        told.next(7, secs(200), secs(100));
        assert_eq!(told.next(8, secs(200), secs(0)), Tell::NowPlaying);
        assert_eq!(told.next(8, secs(200), secs(100)), Tell::Listened);
    }

    #[test]
    fn a_play_first_seen_past_half_is_announced_then_counted() {
        // The app came back to a song that had been playing for a while.
        let mut told = Told::default();
        assert_eq!(told.next(3, secs(200), secs(150)), Tell::NowPlaying);
        assert_eq!(told.next(3, secs(200), secs(150)), Tell::Listened);
    }

    #[test]
    fn a_skipped_song_is_never_counted() {
        let mut told = Told::default();
        assert_eq!(told.next(1, secs(200), secs(0)), Tell::NowPlaying);
        assert_eq!(told.next(1, secs(200), secs(40)), Tell::Nothing);
        assert_eq!(told.next(2, secs(200), secs(0)), Tell::NowPlaying);
    }

    #[test]
    fn forgetting_announces_the_song_again() {
        let mut told = Told::default();
        told.next(7, secs(200), secs(0));
        told.forget();
        assert_eq!(told.next(7, secs(200), secs(20)), Tell::NowPlaying);
    }

    #[test]
    fn waiting_listens_outlive_the_app_in_the_order_heard() {
        let path = folder("kept").join("queue.json");
        let mut out = Outbox::open(path.clone());
        out.push(listen("Sinnerman"));
        out.push(listen("Be My Husband"));
        let again = Outbox::open(path);
        assert_eq!(again.len(), 2);
        assert_eq!(again.first(1), [listen("Sinnerman")]);
        assert_eq!(again.first(50), [listen("Sinnerman"), listen("Be My Husband")]);
    }

    #[test]
    fn listens_done_with_leave_the_file() {
        let path = folder("done").join("queue.json");
        let mut out = Outbox::open(path.clone());
        out.push(listen("Sinnerman"));
        out.push(listen("Be My Husband"));
        out.done(1);
        assert_eq!(Outbox::open(path.clone()).first(50), [listen("Be My Husband")]);
        out.done(1);
        assert!(!path.exists(), "nothing waits, so no file is left");
    }

    #[test]
    fn more_done_than_wait_is_not_a_crash() {
        // The account was removed while its listens were on their way.
        let mut out = Outbox::open(folder("over").join("queue.json"));
        out.push(listen("Sinnerman"));
        out.clear();
        out.done(1);
        assert_eq!(out.len(), 0);
    }

    #[test]
    fn clearing_removes_the_file() {
        let path = folder("clear").join("queue.json");
        let mut out = Outbox::open(path.clone());
        out.push(listen("Sinnerman"));
        out.clear();
        assert_eq!(out.len(), 0);
        assert!(!path.exists());
    }

    #[test]
    fn a_file_that_is_not_a_queue_reads_as_empty() {
        let path = folder("garbled").join("queue.json");
        std::fs::write(&path, b"{ not a queue").unwrap();
        let mut out = Outbox::open(path.clone());
        assert_eq!(out.len(), 0);
        out.push(listen("Sinnerman"));
        assert_eq!(Outbox::open(path).first(50), [listen("Sinnerman")]);
    }

    #[test]
    fn the_queue_last_fm_left_before_still_reads() {
        // The file's shape from before the queue was shared: it must not be lost by an update.
        let path = folder("old").join("lastfm_queue.json");
        std::fs::write(&path, br#"[{"artist":"Nina Simone","track":"Sinnerman","album":null,"duration":620,"timestamp":1700000000}]"#).unwrap();
        let out = Outbox::open(path);
        assert_eq!(out.first(50), [Listen { artist: "Nina Simone".into(), track: "Sinnerman".into(), album: None, duration: Some(620), timestamp: 1_700_000_000 }]);
    }

    #[test]
    fn an_outbox_without_a_file_keeps_nothing_on_disk() {
        // Before the data folder is known: nothing is written to wherever the app runs from.
        let mut out = Outbox::default();
        out.push(listen("Sinnerman"));
        assert_eq!(out.len(), 1);
        assert!(!std::path::Path::new("queue.json").exists());
    }
}
