//! Song info: a sheet with what is known about a song, opened from the song's menu.
//!
//! First what the song itself says (its title, artists, album and length), then, for a
//! YouTube video, what YouTube says about it (`crate::song_info`): views, likes,
//! comments, the day it went up, and for a label's upload the day the recording came
//! out and its credits. A row is there only when its fact is known.
//!
//! YouTube is asked when the sheet is opened, for that one song, and its answer is kept
//! for the session. The Best part button asks the same question of the song that plays,
//! so its answer is kept here too and that song's sheet needs no request. A file from
//! the phone or an addon's song is not a video: nothing is asked about it.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::{App, m3, sheet, widgets};
use crate::backend::Req;
use crate::material::{self, Type};
use crate::model::Track;
use crate::song_info::{Count, Facts};
use crate::theme::{self, icon};

/// The room at a row's sides, between a fact's name and the fact, and above and below it.
const SIDE: f32 = 8.0;
const GAP: f32 = 16.0;
const ROW_PAD: f32 = 8.0;
/// The least a row is tall.
const ROW_MIN: f32 = 40.0;
/// How many lines a fact may take before it is cut: a title is rarely longer.
const FACT_LINES: usize = 6;
/// And the names under one role.
const NAME_LINES: usize = 12;
/// While more of the list is below: how tall the mark at its foot is, and how much of
/// the list fades out above the mark.
const MORE_MARK: f32 = 16.0;
const MORE_FADE: f32 = 24.0;

/// What is still to come from YouTube for the song on the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rest {
    /// Nothing: it has answered, or the song is not one it is asked about.
    Nothing,
    Coming,
    /// It did not answer, or had nothing on the video.
    Failed,
}

/// The sheet, and what YouTube has said this session.
#[derive(Default)]
pub struct State {
    /// The song the sheet is about (kept while it slides away).
    song: Option<Track>,
    open: bool,
    /// What YouTube said about a video, by its id.
    known: HashMap<String, Facts>,
    /// The video asked about for the open sheet, until its answer is in.
    asking: Option<String>,
    /// The video whose request brought nothing, until its sheet is opened again.
    failed: Option<String>,
}

impl State {
    /// Open the sheet for `track`. Whether YouTube is to be asked about it now: only
    /// about a video, and only while no answer is kept. Opening a sheet again asks
    /// again when the last request brought nothing.
    pub(super) fn show(&mut self, track: Track) -> bool {
        let ask = crate::best_part::is_youtube_id(&track.id) && !self.known.contains_key(&track.id);
        self.asking = ask.then(|| track.id.clone());
        self.failed = None;
        self.song = Some(track);
        self.open = true;
        ask
    }

    /// YouTube's answer to the sheet's own request for `video_id`: its facts, or `None`
    /// when the request failed or the answer held nothing on the video.
    pub(super) fn answered(&mut self, video_id: String, facts: Option<Facts>) {
        if self.asking.as_deref() == Some(video_id.as_str()) {
            self.asking = None;
            if facts.is_none() {
                self.failed = Some(video_id.clone());
            }
        }
        if let Some(facts) = facts {
            self.known.insert(video_id, facts);
        }
    }

    /// What an answer asked for by something else (the Best part button) said of
    /// `video_id`: kept, so the song's sheet needs no request of its own.
    pub(super) fn learn(&mut self, video_id: String, facts: Facts) {
        self.known.insert(video_id, facts);
    }

    /// What is still to come for the song on the sheet.
    fn rest(&self) -> Rest {
        match self.song.as_ref().map(|t| t.id.as_str()) {
            Some(id) if self.known.contains_key(id) => Rest::Nothing,
            Some(id) if self.asking.as_deref() == Some(id) => Rest::Coming,
            Some(id) if self.failed.as_deref() == Some(id) => Rest::Failed,
            _ => Rest::Nothing,
        }
    }
}

/// What the sheet lists.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Listing {
    /// What a fact is called, and the fact: "Views", "148M".
    pub facts: Vec<(&'static str, String)>,
    /// A role, and who had it.
    pub credits: Vec<(String, String)>,
}

/// What there is to list of `track`: what the song itself says, then what YouTube
/// `said` of it. Counts and dates are worded as the rest of the app words them; a count
/// YouTube only gave rounded stays in its words.
pub(super) fn listing(track: &Track, said: Option<&Facts>) -> Listing {
    let mut facts = Vec::new();
    let mut add = |name: &'static str, fact: Option<String>| facts.extend(fact.filter(|f| !f.trim().is_empty()).map(|f| (name, f)));
    add("Title", Some(track.title.clone()));
    add(if track.artists.len() > 1 { "Artists" } else { "Artist" }, Some(track.artist_line()));
    let own_album = track.album.as_ref().map(|a| a.name.clone()).filter(|name| !name.trim().is_empty());
    add("Album", own_album.or_else(|| said.and_then(|s| s.album.clone())));
    add("Duration", track.duration.filter(|secs| *secs > 0).map(super::fmt_time));
    if let Some(s) = said {
        add("Released", s.released.map(super::stats::date_text));
        add("Uploaded", s.uploaded.map(super::stats::date_text));
        add("Views", s.views.as_ref().map(|views| match views {
            Count::Exact(n) => crate::backend::compact(*n),
            Count::Text(words) => words.clone(),
        }));
        add("Likes", s.likes.clone());
        add("Comments", s.comments.clone());
    }
    let credits = said.map(|s| s.credits.iter().map(|c| (c.role.clone(), c.names.join(", "))).collect()).unwrap_or_default();
    Listing { facts, credits }
}

impl App {
    /// Open Song info for `track`, asking YouTube about it when it is a video with no
    /// answer kept.
    pub(super) fn show_song_info(&mut self, track: Track) {
        let video_id = track.id.clone();
        if self.song_info.show(track) {
            self.backend.request(Req::SongInfo { video_id });
        }
    }
}

/// Dev hook: YTM_SONG_INFO opens the sheet for the song that plays, for screenshots.
pub(super) fn dev_hooks(app: &mut App) {
    if super::dev_var("YTM_SONG_INFO").is_some()
        && let Some(track) = app.shown().cloned()
    {
        app.show_song_info(track);
    }
}

pub(super) fn sheet(app: &mut App, ctx: &egui::Context) {
    let state = &mut app.song_info;
    let Some(track) = &state.song else { return };
    let (list, rest) = (listing(track, state.known.get(&track.id)), state.rest());
    // Each song's list starts at its top, wherever the last one was left.
    let scroll = egui::Id::unique(("song-info", &track.id));
    // A long list of credits is taller than a short screen: it scrolls inside the sheet.
    let room = (ctx.content_rect().height() * 0.72 - 60.0).max(240.0);
    let mut open = state.open;
    let shown = sheet::show(ctx, "song-info", &mut open, |ui| {
        body(ui, &list, rest, scroll, room);
    });
    state.open = open;
    if shown.is_none() && !open {
        state.song = None;
    }
}

/// What the sheet holds: its heading over the list, which scrolls once it is taller
/// than `room`. While more of it is below, its foot fades out over a mark that says
/// so. Returns how much is below.
fn body(ui: &mut Ui, list: &Listing, rest: Rest, scroll: egui::Id, room: f32) -> f32 {
    m3::sheet_header(ui, "Song info", "What is known about this song");
    let out = egui::ScrollArea::vertical().id_salt(scroll).max_height(room).show(ui, |ui| contents(ui, list, rest));
    let below = out.content_size.y - out.inner_rect.height() - out.state.clamped_offset().y;
    if below > 1.0 {
        // The mark stands on the sheet's own colour, so never across a line of the list.
        let mark = out.inner_rect.with_min_y(out.inner_rect.bottom() - MORE_MARK);
        let fade = mark.translate(vec2(0.0, -MORE_FADE)).with_max_y(mark.top());
        super::shell::vgradient(ui.painter(), fade, egui::Color32::TRANSPARENT, theme::surface_fill());
        ui.painter().rect_filled(mark, 0.0, theme::surface_fill());
        widgets::icon_at(ui, mark.center(), icon::CHEVRON_DOWN, MORE_MARK, material::scheme().on_surface_variant);
    }
    below
}

/// The facts down the sheet, then the credits, then a line about what is missing.
fn contents(ui: &mut Ui, list: &Listing, rest: Rest) {
    let m = material::scheme();
    let w = ui.available_width();
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    // The facts stand in one column: as far from the left as the longest name needs.
    let names: Vec<_> = list.facts.iter().map(|(name, _)| m3::galley(ui, name, Type::BodyLarge, m.on_surface_variant, w / 2.0)).collect();
    let name_w = names.iter().map(|g| g.size().x).fold(0.0, f32::max);
    for (name, (_, fact)) in names.into_iter().zip(&list.facts) {
        fact_row(ui, name, name_w, fact);
    }
    if !list.credits.is_empty() {
        let (head, _) = ui.allocate_exact_size(vec2(w, ROW_MIN), Sense::hover());
        let title = m3::galley(ui, "Credits", Type::TitleMedium, m.on_surface, w - 2.0 * SIDE);
        ui.painter().galley(pos2(head.left() + SIDE, head.bottom() - ROW_PAD / 2.0 - title.size().y), title, m.on_surface);
        for (role, names) in &list.credits {
            credit_row(ui, role, names);
        }
    }
    let note = match rest {
        Rest::Nothing => return,
        Rest::Coming => "Asking YouTube for the rest\u{2026}",
        Rest::Failed => "The rest could not be loaded.",
    };
    let note = m3::galley_wrapped(ui, note, Type::BodyMedium, m.on_surface_variant, w - 2.0 * SIDE, 2);
    let (row, _) = ui.allocate_exact_size(vec2(w, note.size().y + 2.0 * ROW_PAD), Sense::hover());
    ui.painter().galley(pos2(row.left() + SIDE, row.top() + ROW_PAD), note, m.on_surface_variant);
}

/// `wrapped` with every line set against the right: painted at a point, its lines end
/// at that point's x.
fn against_the_right(ui: &Ui, wrapped: &egui::Galley) -> Arc<egui::Galley> {
    let mut job = (*wrapped.job).clone();
    job.halign = egui::Align::RIGHT;
    ui.fonts_mut(|f| f.layout_job(job))
}

/// One fact on a row of its own: its `name` at the left, the fact against the right,
/// wrapped in the room beside the names (`name_w` wide). Returns where the two stand.
fn fact_row(ui: &mut Ui, name: Arc<egui::Galley>, name_w: f32, fact: &str) -> (Rect, Rect) {
    let m = material::scheme();
    let w = ui.available_width();
    let wrapped = m3::galley_wrapped(ui, fact, Type::BodyLarge, m.on_surface, w - 2.0 * SIDE - name_w - GAP, FACT_LINES);
    let fact = against_the_right(ui, &wrapped);
    let (row, _) = ui.allocate_exact_size(vec2(w, (fact.size().y + 2.0 * ROW_PAD).max(ROW_MIN)), Sense::hover());
    // The name stands on the fact's first line.
    let top = row.center().y - fact.size().y / 2.0;
    let name_at = Rect::from_min_size(pos2(row.left() + SIDE, top), name.size());
    let fact_at = Rect::from_min_max(pos2(row.right() - SIDE - fact.size().x, top), pos2(row.right() - SIDE, top + fact.size().y));
    ui.painter().galley(name_at.min, name, m.on_surface_variant);
    ui.painter().galley(fact_at.right_top(), fact, m.on_surface);
    (name_at, fact_at)
}

/// One role with the names under it, the names wrapped across the sheet (and set
/// against the right when they read right to left). Returns where the two stand.
fn credit_row(ui: &mut Ui, role: &str, names: &str) -> (Rect, Rect) {
    let m = material::scheme();
    let w = ui.available_width();
    let role_text = m3::galley(ui, role, Type::BodyMedium, m.on_surface_variant, w - 2.0 * SIDE);
    let wrapped = m3::galley_wrapped(ui, names, Type::BodyLarge, m.on_surface, w - 2.0 * SIDE, NAME_LINES);
    let (row, _) = ui.allocate_exact_size(vec2(w, role_text.size().y + wrapped.size().y + ROW_PAD), Sense::hover());
    let role_at = Rect::from_min_size(pos2(row.left() + SIDE, row.top()), role_text.size());
    let names_at = Rect::from_min_size(pos2(row.left() + SIDE, role_at.bottom()), wrapped.size());
    ui.painter().galley(role_at.min, role_text, m.on_surface_variant);
    if crate::bidi::rtl_base(names) {
        let names_at = names_at.translate(vec2(row.right() - SIDE - names_at.right(), 0.0));
        ui.painter().galley(names_at.right_top(), against_the_right(ui, &wrapped), m.on_surface);
        return (role_at, names_at);
    }
    ui.painter().galley(names_at.min, wrapped, m.on_surface);
    (role_at, names_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Link;
    use crate::song_info::Credit;
    use crate::stats::Date;

    fn song(id: &str) -> Track {
        Track {
            id: id.to_owned(),
            title: "Paper Lanterns".to_owned(),
            artists: vec![Link { name: "The Low Tide".to_owned(), id: None }],
            album: Some(Link { name: "Harbour".to_owned(), id: None }),
            duration: Some(213),
            thumbs: Vec::new(),
            track_nr: None,
            plays: Some(5),
            music_video: false,
        }
    }

    fn said() -> Facts {
        Facts {
            views: Some(Count::Exact(148_205_464)),
            likes: Some("1.3M".to_owned()),
            comments: Some("8.1K".to_owned()),
            uploaded: Some(Date { year: 2021, month: 7, day: 21 }),
            released: Some(Date { year: 1987, month: 11, day: 12 }),
            album: Some("Harbour (Deluxe)".to_owned()),
            credits: vec![Credit { role: "Producer".to_owned(), names: vec!["Mara Lune".to_owned(), "Okta Reyes".to_owned()] }, Credit { role: "Mixer".to_owned(), names: vec!["Pete Hollow".to_owned()] }],
        }
    }

    fn facts(l: &Listing) -> Vec<(&str, &str)> {
        l.facts.iter().map(|(name, fact)| (*name, fact.as_str())).collect()
    }

    #[test]
    fn a_song_lists_what_it_says_of_itself_when_youtube_has_said_nothing() {
        let l = listing(&song("local:7eb8a9f4d18c764a"), None);
        assert_eq!(facts(&l), [("Title", "Paper Lanterns"), ("Artist", "The Low Tide"), ("Album", "Harbour"), ("Duration", "3:33")]);
        assert!(l.credits.is_empty());
    }

    #[test]
    fn what_youtube_said_follows_in_one_order_worded_as_the_app_words_counts_and_dates() {
        let l = listing(&song("abcdefghijk"), Some(&said()));
        assert_eq!(facts(&l), [
            ("Title", "Paper Lanterns"),
            ("Artist", "The Low Tide"),
            ("Album", "Harbour"),
            ("Duration", "3:33"),
            ("Released", "12 November 1987"),
            ("Uploaded", "21 July 2021"),
            ("Views", "148M"),
            ("Likes", "1.3M"),
            ("Comments", "8.1K"),
        ]);
        assert_eq!(l.credits, [("Producer".to_owned(), "Mara Lune, Okta Reyes".to_owned()), ("Mixer".to_owned(), "Pete Hollow".to_owned())]);
    }

    #[test]
    fn a_fact_that_is_not_known_has_no_row() {
        let bare = Track { title: "Untitled".to_owned(), artists: Vec::new(), album: None, duration: None, ..song("abcdefghijk") };
        assert_eq!(facts(&listing(&bare, None)), [("Title", "Untitled")]);
        let only_views = Facts { views: Some(Count::Text("1.2M".to_owned())), ..Default::default() };
        assert_eq!(facts(&listing(&bare, Some(&only_views))), [("Title", "Untitled"), ("Views", "1.2M")], "rounded by YouTube: its words");
        // The play count a list once showed for the song is not a fact of this sheet's.
        assert!(!facts(&listing(&song("abcdefghijk"), None)).iter().any(|(name, _)| *name == "Views"));
    }

    #[test]
    fn several_artists_are_named_together_and_youtubes_album_fills_in_for_a_song_without_one() {
        let mut duo = song("abcdefghijk");
        duo.artists.push(Link { name: "Hana Koto".to_owned(), id: None });
        duo.album = None;
        let l = listing(&duo, Some(&said()));
        assert_eq!(facts(&l)[1..3], [("Artists", "The Low Tide, Hana Koto"), ("Album", "Harbour (Deluxe)")]);
    }

    #[test]
    fn only_a_video_is_asked_about_and_only_until_youtube_has_answered() {
        let mut s = State::default();
        assert!(!s.show(song("local:7eb8a9f4d18c764a")), "a file from the phone");
        assert_eq!(s.rest(), Rest::Nothing);
        assert!(!s.show(song("addon:tidal:12345")), "an addon's song");
        assert!(s.open);

        assert!(s.show(song("abcdefghijk")));
        assert_eq!(s.rest(), Rest::Coming);
        s.answered("abcdefghijk".to_owned(), Some(said()));
        assert_eq!(s.rest(), Rest::Nothing);
        assert!(!s.show(song("abcdefghijk")), "kept for the session");
        assert_eq!(s.known.get("abcdefghijk"), Some(&said()));
    }

    #[test]
    fn a_request_that_brought_nothing_is_said_so_and_made_again_when_the_sheet_is_opened_again() {
        let mut s = State::default();
        assert!(s.show(song("abcdefghijk")));
        s.answered("abcdefghijk".to_owned(), None);
        assert_eq!(s.rest(), Rest::Failed);
        assert!(s.show(song("abcdefghijk")), "nothing is kept of a failure");
        assert_eq!(s.rest(), Rest::Coming);
    }

    #[test]
    fn an_answer_the_best_part_button_got_spares_the_sheet_its_request() {
        let mut s = State::default();
        s.learn("abcdefghijk".to_owned(), said());
        assert!(!s.show(song("abcdefghijk")));
        assert_eq!(s.rest(), Rest::Nothing);
        // And one that comes in while the sheet waits for its own ends the wait.
        assert!(s.show(song("zyxwvutsrqp")));
        s.learn("zyxwvutsrqp".to_owned(), said());
        assert_eq!(s.rest(), Rest::Nothing);
        s.answered("zyxwvutsrqp".to_owned(), None);
        assert_eq!(s.rest(), Rest::Nothing, "its own request failing after that takes nothing back");
    }

    #[test]
    fn an_answer_for_a_song_whose_sheet_was_left_is_kept_without_touching_the_one_open() {
        let mut s = State::default();
        assert!(s.show(song("abcdefghijk")));
        assert!(s.show(song("zyxwvutsrqp")));
        s.answered("abcdefghijk".to_owned(), None);
        assert_eq!(s.rest(), Rest::Coming, "the open song's answer is still on its way");
        s.answered("abcdefghijk".to_owned(), Some(said()));
        assert_eq!(s.rest(), Rest::Coming);
        assert!(s.known.contains_key("abcdefghijk"));
    }

    /// Draw `add` in a headless egui as wide as the sheet's inside is on a 360-point
    /// phone; what it returns, and how tall what it drew is.
    fn drawn<R>(mut add: impl FnMut(&mut Ui) -> R) -> (R, f32) {
        let ctx = egui::Context::default();
        let mut out = None;
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, 4000.0))), ..Default::default() };
            let run = ctx.run_ui(input, |ui| {
                let made = add(ui);
                out = Some((made, ui.min_rect().height()));
            });
            run.drop_without_applying_deltas();
        }
        out.unwrap()
    }

    const WIDTH: f32 = 328.0;
    const LONG: &str = "A Very Long Song Title That Goes On and On Until It Needs Three Lines of the Sheet (Remastered 2021 Deluxe Edition)";

    fn fact_drawn(name: &'static str, fact: &'static str) -> (Rect, Rect) {
        drawn(|ui| {
            let m = material::scheme();
            let name = m3::galley(ui, name, Type::BodyLarge, m.on_surface_variant, WIDTH / 2.0);
            let name_w = name.size().x;
            fact_row(ui, name, name_w, fact)
        })
        .0
    }

    #[test]
    fn a_short_fact_stands_against_the_right_on_its_names_line() {
        let (name, fact) = fact_drawn("Views", "148M");
        assert_eq!((name.left(), fact.right()), (SIDE, WIDTH - SIDE));
        assert_eq!(name.top(), fact.top());
        assert!(name.right() + GAP <= fact.left());
    }

    #[test]
    fn a_long_fact_wraps_beside_its_name_and_never_under_it_or_off_the_sheet() {
        let (name, fact) = fact_drawn("Title", LONG);
        assert!(fact.height() > 2.0 * name.height(), "on several lines: {fact:?}");
        assert!(name.right() + GAP <= fact.left() + 0.5, "{name:?} and {fact:?}");
        assert!(fact.right() <= WIDTH - SIDE + 0.5);
        assert_eq!(name.top(), fact.top(), "the name is on the first line");
    }

    #[test]
    fn right_to_left_names_stay_inside_the_sheet() {
        // "A very long song from an old album, sung again", in Arabic.
        let (name, fact) = fact_drawn("Title", "\u{623}\u{63a}\u{646}\u{64a}\u{629} \u{637}\u{648}\u{64a}\u{644}\u{629} \u{62c}\u{62f}\u{627} \u{645}\u{646} \u{623}\u{644}\u{628}\u{648}\u{645} \u{642}\u{62f}\u{64a}\u{645} \u{62a}\u{63a}\u{646}\u{649} \u{645}\u{646} \u{62c}\u{62f}\u{64a}\u{62f}");
        assert!(name.right() + GAP <= fact.left() + 0.5 && fact.right() <= WIDTH - SIDE + 0.5, "{name:?} and {fact:?}");
        // "A long song, an old album", in Hebrew.
        let names = "\u{5e9}\u{5d9}\u{5e8} \u{5d0}\u{5e8}\u{5d5}\u{5da}, \u{5d0}\u{5dc}\u{5d1}\u{5d5}\u{5dd} \u{5d9}\u{5e9}\u{5df}";
        let ((role, names), _) = drawn(|ui| credit_row(ui, "Composer", names));
        assert_eq!(role.left(), SIDE);
        assert!(names.left() >= SIDE - 0.5 && (names.right() - (WIDTH - SIDE)).abs() < 0.5, "set against the right, as it reads: {names:?}");
        assert!(names.top() >= role.bottom());
    }

    #[test]
    fn a_role_stands_over_its_names_which_wrap_across_the_sheet() {
        let many = "Mara Lune, Okta Reyes, Hana Koto, Pete Hollow, Dee Marsh, Shirley Marsh, Mae Kenna, Suzanne Rhatt, Mark Guire";
        let ((role, names), tall) = drawn(|ui| credit_row(ui, "Recording Second Engineer", many));
        assert_eq!((role.left(), names.left()), (SIDE, SIDE));
        assert!(names.top() >= role.bottom() && names.right() <= WIDTH - SIDE + 0.5);
        assert!(names.height() > 2.0 * role.height(), "on several lines");
        assert!(tall >= names.bottom(), "the row holds them: {tall} and {names:?}");
    }

    #[test]
    fn a_long_list_of_credits_is_taller_than_a_short_phone_has_room_for() {
        let mut much = said();
        much.credits = (0..14).map(|i| Credit { role: format!("Role {i}"), names: vec!["Mara Lune".to_owned(), "Okta Reyes".to_owned()] }).collect();
        let list = listing(&song("abcdefghijk"), Some(&much));
        let (_, tall) = drawn(|ui| contents(ui, &list, Rest::Nothing));
        // What the sheet gives its list on a 640-point phone: the list scrolls in it.
        let room = (640.0_f32 * 0.72 - 60.0).max(240.0);
        assert!(tall > room, "{tall} points of list in {room}");
        // Every row is counted once: nine facts, the heading and fourteen credits.
        assert!(tall >= 9.0 * ROW_MIN + ROW_MIN + 14.0 * 40.0, "{tall}");
    }

    #[test]
    fn what_is_missing_is_said_in_one_line_under_the_list() {
        let list = listing(&song("abcdefghijk"), None);
        let height = |rest| drawn(|ui| contents(ui, &list, rest)).1;
        let (plain, coming, failed) = (height(Rest::Nothing), height(Rest::Coming), height(Rest::Failed));
        assert_eq!(plain, 4.0 * ROW_MIN, "four facts and nothing under them");
        assert!(coming > plain && coming < plain + ROW_MIN, "one line: {coming}");
        assert_eq!(coming, failed);
    }

    /// The sheet on a 360 x 640 phone in a headless egui, with more credits than fit it.
    struct Phone {
        ctx: egui::Context,
        list: Listing,
        open: bool,
        time: f64,
        /// How much of the list was below its foot when last drawn, and where the sheet was.
        below: f32,
        sheet: Option<Rect>,
    }

    impl Phone {
        fn new() -> Phone {
            let ctx = egui::Context::default();
            // A stand-in for the app's icon font: the mark at the list's foot is set in it.
            let mut fonts = egui::FontDefinitions::default();
            let plain = fonts.families[&egui::FontFamily::Proportional].clone();
            fonts.families.insert(egui::FontFamily::Name("icons".into()), plain);
            ctx.set_fonts(fonts);
            let mut much = said();
            much.credits = (0..14).map(|i| Credit { role: format!("Role {i}"), names: vec!["Mara Lune".to_owned()] }).collect();
            let mut p = Phone { ctx, list: listing(&song("abcdefghijk"), Some(&much)), open: true, time: 0.0, below: 0.0, sheet: None };
            // A touch screen, where a finger scrolls a list by dragging it: one has touched it before.
            let touch = |phase| egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos: pos2(180.0, 4.0), force: None };
            p.frame(vec![touch(egui::TouchPhase::Start), touch(egui::TouchPhase::End)]);
            // Slid all the way up before a finger comes down.
            for _ in 0..60 {
                p.frame(vec![]);
            }
            p
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360.0, 640.0))), time: Some(self.time), events, ..Default::default() };
            let (mut open, mut below, mut sheet) = (self.open, 0.0, None);
            let out = self.ctx.run_ui(input, |ui| {
                sheet = sheet::show(ui.ctx(), "song-info", &mut open, |ui| below = body(ui, &self.list, Rest::Nothing, egui::Id::unique("list"), 400.0));
            });
            out.drop_without_applying_deltas();
            (self.open, self.below, self.sheet) = (open, below, sheet);
        }

        /// A finger slides from `from` to `to`, then lifts.
        fn swipe(&mut self, from: egui::Pos2, to: egui::Pos2) {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
            for i in 1..=12 {
                self.frame(vec![egui::Event::PointerMoved(from + (to - from) * (i as f32 / 12.0))]);
            }
            self.frame(vec![button(to, false)]);
            // Let it settle: a flick glides on, a sheet let go slides back.
            for _ in 0..90 {
                self.frame(vec![]);
            }
        }
    }

    #[test]
    fn a_finger_on_the_list_scrolls_it_and_the_sheet_stays() {
        let mut p = Phone::new();
        let (before, top) = (p.below, p.sheet.expect("the sheet is up").top());
        assert!(before > 200.0, "more credits than the sheet has room for: {before} below");
        p.swipe(pos2(180.0, 520.0), pos2(180.0, 370.0));
        assert!(p.below < before - 100.0, "{before} below before, {} after", p.below);
        assert!(p.open, "scrolling the list is not pulling the sheet down");
        assert_eq!(p.sheet.map(|r| r.top()), Some(top));
    }

    #[test]
    fn a_pull_on_the_heading_still_sends_the_sheet_away() {
        let mut p = Phone::new();
        let top = p.sheet.expect("the sheet is up").top();
        p.swipe(pos2(180.0, top + 50.0), pos2(180.0, top + 350.0));
        assert!(!p.open);
    }
}
