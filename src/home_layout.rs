//! Customize Home: the order the listener gave Home's sections, and the ones they hid.
//!
//! A section is known by a key that outlives the feed changing under it: a shelf of
//! YouTube Music's by its title, the rows Aoto adds itself by a name of their own. The
//! listener's rows come first, in their order; whatever the feed offers that they never
//! placed follows as the feed has it, so a shelf that is new today still shows.

use std::collections::HashSet;

use crate::model::{Shelf, ShelfKind, Target};

/// The feed's moods, the row of filter chips.
pub const MOODS: &str = "moods";
/// The large card Home leads with.
pub const HERO: &str = "hero";

/// What a shelf's key starts with, so that no title is taken for a row of Aoto's own.
const SHELF: &str = "shelf:";

/// The key a shelf is known by: its title, whatever its case and spacing.
pub fn shelf_key(title: &str) -> String {
    format!("{SHELF}{}", title.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
}

/// One row of Customize Home.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Section {
    pub key: String,
    /// What the list calls it: a shelf's title as the feed last wrote it.
    pub title: String,
    #[serde(default = "yes")]
    pub visible: bool,
    /// The listener hid, showed or moved this row themselves: it is remembered also
    /// when the feed stops offering it.
    #[serde(default = "yes")]
    pub touched: bool,
}

fn yes() -> bool {
    true
}

/// What a Home draws besides the feed's shelves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    /// The moods' chips, when the feed sent some.
    pub moods: bool,
    pub hero: bool,
}

/// What Home draws, one under the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Moods,
    /// The hero card: the first card of this shelf, which the shelf then leaves out.
    Hero(usize),
    Shelf(usize),
}

/// Whether a shelf can give the hero card: one of cards that opens with an album or a
/// playlist.
fn gives_hero(shelf: &Shelf) -> bool {
    matches!(&shelf.kind, ShelfKind::Cards(cards) if matches!(cards.first().map(|c| &c.target), Some(Target::Album(_) | Target::Playlist(_))))
}

/// Home's sections as the feed has them, every one shown: Home without a layout.
/// Shelves that share a title are one section.
pub fn sections(own: Own, shelves: &[Shelf]) -> Vec<Section> {
    let row = |key: String, title: &str| Section { key, title: title.to_owned(), visible: true, touched: false };
    let mut rows = Vec::new();
    if own.moods {
        rows.push(row(MOODS.to_owned(), "Moods"));
    }
    if own.hero && shelves.iter().any(gives_hero) {
        rows.push(row(HERO.to_owned(), "Featured"));
    }
    for shelf in shelves {
        let key = shelf_key(&shelf.title);
        if !rows.iter().any(|r| r.key == key) {
            rows.push(row(key, &shelf.title));
        }
    }
    rows
}

/// Is every shelf of a feed that has some hidden? Then Home has nothing to show, and
/// says so; but not while `more` of the feed is to come, which may be shown.
pub fn all_hidden(parts: &[Part], shelves: &[Shelf], more: bool) -> bool {
    !more && !shelves.is_empty() && !parts.iter().any(|p| matches!(p, Part::Shelf(_)))
}

/// The shelves known by `key`, by their place in the feed.
fn shelves_of<'a>(keys: &'a [String], key: &'a str) -> impl Iterator<Item = usize> + 'a {
    keys.iter().enumerate().filter(move |(_, k)| *k == key).map(|(i, _)| i)
}

/// The listener's rows. None is Home as the feed has it, and what Reset returns to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    sections: Vec<Section>,
}

impl Layout {
    /// Read what `save` wrote. Anything else is no layout; a row that is no row, has no
    /// key or is said a second time is left out.
    pub fn load(saved: Option<&str>) -> Layout {
        let rows: Vec<serde_json::Value> = saved.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        let mut sections: Vec<Section> = Vec::new();
        for row in rows.into_iter().filter_map(|r| serde_json::from_value::<Section>(r).ok()) {
            if !row.key.is_empty() && !sections.iter().any(|s| s.key == row.key) {
                sections.push(row);
            }
        }
        Layout { sections }
    }

    pub fn save(&self) -> String {
        serde_json::to_string(&self.sections).unwrap_or_default()
    }

    pub fn is_default(&self) -> bool {
        self.sections.is_empty()
    }

    /// Is the section shown? One the listener never hid is.
    pub fn shows(&self, key: &str) -> bool {
        !self.sections.iter().any(|s| s.key == key && !s.visible)
    }

    fn has(&self, key: &str) -> bool {
        self.sections.iter().any(|s| s.key == key)
    }

    /// What Home draws of this feed, in order: the listener's rows first, then the
    /// sections they never placed as the feed has them, the hidden ones left out. The
    /// hero is the first card of the first shelf drawn that can give one.
    pub fn arrange(&self, own: Own, shelves: &[Shelf]) -> Vec<Part> {
        let natural = sections(own, shelves);
        let placed = self.sections.iter().filter(|s| s.visible && natural.iter().any(|n| n.key == s.key));
        let order: Vec<&str> = placed.chain(natural.iter().filter(|n| !self.has(&n.key))).map(|s| s.key.as_str()).collect();
        let keys: Vec<String> = shelves.iter().map(|s| shelf_key(&s.title)).collect();
        let hero = order.iter().flat_map(|key| shelves_of(&keys, key)).find(|&i| gives_hero(&shelves[i]));
        let mut parts = Vec::new();
        for key in &order {
            match *key {
                MOODS => parts.push(Part::Moods),
                HERO => parts.extend(hero.map(Part::Hero)),
                key => parts.extend(shelves_of(&keys, key).map(Part::Shelf)),
            }
        }
        parts
    }

    /// The rows Customize Home lists: the saved ones, also those today's feed lacks,
    /// then what the feed (`natural`, see [`sections`]) has that was never saved.
    ///
    /// A saved shelf the listener left alone is not listed once no feed seen (`known`,
    /// their keys) offers it any more: the list would grow with every shelf YouTube
    /// Music ever named. With no feed seen at all, nothing is known to be gone.
    pub fn rows(&self, natural: &[Section], known: &HashSet<String>) -> Vec<Section> {
        let kept = |s: &&Section| s.touched || !s.key.starts_with(SHELF) || known.is_empty() || known.contains(&s.key);
        let named = |s: &Section| Section { title: natural.iter().find(|n| n.key == s.key).map_or(&s.title, |n| &n.title).clone(), ..s.clone() };
        self.sections.iter().filter(kept).map(named).chain(natural.iter().filter(|n| !self.has(&n.key)).cloned()).collect()
    }

    /// Show or hide a row. The whole list is saved with it, so the other rows stay in
    /// the order the listener saw them in.
    pub fn set_visible(&mut self, natural: &[Section], known: &HashSet<String>, key: &str, visible: bool) {
        let mut rows = self.rows(natural, known);
        let Some(row) = rows.iter_mut().find(|s| s.key == key) else { return };
        row.visible = visible;
        row.touched = true;
        self.sections = rows;
    }

    /// Move a row one place up or down the list. The first has no further up to go,
    /// the last no further down.
    pub fn shift(&mut self, natural: &[Section], known: &HashSet<String>, key: &str, up: bool) {
        let mut rows = self.rows(natural, known);
        let Some(from) = rows.iter().position(|s| s.key == key) else { return };
        let Some(to) = (if up { from.checked_sub(1) } else { Some(from + 1).filter(|&to| to < rows.len()) }) else { return };
        rows.swap(from, to);
        rows[to].touched = true;
        self.sections = rows;
    }

    /// Back to the feed's own order, nothing hidden.
    pub fn reset(&mut self) {
        self.sections.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Card;

    fn card(target: Target) -> Card {
        Card { title: "x".into(), subtitle: String::new(), thumbs: vec![], target, round: false, links: vec![] }
    }

    fn albums(title: &str) -> Shelf {
        Shelf { title: title.to_owned(), strapline: None, strap_thumb: None, kind: ShelfKind::Cards(vec![card(Target::Album("a".into())), card(Target::Album("b".into()))]) }
    }

    /// A shelf that opens with an artist: its later album is not one to lead Home with.
    fn artists(title: &str) -> Shelf {
        Shelf { title: title.to_owned(), strapline: None, strap_thumb: None, kind: ShelfKind::Cards(vec![card(Target::Artist("a".into())), card(Target::Album("b".into()))]) }
    }

    fn songs(title: &str) -> Shelf {
        Shelf { title: title.to_owned(), strapline: None, strap_thumb: None, kind: ShelfKind::Songs { tracks: vec![], rows: 4 } }
    }

    /// A phone's Home: the chips and the hero card.
    const PHONE: Own = Own { moods: true, hero: true };
    /// A Home of shelves only.
    const PLAIN: Own = Own { moods: false, hero: false };

    /// A feed as an account gets it: 0 Quick picks, 1 Listen again, 2 Mixed for you, 3 Similar to Okta.
    fn feed() -> Vec<Shelf> {
        vec![songs("Quick picks"), albums("Listen again"), albums("Mixed for you"), artists("Similar to Okta")]
    }

    fn key(title: &str) -> String {
        shelf_key(title)
    }

    fn keys(rows: &[Section]) -> Vec<&str> {
        rows.iter().map(|s| s.key.as_str()).collect()
    }

    /// Every row a layout holds, as listed before any feed is seen.
    fn saved(layout: &Layout) -> Vec<Section> {
        layout.rows(&[], &HashSet::new())
    }

    /// The keys of a feed's sections: all that is known of today's feed.
    fn known(own: Own, shelves: &[Shelf]) -> HashSet<String> {
        sections(own, shelves).into_iter().map(|s| s.key).collect()
    }

    /// A layout after the listener's changes to `shelves`: each is a row's key with
    /// "hide", "show", "up" or "down".
    fn edited(own: Own, shelves: &[Shelf], changes: &[(&str, &str)]) -> Layout {
        let (natural, known) = (sections(own, shelves), known(own, shelves));
        let mut layout = Layout::default();
        for (key, what) in changes {
            match *what {
                "hide" => layout.set_visible(&natural, &known, key, false),
                "show" => layout.set_visible(&natural, &known, key, true),
                "up" => layout.shift(&natural, &known, key, true),
                _ => layout.shift(&natural, &known, key, false),
            }
        }
        layout
    }

    #[test]
    fn a_shelf_is_known_by_its_title_whatever_its_case_and_spacing() {
        assert_eq!(shelf_key("Quick picks"), "shelf:quick picks");
        assert_eq!(shelf_key("  QUICK   Picks "), shelf_key("Quick picks"));
        assert_ne!(shelf_key("Moods"), MOODS, "a shelf can't be taken for one of Aoto's own rows");
        assert_ne!(shelf_key("hero"), HERO);
    }

    #[test]
    fn home_has_the_chips_the_hero_and_the_feeds_shelves_by_name() {
        let rows = sections(PHONE, &feed());
        assert_eq!(keys(&rows), [MOODS, HERO, &key("Quick picks"), &key("Listen again"), &key("Mixed for you"), &key("Similar to Okta")]);
        assert_eq!(rows.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Moods", "Featured", "Quick picks", "Listen again", "Mixed for you", "Similar to Okta"]);
        assert!(rows.iter().all(|s| s.visible && !s.touched));
        // A Home that draws neither, and a feed that can give no hero, don't offer them.
        assert_eq!(keys(&sections(PLAIN, &feed())), [key("Quick picks"), key("Listen again"), key("Mixed for you"), key("Similar to Okta")]);
        assert_eq!(keys(&sections(PHONE, &[songs("Quick picks"), artists("Similar to Okta")])), [MOODS, &key("Quick picks"), &key("Similar to Okta")]);
    }

    #[test]
    fn without_a_layout_home_is_the_feed_as_it_comes() {
        assert_eq!(Layout::default().arrange(PHONE, &feed()), [Part::Moods, Part::Hero(1), Part::Shelf(0), Part::Shelf(1), Part::Shelf(2), Part::Shelf(3)]);
        assert_eq!(Layout::default().arrange(PLAIN, &feed()), [Part::Shelf(0), Part::Shelf(1), Part::Shelf(2), Part::Shelf(3)]);
        assert_eq!(Layout::default().arrange(PHONE, &[]), [Part::Moods], "a mood with nothing in it keeps the chips, the way to another");
    }

    #[test]
    fn the_hero_is_the_album_or_playlist_that_opens_the_first_shelf_of_cards() {
        let playlists = Shelf { kind: ShelfKind::Cards(vec![card(Target::Playlist("p".into()))]), ..albums("Mixes") };
        assert_eq!(Layout::default().arrange(Own { moods: false, hero: true }, &[songs("Quick picks"), playlists, albums("Albums")]), [Part::Hero(1), Part::Shelf(0), Part::Shelf(1), Part::Shelf(2)]);
    }

    #[test]
    fn a_shelf_that_opens_with_an_artist_does_not_give_the_hero() {
        // Its later album would be an arbitrary card to lead with: the next shelf gives it.
        assert_eq!(Layout::default().arrange(Own { moods: false, hero: true }, &[artists("Artists for you"), albums("Mixed for you")]), [Part::Hero(1), Part::Shelf(0), Part::Shelf(1)]);
    }

    #[test]
    fn a_feed_with_nothing_to_lead_with_has_no_hero() {
        let empty = Shelf { kind: ShelfKind::Cards(vec![]), ..albums("Empty") };
        assert_eq!(Layout::default().arrange(PHONE, &[songs("Quick picks"), artists("Artists for you"), empty]), [Part::Moods, Part::Shelf(0), Part::Shelf(1), Part::Shelf(2)]);
    }

    #[test]
    fn the_listeners_order_comes_first_and_what_they_never_placed_follows_as_the_feed_has_it() {
        // "Listen again" above "Quick picks", saved on the day the feed was those four.
        let layout = edited(PLAIN, &feed(), &[(&key("Listen again"), "up")]);
        assert_eq!(layout.arrange(PLAIN, &feed()), [Part::Shelf(1), Part::Shelf(0), Part::Shelf(2), Part::Shelf(3)]);
        // Another day: a shelf never seen opens the feed, and one of the saved is gone.
        let today = vec![albums("New releases"), songs("Quick picks"), albums("Listen again"), artists("Similar to Okta"), albums("Charts")];
        assert_eq!(layout.arrange(PLAIN, &today), [Part::Shelf(2), Part::Shelf(1), Part::Shelf(3), Part::Shelf(0), Part::Shelf(4)]);
    }

    #[test]
    fn two_sections_trade_places() {
        let layout = edited(PHONE, &feed(), &[(&key("Mixed for you"), "up")]);
        assert_eq!(layout.arrange(PHONE, &feed()), [Part::Moods, Part::Hero(2), Part::Shelf(0), Part::Shelf(2), Part::Shelf(1), Part::Shelf(3)]);
        let back = edited(PHONE, &feed(), &[(&key("Mixed for you"), "up"), (&key("Mixed for you"), "down")]);
        assert_eq!(back.arrange(PHONE, &feed()), Layout::default().arrange(PHONE, &feed()));
    }

    #[test]
    fn the_first_and_the_last_row_have_nowhere_further_to_go() {
        let top = edited(PLAIN, &feed(), &[(&key("Quick picks"), "up")]);
        let bottom = edited(PLAIN, &feed(), &[(&key("Similar to Okta"), "down")]);
        for layout in [top, bottom] {
            assert_eq!(layout.arrange(PLAIN, &feed()), [Part::Shelf(0), Part::Shelf(1), Part::Shelf(2), Part::Shelf(3)]);
        }
        let mut layout = Layout::default();
        layout.shift(&sections(PLAIN, &feed()), &known(PLAIN, &feed()), "shelf:no such row", true);
        assert!(layout.is_default(), "a row that isn't listed changes nothing");
    }

    #[test]
    fn a_hidden_section_is_not_drawn_and_does_not_come_back_as_a_new_one() {
        let layout = edited(PHONE, &feed(), &[(&key("Mixed for you"), "hide"), (MOODS, "hide")]);
        assert_eq!(layout.arrange(PHONE, &feed()), [Part::Hero(1), Part::Shelf(0), Part::Shelf(1), Part::Shelf(3)]);
        assert!(!layout.shows(MOODS) && !layout.shows(&key("Mixed for you")));
        assert!(layout.shows(&key("Quick picks")) && layout.shows("shelf:never seen"), "what was never hidden is shown");
        let again = edited(PHONE, &feed(), &[(&key("Mixed for you"), "hide"), (&key("Mixed for you"), "show")]);
        assert_eq!(again.arrange(PHONE, &feed()), Layout::default().arrange(PHONE, &feed()));
    }

    #[test]
    fn the_hero_is_never_taken_from_a_hidden_shelf() {
        let layout = edited(PHONE, &feed(), &[(&key("Listen again"), "hide")]);
        assert_eq!(layout.arrange(PHONE, &feed()), [Part::Moods, Part::Hero(2), Part::Shelf(0), Part::Shelf(2), Part::Shelf(3)], "the next shelf that can gives it");
        let none = edited(PHONE, &feed(), &[(&key("Listen again"), "hide"), (&key("Mixed for you"), "hide")]);
        assert_eq!(none.arrange(PHONE, &feed()), [Part::Moods, Part::Shelf(0), Part::Shelf(3)], "no shelf left to give one");
    }

    #[test]
    fn the_hero_follows_the_order_the_shelves_are_drawn_in() {
        let layout = edited(PHONE, &feed(), &[(&key("Mixed for you"), "up")]);
        assert_eq!(layout.arrange(PHONE, &feed())[1], Part::Hero(2), "Mixed for you is now the first shelf of albums");
    }

    #[test]
    fn a_hidden_hero_leaves_its_card_in_its_shelf() {
        let layout = edited(PHONE, &feed(), &[(HERO, "hide")]);
        assert_eq!(layout.arrange(PHONE, &feed()), [Part::Moods, Part::Shelf(0), Part::Shelf(1), Part::Shelf(2), Part::Shelf(3)]);
    }

    #[test]
    fn the_chips_and_the_hero_move_like_any_other_row() {
        let layout = edited(PHONE, &feed(), &[(MOODS, "down"), (MOODS, "down")]);
        assert_eq!(layout.arrange(PHONE, &feed()), [Part::Hero(1), Part::Shelf(0), Part::Moods, Part::Shelf(1), Part::Shelf(2), Part::Shelf(3)]);
    }

    #[test]
    fn a_home_of_shelves_only_ignores_the_rows_it_does_not_draw() {
        let layout = edited(PHONE, &feed(), &[(MOODS, "down"), (&key("Mixed for you"), "hide")]);
        assert_eq!(layout.arrange(PLAIN, &feed()), [Part::Shelf(0), Part::Shelf(1), Part::Shelf(3)]);
    }

    #[test]
    fn with_every_section_hidden_nothing_is_drawn_and_home_knows_to_say_so() {
        let all: Vec<(String, &str)> = sections(PHONE, &feed()).into_iter().map(|s| (s.key, "hide")).collect();
        let all: Vec<(&str, &str)> = all.iter().map(|(k, w)| (k.as_str(), *w)).collect();
        let nothing = edited(PHONE, &feed(), &all);
        assert!(nothing.arrange(PHONE, &feed()).is_empty());
        assert!(all_hidden(&nothing.arrange(PHONE, &feed()), &feed(), false));
        // The chips alone are no feed either.
        let chips_only = edited(PHONE, &feed(), &all[1..]);
        assert_eq!(chips_only.arrange(PHONE, &feed()), [Part::Moods]);
        assert!(all_hidden(&chips_only.arrange(PHONE, &feed()), &feed(), false));
        // One shelf shown is a Home; and a feed that came empty has nothing hidden.
        let one = edited(PHONE, &feed(), &all[..all.len() - 1]);
        assert!(!all_hidden(&one.arrange(PHONE, &feed()), &feed(), false));
        assert!(!all_hidden(&Layout::default().arrange(PHONE, &[]), &[], false));
    }

    #[test]
    fn home_does_not_call_itself_hidden_while_more_of_the_feed_is_to_come() {
        // The first shelves are all hidden, but the feed goes on: what follows may well
        // be shown, and saying "hidden" for the moment it takes would only flicker.
        let all: Vec<(String, &str)> = sections(PLAIN, &feed()).into_iter().map(|s| (s.key, "hide")).collect();
        let all: Vec<(&str, &str)> = all.iter().map(|(k, w)| (k.as_str(), *w)).collect();
        let nothing = edited(PLAIN, &feed(), &all);
        assert!(!all_hidden(&nothing.arrange(PLAIN, &feed()), &feed(), true));
        // It came, with a shelf never hidden: that one is drawn.
        let mut more = feed();
        more.push(albums("Charts"));
        assert_eq!(nothing.arrange(PLAIN, &more), [Part::Shelf(4)]);
        assert!(!all_hidden(&nothing.arrange(PLAIN, &more), &more, false));
        // Or the feed ended there: now it is said.
        assert!(all_hidden(&nothing.arrange(PLAIN, &feed()), &feed(), false));
    }

    #[test]
    fn shelves_that_share_a_title_are_one_row_and_stay_together() {
        let twice = vec![songs("Quick picks"), albums("For you"), artists("Similar to Okta"), albums("for you")];
        assert_eq!(keys(&sections(PLAIN, &twice)), [key("Quick picks"), key("For you"), key("Similar to Okta")]);
        assert_eq!(Layout::default().arrange(PLAIN, &twice), [Part::Shelf(0), Part::Shelf(1), Part::Shelf(3), Part::Shelf(2)]);
        let hidden = edited(PLAIN, &twice, &[(&key("For you"), "hide")]);
        assert_eq!(hidden.arrange(PLAIN, &twice), [Part::Shelf(0), Part::Shelf(2)]);
    }

    #[test]
    fn shelves_that_come_with_more_of_the_feed_go_last_and_the_placed_ones_keep_their_place() {
        // Saved with the first page only: "Quick picks" moved under "Listen again".
        let layout = edited(PLAIN, &feed(), &[(&key("Quick picks"), "down"), (&key("Similar to Okta"), "hide")]);
        let mut shelves = feed();
        let before = layout.arrange(PLAIN, &shelves);
        assert_eq!(before, [Part::Shelf(1), Part::Shelf(0), Part::Shelf(2)]);
        // The page was scrolled to its end: two more shelves, one of them hidden before.
        shelves.extend([albums("Charts"), artists("Similar to Okta"), albums("Long listens")]);
        let after = layout.arrange(PLAIN, &shelves);
        assert_eq!(after[..before.len()], before[..], "what was on the page does not move");
        assert_eq!(after[before.len()..], [Part::Shelf(4), Part::Shelf(6)]);
    }

    #[test]
    fn quick_picks_keeps_its_index_in_the_feed_wherever_it_is_drawn() {
        // The feed is grown under that index (more picks, more shelves), so it must not change.
        let layout = edited(PLAIN, &feed(), &[(&key("Quick picks"), "down"), (&key("Quick picks"), "down")]);
        let shelves = feed();
        let parts = layout.arrange(PLAIN, &shelves);
        assert_eq!(parts[2], Part::Shelf(0));
        assert!(matches!(parts[2], Part::Shelf(i) if shelves[i].title == "Quick picks"));
    }

    #[test]
    fn the_list_shows_the_saved_rows_then_what_the_feed_has_since() {
        let layout = edited(PLAIN, &feed(), &[(&key("Listen again"), "up"), (&key("Mixed for you"), "hide")]);
        let today = vec![albums("New releases"), songs("QUICK PICKS"), albums("Listen again"), albums("Charts")];
        let rows = layout.rows(&sections(PLAIN, &today), &known(PLAIN, &today));
        assert_eq!(keys(&rows), [key("Listen again"), key("Quick picks"), key("Mixed for you"), key("New releases"), key("Charts")], "without \"Similar to Okta\", left alone and gone from the feed");
        assert_eq!(rows[1].title, "QUICK PICKS", "named as the feed names it today");
        assert_eq!(rows[2].title, "Mixed for you", "one the feed lacks today keeps the name it was saved under");
        assert!(!rows[2].visible && rows[2].touched);
        assert!(rows[0].touched && !rows[1].touched && !rows[3].touched);
        // Before anything is saved the list is the feed.
        assert_eq!(Layout::default().rows(&sections(PLAIN, &today), &known(PLAIN, &today)), sections(PLAIN, &today));
    }

    #[test]
    fn a_row_the_listener_never_touched_is_forgotten_once_the_feed_drops_it() {
        // Saved on a day of four shelves: one moved, one hidden, two left alone.
        let layout = edited(PLAIN, &feed(), &[(&key("Listen again"), "up"), (&key("Mixed for you"), "hide")]);
        // Later the feed has none of them, and the listener changes a row.
        let today = vec![albums("Charts"), albums("New releases")];
        let (natural, known) = (sections(PLAIN, &today), known(PLAIN, &today));
        let mut later = layout.clone();
        later.set_visible(&natural, &known, &key("Charts"), false);
        assert_eq!(keys(&saved(&later)), [key("Listen again"), key("Mixed for you"), key("Charts"), key("New releases")], "the moved and the hidden one stay; the two left alone are gone");
        // With nothing known of today's feed (Home never loaded), nothing is forgotten.
        let mut offline = layout.clone();
        offline.set_visible(&[], &HashSet::new(), &key("Mixed for you"), true);
        assert_eq!(keys(&saved(&offline)), [key("Listen again"), key("Quick picks"), key("Mixed for you"), key("Similar to Okta")]);
    }

    #[test]
    fn the_chips_and_the_hero_are_aotos_own_and_never_taken_for_gone() {
        // Saved with the list (untouched), then looked at while a mood's feed is still
        // on its way: Home has neither for the moment, and other feeds are known.
        let layout = edited(PHONE, &feed(), &[(&key("Listen again"), "up")]);
        let rows = layout.rows(&[], &known(PLAIN, &feed()));
        assert_eq!(keys(&rows)[..2], [MOODS, HERO]);
    }

    #[test]
    fn a_shelf_of_another_mood_seen_this_session_is_not_forgotten() {
        let layout = edited(PLAIN, &feed(), &[(&key("Listen again"), "up")]);
        // On the "Relax" mood, whose shelves are others; the main feed is still known.
        let relax = vec![albums("Calm"), albums("Unwind")];
        let mut all = known(PLAIN, &relax);
        all.extend(known(PLAIN, &feed()));
        let mut later = layout.clone();
        later.set_visible(&sections(PLAIN, &relax), &all, &key("Calm"), false);
        assert_eq!(later.arrange(PLAIN, &feed()), layout.arrange(PLAIN, &feed()), "the main feed is as it was arranged");
    }

    #[test]
    fn reset_is_the_feeds_own_order_with_nothing_hidden() {
        let mut layout = edited(PHONE, &feed(), &[(&key("Listen again"), "up"), (MOODS, "hide"), (HERO, "hide")]);
        assert!(!layout.is_default());
        layout.reset();
        assert!(layout.is_default());
        assert_eq!(layout.arrange(PHONE, &feed()), Layout::default().arrange(PHONE, &feed()));
        assert_eq!(layout.rows(&sections(PHONE, &feed()), &known(PHONE, &feed())), sections(PHONE, &feed()));
    }

    #[test]
    fn a_saved_layout_comes_back_as_it_was() {
        let layout = edited(PHONE, &feed(), &[(&key("Listen again"), "up"), (MOODS, "hide")]);
        assert_eq!(Layout::load(Some(&layout.save())), layout);
        assert_eq!(Layout::load(Some(&Layout::default().save())), Layout::default());
        assert_eq!(Layout::load(None), Layout::default());
    }

    #[test]
    fn a_damaged_layout_is_read_as_far_as_it_makes_sense() {
        for junk in ["", "not json", "{}", "42", "[1, 2]", "[{\"title\": \"no key\"}]", "[{\"key\": \"\", \"title\": \"empty\"}]"] {
            assert!(Layout::load(Some(junk)).is_default(), "{junk:?}");
        }
        // A row said twice counts once (the first), a row that is no row is skipped, an
        // unknown field is ignored, and a row that doesn't say is shown.
        let text = r#"[
            {"key": "shelf:listen again", "title": "Listen again", "visible": false, "touched": true, "pinned": 3},
            "nonsense",
            {"key": "shelf:quick picks", "title": "Quick picks"},
            {"key": "shelf:listen again", "title": "Listen again", "visible": true}
        ]"#;
        let layout = Layout::load(Some(text));
        assert_eq!(keys(&saved(&layout)), [key("Listen again"), key("Quick picks")]);
        assert!(!layout.shows(&key("Listen again")) && layout.shows(&key("Quick picks")));
        assert_eq!(layout.arrange(PLAIN, &feed()), [Part::Shelf(0), Part::Shelf(2), Part::Shelf(3)]);
    }
}
