//! Now Playing's Best part button on the phone: a button at the foot of the cover that
//! skips to the stretch of the song YouTube's listeners replay most, or failing that to
//! its chorus (`crate::best_part` says where that is).
//!
//! It is there only while it has somewhere to take the listener: a song with no best
//! part known never shows it, and once the playhead has reached the best part, by the
//! button or by just listening, it stays away for the rest of that play.
//!
//! The replay curve is asked for when the player's artwork is first shown for a song,
//! once, and kept for the session. Nothing waits for it: until it arrives, and if it
//! never does, there is simply no button.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use egui::{Rect, Ui, pos2};

use super::widgets::named;
use super::{Action, App, m3};
use crate::backend::Req;
use crate::best_part::{self, Heatmap, Line, Source, Start};
use crate::lyrics::{Provider, Sync};
use crate::model::Track;
use crate::theme::{self, icon};

/// How far the button keeps from the cover's foot, and how much further it is lifted
/// to clear the stats for nerds when those are shown there.
const FOOT: f32 = 8.0;
const STATS_LIFT: f32 = 18.0;

/// What the button knows this session.
#[derive(Default)]
pub struct State {
    /// Replay curves by video id (`None`: YouTube charts none for that video).
    curves: HashMap<String, Option<Heatmap>>,
    /// The video last asked about: one whose answer is on its way, or never came, is
    /// not asked about again every frame.
    asked: Option<String>,
    /// The play whose best part has been reached: its button stays away.
    heard: Option<u64>,
    /// The start last worked out, and what it was worked out from.
    worked_out: Option<(Basis, Option<Start>)>,
}

/// What a start was worked out from: when none of it has changed, neither has the start.
#[derive(Clone, Debug, PartialEq)]
struct Basis {
    id: String,
    curve: bool,
    /// The synced lyrics on screen, and the listener's timing offset for them in ms.
    lyrics: Option<(Provider, i64)>,
    duration_ms: i64,
}

impl State {
    /// YouTube's answer about a video: kept for the session, a "no curve" too.
    pub fn learn(&mut self, video_id: String, heat: Option<Heatmap>) {
        self.curves.insert(video_id, heat);
    }

    /// The curve of the song `id`, once YouTube has sent one.
    fn known(&self, id: &str) -> Option<&Heatmap> {
        self.curves.get(id)?.as_ref()
    }

    /// Whether to ask YouTube about the song `id` now: only about a video, only when no
    /// answer is kept, and only once while it is the song being asked about. A request
    /// that got no answer is made again when the song next comes round.
    fn ask(&mut self, id: &str) -> bool {
        if !best_part::is_youtube_id(id) || self.curves.contains_key(id) || self.asked.as_deref() == Some(id) {
            return false;
        }
        self.asked = Some(id.to_owned());
        true
    }

    /// Where the button would take the listener, when it is worth showing: the best part
    /// at `start_ms` is still ahead of the playhead and has not been reached in this play
    /// (`generation`). `position_ms` is `None` while the player has no position of this
    /// song's to give, which shows nothing and counts for nothing.
    fn offer(&mut self, start_ms: i64, position_ms: Option<i64>, generation: u64) -> Option<i64> {
        let position_ms = position_ms?;
        if best_part::hearing(start_ms, position_ms) {
            self.heard = Some(generation);
        }
        (self.heard != Some(generation) && best_part::ahead(start_ms, position_ms)).then_some(start_ms)
    }

    /// The button was pressed in the play `generation`: that is its best part heard.
    fn taken(&mut self, generation: u64) {
        self.heard = Some(generation);
    }
}

impl App {
    /// Where the best part of `heard` (the song that plays) starts, from what is known
    /// now: its replay curve once YouTube has answered, and the synced lyrics on screen
    /// if there are any (none are fetched for this). Asks for the curve the first time.
    fn best_part_start(&mut self, heard: &Track) -> Option<Start> {
        let id = heard.id.as_str();
        if self.best_part.ask(id) {
            self.backend.request(Req::BestPart { video_id: id.to_owned() });
        }
        let lyrics = self.lyrics.as_ref().filter(|(of, _)| of == id).and_then(|_| self.lyric_choice()).filter(|l| l.sync != Sync::None);
        // A line is sung that much later than its stamp when the listener moved the lyrics.
        let lyrics = lyrics.map(|l| (l, (self.lyric_prefs.offset(id, l.provider, l.sync == Sync::Word) * 1000.0).round() as i64));
        let curve = self.best_part.known(id);
        let basis = Basis { id: id.to_owned(), curve: curve.is_some(), lyrics: lyrics.map(|(l, offset)| (l.provider, offset)), duration_ms: self.audio.status.duration_ms.load(Ordering::Relaxed) as i64 };
        if let Some((_, start)) = self.best_part.worked_out.as_ref().filter(|(from, _)| *from == basis) {
            return *start;
        }
        let lines: Vec<Line> = lyrics.map(|(l, offset)| l.lines.iter().filter(|x| !x.instrumental).map(|x| Line { start_ms: x.start as i64 + offset, text: &x.text }).collect()).unwrap_or_default();
        let start = best_part::pick(curve, &lines, basis.duration_ms);
        if let Some(s) = start {
            let from = match s.source {
                Source::Heatmap => "the replay curve",
                Source::Lyrics => "the chorus in the lyrics",
            };
            log::info!("best part: {id} at {} from {from}", super::fmt_time((s.ms / 1000) as u32));
        }
        self.best_part.worked_out = Some((basis, start));
        start
    }

    /// Where the playing song is, in ms; `None` while the player has no position of its
    /// own to give (a song that is starting still shows the last one's).
    fn song_position_ms(&self) -> Option<i64> {
        let status = &self.audio.status;
        let known = self.resume_at.is_some() || (!self.buffering && status.playing_gen.load(Ordering::Relaxed) == self.generation);
        known.then(|| status.position().as_millis() as i64)
    }
}

/// The button over the foot of the cover `art`, while the song that plays (`heard`) has
/// a best part ahead of it; a tap seeks there, the way the seek bar does.
pub(super) fn show(app: &mut App, ui: &mut Ui, art: Rect, heard: &Track) {
    // Not while Automix blends into the next song (what is ahead then is that song),
    // and not where the seek would be turned down: in a party only its host drives.
    let offer = if app.show_best_part && app.mix_hold().is_none() && !app.mixing() && !app.jam.locked() {
        let position = app.song_position_ms();
        app.best_part_start(heard).and_then(|start| app.best_part.offer(start.ms, position, app.generation))
    } else {
        None
    };
    let shown = theme::anim_bool(ui.ctx(), "np-best-part", offer.is_some(), 0.28);
    let stats = app.show_nerd_stats && app.stream_stats.is_some();
    if pill(ui, row(art, stats), shown, offer.is_some())
        && let Some(at) = offer
    {
        app.best_part.taken(app.generation);
        app.actions.push(Action::Seek(at as f32 / 1000.0));
    }
}

/// Where the button's touch target is: across the foot of the cover `art`, above the
/// stats for nerds when those are shown (`stats`).
fn row(art: Rect, stats: bool) -> Rect {
    let bottom = art.bottom() - FOOT - if stats { STATS_LIFT } else { 0.0 };
    Rect::from_min_max(pos2(art.left(), bottom - m3::TOUCH), pos2(art.right(), bottom))
}

/// Draw the button in the middle of `row`, `shown` of the way in. True when tapped,
/// which only a `live` one can be: one fading out has nowhere left to take the listener.
fn pill(ui: &mut Ui, row: Rect, shown: f32, live: bool) -> bool {
    if shown <= 0.01 {
        return false;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("np-best-part").max_rect(row).layout(egui::Layout::top_down(egui::Align::Center)));
    child.multiply_opacity(shown);
    // The label is short for the cover's sake; a screen reader is told what a tap does.
    let resp = named(m3::button(&mut child, "Best part", Some(icon::MUSIC), m3::ButtonStyle::Tonal), "Skip to the best part");
    live && resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, vec2};

    const SONG: &str = "dQw4w9WgXcQ";
    const OTHER: &str = "J7p4bzqLvCw";

    fn curve() -> Heatmap {
        Heatmap { segment_ms: 2_400, intensity: vec![0.4; 100] }
    }

    #[test]
    fn a_song_is_asked_about_once_and_not_again_while_its_answer_is_on_the_way() {
        let mut s = State::default();
        assert!(s.ask(SONG), "the first frame asks");
        for _ in 0..3 {
            assert!(!s.ask(SONG), "the frames after it wait");
        }
        assert_eq!(s.known(SONG), None);
    }

    #[test]
    fn a_file_or_an_addons_song_is_never_asked_about() {
        let mut s = State::default();
        for id in ["local:00a1b2c3d4e5f607", "tidal:12345", ""] {
            assert!(!s.ask(id), "{id}");
        }
        assert!(s.ask(SONG), "and it does not stand in the way of a video's");
    }

    #[test]
    fn an_answer_is_kept_for_the_session_also_when_it_says_there_is_no_curve() {
        let mut s = State::default();
        assert!(s.ask(SONG));
        s.learn(SONG.to_owned(), Some(curve()));
        assert!(s.ask(OTHER));
        s.learn(OTHER.to_owned(), None);
        // Back and forth between the two: neither is asked about again.
        for id in [SONG, OTHER, SONG, OTHER] {
            assert!(!s.ask(id), "{id}");
        }
        assert_eq!(s.known(OTHER), None);
        assert_eq!(s.known(SONG), Some(&curve()));
    }

    #[test]
    fn a_request_that_got_no_answer_is_made_again_when_the_song_comes_round() {
        let mut s = State::default();
        assert!(s.ask(SONG));
        // Nothing came back (offline, say). The next song is asked about...
        assert!(s.ask(OTHER));
        s.learn(OTHER.to_owned(), None);
        // ...and when the first plays again, so is it.
        assert!(s.ask(SONG));
        assert!(!s.ask(SONG));
    }

    #[test]
    fn the_button_is_offered_while_the_best_part_is_ahead_and_goes_once_it_is_reached() {
        let mut s = State::default();
        assert_eq!(s.offer(60_000, Some(0), 1), Some(60_000));
        assert_eq!(s.offer(60_000, Some(40_000), 1), Some(60_000));
        assert_eq!(s.offer(60_000, Some(60_500), 1), None, "listened into it");
        // Gone for the rest of the play, also after a seek back to the start.
        assert_eq!(s.offer(60_000, Some(5_000), 1), None);
    }

    #[test]
    fn a_skip_past_the_best_part_hides_the_button_until_a_seek_back_before_it() {
        let mut s = State::default();
        assert_eq!(s.offer(60_000, Some(150_000), 1), None, "nothing ahead to skip to");
        assert_eq!(s.offer(60_000, Some(20_000), 1), Some(60_000), "it was never heard, so it is offered again");
    }

    #[test]
    fn pressing_the_button_puts_it_away_and_a_new_play_of_the_song_offers_it_again() {
        let mut s = State::default();
        assert_eq!(s.offer(60_000, Some(10_000), 1), Some(60_000));
        s.taken(1);
        // The seek has not shown in the position yet: the button does not flash back.
        assert_eq!(s.offer(60_000, Some(10_100), 1), None);
        assert_eq!(s.offer(60_000, Some(60_000), 1), None);
        assert_eq!(s.offer(60_000, Some(0), 2), Some(60_000), "the next play starts afresh");
    }

    #[test]
    fn a_position_nobody_knows_neither_offers_the_button_nor_counts_as_heard() {
        let mut s = State::default();
        // A song is starting: the player still holds the last song's position.
        assert_eq!(s.offer(60_000, None, 1), None);
        assert_eq!(s.offer(60_000, Some(1_000), 1), Some(60_000), "and once it plays, the button is there");
    }

    /// The covers `np_phone` draws, from a short narrow phone's to a wide one's.
    const COVERS: [f32; 3] = [170.0, 296.0, 338.0];

    fn cover(side: f32) -> Rect {
        Rect::from_min_size(pos2(37.0, 100.0), vec2(side, side))
    }

    #[test]
    fn the_button_stands_across_the_foot_of_the_cover_a_finger_tall() {
        for side in COVERS {
            let art = cover(side);
            for stats in [false, true] {
                let r = row(art, stats);
                assert!(art.contains_rect(r), "{side} {stats}: {r:?} stays on the cover");
                assert_eq!(r.height(), m3::TOUCH);
                assert_eq!((r.left(), r.right()), (art.left(), art.right()));
                assert!(r.top() > art.center().y, "{side} {stats}: in the cover's lower half");
            }
        }
    }

    #[test]
    fn the_button_is_lifted_clear_of_the_stats_for_nerds() {
        let art = cover(296.0);
        // Its 40-point body sits in the middle of its 48-point target.
        let body_bottom = |stats: bool| row(art, stats).bottom() - 4.0;
        assert_eq!(body_bottom(false), art.bottom() - 12.0);
        // The stats are an 11-point line that ends 8 points above the cover's foot.
        let stats_top = art.bottom() - 8.0 - 14.0;
        assert!(body_bottom(true) <= stats_top - 6.0, "{} against {stats_top}", body_bottom(true));
    }

    /// The button drawn in a headless egui at the foot of a cover, and tapped.
    struct Drawn {
        ctx: egui::Context,
        row: Rect,
        shown: f32,
        live: bool,
        time: f64,
        taps: usize,
    }

    impl Drawn {
        fn new(shown: f32, live: bool) -> Self {
            let mut d = Self { ctx: egui::Context::default(), row: row(cover(296.0), false), shown, live, time: 0.0, taps: 0 };
            d.frame(vec![]);
            d.frame(vec![]);
            d
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(412.0, 892.0))), time: Some(self.time), events, ..Default::default() };
            let mut tapped = false;
            let out = self.ctx.run_ui(input, |ui| tapped = pill(ui, self.row, self.shown, self.live));
            out.drop_without_applying_deltas();
            self.taps += tapped as usize;
        }

        fn tap(&mut self, at: Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(at), button(true)]);
            self.frame(vec![button(false)]);
            self.frame(vec![]);
        }
    }

    #[test]
    fn a_tap_on_the_button_is_taken_and_one_beside_it_on_the_cover_is_not() {
        let mut d = Drawn::new(1.0, true);
        d.tap(d.row.center());
        assert_eq!(d.taps, 1);
        // The row runs the cover's width; the button is only its middle.
        d.tap(pos2(d.row.left() + 10.0, d.row.center().y));
        d.tap(pos2(d.row.right() - 10.0, d.row.center().y));
        d.tap(pos2(d.row.center().x, d.row.top() - 30.0));
        assert_eq!(d.taps, 1);
    }

    #[test]
    fn a_button_still_fading_in_takes_a_tap_and_one_fading_out_does_not() {
        let mut coming = Drawn::new(0.4, true);
        coming.tap(coming.row.center());
        assert_eq!(coming.taps, 1);
        let mut going = Drawn::new(0.4, false);
        going.tap(going.row.center());
        let mut gone = Drawn::new(0.0, false);
        gone.tap(gone.row.center());
        assert_eq!((going.taps, gone.taps), (0, 0));
    }
}
