//! ListenBrainz: "playing now" when a song starts and a listen once it counts, at the
//! same moments as Last.fm's (`scrobble`).
//!
//! There is no sign-in page: the listener pastes the user token from their ListenBrainz
//! settings. It is checked with ListenBrainz, which says whose it is, and kept where the
//! other sign-ins are (`vault`). Listens that can't be sent (offline, ListenBrainz down
//! or busy) wait in `listenbrainz_queue.json` and go out with the next one.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

use crate::scrobble::{Listen, Outbox};

const ROOT: &str = "https://api.listenbrainz.org/1/";
const VAULT: &str = "listenbrainz";
/// What Aoto calls itself to ListenBrainz, as the player and as the sender.
const CLIENT: &str = "Aoto";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const AGENT: &str = concat!("Aoto/", env!("CARGO_PKG_VERSION"));
/// ListenBrainz takes no listen from before October 2002: a phone whose clock was
/// never set would have every listen turned away.
const EARLIEST: i64 = 1_033_430_400;
const TIMEOUT: Duration = Duration::from_secs(20);

/// What a request body says the listen is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    PlayingNow,
    Listened,
}

/// What ListenBrainz made of a listen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Sent,
    /// No answer, or one that says to come back: it waits for the next listen.
    Later,
    /// The token isn't taken any more.
    Refused,
    /// This listen will never be taken: it is dropped, so the ones behind it get through.
    Rejected,
}

/// What ListenBrainz said about a token.
#[derive(Debug, PartialEq)]
enum Checked {
    /// It is this user's.
    Valid(String),
    Wrong,
    /// ListenBrainz couldn't say: why.
    Unsure(String),
}

struct Session {
    name: String,
    token: String,
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    data_dir: PathBuf,
    outbox: Outbox,
    /// The token was refused since the app started: Settings says so.
    refused: bool,
}

impl State {
    /// The account is gone, and with it the listens that waited for it.
    fn forget(&mut self) {
        self.session = None;
        self.outbox.clear();
    }
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
/// One send at a time, so a waiting listen never goes out twice.
static SENDING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Load the saved token and any listens still waiting to be sent.
pub fn init(data_dir: &Path) {
    let session = crate::vault::get(VAULT, data_dir).and_then(|b| saved(&b));
    *lock(&STATE) = State { session, data_dir: data_dir.to_owned(), outbox: Outbox::open(data_dir.join("listenbrainz_queue.json")), refused: false };
}

/// The ListenBrainz user listens go to.
pub fn user() -> Option<String> {
    lock(&STATE).session.as_ref().map(|s| s.name.clone())
}

pub fn connected() -> bool {
    lock(&STATE).session.is_some()
}

/// ListenBrainz stopped taking the token while the app ran, so it was removed.
pub fn refused() -> bool {
    lock(&STATE).refused
}

/// Remove the token, and the listens that waited for its account.
pub fn disconnect() {
    let mut st = lock(&STATE);
    st.forget();
    st.refused = false;
    crate::vault::delete(VAULT, &st.data_dir);
}

/// Ask ListenBrainz whose token `typed` is, and keep it when it is someone's. Returns
/// the user's name, or what to tell the listener.
pub async fn connect(http: &reqwest::Client, typed: &str) -> Result<String, String> {
    const WRONG: &str = "ListenBrainz doesn't know this token. Copy it again from your ListenBrainz settings.";
    let Some(token) = typed_token(typed) else { return Err(WRONG.to_owned()) };
    let asked = http.get(format!("{ROOT}validate-token")).header(reqwest::header::AUTHORIZATION, format!("Token {token}")).header(reqwest::header::USER_AGENT, AGENT).timeout(TIMEOUT).send().await;
    let said = match asked {
        Ok(r) => {
            let status = r.status().as_u16();
            checked(status, &r.text().await.unwrap_or_default())
        }
        Err(e) => {
            log::warn!("listenbrainz: couldn't check the token: {e:#}");
            Checked::Unsure("ListenBrainz couldn't be reached".to_owned())
        }
    };
    match said {
        Checked::Valid(name) => {
            let mut st = lock(&STATE);
            crate::vault::set(VAULT, &st.data_dir, to_save(token, &name).as_bytes()).map_err(|e| format!("Couldn't keep the ListenBrainz token on this device: {e:#}"))?;
            // Listens that waited for another account are not this one's.
            if st.session.as_ref().is_some_and(|s| s.token != token) {
                st.outbox.clear();
            }
            st.session = Some(Session { name: name.clone(), token: token.to_owned() });
            st.refused = false;
            log::info!("listenbrainz: connected as {name}");
            Ok(name)
        }
        Checked::Wrong => Err(WRONG.to_owned()),
        Checked::Unsure(why) => Err(format!("Couldn't check the token: {why}. Try again.")),
    }
}

pub async fn now_playing(http: &reqwest::Client, listen: &Listen) {
    let Some(token) = token() else { return };
    match answer(post(http, &token, body(Kind::PlayingNow, listen, 0)).await) {
        Answer::Sent => log::debug!("listenbrainz: playing now {} - {}", listen.artist, listen.track),
        Answer::Refused => {
            let mut st = lock(&STATE);
            if st.session.as_ref().is_some_and(|s| s.token == token) {
                st.forget();
                st.refused = true;
            }
            drop(st);
            drop_refused_token();
        }
        Answer::Later | Answer::Rejected => log::debug!("listenbrainz: playing now wasn't taken"),
    }
}

/// Send `listen`, along with any earlier ones still waiting.
pub async fn listened(http: &reqwest::Client, listen: Listen) {
    let _sending = SENDING.lock().await;
    let Some(token) = token() else { return };
    lock(&STATE).outbox.push(listen);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    if deliver(&STATE, &token, now, |body| post(http, &token, body)).await {
        drop_refused_token();
    }
}

fn token() -> Option<String> {
    lock(&STATE).session.as_ref().map(|s| s.token.clone())
}

/// The token ListenBrainz refused leaves the device too, unless another was connected
/// in the meantime.
fn drop_refused_token() {
    let st = lock(&STATE);
    if st.session.is_none() {
        log::warn!("listenbrainz: the token is no longer accepted; disconnected");
        crate::vault::delete(VAULT, &st.data_dir);
    }
}

/// The token and whose it is, as they are kept: the token first, since it has no line
/// break in it whatever the name holds.
fn to_save(token: &str, name: &str) -> String {
    format!("{token}\n{name}")
}

fn saved(secret: &[u8]) -> Option<Session> {
    let (token, name) = std::str::from_utf8(secret).ok()?.split_once('\n')?;
    Some(Session { name: name.to_owned(), token: typed_token(token)?.to_owned() })
}

/// What is typed as a token, without the spaces a paste brings along. None when it
/// can't be a token at all.
fn typed_token(typed: &str) -> Option<&str> {
    let token = typed.trim();
    (!token.is_empty() && token.chars().all(|c| c.is_ascii_graphic())).then_some(token)
}

/// The body of a submission. `now`: unix seconds.
fn body(kind: Kind, listen: &Listen, now: i64) -> Value {
    let mut info = json!({
        "media_player": CLIENT,
        "media_player_version": VERSION,
        "submission_client": CLIENT,
        "submission_client_version": VERSION,
    });
    // ListenBrainz rejects a zero length and an empty album: what isn't known is left out.
    if let Some(secs) = listen.duration.filter(|d| *d > 0) {
        info["duration_ms"] = json!(u64::from(secs) * 1000);
    }
    let mut track = json!({ "artist_name": listen.artist, "track_name": listen.track, "additional_info": info });
    if let Some(album) = listen.album.as_deref().filter(|a| !a.trim().is_empty()) {
        track["release_name"] = json!(album);
    }
    let mut heard = json!({ "track_metadata": track });
    let listen_type = match kind {
        Kind::PlayingNow => "playing_now",
        Kind::Listened => {
            heard["listened_at"] = json!(if listen.timestamp < EARLIEST { now } else { listen.timestamp });
            "single"
        }
    };
    json!({ "listen_type": listen_type, "payload": [heard] })
}

/// What an HTTP status means for a listen that was sent; None is no answer at all.
fn answer(status: Option<u16>) -> Answer {
    match status {
        Some(200..=299) => Answer::Sent,
        Some(401 | 403) => Answer::Refused,
        Some(408 | 429) => Answer::Later,
        Some(400..=499) => Answer::Rejected,
        _ => Answer::Later,
    }
}

/// What the answer to "is this token valid" means.
fn checked(status: u16, body: &str) -> Checked {
    let unreadable = || Checked::Unsure("ListenBrainz gave an answer Aoto can't read".to_owned());
    match status {
        200 => {
            let Ok(said) = serde_json::from_str::<Value>(body) else { return unreadable() };
            match (said["valid"].as_bool(), said["user_name"].as_str().filter(|n| !n.is_empty())) {
                (Some(true), Some(name)) => Checked::Valid(name.to_owned()),
                (Some(false), _) => Checked::Wrong,
                _ => unreadable(),
            }
        }
        400 | 401 => Checked::Wrong,
        other => Checked::Unsure(format!("ListenBrainz answered {other}")),
    }
}

/// Give ListenBrainz the listens that wait in `state`, oldest first, through `post`
/// (which answers with the HTTP status), until one has to wait longer. True when the
/// token was refused: the account is forgotten then, and the caller removes the token.
async fn deliver<F: Future<Output = Option<u16>>>(state: &Mutex<State>, token: &str, now: i64, post: impl Fn(Value) -> F) -> bool {
    loop {
        let next = lock(state).outbox.first(1).pop();
        let Some(next) = next else { return false };
        let answer = answer(post(body(Kind::Listened, &next, now)).await);
        let mut st = lock(state);
        // Disconnected, or connected as someone else, while the request was out: what
        // waits now isn't this token's to send or to drop.
        if st.session.as_ref().is_none_or(|s| s.token != token) {
            return false;
        }
        match answer {
            Answer::Sent => {
                log::debug!("listenbrainz: sent {} - {}", next.artist, next.track);
                st.outbox.done(1);
            }
            Answer::Rejected => {
                log::warn!("listenbrainz: {} - {} was turned away for good; dropping it", next.artist, next.track);
                st.outbox.done(1);
            }
            Answer::Later => {
                log::warn!("listenbrainz: not sent, keeping {} for later", st.outbox.len());
                return false;
            }
            Answer::Refused => {
                st.forget();
                st.refused = true;
                return true;
            }
        }
    }
}

/// The HTTP status ListenBrainz answers a submission with; None when nothing answered.
async fn post(http: &reqwest::Client, token: &str, body: Value) -> Option<u16> {
    let sent = http.post(format!("{ROOT}submit-listens")).header(reqwest::header::AUTHORIZATION, format!("Token {token}")).header(reqwest::header::USER_AGENT, AGENT).json(&body).timeout(TIMEOUT).send().await;
    match sent {
        Ok(r) => {
            if !r.status().is_success() {
                log::debug!("listenbrainz: answered {}", r.status());
            }
            Some(r.status().as_u16())
        }
        Err(e) => {
            log::debug!("listenbrainz: no answer: {e:#}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn sinnerman() -> Listen {
        Listen { artist: "Nina Simone".into(), track: "Sinnerman".into(), album: Some("Pastel Blues".into()), duration: Some(620), timestamp: 1_700_000_000 }
    }

    #[test]
    fn a_listen_carries_when_it_started_and_what_it_was() {
        assert_eq!(
            body(Kind::Listened, &sinnerman(), NOW),
            json!({
                "listen_type": "single",
                "payload": [{
                    "listened_at": 1_700_000_000,
                    "track_metadata": {
                        "artist_name": "Nina Simone",
                        "track_name": "Sinnerman",
                        "release_name": "Pastel Blues",
                        "additional_info": {
                            "duration_ms": 620_000,
                            "media_player": "Aoto",
                            "media_player_version": VERSION,
                            "submission_client": "Aoto",
                            "submission_client_version": VERSION,
                        },
                    },
                }],
            })
        );
    }

    #[test]
    fn playing_now_has_no_time() {
        // ListenBrainz turns a "playing now" with a time away.
        let b = body(Kind::PlayingNow, &sinnerman(), NOW);
        assert_eq!(b["listen_type"], "playing_now");
        assert!(b["payload"][0].get("listened_at").is_none());
        assert_eq!(b["payload"][0]["track_metadata"]["track_name"], "Sinnerman");
        assert_eq!(b["payload"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        // ListenBrainz rejects a zero length and an empty album name.
        for (album, duration) in [(None, None), (Some("  ".to_owned()), Some(0))] {
            let b = body(Kind::Listened, &Listen { album, duration, ..sinnerman() }, NOW);
            let meta = &b["payload"][0]["track_metadata"];
            assert!(meta.get("release_name").is_none(), "{meta}");
            assert!(meta["additional_info"].get("duration_ms").is_none(), "{meta}");
            assert_eq!(meta["additional_info"]["media_player"], "Aoto");
        }
    }

    #[test]
    fn the_sender_is_aoto_and_never_anything_else() {
        let text = body(Kind::Listened, &sinnerman(), NOW).to_string();
        assert!(text.contains(r#""submission_client":"Aoto""#), "{text}");
        assert!(!text.to_lowercase().contains("bitchord"), "{text}");
        assert!(AGENT.starts_with("Aoto/"));
    }

    #[test]
    fn quotes_and_line_breaks_in_a_title_stay_valid_json() {
        let odd = Listen { track: "\"Heroes\"\n\\ (2017 Remaster)\u{1}".into(), ..sinnerman() };
        let text = body(Kind::Listened, &odd, NOW).to_string();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back["payload"][0]["track_metadata"]["track_name"], "\"Heroes\"\n\\ (2017 Remaster)\u{1}");
    }

    #[test]
    fn a_listen_from_a_clock_that_was_never_set_is_given_the_time_now() {
        let b = body(Kind::Listened, &Listen { timestamp: 42, ..sinnerman() }, NOW);
        assert_eq!(b["payload"][0]["listened_at"], NOW);
        let b = body(Kind::Listened, &Listen { timestamp: EARLIEST, ..sinnerman() }, NOW);
        assert_eq!(b["payload"][0]["listened_at"], EARLIEST);
    }

    #[test]
    fn each_status_says_what_becomes_of_the_listen() {
        assert_eq!(answer(Some(200)), Answer::Sent);
        assert_eq!(answer(Some(204)), Answer::Sent);
        // Offline, a timeout, a proxy that isn't there.
        assert_eq!(answer(None), Answer::Later);
        // Too many at once, and ListenBrainz's own trouble.
        for status in [408, 429, 500, 502, 503, 504] {
            assert_eq!(answer(Some(status)), Answer::Later, "{status}");
        }
        assert_eq!(answer(Some(401)), Answer::Refused);
        assert_eq!(answer(Some(403)), Answer::Refused);
        // A listen ListenBrainz can't read will not be read the next time either.
        for status in [400, 404, 413, 422] {
            assert_eq!(answer(Some(status)), Answer::Rejected, "{status}");
        }
        // Anything unexpected (a redirect from a sign-in page on café Wi-Fi) is not a no.
        assert_eq!(answer(Some(302)), Answer::Later);
    }

    #[test]
    fn a_valid_token_names_its_user() {
        let said = r#"{"code":200,"message":"Token valid.","valid":true,"user_name":"nina"}"#;
        assert_eq!(checked(200, said), Checked::Valid("nina".into()));
    }

    #[test]
    fn a_wrong_token_is_called_wrong() {
        assert_eq!(checked(200, r#"{"code":200,"message":"Token invalid.","valid":false}"#), Checked::Wrong);
        assert_eq!(checked(401, r#"{"code":401,"error":"Invalid authorization token."}"#), Checked::Wrong);
        assert_eq!(checked(400, r#"{"code":400,"error":"You need to provide an Authorization token."}"#), Checked::Wrong);
    }

    #[test]
    fn an_answer_that_settles_nothing_is_not_called_a_wrong_token() {
        for (status, said) in [(503, "<html>Service Unavailable</html>"), (429, r#"{"code":429,"error":"Too many requests"}"#), (200, "<html>Sign in to this Wi-Fi</html>"), (200, r#"{"valid":true}"#), (200, r#"{"valid":true,"user_name":""}"#)] {
            assert!(matches!(checked(status, said), Checked::Unsure(_)), "{status} {said}");
        }
    }

    #[test]
    fn a_pasted_token_loses_the_spaces_around_it() {
        assert_eq!(typed_token("  1f2a3b4c-0000-4111-8222-333344445555\n"), Some("1f2a3b4c-0000-4111-8222-333344445555"));
        assert_eq!(typed_token(""), None);
        assert_eq!(typed_token("   "), None);
        // Nothing with a space or a line break inside is a token, and it would break the
        // request's header and the saved file.
        assert_eq!(typed_token("my token"), None);
        assert_eq!(typed_token("line\nbreak"), None);
        assert_eq!(typed_token("tökén"), None);
    }

    #[test]
    fn the_kept_token_reads_back_with_its_user() {
        let back = saved(to_save("tok-123", "nina").as_bytes()).unwrap();
        assert_eq!((back.token.as_str(), back.name.as_str()), ("tok-123", "nina"));
        // A name is ListenBrainz's to choose: one with a line break in it still reads.
        let back = saved(to_save("tok-123", "ni\nna").as_bytes()).unwrap();
        assert_eq!((back.token.as_str(), back.name.as_str()), ("tok-123", "ni\nna"));
    }

    #[test]
    fn a_kept_secret_that_is_not_a_token_is_no_account() {
        assert!(saved(b"").is_none());
        assert!(saved(b"only-one-line").is_none());
        assert!(saved(b"\nnina").is_none());
        assert!(saved(&[0xff, 0xfe, b'\n', b'n']).is_none());
    }

    fn waiting(name: &str, tracks: &[&str]) -> Mutex<State> {
        let dir = std::env::temp_dir().join(format!("aoto-test-listenbrainz-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut outbox = Outbox::open(dir.join("listenbrainz_queue.json"));
        for t in tracks {
            outbox.push(Listen { track: (*t).into(), ..sinnerman() });
        }
        Mutex::new(State { session: Some(Session { name: "nina".into(), token: "tok".into() }), data_dir: dir, outbox, refused: false })
    }

    fn left(state: &Mutex<State>) -> Vec<String> {
        state.lock().unwrap().outbox.first(99).into_iter().map(|l| l.track).collect()
    }

    /// Deliver what waits, ListenBrainz answering with `statuses` in turn. How many
    /// requests were made, and whether the token was refused.
    async fn run(state: &Mutex<State>, statuses: &[Option<u16>]) -> (usize, bool) {
        let asked = AtomicUsize::new(0);
        let refused = deliver(state, "tok", NOW, |_| {
            let i = asked.fetch_add(1, Ordering::Relaxed);
            let status = statuses.get(i).copied().unwrap_or(Some(500));
            async move { status }
        })
        .await;
        (asked.load(Ordering::Relaxed), refused)
    }

    #[tokio::test]
    async fn waiting_listens_go_out_oldest_first() {
        let state = waiting("order", &["one", "two"]);
        let sent = Mutex::new(Vec::new());
        deliver(&state, "tok", NOW, |body| {
            sent.lock().unwrap().push(body["payload"][0]["track_metadata"]["track_name"].as_str().unwrap_or_default().to_owned());
            async { Some(200) }
        })
        .await;
        assert_eq!(*sent.lock().unwrap(), ["one", "two"]);
        assert!(left(&state).is_empty());
    }

    #[tokio::test]
    async fn offline_keeps_everything_and_asks_once() {
        let state = waiting("offline", &["one", "two"]);
        assert_eq!(run(&state, &[None]).await, (1, false));
        assert_eq!(left(&state), ["one", "two"]);
    }

    #[tokio::test]
    async fn a_busy_listenbrainz_keeps_what_is_left_for_later() {
        let state = waiting("busy", &["one", "two", "three"]);
        assert_eq!(run(&state, &[Some(200), Some(429)]).await, (2, false));
        assert_eq!(left(&state), ["two", "three"]);
    }

    #[tokio::test]
    async fn a_rejected_listen_does_not_hold_up_the_ones_behind_it() {
        let state = waiting("rejected", &["bad", "good"]);
        assert_eq!(run(&state, &[Some(400), Some(200)]).await, (2, false));
        assert!(left(&state).is_empty());
    }

    #[tokio::test]
    async fn a_refused_token_forgets_the_account_and_says_so() {
        let state = waiting("refused", &["one", "two"]);
        assert_eq!(run(&state, &[Some(401)]).await, (1, true));
        let st = state.lock().unwrap();
        assert!(st.session.is_none());
        assert!(st.refused);
        assert_eq!(st.outbox.len(), 0, "the listens were that account's");
    }

    #[tokio::test]
    async fn listens_are_not_given_to_another_account_than_the_one_they_were_heard_on() {
        // Disconnected and connected again as someone else while a request was out.
        let state = waiting("swapped", &["one", "two"]);
        let (state_ref, asked) = (&state, AtomicUsize::new(0));
        deliver(&state, "tok", NOW, |_| {
            asked.fetch_add(1, Ordering::Relaxed);
            async move {
                let mut st = state_ref.lock().unwrap();
                st.session = Some(Session { name: "other".into(), token: "other-tok".into() });
                Some(200)
            }
        })
        .await;
        assert_eq!(asked.load(Ordering::Relaxed), 1);
        assert_eq!(left(&state), ["one", "two"], "what waits now is the other account's to send");
    }

    #[tokio::test]
    async fn nothing_waiting_asks_nothing() {
        let state = waiting("empty", &[]);
        assert_eq!(run(&state, &[]).await, (0, false));
    }
}
