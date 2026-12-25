//! Where a song's best part starts: the stretch YouTube's listeners replay most, and
//! failing that the first time its chorus comes round in the synced lyrics. Worked out
//! from what other people do with the song and from its words, never from its audio.
//!
//! The curve's hottest moment is no use on its own: nearly every curve is hottest in its
//! first seconds and falls from there as people drift off. What marks the best part is a
//! bump above that falling trend, so each moment is measured against the curve around it,
//! as far back as forward: a curve that only falls has no best part, however steeply it
//! falls. Lyric lines are the only grid a start is snapped to.
//!
//! Everything here is plain arithmetic on what it is handed, so the thresholds are
//! pinned by tests. A song nothing can place has no best part: there is no guess.

use std::collections::HashMap;

use serde_json::Value;

/// Nothing in a song's opening seconds counts: everyone "replays" the start.
const SKIP_HEAD_MS: i64 = 5_000;
/// A best part needs some song left after it.
const SKIP_TAIL_MS: i64 = 30_000;
/// Interludes and skits have no best part to skip to.
const MIN_SONG_MS: i64 = 60_000;
/// Fewer markers than this is a video YouTube has too few views on to chart.
const MIN_MARKERS: usize = 10;
/// How far, as a share, the peak has to stand above the trend around it.
const MIN_RISE: f32 = 0.08;
/// And at least this much in absolute terms, since curves are 0..1.
const MIN_LIFT: f32 = 0.03;
/// The smoothing either side of a moment: one hot second shouldn't beat a hot chorus.
const SMOOTH_HALF_MS: f64 = 4_500.0;
/// The trend around a moment is the median of the curve this far either side.
const TREND_HALF_MS: f64 = 45_000.0;
/// A trend lower than this is taken as this, so a near-silent stretch can't make any
/// bump look huge.
const TREND_FLOOR: f32 = 0.05;
/// A line that starts this long before the target, or this long after it, is one to
/// start on.
const SNAP_BACK_MS: i64 = 4_000;
const SNAP_AHEAD_MS: i64 = 1_500;
/// A start leads the line's first word by this much, so the word is not clipped.
const LINE_LEAD_MS: i64 = 250;
/// With no line near it, a start is pulled this far back, so it does not open mid-word.
const NO_LINE_LEAD_MS: i64 = 1_000;
/// Just short of the best part already counts as there, so the button doesn't flash
/// back on a late reading of the position.
const AHEAD_SLACK_MS: i64 = 400;
/// How far into the best part a playhead still counts as having heard it.
const HEARD_WINDOW_MS: i64 = 20_000;

/// YouTube's "Most replayed" curve for a video: how much each `segment_ms` stretch of
/// it gets replayed, 0..1, start to end.
#[derive(Clone, Debug, PartialEq)]
pub struct Heatmap {
    pub segment_ms: i64,
    pub intensity: Vec<f32>,
}

impl Heatmap {
    pub fn duration_ms(&self) -> i64 {
        self.segment_ms * self.intensity.len() as i64
    }
}

/// What said where the best part starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The bump in YouTube's "Most replayed" curve.
    Heatmap,
    /// The first time the chorus comes round in the synced lyrics.
    Lyrics,
}

/// Where a song's best part starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub ms: i64,
    pub source: Source,
}

/// A sung line of time-synced lyrics: when it starts in the song, and its words.
/// Instrumental gaps are left out by whoever builds the list.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    pub start_ms: i64,
    pub text: &'a str,
}

/// Whether `id` is a YouTube video id rather than a file's or an addon's key: only a
/// video has a curve to ask for.
pub fn is_youtube_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// ------------------------------------------------------------------ the heat curve

/// The heat markers in a youtube.com `next` answer, or `None` when the video has none.
///
/// They sit in a `macroMarkersListEntity` under the answer's framework updates, which
/// have moved around more than once, so the entity is looked for anywhere in the answer
/// rather than down a fixed path. A chapters entity has the same shape and is passed over.
pub fn parse_heatmap(answer: &Value) -> Option<Heatmap> {
    let mut entities = Vec::new();
    find_all(answer, "macroMarkersListEntity", &mut entities);
    let list = entities.into_iter().map(|e| &e["markersList"]).find(|l| l["markerType"] == "MARKER_TYPE_HEATMAP")?;
    let mut markers: Vec<(i64, i64, f32)> = list["markers"]
        .as_array()?
        .iter()
        .filter_map(|m| Some((whole(&m["startMillis"])?, whole(&m["durationMillis"])?, number(&m["intensityScoreNormalized"])?.clamp(0.0, 1.0))))
        .collect();
    if markers.len() < MIN_MARKERS {
        return None;
    }
    markers.sort_by_key(|m| m.0);
    // The segments are equal (a hundredth of the video each). The median is taken rather
    // than the first in case the last one is cut short.
    let mut lengths: Vec<i64> = markers.iter().map(|m| m.1).collect();
    lengths.sort_unstable();
    let segment_ms = lengths[lengths.len() / 2];
    (segment_ms > 0).then(|| Heatmap { segment_ms, intensity: markers.into_iter().map(|m| m.2).collect() })
}

/// Every value under `key` anywhere in `v` (not looked into further itself).
pub(crate) fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            for (k, inner) in map {
                if k == key {
                    out.push(inner);
                } else {
                    find_all(inner, key, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|inner| find_all(inner, key, out)),
        _ => {}
    }
}

/// A whole number sent as one or as text: YouTube sends the times as strings.
fn whole(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

/// A number sent as one or as text: YouTube sends the heat as a number.
fn number(v: &Value) -> Option<f32> {
    let n = v.as_f64().or_else(|| v.as_str()?.parse().ok())?;
    n.is_finite().then_some(n as f32)
}

/// Where the most replayed stretch begins, in ms, for a song `duration_ms` long (the
/// curve's own length if 0). `None` when nothing stands out, or the song is too short
/// to have a best part.
pub fn peak_ms(heat: &Heatmap, duration_ms: i64) -> Option<i64> {
    let (seg, n) = (heat.segment_ms, heat.intensity.len());
    if seg <= 0 || n < MIN_MARKERS {
        return None;
    }
    let duration = if duration_ms > 0 { duration_ms } else { heat.duration_ms() };
    if duration < MIN_SONG_MS {
        return None;
    }
    let reach = |half_ms: f64, least: usize| ((half_ms / seg as f64).round() as usize).max(least);

    let half = reach(SMOOTH_HALF_MS, 1);
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let window = &heat.intensity[i.saturating_sub(half)..=(i + half).min(n - 1)];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect();
    let wide = reach(TREND_HALF_MS, 3);
    let trend: Vec<f32> = (0..n)
        .map(|i| {
            // The opening segment is left out: its heat is everyone pressing play. The
            // window reaches as far back as forward. Cut off on one side only, as it is
            // near either end of a song, its median is the level of the other side, and
            // on a curve that merely falls every early moment then looks like a rise.
            let reach = wide.min(i.saturating_sub(1)).min(n - 1 - i);
            let mut window = smooth[(i - reach).max(1)..=(i + reach).max(1)].to_vec();
            window.sort_by(f32::total_cmp);
            window[window.len() / 2]
        })
        .collect();
    let over = |heat: f32, i: usize| heat / trend[i].max(TREND_FLOOR) - 1.0;
    let rise = |i: usize| over(smooth[i], i);

    // The moments a best part may start at: past the opening, with some song left.
    let at = |i: usize| i as i64 * seg;
    let head = SKIP_HEAD_MS.max(2 * seg);
    let first = (0..n).find(|&i| at(i) >= head && at(i) <= duration - SKIP_TAIL_MS)?;
    let last = (first..n).take_while(|&i| at(i) <= duration - SKIP_TAIL_MS).last()?;
    // The first of them, where several rise as far.
    let peak = (first..=last).fold(first, |best, i| if rise(i) > rise(best) { i } else { best });
    if rise(peak) < MIN_RISE || smooth[peak] - trend[peak] < MIN_LIFT {
        return None;
    }

    // Back from the peak to where the heat starts climbing towards it: half the peak's
    // rise. That is where the chorus starts, not where it is hottest.
    let floor = rise(peak) * 0.5;
    let mut start = peak;
    while start > first && rise(start - 1) >= floor {
        start -= 1;
    }
    // The smoothed curve climbs gradually; the raw segments say where it jumps.
    let jump = (start..=peak).find(|&i| over(heat.intensity[i], i) >= floor).unwrap_or(start);
    Some(at(jump))
}

// ------------------------------------------------------------------ the words

/// The first time the chorus comes round, from time-synced `lines`: the earliest line
/// of the most repeated lyric, walked back over the lines of its block that come before
/// it. `None` when nothing repeats.
pub fn chorus_ms(lines: &[Line], duration_ms: i64) -> Option<i64> {
    if (1..MIN_SONG_MS).contains(&duration_ms) {
        return None;
    }
    let timed: Vec<&Line> = lines.iter().filter(|l| l.start_ms >= 0 && !l.text.trim().is_empty()).collect();
    if timed.len() < 4 {
        return None;
    }
    // A line is the same line whatever its case and punctuation.
    let keys: Vec<String> = timed.iter().map(|l| l.text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()).collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for key in keys.iter().filter(|k| k.chars().count() >= 4) {
        *counts.entry(key).or_default() += 1;
    }
    let count = |i: usize| counts.get(keys[i].as_str()).copied().unwrap_or(0);
    let most = counts.values().copied().max().filter(|most| *most >= 2)?;
    let limit = if duration_ms > 0 { duration_ms - SKIP_TAIL_MS } else { i64::MAX };
    let first = (0..timed.len()).find(|&i| count(i) == most && timed[i].start_ms >= SKIP_HEAD_MS && timed[i].start_ms <= limit)?;
    // Walk back over lines that repeat about as often: they are the same block, and a
    // chorus is heard from its first line, not its hook line.
    let mut start = first;
    while start > 0 && first - start < 4 {
        let before = count(start - 1);
        if before < 2 || before + 1 < most || timed[start - 1].start_ms < SKIP_HEAD_MS {
            break;
        }
        start -= 1;
    }
    Some(timed[start].start_ms)
}

/// Pull `target_ms` back to a natural start: a lyric line beginning near it (just
/// before, or a moment after), else a second before it.
pub fn snap(target_ms: i64, line_starts: &[i64]) -> i64 {
    let near = line_starts
        .iter()
        .copied()
        .filter(|at| (target_ms - SNAP_BACK_MS..=target_ms + SNAP_AHEAD_MS).contains(at))
        // A line after the target has to be that much nearer to win over one before it.
        .min_by_key(|at| (at - target_ms).abs() + if *at > target_ms { SNAP_AHEAD_MS } else { 0 });
    match near {
        Some(line) => (line - LINE_LEAD_MS).max(0),
        None => (target_ms - NO_LINE_LEAD_MS).max(0),
    }
}

/// The best part of a song `duration_ms` long: from its `heat` curve if that has a bump,
/// else the chorus in its synced `lines`, else `None`.
pub fn pick(heat: Option<&Heatmap>, lines: &[Line], duration_ms: i64) -> Option<Start> {
    let line_starts: Vec<i64> = lines.iter().map(|l| l.start_ms).filter(|at| *at >= 0).collect();
    let (target, source) = match heat.and_then(|h| peak_ms(h, duration_ms)) {
        Some(peak) => (peak, Source::Heatmap),
        None => (chorus_ms(lines, duration_ms)?, Source::Lyrics),
    };
    Some(Start { ms: snap(target, &line_starts), source })
}

// ------------------------------------------------------------------ the button

/// Whether a playhead at `position_ms` still has the best part at `start_ms` ahead of
/// it: only then is there anything to skip to.
pub fn ahead(start_ms: i64, position_ms: i64) -> bool {
    position_ms < start_ms - AHEAD_SLACK_MS
}

/// Whether a playhead at `position_ms` is inside the best part at `start_ms`, which
/// counts as having heard it. Further on does not: that is a skip past it, and a seek
/// back to before it should find the button again.
pub fn hearing(start_ms: i64, position_ms: i64) -> bool {
    (start_ms - AHEAD_SLACK_MS..=start_ms + HEARD_WINDOW_MS).contains(&position_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A four-minute song in YouTube's hundred equal segments.
    const SEGMENT: i64 = 2_400;

    /// How a real curve looks: hot at the very start, sagging as people drift off, with
    /// the chorus standing up out of the sag over `bump`.
    fn decaying(bump: Option<(usize, usize)>) -> Heatmap {
        let intensity = (0..100)
            .map(|i| {
                let base = if i == 0 { 1.0 } else { 0.6 - 0.003 * i as f32 };
                base + if bump.is_some_and(|(from, to)| (from..=to).contains(&i)) { 0.25 } else { 0.0 }
            })
            .collect();
        Heatmap { segment_ms: SEGMENT, intensity }
    }

    fn flat() -> Heatmap {
        Heatmap { segment_ms: SEGMENT, intensity: vec![0.4; 100] }
    }

    /// A `next` answer whose markers of `kind` have these heats, after a chapters entity:
    /// that one is the same shape and must be passed over.
    fn next_answer(heats: &[f32], kind: &str) -> Value {
        let markers: Vec<Value> = heats
            .iter()
            .enumerate()
            .map(|(i, heat)| json!({"startMillis": (i as i64 * SEGMENT).to_string(), "durationMillis": SEGMENT.to_string(), "intensityScoreNormalized": heat}))
            .collect();
        json!({"frameworkUpdates": {"entityBatchUpdate": {"mutations": [
            {"payload": {"macroMarkersListEntity": {"markersList": {"markerType": "MARKER_TYPE_CHAPTERS", "markers": []}}}},
            {"payload": {"macroMarkersListEntity": {"markersList": {"markerType": kind, "markers": markers}}}},
        ]}}})
    }

    #[test]
    fn the_heat_markers_are_read_out_of_the_next_answer() {
        let heat = parse_heatmap(&next_answer(&decaying(Some((40, 50))).intensity, "MARKER_TYPE_HEATMAP")).expect("a curve");
        assert_eq!(heat.segment_ms, SEGMENT);
        assert_eq!(heat.intensity.len(), 100);
        assert_eq!(heat.intensity[0], 1.0);
        assert_eq!(heat.duration_ms(), 240_000);
    }

    #[test]
    fn an_answer_without_heat_markers_has_no_curve() {
        assert_eq!(parse_heatmap(&next_answer(&decaying(None).intensity, "MARKER_TYPE_CHAPTERS")), None);
        assert_eq!(parse_heatmap(&json!({"contents": "nothing"})), None);
        assert_eq!(parse_heatmap(&json!(null)), None);
    }

    #[test]
    fn a_video_with_too_few_markers_has_no_curve() {
        assert_eq!(parse_heatmap(&next_answer(&[0.5; 6], "MARKER_TYPE_HEATMAP")), None);
    }

    #[test]
    fn markers_come_out_in_order_whatever_order_and_form_they_arrive_in() {
        // Times as numbers, the heat as text, the markers back to front, and one that is
        // not a marker at all: the curve is the same.
        let mut markers: Vec<Value> = (0..12).map(|i| json!({"startMillis": i * 1_000, "durationMillis": 1_000, "intensityScoreNormalized": format!("{}", i as f32 / 20.0)})).collect();
        markers.reverse();
        markers.push(json!({"startMillis": "soon"}));
        markers.push(json!("not a marker"));
        let heat = parse_heatmap(&json!({"macroMarkersListEntity": {"markersList": {"markerType": "MARKER_TYPE_HEATMAP", "markers": markers}}})).expect("a curve");
        assert_eq!(heat.segment_ms, 1_000);
        assert_eq!(heat.intensity.len(), 12);
        assert_eq!(heat.intensity[0], 0.0);
        assert_eq!(heat.intensity[11], 0.55);
    }

    #[test]
    fn a_heat_outside_its_scale_is_held_to_it_and_segments_of_no_length_are_no_curve() {
        let markers = |length: i64| -> Vec<Value> { (0..10).map(|i| json!({"startMillis": (i * 1_000).to_string(), "durationMillis": length.to_string(), "intensityScoreNormalized": 7.5 - i as f64})).collect() };
        let entity = |length: i64| json!({"macroMarkersListEntity": {"markersList": {"markerType": "MARKER_TYPE_HEATMAP", "markers": markers(length)}}});
        let heat = parse_heatmap(&entity(1_000)).expect("a curve");
        assert_eq!((heat.intensity[0], heat.intensity[9]), (1.0, 0.0));
        assert_eq!(parse_heatmap(&entity(0)), None);
    }

    #[test]
    fn the_chorus_bump_wins_over_the_hot_opening() {
        let start = peak_ms(&decaying(Some((40, 50))), 240_000).expect("a best part");
        // Where the bump starts climbing, not its middle and not the opening.
        assert!((38 * SEGMENT..=41 * SEGMENT).contains(&start), "started at {start}");
    }

    #[test]
    fn a_song_of_unknown_length_is_as_long_as_its_curve() {
        assert_eq!(peak_ms(&decaying(Some((40, 50))), 0), peak_ms(&decaying(Some((40, 50))), 240_000));
    }

    #[test]
    fn a_flat_curve_has_no_best_part() {
        assert_eq!(peak_ms(&flat(), 240_000), None);
    }

    #[test]
    fn a_curve_that_only_falls_has_no_best_part() {
        // Many real curves are this: people drift off, and nothing brings them back.
        assert_eq!(peak_ms(&decaying(None), 240_000), None);
        // Also when it holds its level for the first half minute before it slides: the
        // end of that level is not a bump.
        let intensity = (0..100usize).map(|i| if i == 0 { 1.0 } else { (0.65 - 0.02 * i.saturating_sub(13) as f32).max(0.1) }).collect();
        assert_eq!(peak_ms(&Heatmap { segment_ms: SEGMENT, intensity }, 240_000), None);
    }

    #[test]
    fn a_steep_opening_is_not_the_best_part() {
        // The opening's heat takes several segments to drain away; further on the chorus
        // stands a little out of a curve that is nearly level by then.
        let intensity = (0..100)
            .map(|i| {
                let opening = [1.0, 0.42, 0.36, 0.30, 0.28, 0.24, 0.21, 0.20].get(i).copied();
                opening.unwrap_or(0.19 - 0.001 * i as f32) + if (17..=22).contains(&i) { 0.07 } else { 0.0 }
            })
            .collect();
        let start = peak_ms(&Heatmap { segment_ms: SEGMENT, intensity }, 240_000).expect("a best part");
        assert!((15 * SEGMENT..=18 * SEGMENT).contains(&start), "started at {start}");
    }

    #[test]
    fn a_bump_soon_after_the_opening_is_still_found() {
        let start = peak_ms(&decaying(Some((12, 16))), 240_000).expect("a best part");
        assert!((10 * SEGMENT..=13 * SEGMENT).contains(&start), "started at {start}");
    }

    #[test]
    fn a_short_song_has_no_best_part() {
        assert_eq!(peak_ms(&decaying(Some((40, 50))), 50_000), None);
    }

    #[test]
    fn a_bump_in_the_last_half_minute_does_not_count() {
        // 97..99 is the final seven seconds of a four-minute song.
        assert_eq!(peak_ms(&decaying(Some((97, 99))), 240_000), None);
    }

    #[test]
    fn a_curve_that_makes_no_sense_has_no_best_part_and_breaks_nothing() {
        assert_eq!(peak_ms(&Heatmap { segment_ms: 0, intensity: vec![0.5; 100] }, 240_000), None);
        assert_eq!(peak_ms(&Heatmap { segment_ms: -5, intensity: vec![0.5; 100] }, 240_000), None);
        assert_eq!(peak_ms(&Heatmap { segment_ms: SEGMENT, intensity: Vec::new() }, 240_000), None);
        assert_eq!(peak_ms(&Heatmap { segment_ms: SEGMENT, intensity: vec![0.5; 9] }, 240_000), None);
        // Segments so long that none lies between the opening and the last half minute.
        assert_eq!(peak_ms(&Heatmap { segment_ms: 60_000, intensity: vec![0.5; 10] }, 100_000), None);
    }

    const LYRICS: [Line<'static>; 12] = [
        Line { start_ms: 10_000, text: "Woke up early in the morning" },
        Line { start_ms: 14_000, text: "Coffee on the window sill" },
        Line { start_ms: 18_000, text: "Every road is getting longer" },
        Line { start_ms: 22_000, text: "" },
        Line { start_ms: 30_000, text: "Hold on to me" },
        Line { start_ms: 34_000, text: "Never let go" },
        Line { start_ms: 50_000, text: "Streetlights humming out of tune" },
        Line { start_ms: 54_000, text: "Somebody singing on the bus" },
        Line { start_ms: 70_000, text: "Hold on to me" },
        Line { start_ms: 74_000, text: "Never let go" },
        Line { start_ms: 110_000, text: "Hold on, to me!" },
        Line { start_ms: 114_000, text: "Never let go" },
    ];

    #[test]
    fn the_chorus_is_where_the_most_repeated_lines_first_come() {
        assert_eq!(chorus_ms(&LYRICS, 180_000), Some(30_000));
        // A song of unknown length is taken as long enough.
        assert_eq!(chorus_ms(&LYRICS, 0), Some(30_000));
    }

    #[test]
    fn words_that_never_repeat_have_no_chorus() {
        let verses: Vec<Line> = LYRICS.iter().copied().filter(|l| !l.text.contains("Hold") && !l.text.contains("Never")).collect();
        assert_eq!(chorus_ms(&verses, 180_000), None);
        assert_eq!(chorus_ms(&[], 180_000), None);
    }

    #[test]
    fn a_short_song_or_a_chorus_in_its_last_half_minute_is_no_chorus() {
        assert_eq!(chorus_ms(&LYRICS, 59_000), None);
        // Three minutes of song, and the only repeat is in its last half minute.
        let late = [
            Line { start_ms: 10_000, text: "One line of the verse" },
            Line { start_ms: 20_000, text: "Another line of it" },
            Line { start_ms: 160_000, text: "Sing it again" },
            Line { start_ms: 170_000, text: "Sing it again" },
        ];
        assert_eq!(chorus_ms(&late, 180_000), None);
    }

    #[test]
    fn the_start_is_pulled_back_to_a_line_beginning() {
        // The earlier line is preferred over a slightly nearer later one, and the start
        // leads its first word by a quarter second.
        assert_eq!(snap(96_000, &[95_200, 96_500]), 94_950);
        // A line a moment after is taken when none is before.
        assert_eq!(snap(96_000, &[90_000, 97_000]), 96_750);
        // No line nearby: a second early.
        assert_eq!(snap(96_000, &[10_000, 200_000]), 95_000);
        assert_eq!(snap(96_000, &[]), 95_000);
        // Never before the song starts.
        assert_eq!(snap(400, &[]), 0);
        assert_eq!(snap(100, &[100]), 0);
    }

    #[test]
    fn the_curve_is_trusted_before_the_words_and_without_either_there_is_no_best_part() {
        let heat = decaying(Some((40, 50)));
        assert_eq!(pick(Some(&heat), &LYRICS, 240_000).map(|s| s.source), Some(Source::Heatmap));
        assert_eq!(pick(None, &LYRICS, 240_000), Some(Start { ms: 29_750, source: Source::Lyrics }));
        assert_eq!(pick(Some(&flat()), &LYRICS, 240_000).map(|s| s.source), Some(Source::Lyrics));
        // BitChord's Replay story falls back to a fixed point here; a button does not guess.
        assert_eq!(pick(None, &[], 200_000), None);
        assert_eq!(pick(Some(&flat()), &[], 240_000), None);
    }

    #[test]
    fn a_start_from_the_curve_lands_on_the_lyric_line_beside_it() {
        let heat = decaying(Some((40, 50)));
        let raw = peak_ms(&heat, 240_000).expect("a best part");
        let lines = [Line { start_ms: raw - 2_000, text: "Here it comes" }, Line { start_ms: raw + 9_000, text: "And there it goes" }];
        assert_eq!(pick(Some(&heat), &lines, 240_000), Some(Start { ms: raw - 2_250, source: Source::Heatmap }));
        assert_eq!(pick(Some(&heat), &[], 240_000), Some(Start { ms: raw - 1_000, source: Source::Heatmap }));
    }

    #[test]
    fn only_a_video_id_has_a_curve_to_ask_for() {
        assert!(is_youtube_id("dQw4w9WgXcQ"));
        assert!(is_youtube_id("--6CdAypJsQ") && is_youtube_id("a_b-c_d-e_f"));
        assert!(!is_youtube_id("local:00a1b2c3d4e5f607"), "a file on the phone");
        assert!(!is_youtube_id("dQw4w9WgXc") && !is_youtube_id("dQw4w9WgXcQQ"), "too short, too long");
        assert!(!is_youtube_id("dQw4w9 gXcQ") && !is_youtube_id("dQw4w9WgXc\u{e9}") && !is_youtube_id(""));
    }

    #[test]
    fn the_button_is_offered_only_while_the_best_part_is_still_ahead() {
        assert!(ahead(60_000, 0));
        assert!(ahead(60_000, 59_000));
        assert!(!ahead(60_000, 59_700), "just short of it already counts as there");
        assert!(!ahead(60_000, 60_000));
        assert!(!ahead(60_000, 150_000));
    }

    #[test]
    fn a_playhead_inside_the_best_part_has_heard_it_and_one_far_past_it_has_not() {
        assert!(!hearing(60_000, 30_000));
        assert!(hearing(60_000, 59_700));
        assert!(hearing(60_000, 60_000));
        assert!(hearing(60_000, 80_000));
        assert!(!hearing(60_000, 80_001), "skipped past: seeking back finds the button again");
    }
}
