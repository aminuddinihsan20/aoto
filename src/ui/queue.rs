//! The play queue: its songs, the one playing, repeat, and the songs of a playlist
//! still coming in. Only the state: the app starts the songs these pick, prefetches,
//! and asks for radio.

use crate::model::Track;

#[derive(Clone, Copy, PartialEq)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    /// What the repeat button turns it into: all, then one song, then off again.
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }

    /// The number the media session (Java) knows it by.
    pub fn code(self) -> i64 {
        match self {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        }
    }
}

/// A playlist's load whose next pages also go to the queue, and whether that queue
/// is shuffled (they're then mixed into what's still to come). `ran_out`: playback
/// reached the end of what had come, and carries on when more does (or the load ends).
pub struct QueueFill {
    pub id: String,
    pub load: u64,
    pub shuffled: bool,
    pub ran_out: bool,
}

/// More of a playlist joined the queue.
pub struct Filled {
    /// Playback was waiting for it: go on to the next song.
    pub ran_out: bool,
    /// The song playing was the last one before.
    pub was_at_end: bool,
}

pub struct Queue {
    pub tracks: Vec<Track>,
    /// The song playing (or paused, or loading).
    pub index: Option<usize>,
    pub repeat: Repeat,
    /// The queue is a playlist played while its songs were still coming in: the rest
    /// join the queue as they arrive.
    pub fill: Option<QueueFill>,
}

/// How long Undo is offered after songs are taken out of the queue, in seconds: for as
/// long as the message that carries it shows.
pub const UNDO_SECS: f64 = 4.5;

/// Songs taken out of the queue, with what it takes to put them back where they were.
pub struct Taken {
    /// Each song with the place it had, first to last.
    songs: Vec<(usize, Track)>,
    /// What was left, in order, and which of them was playing: the songs go back only
    /// into a queue that still starts like this.
    left: Vec<String>,
    index: Option<usize>,
}

impl Taken {
    /// What the message says was done: one song by its title, several by their number.
    pub fn summary(&self) -> String {
        match &self.songs[..] {
            [(_, one)] => format!("Removed \u{201c}{}\u{201d}", one.title),
            songs => format!("Removed {} songs", songs.len()),
        }
    }
}

/// The offer to put back what was just taken out, open for `UNDO_SECS`.
pub struct Undo {
    taken: Taken,
    until: f64,
}

impl Undo {
    /// `now`: seconds since the app started.
    pub fn offer(taken: Taken, now: f64) -> Self {
        Self { taken, until: now + UNDO_SECS }
    }

    /// Whether Undo would still put the songs back: its time isn't over, and the queue
    /// is still what the removal left.
    pub fn open(&self, queue: &Queue, now: f64) -> bool {
        now <= self.until && queue.holds(&self.taken)
    }

    /// Undo: the songs go back where they were. False, and nothing changes, once the
    /// offer is over.
    pub fn accept(self, queue: &mut Queue, now: f64) -> bool {
        now <= self.until && queue.put_back(self.taken)
    }
}

/// Queue rows picked for a batch action. A pick is a row and the song it held, so one
/// whose song is no longer there (up next was shuffled, a party's order took over, a
/// song before it left) is dropped rather than acted on as another song.
#[derive(Default)]
pub struct Picks {
    on: bool,
    rows: std::collections::BTreeMap<usize, String>,
}

impl Picks {
    /// Rows are being picked: a tap on one picks it instead of playing it.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Start picking, from row `first` when a row's own menu asked.
    pub fn start(&mut self, queue: &Queue, first: Option<usize>) {
        *self = Self { on: true, ..Self::default() };
        if let Some(i) = first {
            self.toggle(queue, i);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn picked(&self, i: usize) -> bool {
        self.rows.contains_key(&i)
    }

    /// The picked rows, first to last.
    pub fn rows(&self) -> Vec<usize> {
        self.rows.keys().copied().collect()
    }

    /// Pick row `i`, or let go of it. The song playing can't be picked.
    pub fn toggle(&mut self, queue: &Queue, i: usize) {
        if self.rows.remove(&i).is_none()
            && let Some(t) = queue.tracks.get(i).filter(|_| Some(i) != queue.index)
        {
            self.rows.insert(i, t.id.clone());
        }
    }

    /// Every row of `shown` that can be picked is.
    pub fn all(&self, queue: &Queue, shown: std::ops::Range<usize>) -> bool {
        let mut rows = shown.filter(|&i| i < queue.tracks.len() && Some(i) != queue.index).peekable();
        rows.peek().is_some() && rows.all(|i| self.picked(i))
    }

    /// Pick every row of `shown` (the rows on the queue screen) but the song playing,
    /// or none when they all are already.
    pub fn toggle_all(&mut self, queue: &Queue, shown: std::ops::Range<usize>) {
        let all = self.all(queue, shown.clone());
        self.rows.clear();
        if !all {
            for i in shown {
                self.toggle(queue, i);
            }
        }
    }

    /// Let go of the picks whose rows no longer hold their songs, and of a song that
    /// has started playing.
    pub fn retain(&mut self, queue: &Queue) {
        self.rows.retain(|&i, id| Some(i) != queue.index && queue.tracks.get(i).is_some_and(|t| t.id == *id));
    }
}

/// How many of the songs before the current one the queue screen shows above it, when
/// the listener asks to see what played before.
pub const HISTORY_SHOWN: usize = 25;

/// How many songs before and after the current one a saved session keeps: liked-songs
/// queues can run to 1000+ songs.
const SAVED_BEFORE: usize = 50;
const SAVED_AFTER: usize = 150;

impl Queue {
    pub fn new(repeat: Repeat) -> Self {
        Self { tracks: Vec::new(), index: None, repeat, fill: None }
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.tracks.get(i))
    }

    /// The song playing is the last one.
    pub fn at_end(&self) -> bool {
        self.index.is_some_and(|i| i + 1 >= self.tracks.len())
    }

    /// Play `tracks` from `start`; `fill`: a playlist still coming in, whose other songs
    /// follow. False (and nothing changes) when there are none.
    pub fn replace(&mut self, tracks: Vec<Track>, start: usize, fill: Option<QueueFill>) -> bool {
        if tracks.is_empty() {
            return false;
        }
        self.fill = fill;
        self.index = Some(start.min(tracks.len() - 1));
        self.tracks = tracks;
        true
    }

    /// Take up a queue from elsewhere (last session, another device), at `index`, which
    /// the caller has checked is one of `tracks`.
    pub fn adopt(&mut self, tracks: Vec<Track>, index: usize) {
        self.tracks = tracks;
        self.index = Some(index);
        self.fill = None;
    }

    /// Next, or the end of a song: true when there's a song to play. At the end of a
    /// playlist still coming in, playback waits for its next songs. (Repeating one song
    /// is the caller's: a song's end replays it rather than coming here.)
    pub fn advance(&mut self) -> bool {
        let Some(i) = self.index else { return false };
        if i + 1 < self.tracks.len() {
            self.index = Some(i + 1);
        } else if let Some(fill) = &mut self.fill {
            fill.ran_out = true;
            return false;
        } else if self.repeat == Repeat::All && !self.tracks.is_empty() {
            self.index = Some(0);
        } else {
            return false;
        }
        true
    }

    /// Back to the song before: false at the first.
    pub fn back(&mut self) -> bool {
        match self.index.filter(|&i| i > 0) {
            Some(i) => {
                self.index = Some(i - 1);
                true
            }
            None => false,
        }
    }

    /// What plays after the current song, to fetch ahead.
    pub fn upcoming(&self) -> Option<&Track> {
        let i = self.index?;
        match self.repeat {
            Repeat::One => None,
            Repeat::All => self.tracks.get(i + 1).or(self.tracks.first()),
            Repeat::Off => self.tracks.get(i + 1),
        }
    }

    /// A song started: it no longer waits for a playlist's next songs.
    pub fn started(&mut self) {
        if let Some(fill) = &mut self.fill {
            fill.ran_out = false;
        }
    }

    /// Shuffle what's still to come (and what of a playlist is still coming in): false
    /// when nothing is.
    pub fn shuffle_upcoming(&mut self) -> bool {
        let start = self.index.map_or(0, |i| i + 1);
        if start >= self.tracks.len() {
            return false;
        }
        super::shuffle(&mut self.tracks[start..]);
        if let Some(fill) = &mut self.fill {
            fill.shuffled = true;
        }
        true
    }

    /// Play `t` after the current song: true when nothing was playing, so it starts now.
    pub fn play_next(&mut self, t: Track) -> bool {
        let at = self.index.map_or(0, |i| i + 1).min(self.tracks.len());
        self.tracks.insert(at, t);
        if self.index.is_some() {
            return false;
        }
        self.index = Some(0);
        true
    }

    /// Add `t` at the end: true when nothing was playing, so it starts now.
    pub fn enqueue(&mut self, t: Track) -> bool {
        self.tracks.push(t);
        if self.index.is_some() {
            return false;
        }
        self.index = Some(self.tracks.len() - 1);
        true
    }

    /// Take the songs at `rows` out, all but the one playing, which stays where it is.
    /// What comes back is what Undo needs; `None` when nothing was taken.
    pub fn take(&mut self, rows: &[usize]) -> Option<Taken> {
        let mut rows: Vec<usize> = rows.iter().copied().filter(|&i| i < self.tracks.len() && Some(i) != self.index).collect();
        rows.sort_unstable();
        rows.dedup();
        if rows.is_empty() {
            return None;
        }
        // The song playing moves up by as many as were taken from before it.
        let index = self.index.map(|cur| cur - rows.iter().filter(|&&i| i < cur).count());
        let mut songs = Vec::with_capacity(rows.len());
        let mut kept = Vec::with_capacity(self.tracks.len() - rows.len());
        let mut rows = rows.into_iter().peekable();
        for (i, t) in std::mem::take(&mut self.tracks).into_iter().enumerate() {
            if rows.next_if_eq(&i).is_some() {
                songs.push((i, t));
            } else {
                kept.push(t);
            }
        }
        self.tracks = kept;
        self.index = index;
        Some(Taken { songs, left: self.tracks.iter().map(|t| t.id.clone()).collect(), index })
    }

    /// The rows the queue screen shows: the song playing and what follows it, and with
    /// `history` the songs before it too, the nearest `HISTORY_SHOWN` of them.
    pub fn shown_rows(&self, history: bool) -> std::ops::Range<usize> {
        let current = self.index.unwrap_or(0).min(self.tracks.len());
        let first = if history { current.saturating_sub(HISTORY_SHOWN) } else { current };
        first..self.tracks.len()
    }

    /// The rows after the song playing: what clearing up next takes out.
    pub fn upcoming_rows(&self) -> std::ops::Range<usize> {
        self.index.map_or(0, |i| i + 1).min(self.tracks.len())..self.tracks.len()
    }

    /// Whether the queue is still as taking `taken` out left it: the same songs in the
    /// same order with the same one playing. Songs that joined its end since (radio, a
    /// playlist's next page) don't count, unless one of them is a song that was taken.
    pub fn holds(&self, taken: &Taken) -> bool {
        let Some((left, added)) = self.tracks.split_at_checked(taken.left.len()) else { return false };
        self.index == taken.index
            && left.iter().zip(&taken.left).all(|(t, id)| t.id == *id)
            && !added.iter().any(|t| taken.songs.iter().any(|(_, s)| s.id == t.id))
    }

    /// Put `taken` back where each song was, around the song playing, which neither
    /// moves nor restarts. False, and nothing changes, when the queue has moved on.
    pub fn put_back(&mut self, taken: Taken) -> bool {
        if !self.holds(&taken) {
            return false;
        }
        let mut index = self.index;
        let mut all = Vec::with_capacity(self.tracks.len() + taken.songs.len());
        let mut rest = std::mem::take(&mut self.tracks).into_iter();
        for (place, song) in taken.songs {
            // What stood before its place stands there again by now.
            all.extend(rest.by_ref().take(place.saturating_sub(all.len())));
            if let Some(cur) = index.filter(|&cur| place <= cur) {
                index = Some(cur + 1);
            }
            all.push(song);
        }
        all.extend(rest);
        self.tracks = all;
        self.index = index;
        true
    }

    /// Move the songs at `rows` to play right after the current one, in the order they
    /// had. False when there are none to move (the song playing isn't one).
    pub fn play_rows_next(&mut self, rows: &[usize]) -> bool {
        let Some(taken) = self.take(rows) else { return false };
        let at = self.upcoming_rows().start;
        self.tracks.splice(at..at, taken.songs.into_iter().map(|(_, t)| t));
        true
    }

    /// Slide queue row `i` one place — `dir` negative moves it up. Only what's still to
    /// come moves, and only past another song still to come: false otherwise.
    pub fn shift(&mut self, i: usize, dir: isize) -> bool {
        let first = self.index.map_or(0, |c| c + 1);
        let Some(j) = i.checked_add_signed(dir) else { return false };
        if i < first || j < first || j >= self.tracks.len() {
            return false;
        }
        self.tracks.swap(i, j);
        true
    }

    /// Radio songs for `seed` join the end, without the seed or songs already queued.
    /// Returns whether the song playing was the last one.
    pub fn add_radio(&mut self, seed: &str, tracks: Vec<Track>) -> bool {
        let have: std::collections::HashSet<String> = self.tracks.iter().map(|t| t.id.clone()).collect();
        let was_at_end = self.at_end();
        self.tracks.extend(tracks.into_iter().filter(|t| t.id != seed && !have.contains(&t.id)));
        was_at_end
    }

    /// The next page of the playlist the queue fills from (`id`, `load`) joins it; `more`:
    /// pages still follow. `playing_it`: the queue still plays that playlist. `None` when
    /// the page doesn't apply (though the last one still ends the fill); an empty last
    /// page that does still says whether playback was waiting for it.
    pub fn fill_from(&mut self, id: &str, load: u64, tracks: Vec<Track>, more: bool, playing_it: bool) -> Option<Filled> {
        let fill = self.fill.as_mut().filter(|f| f.id == id && f.load == load)?;
        let (shuffled, ran_out) = (fill.shuffled, std::mem::take(&mut fill.ran_out));
        if !more {
            self.fill = None;
        }
        if !playing_it {
            return None;
        }
        let was_at_end = self.at_end();
        self.tracks.extend(tracks);
        if shuffled {
            // Mixed into what's still to come, past the next song (it may be loading already).
            let from = self.index.map_or(0, |i| i + if was_at_end { 1 } else { 2 }).min(self.tracks.len());
            super::shuffle(&mut self.tracks[from..]);
        }
        Some(Filled { ran_out, was_at_end })
    }

    /// The part of the queue a saved session keeps, and the current song's place in it.
    pub fn saved(&self) -> Option<(&[Track], usize)> {
        let i = self.index?;
        let from = i.saturating_sub(SAVED_BEFORE);
        let to = (i + SAVED_AFTER).min(self.tracks.len());
        Some((&self.tracks[from..to], i - from))
    }
}

#[cfg(test)]
mod tests {
    use super::{Picks, Queue, QueueFill, Repeat, Track, Undo};

    #[test]
    fn the_repeat_button_goes_from_off_to_all_to_one_and_back() {
        assert!(Repeat::Off.next() == Repeat::All && Repeat::All.next() == Repeat::One && Repeat::One.next() == Repeat::Off);
        assert_eq!([Repeat::Off.code(), Repeat::All.code(), Repeat::One.code()], [0, 1, 2], "PlaybackService.java reads these");
    }

    fn track(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), artists: vec![], album: None, duration: None, thumbs: vec![], track_nr: None, plays: None, music_video: false }
    }

    fn queue(songs: &[&str], index: usize, repeat: Repeat) -> Queue {
        let mut q = Queue::new(repeat);
        assert!(q.replace(songs.iter().map(|s| track(s)).collect(), index, None));
        q
    }

    fn ids(q: &Queue) -> Vec<&str> {
        q.tracks.iter().map(|t| t.id.as_str()).collect()
    }

    fn filling(id: &str, load: u64, shuffled: bool) -> Option<QueueFill> {
        Some(QueueFill { id: id.into(), load, shuffled, ran_out: false })
    }

    #[test]
    fn next_and_back_follow_repeat() {
        let mut q = queue(&["a", "b"], 0, Repeat::Off);
        assert!(q.advance());
        assert_eq!(q.index, Some(1));
        // At the end: stays there, unless repeating all.
        assert!(!q.advance());
        assert_eq!(q.index, Some(1));
        q.repeat = Repeat::All;
        assert!(q.advance());
        assert_eq!(q.index, Some(0));
        // Next moves on even when repeating one song (the song's own end replays it).
        q.repeat = Repeat::One;
        assert!(q.advance());
        assert_eq!(q.index, Some(1));
        assert!(q.back());
        assert!(!q.back());
        assert_eq!(q.index, Some(0));
        // Nothing queued: nothing to do.
        assert!(!Queue::new(Repeat::All).advance());
    }

    #[test]
    fn what_plays_next_is_fetched_ahead() {
        let q = queue(&["a", "b"], 1, Repeat::Off);
        assert!(q.upcoming().is_none());
        let q = queue(&["a", "b"], 1, Repeat::All);
        assert_eq!(q.upcoming().unwrap().id, "a");
        let q = queue(&["a", "b"], 0, Repeat::One);
        assert!(q.upcoming().is_none());
        let q = queue(&["a", "b"], 0, Repeat::Off);
        assert_eq!(q.upcoming().unwrap().id, "b");
    }

    #[test]
    fn playing_nothing_leaves_the_queue_as_it_was() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a")], 0, filling("PL1", 1, false));
        assert!(!q.replace(vec![], 0, None));
        assert_eq!(ids(&q), ["a"]);
        assert_eq!(q.fill.as_ref().unwrap().id, "PL1");
        // A start past the end plays the last song.
        assert!(q.replace(vec![track("x"), track("y")], 9, None));
        assert_eq!(q.current().unwrap().id, "y");
    }

    #[test]
    fn songs_added_by_hand() {
        let mut q = Queue::new(Repeat::Off);
        // Into an empty queue: it starts.
        assert!(q.enqueue(track("a")));
        assert_eq!(q.index, Some(0));
        assert!(!q.enqueue(track("c")));
        assert!(!q.play_next(track("b")));
        assert_eq!(ids(&q), ["a", "b", "c"]);
        let mut empty = Queue::new(Repeat::Off);
        assert!(empty.play_next(track("x")));
        assert_eq!(empty.current().unwrap().id, "x");

        // Taking one out keeps the song playing where it is; the one playing stays.
        q.index = Some(2);
        assert!(q.take(&[0]).is_some());
        assert_eq!(ids(&q), ["b", "c"]);
        assert_eq!(q.current().unwrap().id, "c");
        assert!(q.take(&[1]).is_none());
        assert!(q.take(&[5]).is_none());
        assert!(q.take(&[]).is_none());
        assert_eq!(ids(&q), ["b", "c"]);
    }

    #[test]
    fn songs_taken_out_come_back_where_they_were() {
        let mut q = queue(&["a", "b", "now", "c", "d", "e"], 2, Repeat::Off);
        // In any order, a row twice, the song playing among them: it stays.
        let taken = q.take(&[4, 0, 2, 4, 5]).unwrap();
        assert_eq!(ids(&q), ["b", "now", "c"]);
        assert_eq!((q.index, q.current().unwrap().id.as_str()), (Some(1), "now"));
        assert_eq!(taken.summary(), "Removed 3 songs");
        // The session saved meanwhile holds what is left; after Undo, all of it again.
        assert_eq!(q.saved().unwrap().0.len(), 3);
        assert!(q.holds(&taken));
        assert!(q.put_back(taken));
        assert_eq!(ids(&q), ["a", "b", "now", "c", "d", "e"]);
        assert_eq!((q.index, q.current().unwrap().id.as_str()), (Some(2), "now"));
        assert_eq!(q.saved().unwrap(), (&q.tracks[..], 2));
    }

    #[test]
    fn what_was_taken_out_is_named_or_counted() {
        let mut q = queue(&["now", "Night Bus", "c"], 0, Repeat::Off);
        assert_eq!(q.take(&[1]).unwrap().summary(), "Removed \u{201c}Night Bus\u{201d}");
        let mut q = queue(&["now", "b", "c"], 0, Repeat::Off);
        assert_eq!(q.take(&[1, 2]).unwrap().summary(), "Removed 2 songs");
    }

    #[test]
    fn undo_brings_back_the_song_that_was_to_play_next() {
        // It may have been fetched ahead already: what plays next follows the queue both ways.
        let mut q = queue(&["now", "next", "later"], 0, Repeat::Off);
        let taken = q.take(&[1]).unwrap();
        assert_eq!(q.upcoming().unwrap().id, "later");
        assert!(q.put_back(taken));
        assert_eq!(q.upcoming().unwrap().id, "next");
        assert_eq!((q.index, q.current().unwrap().id.as_str()), (Some(0), "now"));
        // The last song taken out: nothing plays next, and with repeat the first would.
        let mut q = queue(&["a", "now", "last"], 1, Repeat::All);
        let taken = q.take(&[2]).unwrap();
        assert!(q.at_end());
        assert_eq!(q.upcoming().unwrap().id, "a");
        assert!(q.put_back(taken));
        assert_eq!(q.upcoming().unwrap().id, "last");
    }

    #[test]
    fn clearing_up_next_takes_everything_after_the_song_playing() {
        let mut q = queue(&["a", "now", "b", "c"], 1, Repeat::Off);
        assert_eq!(q.upcoming_rows(), 2..4);
        let rows: Vec<usize> = q.upcoming_rows().collect();
        let taken = q.take(&rows).unwrap();
        assert_eq!(ids(&q), ["a", "now"]);
        assert!(q.at_end());
        // Nothing is up next: there is nothing to clear.
        assert!(q.upcoming_rows().is_empty());
        assert!(q.put_back(taken));
        assert_eq!(ids(&q), ["a", "now", "b", "c"]);
        assert!(Queue::new(Repeat::Off).upcoming_rows().is_empty());
    }

    #[test]
    fn undo_is_over_once_another_song_plays() {
        // The queue went on by itself, or the listener went back or picked a song.
        for moved in [Queue::advance as fn(&mut Queue) -> bool, Queue::back, |q| std::mem::replace(&mut q.index, Some(3)).is_some()] {
            let mut q = queue(&["a", "now", "b", "c", "d"], 1, Repeat::Off);
            let taken = q.take(&[2]).unwrap();
            assert!(moved(&mut q));
            let (left, index) = (ids(&q).join(" "), q.index);
            assert!(!q.holds(&taken));
            assert!(!q.put_back(taken));
            assert_eq!((ids(&q).join(" "), q.index), (left, index));
        }
    }

    #[test]
    fn undo_still_works_while_a_playlist_fills_the_queue() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("now"), track("a"), track("b")], 0, filling("PL1", 1, false));
        let taken = q.take(&[1]).unwrap();
        // Its next page joins the end: what was taken still has its place.
        q.fill_from("PL1", 1, vec![track("c"), track("d")], true, true).unwrap();
        assert!(q.put_back(taken));
        assert_eq!(ids(&q), ["now", "a", "b", "c", "d"]);
        assert_eq!(q.index, Some(0));
        // The playlist goes on filling it.
        q.fill_from("PL1", 1, vec![track("e")], false, true).unwrap();
        assert_eq!(ids(&q), ["now", "a", "b", "c", "d", "e"]);

        // Playback had reached the end and waits for the next page: it still does.
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("now"), track("a")], 0, filling("PL1", 1, false));
        let taken = q.take(&[1]).unwrap();
        assert!(!q.advance());
        assert!(q.put_back(taken));
        assert_eq!(q.index, Some(0));
        assert!(q.fill_from("PL1", 1, vec![track("b")], true, true).unwrap().ran_out);
    }

    #[test]
    fn undo_is_over_once_up_next_has_another_order() {
        let songs: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        // Shuffle pressed in between.
        let mut q = queue(&refs, 0, Repeat::Off);
        let taken = q.take(&[5]).unwrap();
        assert!(q.shuffle_upcoming());
        let shuffled = ids(&q).join(" ");
        assert!(!q.put_back(taken));
        assert_eq!(ids(&q).join(" "), shuffled);
        // A shuffled playlist's next page, mixed into what was left.
        let mut q = queue(&refs[..20], 0, Repeat::Off);
        q.fill = filling("PL1", 1, true);
        let taken = q.take(&[5]).unwrap();
        q.fill_from("PL1", 1, (20..40).map(|i| track(&i.to_string())).collect(), true, true).unwrap();
        assert!(!q.put_back(taken));
        assert_eq!(q.tracks.len(), 39);
    }

    #[test]
    fn a_song_that_came_back_on_its_own_is_not_put_back_twice() {
        // Radio for the song playing joins the end after up next was cleared.
        let mut q = queue(&["now", "a", "b"], 0, Repeat::Off);
        let taken = q.take(&[1, 2]).unwrap();
        q.add_radio("now", vec![track("x"), track("y")]);
        assert!(q.holds(&taken), "other songs at the end leave the places as they were");
        assert!(q.put_back(taken));
        assert_eq!(ids(&q), ["now", "a", "b", "x", "y"]);
        let taken = q.take(&[1, 2]).unwrap();
        q.add_radio("now", vec![track("z"), track("b")]);
        assert!(!q.put_back(taken));
        assert_eq!(ids(&q), ["now", "x", "y", "z", "b"]);
    }

    #[test]
    fn a_second_removal_ends_the_undo_of_the_first() {
        let mut q = queue(&["now", "a", "b", "c"], 0, Repeat::Off);
        let first = q.take(&[1]).unwrap();
        let second = q.take(&[1]).unwrap();
        assert!(!q.holds(&first));
        assert!(q.holds(&second));
    }

    #[test]
    fn undo_is_offered_for_a_few_seconds() {
        let mut q = queue(&["now", "a", "b"], 0, Repeat::Off);
        let undo = Undo::offer(q.take(&[1]).unwrap(), 100.0);
        assert!(undo.open(&q, 100.0) && undo.open(&q, 104.4));
        assert!(!undo.open(&q, 104.6));
        // Past its time it does nothing.
        assert!(!undo.accept(&mut q, 104.6));
        assert_eq!(ids(&q), ["now", "b"]);
        let undo = Undo::offer(q.take(&[1]).unwrap(), 200.0);
        assert!(undo.accept(&mut q, 203.0));
        assert_eq!(ids(&q), ["now", "b"]);
        // In time, but the queue has moved on: nothing either.
        let undo = Undo::offer(q.take(&[1]).unwrap(), 300.0);
        q.enqueue(track("c"));
        assert!(q.advance());
        assert!(!undo.open(&q, 301.0));
        assert!(!undo.accept(&mut q, 301.0));
        assert_eq!(ids(&q), ["now", "c"]);
    }

    #[test]
    fn a_queued_song_can_move_one_place() {
        let mut q = queue(&["now", "a", "b", "c"], 0, Repeat::Off);
        // The song playing and the one before it stay where they are.
        assert!(!q.shift(0, 1));
        assert!(!q.shift(1, -1));
        assert!(q.shift(1, 1));
        assert_eq!(ids(&q), ["now", "b", "a", "c"]);
        // The last row has nowhere to go down to.
        assert!(!q.shift(3, 1));
        assert!(q.shift(3, -1));
        assert_eq!(ids(&q), ["now", "b", "c", "a"]);
        // Nothing playing: every row is coming up, so the first may move down.
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b")], 0, None);
        q.index = None;
        assert!(q.shift(0, 1));
        assert_eq!(ids(&q), ["b", "a"]);
    }

    #[test]
    fn picking_starts_empty_or_from_the_row_that_asked() {
        let q = queue(&["a", "now", "b", "c"], 1, Repeat::Off);
        let mut picks = Picks::default();
        assert!(!picks.on());
        picks.start(&q, None);
        assert!(picks.on() && picks.rows().is_empty());
        picks.start(&q, Some(2));
        assert_eq!(picks.rows(), [2]);
        assert!(picks.picked(2) && !picks.picked(3));
        // A tap picks a row, another lets go of it.
        picks.toggle(&q, 3);
        picks.toggle(&q, 0);
        assert_eq!(picks.rows(), [0, 2, 3]);
        picks.toggle(&q, 2);
        assert_eq!(picks.rows(), [0, 3]);
        picks.clear();
        assert!(!picks.on() && picks.rows().is_empty());
    }

    #[test]
    fn the_song_playing_cannot_be_picked() {
        let q = queue(&["a", "now", "b"], 1, Repeat::Off);
        let mut picks = Picks::default();
        // Asked from the row playing, or from a row that isn't there: picking, nothing picked.
        picks.start(&q, Some(1));
        assert!(picks.on() && picks.rows().is_empty());
        picks.toggle(&q, 1);
        picks.toggle(&q, 9);
        assert!(picks.rows().is_empty());
    }

    #[test]
    fn select_all_picks_every_row_shown_but_the_song_playing_then_none() {
        let q = queue(&["a", "b", "now", "c", "d"], 2, Repeat::Off);
        let mut picks = Picks::default();
        picks.start(&q, Some(3));
        // The queue screen shows the song playing and what follows it.
        assert!(!picks.all(&q, 2..5));
        picks.toggle_all(&q, 2..5);
        assert_eq!(picks.rows(), [3, 4]);
        assert!(picks.all(&q, 2..5));
        picks.toggle_all(&q, 2..5);
        assert!(picks.on() && picks.rows().is_empty());
        // With what played before shown too, those rows are picked as well.
        picks.toggle_all(&q, 0..5);
        assert_eq!(picks.rows(), [0, 1, 3, 4]);
        // Only the song playing on screen: there is nothing to pick, so nothing is "all".
        let last = queue(&["now"], 0, Repeat::Off);
        picks.clear();
        picks.start(&last, None);
        assert!(!picks.all(&last, 0..1));
    }

    #[test]
    fn a_pick_whose_song_is_no_longer_in_its_row_is_dropped() {
        let songs: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = queue(&refs, 0, Repeat::Off);
        let mut picks = Picks::default();
        picks.start(&q, None);
        picks.toggle_all(&q, 0..40);
        // More songs at the end leave every pick where it was.
        q.enqueue(track("more"));
        picks.retain(&q);
        assert_eq!(picks.rows().len(), 39);
        // The next song starts: it can no longer be picked.
        assert!(q.advance());
        picks.retain(&q);
        assert_eq!(picks.rows().len(), 38);
        assert!(!picks.picked(1));
        // Up next is shuffled: a pick stays only where the same song still is.
        assert!(q.shuffle_upcoming());
        picks.retain(&q);
        assert!(picks.rows().len() < 30, "39 songs don't stay in place by chance");
        assert!(picks.rows().iter().all(|&i| q.tracks[i].id == refs[i]));
        // A song before the picks leaves: the rows after it hold other songs now.
        let mut q = queue(&["now", "a", "b", "c"], 0, Repeat::Off);
        picks.clear();
        picks.start(&q, Some(2));
        picks.toggle(&q, 3);
        q.take(&[1]);
        picks.retain(&q);
        assert!(picks.on() && picks.rows().is_empty());
    }

    #[test]
    fn picked_songs_move_up_to_play_next_in_their_order() {
        let mut q = queue(&["a", "b", "now", "c", "d", "e"], 2, Repeat::Off);
        // From after and from before the song playing, which stays the one playing.
        assert!(q.play_rows_next(&[5, 0, 2]));
        assert_eq!(ids(&q), ["b", "now", "a", "e", "c", "d"]);
        assert_eq!((q.index, q.current().unwrap().id.as_str()), (Some(1), "now"));
        assert_eq!(q.upcoming().unwrap().id, "a");
        // Nothing but the song playing, or nothing at all: nothing moves.
        assert!(!q.play_rows_next(&[1]));
        assert!(!q.play_rows_next(&[]));
        assert_eq!(ids(&q), ["b", "now", "a", "e", "c", "d"]);
    }

    #[test]
    fn the_queue_screen_shows_what_played_before_only_when_asked() {
        let mut q = queue(&["a", "b", "now", "c"], 2, Repeat::Off);
        assert_eq!(q.shown_rows(false), 2..4);
        assert_eq!(q.shown_rows(true), 0..4);
        // The song that ends joins them; going back takes one away again.
        assert!(q.advance());
        assert_eq!(q.shown_rows(true), 0..4);
        assert_eq!(q.shown_rows(false), 3..4);
        assert!(q.back() && q.back());
        assert_eq!((q.shown_rows(true), q.shown_rows(false)), (0..4, 1..4));
        // At the first song, and with nothing queued, there is nothing before.
        assert_eq!(queue(&["now", "a"], 0, Repeat::Off).shown_rows(true), 0..2);
        assert!(Queue::new(Repeat::Off).shown_rows(true).is_empty());
    }

    #[test]
    fn no_more_than_the_last_25_songs_played_are_shown() {
        let songs: Vec<String> = (0..60).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let q = queue(&refs, 40, Repeat::Off);
        assert_eq!(q.shown_rows(true), 15..60);
        // They stay in the queue all the same: Back still reaches them, and the saved
        // session keeps its own number of them.
        assert_eq!(q.tracks.len(), 60);
        assert_eq!(q.saved().unwrap().1, 40);
        assert_eq!(queue(&refs, 25, Repeat::Off).shown_rows(true), 0..60);
        assert_eq!(queue(&refs, 26, Repeat::Off).shown_rows(true), 1..60);
    }

    #[test]
    fn radio_adds_only_new_songs() {
        let mut q = queue(&["seed", "a"], 1, Repeat::Off);
        assert!(q.add_radio("seed", vec![track("seed"), track("a"), track("b"), track("c")]));
        assert_eq!(ids(&q), ["seed", "a", "b", "c"]);
        assert!(!q.add_radio("seed", vec![track("d")]));
    }

    #[test]
    fn a_playlist_still_coming_in_fills_the_queue() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b")], 0, filling("PL1", 3, false));
        // Another playlist's page, or another load's, doesn't join.
        assert!(q.fill_from("PL2", 3, vec![track("x")], true, true).is_none());
        assert!(q.fill_from("PL1", 2, vec![track("x")], true, true).is_none());
        let f = q.fill_from("PL1", 3, vec![track("c")], true, true).unwrap();
        assert!(!f.ran_out && !f.was_at_end);
        assert_eq!(ids(&q), ["a", "b", "c"]);

        // Playback reached the end before the next page: it waits, then carries on.
        q.index = Some(2);
        assert!(!q.advance());
        assert!(q.fill.as_ref().unwrap().ran_out);
        let f = q.fill_from("PL1", 3, vec![track("d")], false, true).unwrap();
        assert!(f.ran_out && f.was_at_end);
        assert!(q.fill.is_none());
        assert!(q.advance());
        assert_eq!(q.current().unwrap().id, "d");
    }

    #[test]
    fn waiting_for_a_playlist_comes_before_repeating_it() {
        let mut q = Queue::new(Repeat::All);
        q.replace(vec![track("a"), track("b")], 1, filling("PL1", 1, false));
        // At the end of what came: it waits rather than starting over.
        assert!(!q.advance());
        assert_eq!(q.index, Some(1));
        // The load ends with nothing more: playback goes on, and now starts over.
        let f = q.fill_from("PL1", 1, vec![], false, true).unwrap();
        assert!(f.ran_out && f.was_at_end);
        assert!(q.fill.is_none());
        assert!(q.advance());
        assert_eq!(q.index, Some(0));
    }

    #[test]
    fn filling_stops_when_something_else_plays() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a")], 0, filling("PL1", 1, false));
        // The queue plays something else now: the page doesn't join, and the last one ends the fill.
        assert!(q.fill_from("PL1", 1, vec![track("b")], true, false).is_none());
        assert!(q.fill.is_some());
        assert!(q.fill_from("PL1", 1, vec![track("c")], false, false).is_none());
        assert!(q.fill.is_none());
        assert_eq!(ids(&q), ["a"]);
        // A song starting means it no longer waits.
        q.replace(vec![track("a")], 0, filling("PL1", 2, false));
        q.advance();
        q.started();
        assert!(!q.fill.as_ref().unwrap().ran_out);
    }

    #[test]
    fn shuffling_up_next_leaves_what_played() {
        let songs: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = queue(&refs, 5, Repeat::Off);
        q.fill = filling("PL1", 1, false);
        assert!(q.shuffle_upcoming());
        assert!(q.fill.as_ref().unwrap().shuffled);
        assert_eq!(ids(&q)[..6], refs[..6]);
        let mut rest: Vec<&str> = ids(&q)[6..].to_vec();
        // 34 songs coming back in their order by chance is too unlikely to happen.
        assert_ne!(rest, refs[6..]);
        rest.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(rest, refs[6..]);
        // At the last song there's nothing to shuffle.
        let mut q = queue(&["a", "b"], 1, Repeat::Off);
        assert!(!q.shuffle_upcoming());
    }

    #[test]
    fn a_shuffled_playlists_next_pages_mix_in_after_the_next_song() {
        let songs: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        // The song after the current one stays: it may be loading already.
        let mut q = queue(&refs[..10], 2, Repeat::Off);
        q.fill = filling("PL1", 1, true);
        let more: Vec<Track> = (10..40).map(|i| track(&i.to_string())).collect();
        q.fill_from("PL1", 1, more, true, true).unwrap();
        assert_eq!(ids(&q)[..4], refs[..4]);
        let mut rest: Vec<&str> = ids(&q)[4..].to_vec();
        assert_ne!(rest, refs[4..]);
        rest.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(rest, refs[4..]);
    }

    #[test]
    fn a_saved_session_keeps_the_songs_around_the_current_one() {
        let songs: Vec<String> = (0..300).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let q = queue(&refs, 120, Repeat::Off);
        let (saved, i) = q.saved().unwrap();
        assert_eq!((saved.len(), i), (200, 50));
        assert_eq!(saved[i].id, "120");
        let q = queue(&refs[..10], 3, Repeat::Off);
        let (saved, i) = q.saved().unwrap();
        assert_eq!((saved.len(), i), (10, 3));
        assert!(Queue::new(Repeat::Off).saved().is_none());
    }
}
