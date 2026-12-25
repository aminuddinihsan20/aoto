//! Customize Home: the page that lists Home's sections, each with a switch to show or
//! hide it and buttons to move it up or down, opened from Settings › Appearance. What
//! the list means for Home is `crate::home_layout`.

use std::collections::HashSet;

use egui::{Sense, Ui, pos2, vec2};

use super::widgets::pill;
use super::{Action, App, HomeState, m3, pages};
use crate::home_layout::{self, Own, Section};
use crate::material::{self, Type};
use crate::model::Chip;
use crate::theme::{self, icon};

/// What this Home draws besides the feed's shelves: the Material phone's has the moods'
/// chips and the hero card, the desktop's neither.
pub(super) fn own(home: &HomeState) -> Own {
    Own { moods: m3::on() && !home.chips.is_empty(), hero: m3::on() }
}

const INTRO: &str = "Home shows its sections in this order. What YouTube Music adds later comes after them.";

/// What a row says under its name: what Aoto's own rows are, and that a section isn't
/// on Home today (a shelf the feed left out, kept in case it comes back).
fn note(key: &str, on_home: bool) -> &'static str {
    match key {
        _ if !on_home => "Not on Home right now",
        home_layout::MOODS => "The chips that filter Home",
        home_layout::HERO => "The large card",
        _ => "",
    }
}

/// Hiding the chips while one is chosen would leave Home on that mood with no way
/// out: it goes back to all of them.
fn leaves_mood(key: &str, visible: bool, chips: &[Chip]) -> bool {
    key == home_layout::MOODS && !visible && chips.iter().any(|c| c.selected)
}

/// What was pressed on the page.
enum Tap {
    Show(String, bool),
    /// Up when true.
    Move(String, bool),
    Reset,
}

/// One row: its switch, its name and its note, and the two buttons that move it.
/// `at` is where it stands in a list of `count`.
fn row(ui: &mut Ui, section: &Section, note: &str, at: usize, count: usize) -> Option<Tap> {
    let key = &section.key;
    let mut tap = None;
    let (up_name, down_name) = (format!("Move {} up", section.title), format!("Move {} down", section.title));
    // A row's parts are named by its section, so it keeps its switch (and where the
    // switch's handle is) when it changes places with another.
    let line = |ui: &mut Ui, rect: egui::Rect| ui.new_child(egui::UiBuilder::new().id_salt(("home-section", key)).max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let mut shown = section.visible;
    if m3::on() {
        let m = material::scheme();
        let w = ui.available_width();
        // The name's room: what the switch and the two buttons leave.
        let text_w = (w - pages::toggle_size().x - 10.0 - 2.0 * m3::TOUCH - 4.0).max(0.0);
        let ink = if section.visible { m.on_surface } else { m.on_surface_variant };
        let title = m3::galley_wrapped(ui, &section.title, Type::BodyLarge, ink, text_w, 3);
        let sub = (!note.is_empty()).then(|| m3::galley_wrapped(ui, note, Type::BodySmall, m.on_surface_variant, text_w, 2));
        let text_h = title.size().y + sub.as_ref().map_or(0.0, |g| g.size().y);
        let (rect, _) = ui.allocate_exact_size(vec2(w, (text_h + 16.0).max(56.0)), Sense::hover());
        if pages::toggle(&mut line(ui, rect), &mut shown, &section.title).changed() {
            tap = Some(Tap::Show(key.clone(), shown));
        }
        let left = rect.left() + pages::toggle_size().x + 10.0;
        let top = rect.center().y - text_h / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(left, top), title, ink);
        if let Some(sub) = sub {
            ui.painter().galley(pos2(left, top + title_h), sub, m.on_surface_variant);
        }
        let (down, up) = (pos2(rect.right() - m3::TOUCH / 2.0, rect.center().y), pos2(rect.right() - m3::TOUCH * 1.5, rect.center().y));
        let id = ui.scope_id().with(("home-section", key));
        if at > 0 && m3::IconButton::new(icon::CHEVRON_UP, &up_name).show_at(ui, up, id.with("up")).clicked() {
            tap = Some(Tap::Move(key.clone(), true));
        }
        if at + 1 < count && m3::IconButton::new(icon::CHEVRON_DOWN, &down_name).show_at(ui, down, id.with("down")).clicked() {
            tap = Some(Tap::Move(key.clone(), false));
        }
        return tap;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    // The buttons take their room at the right first; a long name is cut short before them.
    let mut ends = ui.new_child(egui::UiBuilder::new().id_salt(("home-section-ends", key)).max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if ends.add_enabled(at + 1 < count, egui::Button::new("↓").min_size(vec2(28.0, 24.0))).on_hover_text(down_name).clicked() {
        tap = Some(Tap::Move(key.clone(), false));
    }
    if ends.add_enabled(at > 0, egui::Button::new("↑").min_size(vec2(28.0, 24.0))).on_hover_text(up_name).clicked() {
        tap = Some(Tap::Move(key.clone(), true));
    }
    let mut line = line(ui, rect.with_max_x(ends.min_rect().left() - 12.0));
    if pages::toggle(&mut line, &mut shown, &section.title).changed() {
        tap = Some(Tap::Show(key.clone(), shown));
    }
    line.add_space(10.0);
    line.add(egui::Label::new(egui::RichText::new(&section.title).font(theme::semibold(13.5)).color(if section.visible { theme::text() } else { theme::text_dim() })).truncate());
    if !note.is_empty() {
        line.add(egui::Label::new(egui::RichText::new(note).font(theme::regular(12.0)).color(theme::text_dim())).truncate());
    }
    tap
}

/// The page under its name: what the order means, the rows, and Reset.
fn contents(ui: &mut Ui, rows: &[Section], on_home: &HashSet<&str>, changed: bool) -> Option<Tap> {
    let material = m3::on();
    // The Material phone names the page in its top bar.
    if !material {
        pages::page_title(ui, "Customize Home");
        ui.add_space(14.0);
    }
    let said = if rows.is_empty() { "Home hasn't loaded yet. Its sections are listed here once it has." } else { INTRO };
    if material {
        let m = material::scheme();
        let text = m3::galley_wrapped(ui, said, Type::BodyMedium, m.on_surface_variant, ui.available_width() - 16.0, 6);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), text.size().y + 12.0), Sense::hover());
        ui.painter().galley(pos2(rect.left() + 8.0, rect.top()), text, m.on_surface_variant);
    } else {
        ui.label(egui::RichText::new(said).font(theme::regular(13.0)).color(theme::text_dim()));
        ui.add_space(12.0);
    }
    if rows.is_empty() {
        return None;
    }
    let mut tap = None;
    pages::settings_card(ui, |ui| {
        for (at, section) in rows.iter().enumerate() {
            if let Some(t) = row(ui, section, note(&section.key, on_home.contains(section.key.as_str())), at, rows.len()) {
                tap = Some(t);
            }
        }
    });
    if !material {
        ui.add_space(12.0);
    }
    ui.add_enabled_ui(changed, |ui| {
        if pill(ui, "Reset to default", None, false).clicked() {
            tap = Some(Tap::Reset);
        }
    });
    tap
}

pub(super) fn page(app: &mut App, ui: &mut Ui) {
    let natural = app.home.as_ref().map(|h| home_layout::sections(own(h), &h.shelves)).unwrap_or_default();
    // Every shelf seen since the app started, also under another mood: only one that
    // none of those feeds has is taken for gone.
    let known: HashSet<String> = natural.iter().map(|s| s.key.clone()).chain(app.home_feeds.shelves().map(|s| home_layout::shelf_key(&s.title))).collect();
    let rows = app.home_layout.rows(&natural, &known);
    let on_home: HashSet<&str> = natural.iter().map(|s| s.key.as_str()).collect();
    // One column, as on a phone, also where there is room for more.
    let w = ui.available_width().min(520.0);
    let changed = !app.home_layout.is_default();
    let tap = ui.scope(|ui| {
        ui.set_max_width(w);
        contents(ui, &rows, &on_home, changed)
    });
    match tap.inner {
        Some(Tap::Show(key, visible)) => {
            app.home_layout.set_visible(&natural, &known, &key, visible);
            if app.home.as_ref().is_some_and(|h| leaves_mood(&key, visible, &h.chips)) {
                app.actions.push(Action::HomeChip(None));
            }
        }
        Some(Tap::Move(key, up)) => app.home_layout.shift(&natural, &known, &key, up),
        Some(Tap::Reset) => app.home_layout.reset(),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(title: &str, selected: bool) -> Chip {
        Chip { title: title.to_owned(), params: Some(format!("p-{title}")), selected }
    }

    #[test]
    fn a_row_says_what_it_is_or_that_home_lacks_it_today() {
        assert_eq!(note(home_layout::MOODS, true), "The chips that filter Home");
        assert_eq!(note(home_layout::HERO, true), "The large card");
        assert_eq!(note(&home_layout::shelf_key("Quick picks"), true), "", "a shelf's name says it all");
        assert_eq!(note(&home_layout::shelf_key("Charts"), false), "Not on Home right now");
        assert_eq!(note(home_layout::MOODS, false), "Not on Home right now", "a feed that sent no chips");
    }

    #[test]
    fn hiding_the_chips_while_a_mood_is_chosen_goes_back_to_all_of_them() {
        let (plain, relax) = ([chip("Relax", false), chip("Sad", false)], [chip("Relax", true), chip("Sad", false)]);
        assert!(leaves_mood(home_layout::MOODS, false, &relax));
        assert!(!leaves_mood(home_layout::MOODS, false, &plain), "no mood is chosen: Home is on all of them already");
        assert!(!leaves_mood(home_layout::MOODS, true, &relax), "showing the chips changes no feed");
        assert!(!leaves_mood(&home_layout::shelf_key("Calm"), false, &relax), "hiding a shelf of the mood leaves the mood");
    }
}
