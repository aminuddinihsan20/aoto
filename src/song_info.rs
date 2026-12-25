//! Song info: what YouTube says about a video beyond what its row shows. How often it
//! was watched and liked, how many comments it has, when it was uploaded, and for an
//! upload from a label's catalogue what its description states: the album, the day the
//! recording came out and who made it.
//!
//! All of it is read out of youtube.com's `next` answer for the video
//! (`innertube::watch_next`), the one the Best part button already asks for. Only what
//! the answer states is kept: a count YouTube gives rounded stays in YouTube's words, a
//! date it words another way is left out, and nothing is worked out or guessed.

use serde_json::Value;

use crate::best_part::find_all;
use crate::stats::Date;

/// A count as YouTube gave it: to the last one, or only rounded, in its own words ("1.2M").
#[derive(Clone, Debug, PartialEq)]
pub enum Count {
    Exact(u64),
    Text(String),
}

/// People credited with one role on a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Credit {
    pub role: String,
    pub names: Vec<String>,
}

/// What YouTube says about one video. Every part is there only when it was stated.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub views: Option<Count>,
    /// Rounded, as the like button shows it ("1.3M").
    pub likes: Option<String>,
    /// Rounded, as the comments' heading shows it ("8.1K").
    pub comments: Option<String>,
    /// The day the video went up.
    pub uploaded: Option<Date>,
    /// The day the recording came out, where a catalogue upload states it. Never the
    /// upload's own date: a song from 1987 may have gone up in 2021.
    pub released: Option<Date>,
    /// The album a catalogue upload names.
    pub album: Option<String>,
    pub credits: Vec<Credit>,
}

/// What a `next` answer says about the video `video_id`. `None` when it is about
/// another video, or holds nothing on this one (a video that is gone).
///
/// The counts are taken from the video's own block only: the videos suggested beside
/// it carry views and likes of their own.
pub fn parse(answer: &Value, video_id: &str) -> Option<Facts> {
    if answer["currentVideoEndpoint"]["watchEndpoint"]["videoId"].as_str() != Some(video_id) {
        return None;
    }
    let primary = first(answer, "videoPrimaryInfoRenderer")?;
    let likes = first(primary, "likeButtonViewModel").and_then(|like| {
        let mut buttons = Vec::new();
        find_all(like, "buttonViewModel", &mut buttons);
        buttons.into_iter().find_map(|b| text(&b["title"]).filter(|t| counted(t)))
    });
    let comments = answer["engagementPanels"].as_array().and_then(|panels| {
        let panel = panels.iter().map(|p| &p["engagementPanelSectionListRenderer"]).find(|p| p["panelIdentifier"] == COMMENTS || p["targetId"] == COMMENTS)?;
        text(&panel["header"]["engagementPanelTitleHeaderRenderer"]["contextualInfo"]).filter(|t| counted(t))
    });
    let description = first(answer, "videoSecondaryInfoRenderer").and_then(|s| s["attributedDescription"]["content"].as_str()).unwrap_or_default();
    let (released, album, credits) = described(description);
    Some(Facts {
        views: text(&primary["viewCount"]["videoViewCountRenderer"]["viewCount"]).and_then(|t| views(&t)),
        likes,
        comments,
        uploaded: text(&primary["dateText"]).and_then(|t| worded_day(&t)),
        released,
        album,
        credits,
    })
}

/// The panel of an answer that holds the video's comments.
const COMMENTS: &str = "engagement-panel-comments-section";

/// The first value under `key` anywhere in `v`.
fn first<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    let mut all = Vec::new();
    find_all(v, key, &mut all);
    all.into_iter().next()
}

/// The words of a text YouTube sends as they are, as `simpleText` or in runs; `None`
/// when there are none.
fn text(v: &Value) -> Option<String> {
    let words: String = match v.as_str().or_else(|| v["simpleText"].as_str()) {
        Some(plain) => plain.to_owned(),
        None => v["runs"].as_array()?.iter().filter_map(|run| run["text"].as_str()).collect(),
    };
    let words = words.trim();
    (!words.is_empty()).then(|| words.to_owned())
}

/// Whether a button's or heading's words are a count ("1.3M") and not its name ("Like").
fn counted(words: &str) -> bool {
    words.chars().any(|c| c.is_ascii_digit())
}

/// The count in "148,205,464 views": exact where YouTube writes it out, its own words
/// where it only rounds ("1.2M views"). Anything else (a live stream's "watching now")
/// is not a view count.
fn views(words: &str) -> Option<Count> {
    let figure = words.strip_suffix(" views").or_else(|| words.strip_suffix(" view"))?.trim();
    let digits: String = figure.chars().filter(|c| *c != ',').collect();
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return digits.parse().ok().map(Count::Exact);
    }
    counted(figure).then(|| Count::Text(figure.to_owned()))
}

/// What a description states of the recording: the day it came out, its album and its
/// credits.
///
/// The day is taken from a "Released on:" line wherever one stands. The album and the
/// credits are taken only from the description YouTube writes itself for a label's
/// catalogue ("Provided to YouTube by …": the label, the title and artists, the album,
/// the copyright, the day, then a line for each person with their roles). What an
/// uploader typed is theirs to word as they like, and none of it is read as a credit.
fn described(description: &str) -> (Option<Date>, Option<String>, Vec<Credit>) {
    let released = description.lines().find_map(|line| iso_day(release_line(line.trim())?.trim()));
    let paragraphs: Vec<&str> = description.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).collect();
    let catalogue = description.starts_with("Provided to YouTube by ") && paragraphs.get(1).is_some_and(|p| p.contains(" \u{b7} "));
    if !catalogue {
        return (released, None, Vec::new());
    }
    // A line that is neither the album nor a credit, whatever it has in it.
    let other = |line: &str| line.starts_with('\u{2117}') || line.starts_with('\u{a9}') || line.starts_with("Auto-generated by") || release_line(line).is_some();
    let album = paragraphs.get(2).filter(|p| !p.contains('\n') && !other(p)).map(|p| (*p).to_owned());
    let mut credits: Vec<Credit> = Vec::new();
    for line in paragraphs.iter().skip(if album.is_some() { 3 } else { 2 }).flat_map(|p| p.lines()).map(str::trim).filter(|l| !other(l)) {
        let Some((roles, name)) = line.split_once(": ") else { continue };
        let name = name.trim();
        // "Producer, Keyboards: …" is one person in two roles.
        for role in roles.split(", ").map(|r| r.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|r| !r.is_empty() && !name.is_empty()) {
            match credits.iter_mut().find(|c| c.role == role) {
                Some(credit) if credit.names.iter().any(|n| n == name) => {}
                Some(credit) => credit.names.push(name.to_owned()),
                None => credits.push(Credit { role, names: vec![name.to_owned()] }),
            }
        }
    }
    (released, album, credits)
}

/// What follows "Released on:" in a line that starts with it.
fn release_line(line: &str) -> Option<&str> {
    const LEAD: &str = "Released on:";
    line.get(..LEAD.len()).filter(|lead| lead.eq_ignore_ascii_case(LEAD)).map(|_| &line[LEAD.len()..])
}

/// The day in "Jul 21, 2021", YouTube's wording of a date in English, also after
/// "Premiered" or "Streamed live on". Any other wording ("Premieres …", "5 hours ago")
/// is not the day a video went up.
fn worded_day(text: &str) -> Option<Date> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let text = ["Premiered ", "Streamed live on "].iter().find_map(|lead| text.strip_prefix(lead)).unwrap_or(text);
    let (month_day, year) = text.split_once(", ")?;
    let (month, day) = month_day.split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)? as u32 + 1;
    real(Date { year: number(year, 4)?, month, day: number(day, 2)? })
}

/// The day in "1987-11-12".
fn iso_day(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    real(Date { year: number(year, 4)?, month: number(month, 2)?, day: number(day, 2)? })
}

/// A number of at most `digits` digits and nothing else (no sign, no spaces).
fn number<T: std::str::FromStr>(text: &str, digits: usize) -> Option<T> {
    (!text.is_empty() && text.len() <= digits && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok())?
}

/// The date, if the calendar has such a day.
fn real(date: Date) -> Option<Date> {
    ((1..=12).contains(&date.month) && date.day >= 1 && Date::of(date.number()) == date).then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What a label's catalogue upload says of itself, as YouTube writes it.
    const CATALOGUE: &str = "Provided to YouTube by Tide Records Ltd.\n\nPaper Lanterns · The Low Tide\n\nHarbour: Songs\n\n℗ 1987 Tide Records Limited\n\nReleased on: 1987-11-12\n\nProducer, Keyboards: Mara Lune\nProducer, Guitar: Okta Reyes\nProducer: Hana Koto\nBackground  Vocals: Dee Marsh\nBackground  Vocals: Dee Marsh\nMixer: Pete Hollow\nComposer: Mara Lune\nComposer: Okta Reyes\n\nAuto-generated by YouTube.";

    fn date(year: i32, month: u32, day: u32) -> Date {
        Date { year, month, day }
    }

    fn credit(role: &str, names: &[&str]) -> Credit {
        Credit { role: role.to_owned(), names: names.iter().map(|n| (*n).to_owned()).collect() }
    }

    fn like_button(title: &str) -> Value {
        let button = json!({"buttonViewModel": {"iconName": "LIKE", "title": title, "accessibilityText": "like this video"}});
        json!({"segmentedLikeDislikeButtonViewModel": {
            "likeButtonViewModel": {"likeButtonViewModel": {"toggleButtonViewModel": {"toggleButtonViewModel": {"defaultButtonViewModel": button.clone(), "toggledButtonViewModel": button}}}},
            "dislikeButtonViewModel": {"dislikeButtonViewModel": {"toggleButtonViewModel": {"toggleButtonViewModel": {"defaultButtonViewModel": {"buttonViewModel": {"iconName": "DISLIKE", "title": "Dislike"}}}}}},
        }})
    }

    /// A `next` answer in the shape youtube.com sends, cut down to what is read: the
    /// video's own block among the blocks of other videos, which carry counts too.
    fn next_answer(video_id: &str, views: &str, likes: &str, comments: Option<&str>, date: &str, description: &str) -> Value {
        let mut panels = vec![json!({"engagementPanelSectionListRenderer": {"targetId": "engagement-panel-ads"}})];
        panels.extend(comments.map(|n| {
            json!({"engagementPanelSectionListRenderer": {"panelIdentifier": "engagement-panel-comments-section", "header": {"engagementPanelTitleHeaderRenderer": {
                "title": {"runs": [{"text": "Comments"}]}, "contextualInfo": {"runs": [{"text": n}]}}}}})
        }));
        panels.push(json!({"engagementPanelSectionListRenderer": {"panelIdentifier": "engagement-panel-structured-description", "header": {"engagementPanelTitleHeaderRenderer": {"title": {"simpleText": "Description"}}}}}));
        json!({
            "currentVideoEndpoint": {"watchEndpoint": {"videoId": video_id}},
            "contents": {"twoColumnWatchNextResults": {
                "results": {"results": {"contents": [
                    {"videoPrimaryInfoRenderer": {
                        "title": {"runs": [{"text": "Paper Lanterns"}]},
                        "viewCount": {"videoViewCountRenderer": {"viewCount": {"simpleText": views}, "shortViewCount": {"simpleText": "148M views"}}},
                        "videoActions": {"menuRenderer": {"topLevelButtons": [like_button(likes)]}},
                        "dateText": {"simpleText": date},
                    }},
                    {"videoSecondaryInfoRenderer": {"attributedDescription": {"content": description}}},
                ]}},
                "secondaryResults": {"secondaryResults": {"results": [
                    {"lockupViewModel": {"contentId": "otherVideo1", "metadata": {"viewCount": {"simpleText": "9 views"}}}},
                ]}},
            }},
            "engagementPanels": panels,
        })
    }

    #[test]
    fn a_videos_counts_and_dates_are_read_out_of_the_next_answer() {
        let answer = next_answer("abcdefghijk", "148,205,464 views", "1.3M", Some("8.1K"), "Jul 21, 2021", CATALOGUE);
        let facts = parse(&answer, "abcdefghijk").expect("the video's facts");
        assert_eq!(facts.views, Some(Count::Exact(148_205_464)));
        assert_eq!(facts.likes.as_deref(), Some("1.3M"), "rounded is all YouTube shows of likes");
        assert_eq!(facts.comments.as_deref(), Some("8.1K"));
        assert_eq!(facts.uploaded, Some(date(2021, 7, 21)));
        assert_eq!(facts.released, Some(date(1987, 11, 12)), "the recording's day, not the upload's");
        assert_eq!(facts.album.as_deref(), Some("Harbour: Songs"));
    }

    #[test]
    fn a_catalogue_uploads_credits_are_gathered_by_role_in_the_order_they_come() {
        let (_, _, credits) = described(CATALOGUE);
        assert_eq!(credits, [
            credit("Producer", &["Mara Lune", "Okta Reyes", "Hana Koto"]),
            credit("Keyboards", &["Mara Lune"]),
            credit("Guitar", &["Okta Reyes"]),
            credit("Background Vocals", &["Dee Marsh"]),
            credit("Mixer", &["Pete Hollow"]),
            credit("Composer", &["Mara Lune", "Okta Reyes"]),
        ]);
    }

    #[test]
    fn what_an_uploader_wrote_is_not_taken_for_an_album_or_for_credits() {
        let own = "The official video.\n\nFollow: https://example.com/band\n\nDirector: Sam West\nLyrics:\nWe were paper lanterns";
        assert_eq!(described(own), (None, None, Vec::new()));
        let facts = parse(&next_answer("abcdefghijk", "1,849,801,747 views", "19M", Some("2.4M"), "Oct 24, 2009", own), "abcdefghijk").unwrap();
        assert_eq!((facts.released, facts.album, facts.credits.len()), (None, None, 0));
        assert_eq!(facts.views, Some(Count::Exact(1_849_801_747)));
    }

    #[test]
    fn a_release_day_is_taken_wherever_a_description_states_one_and_only_a_real_day() {
        assert_eq!(described("A song.\nreleased on: 2019-11-29\nMore words").0, Some(date(2019, 11, 29)));
        assert_eq!(described("Released on: 2019-02-30").0, None, "no such day");
        assert_eq!(described("Released on: sometime in 2019").0, None);
        assert_eq!(described("It was released on: 2019-11-29, a Friday").0, None, "a line of its own, as YouTube writes it");
        assert_eq!(described("Released on: 1965-03-01").0, Some(date(1965, 3, 1)), "older than the calendar's first day");
    }

    #[test]
    fn a_catalogue_upload_without_an_album_or_credits_states_neither() {
        let bare = "Provided to YouTube by Tide Records Ltd.\n\nPaper Lanterns · The Low Tide\n\n℗ 1987 Tide Records Limited\n\nAuto-generated by YouTube.";
        assert_eq!(described(bare), (None, None, Vec::new()));
    }

    #[test]
    fn a_count_youtube_only_rounds_stays_in_its_words() {
        let views = |text: &str| parse(&next_answer("abcdefghijk", text, "Like", None, "", ""), "abcdefghijk").unwrap().views;
        assert_eq!(views("1.2M views"), Some(Count::Text("1.2M".to_owned())));
        assert_eq!(views("1 view"), Some(Count::Exact(1)));
        assert_eq!(views("No views"), None);
        assert_eq!(views("312 watching now"), None, "a live stream's audience is not its views");
    }

    #[test]
    fn hidden_likes_closed_comments_and_an_odd_date_are_left_out() {
        let facts = parse(&next_answer("abcdefghijk", "12 views", "Like", None, "Started streaming 5 hours ago", ""), "abcdefghijk").unwrap();
        assert_eq!(facts, Facts { views: Some(Count::Exact(12)), ..Default::default() });
    }

    #[test]
    fn the_like_count_is_the_videos_own_not_the_dislike_buttons_or_one_from_elsewhere_in_the_answer() {
        let mut answer = next_answer("abcdefghijk", "12 views", "Like", Some("Comments"), "Jul 21, 2021", "");
        let facts = parse(&answer, "abcdefghijk").unwrap();
        assert_eq!(facts.likes, None, "the dislike button's name is no count either");
        assert_eq!(facts.comments, None, "a heading with no number in it is no count");
        // The video's own block has no like button at all, and something else in the
        // answer has one with a count: that is not this video's.
        answer["contents"]["twoColumnWatchNextResults"]["results"]["results"]["contents"][0]["videoPrimaryInfoRenderer"]["videoActions"] = json!({});
        answer["playerOverlays"] = json!({"likeButtonViewModel": {"buttonViewModel": {"title": "77"}}});
        assert_eq!(parse(&answer, "abcdefghijk").unwrap().likes, None);
    }

    #[test]
    fn an_answer_about_another_video_or_about_none_says_nothing() {
        let answer = next_answer("abcdefghijk", "12 views", "3", None, "Jul 21, 2021", "");
        assert!(parse(&answer, "zyxwvutsrqp").is_none(), "another video's numbers are not this one's");
        // A video that is gone: youtube.com answers, with no block for it.
        let gone = json!({"responseContext": {}, "contents": {"twoColumnWatchNextResults": {"secondaryResults": {}}}, "engagementPanels": []});
        assert!(parse(&gone, "abcdefghijk").is_none());
        assert!(parse(&json!("<html>Before you continue to YouTube</html>"), "abcdefghijk").is_none(), "not an answer at all");
    }

    #[test]
    fn dates_are_read_in_the_two_ways_youtube_writes_them() {
        assert_eq!(worded_day("Jul 21, 2021"), Some(date(2021, 7, 21)));
        assert_eq!(worded_day("Premiered Oct 24, 2009"), Some(date(2009, 10, 24)));
        assert_eq!(worded_day("Streamed live on Mar 3, 2020"), Some(date(2020, 3, 3)));
        assert_eq!(worded_day("Premieres Jan 3, 2030"), None, "a day to come is not when it went up");
        assert_eq!(worded_day("Feb 30, 2021"), None);
        assert_eq!(worded_day("5 years ago"), None);
        assert_eq!(iso_day("1987-11-12"), Some(date(1987, 11, 12)));
        assert_eq!(iso_day("1987-13-01"), None);
        assert_eq!(iso_day("87-11-12"), None);
    }
}
