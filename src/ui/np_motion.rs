//! How the phone's player opens, closes and follows a finger. It is one number, how
//! open the player is, moved by a finger while one holds the cover and by a spring when
//! none does. The spring starts at the speed the finger let go with, so the motion runs
//! on instead of stopping and setting off again.

use egui::{Pos2, Rect, Vec2};

/// How stiff the spring is (per second): the player is nearly there in a quarter of a second.
const STIFFNESS: f32 = 17.0;
/// The most a frame counts for: after a slow one the motion goes on, it doesn't jump.
const LONGEST_FRAME: f32 = 1.0 / 30.0;
/// The fastest a flick sets it off, in whole openings a second.
const FASTEST: f32 = 12.0;
/// Held by a finger it is never quite closed, so the cover stays there to be held.
const HELD_LEAST: f32 = 0.02;

/// How open the player still is when the mini player starts to show.
const MINI_FROM: f32 = 0.12;

/// Where the player is between closed (0) and open (1), and where it is going.
#[derive(Default)]
pub(super) struct Motion {
    open: f32,
    /// Openings a second.
    vel: f32,
    at: f64,
    /// While a finger holds the cover: where on the screen it would be with the player open.
    held: Option<f32>,
}

impl Motion {
    pub fn open(&self) -> f32 {
        self.open
    }

    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// Open all the way and at rest: nothing under the player can be seen.
    pub fn covers(&self) -> bool {
        self.open >= 1.0 && !self.held()
    }

    /// Move on to `now`. `touching`: a finger is down or has just let go. Returns whether
    /// it is still moving.
    pub fn step(&mut self, open: bool, now: f64, touching: bool) -> bool {
        let dt = ((now - self.at) as f32).clamp(0.0, LONGEST_FRAME);
        self.at = now;
        if !touching {
            self.held = None;
        }
        if self.held() {
            return false;
        }
        let target = if open { 1.0 } else { 0.0 };
        if self.open == target && self.vel == 0.0 {
            return false;
        }
        // A critically damped spring, solved exactly: the same path at any frame rate.
        let off = self.open - target;
        let push = self.vel + STIFFNESS * off;
        let decay = (-STIFFNESS * dt).exp();
        self.open = target + (off + push * dt) * decay;
        self.vel = (self.vel - STIFFNESS * push * dt) * decay;
        // Not past either end, and at rest once it can't be told from there.
        let past = if open { self.open > 1.0 } else { self.open < 0.0 };
        if past || ((self.open - target).abs() < 0.001 && self.vel.abs() < 0.05) {
            self.open = target;
            self.vel = 0.0;
        }
        self.open = self.open.clamp(0.0, 1.0);
        true
    }

    /// A finger took hold of the cover at `y`; `travel` is how far the cover goes, in points.
    pub fn grab(&mut self, y: f32, travel: f32) {
        self.held = Some(y - (1.0 - self.open) * travel);
        self.vel = 0.0;
    }

    /// The finger is at `y`: the cover stays under it.
    pub fn drag(&mut self, y: f32, travel: f32) {
        if let Some(from) = self.held {
            self.open = (1.0 - (y - from) / travel.max(1.0)).clamp(HELD_LEAST, 1.0);
        }
    }

    /// The finger let go, moving at `vy` points a second (down is positive).
    pub fn release(&mut self, vy: f32, travel: f32) {
        self.held = None;
        self.vel = (-vy / travel.max(1.0)).clamp(-FASTEST, FASTEST);
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the player's backdrop shows: it dissolves into the page all the way down.
pub(super) fn backdrop_alpha(open: f32) -> f32 {
    smooth(open)
}

/// How much of the player's controls shows: gone by half way, before the page is clear.
pub(super) fn controls_alpha(open: f32) -> f32 {
    smooth(open * 2.0 - 1.0)
}

/// How much of the mini player shows: nothing while the player is on its way, and in over
/// the last stretch, as the cover lands in it. The two are never seen one over the other.
pub(super) fn mini_alpha(open: f32) -> f32 {
    smooth(1.0 - open / MINI_FROM)
}

/// The cover on its way from `from` (the player's) to `to` (the mini player's): its
/// middle keeps to a straight line, so down the screen it moves with the finger.
pub(super) fn cover_at(from: Rect, to: Rect, open: f32) -> Rect {
    let t = 1.0 - open.clamp(0.0, 1.0);
    let center: Pos2 = from.center() + (to.center() - from.center()) * t;
    let size: Vec2 = from.size() + (to.size() - from.size()) * t;
    Rect::from_center_size(center, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    const FRAME: f64 = 1.0 / 60.0;

    fn opened() -> Motion {
        Motion { open: 1.0, ..Default::default() }
    }

    /// Step until it rests; every place it was at.
    fn run(m: &mut Motion, open: bool, from: f64) -> Vec<f32> {
        let mut path = Vec::new();
        for i in 1..240 {
            if !m.step(open, from + i as f64 * FRAME, false) {
                break;
            }
            path.push(m.open());
        }
        path
    }

    #[test]
    fn it_closes_and_opens_in_a_short_while_and_rests_exactly_there() {
        let mut m = opened();
        let down = run(&mut m, false, 0.0);
        assert_eq!(m.open(), 0.0);
        assert!(down.len() < 45, "{} frames", down.len());
        assert!(down.windows(2).all(|w| w[1] <= w[0]), "always on its way: {down:?}");
        let up = run(&mut m, true, 10.0);
        assert_eq!(m.open(), 1.0);
        assert!(up.windows(2).all(|w| w[1] >= w[0]));
        assert!(m.covers());
    }

    #[test]
    fn it_arrives_softly_instead_of_stopping_dead() {
        let down = run(&mut opened(), false, 0.0);
        let steps: Vec<f32> = down.windows(2).map(|w| w[0] - w[1]).collect();
        let fastest = steps.iter().copied().fold(0.0, f32::max);
        assert!(steps[steps.len() - 3] < fastest * 0.1, "{steps:?}");
    }

    #[test]
    fn the_cover_stays_under_the_finger() {
        let mut m = opened();
        m.grab(300.0, 500.0);
        assert!(!m.covers(), "the page is drawn from the moment it is held");
        m.drag(300.0, 500.0);
        assert_eq!(m.open(), 1.0, "taking hold moves nothing");
        m.drag(425.0, 500.0);
        assert!((m.open() - 0.75).abs() < 1e-5);
        assert!(!m.step(true, 1.0, true), "the spring leaves it to the finger");
        assert!((m.open() - 0.75).abs() < 1e-5);
        m.drag(100.0, 500.0);
        assert_eq!(m.open(), 1.0, "no further up than open");
        m.drag(2000.0, 500.0);
        assert!(m.open() > 0.0, "never gone from under the finger");
    }

    #[test]
    fn let_go_it_runs_on_at_the_fingers_speed() {
        let mut m = opened();
        m.step(true, 0.0, true);
        m.grab(300.0, 500.0);
        m.drag(450.0, 500.0);
        let before = m.open();
        m.release(1500.0, 500.0);
        m.step(false, FRAME, false);
        // 1500 points a second is 25 a frame: 0.05 of the way.
        let moved = before - m.open();
        assert!((0.04..0.08).contains(&moved), "{moved}");
    }

    #[test]
    fn a_hold_nothing_ended_does_not_stick() {
        let mut m = opened();
        m.grab(300.0, 500.0);
        m.drag(400.0, 500.0);
        m.step(true, 1.0, false);
        assert!(!m.held());
        run(&mut m, true, 1.0);
        assert!(m.covers());
    }

    #[test]
    fn the_cover_goes_from_one_place_to_the_other_and_level_with_the_finger() {
        let (from, to) = (Rect::from_min_size(pos2(32.0, 100.0), Vec2::splat(300.0)), Rect::from_min_size(pos2(20.0, 700.0), Vec2::splat(48.0)));
        assert_eq!(cover_at(from, to, 1.0), from);
        let there = cover_at(from, to, 0.0);
        assert!((there.min - to.min).length() < 0.01 && (there.size() - to.size()).length() < 0.01);
        let travel = to.center().y - from.center().y;
        let quarter = cover_at(from, to, 0.75);
        assert!((quarter.center().y - (from.center().y + travel * 0.25)).abs() < 0.01);
    }

    #[test]
    fn the_mini_player_waits_until_the_cover_is_all_but_down() {
        for open in [1.0, 0.98, 0.75, 0.5, 0.25, MINI_FROM] {
            assert_eq!(mini_alpha(open), 0.0, "at {open}");
        }
        assert!(mini_alpha(HELD_LEAST) > 0.9, "pulled all the way down it is there, finger or no finger");
        assert_eq!(mini_alpha(0.0), 1.0);
        assert_eq!(controls_alpha(MINI_FROM), 0.0, "never over the player's controls");
    }

    #[test]
    fn the_controls_are_gone_before_the_page_is_clear() {
        assert_eq!((backdrop_alpha(1.0), controls_alpha(1.0)), (1.0, 1.0));
        assert_eq!((backdrop_alpha(0.0), controls_alpha(0.0)), (0.0, 0.0));
        assert_eq!(controls_alpha(0.5), 0.0);
        assert!(backdrop_alpha(0.5) > 0.4);
    }
}
