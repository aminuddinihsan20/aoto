//! YouTube Music's own InnerTube API, as music.youtube.com calls it (the `WEB_REMIX`
//! client): request context, signed-in or anonymous headers, visitor data and the
//! current client version. Parsing lives in `ytm.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::webmusic::{self, Session};

const ORIGIN: &str = "https://music.youtube.com";
/// Used until the live version is read from music.youtube.com.
const FALLBACK_VERSION: &str = "1.20261006.10.00";
/// How long a scraped client version (and visitor ID) is trusted before re-reading it.
const REFRESH: Duration = Duration::from_secs(24 * 3600);
/// Accepts YouTube's cookie consent, so anonymous requests get content, not a consent page.
const CONSENT: &str = "SOCS=CAISAiAD";

/// Client version and visitor ID read from music.youtube.com, cached on disk.
///
/// The version is read again every day. The visitor ID is kept: YouTube asks an ID it
/// has only just handed out to "sign in to confirm you're not a bot" far more readily
/// than one it has seen for days (measured Dec 2026: from one address at one moment, a
/// three-day-old ID got every song asked for and each of a dozen new ones was refused
/// nearly all). So an ID is replaced only when it is refused, or very old, and the ones
/// before it are kept as spares, to be tried when the one in use is refused.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
struct Web {
    version: String,
    visitor_data: String,
    /// Unix seconds when the page was last read: the version's age.
    at: u64,
    /// When the visitor ID in use was handed out. 0 in a file from before it was kept: `at`.
    #[serde(default)]
    visitor_at: u64,
    /// Other visitor IDs this install was handed, oldest first.
    #[serde(default)]
    spares: Vec<Visitor>,
}

/// A visitor ID and when it was handed out (unix seconds).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Visitor {
    id: String,
    at: u64,
}

/// How long a visitor ID is kept: about what a browser keeps the cookie for.
const VISITOR_KEPT: u64 = 150 * 24 * 3600;
/// How many spare IDs are kept, and tried when the one in use is refused.
const SPARES: usize = 2;
/// A new ID to try in place of refused ones is asked for no more often than this: while
/// an address is being checked for bots, new IDs are the ones refused.
const NEW_VISITOR_EVERY: u64 = 10 * 60;

impl Web {
    /// When the ID in use was handed out.
    fn visitor_since(&self) -> u64 {
        if self.visitor_at == 0 { self.at } else { self.visitor_at }
    }

    /// This, after the page was read again as `page` at `now`: its version, and its
    /// visitor ID only when a new one is wanted (`replace`: the one in use was refused)
    /// or there is none to keep. A replaced ID becomes a spare, unless `forget` (each ID
    /// belongs to an address that is gone: Tor).
    fn renewed(&self, page: Web, replace: bool, forget: bool, now: u64) -> Web {
        let keep = !replace && !forget && !self.visitor_data.is_empty() && now.saturating_sub(self.visitor_since()) < VISITOR_KEPT;
        let mut new = Web { version: page.version, at: now, ..self.clone() };
        if keep {
            new.visitor_at = self.visitor_since();
        } else if !page.visitor_data.is_empty() {
            let old = Visitor { id: self.visitor_data.clone(), at: self.visitor_since() };
            new.visitor_data = page.visitor_data;
            new.visitor_at = now;
            new.spares = if forget { Vec::new() } else { spared(old, &self.spares, &new.visitor_data, now) };
        }
        new
    }

    /// The spare `id` becomes the one in use, and the one in use a spare. False: no such spare.
    fn promote(&mut self, id: &str, now: u64) -> bool {
        let Some(i) = self.spares.iter().position(|v| v.id == id) else { return false };
        let chosen = self.spares.remove(i);
        let old = Visitor { id: std::mem::replace(&mut self.visitor_data, chosen.id), at: self.visitor_since() };
        self.visitor_at = chosen.at;
        self.spares = spared(old, &self.spares, &self.visitor_data, now);
        true
    }

    /// A newly handed out ID is kept as a spare (not put in use: it has yet to get a song).
    fn spare(&mut self, id: String, now: u64) {
        self.spares = spared(Visitor { id, at: now }, &self.spares, &self.visitor_data, now);
    }
}

/// `added` joins `rest` as the spares, oldest first (the order they are tried in: the
/// longer YouTube has known an ID, the likelier it passes). No empty ID, none twice, not
/// `in_use`, none kept too long. With more than `SPARES`, the youngest of `rest` go: the
/// oldest stay, and the one just added gets its turn.
fn spared(added: Visitor, rest: &[Visitor], in_use: &str, now: u64) -> Vec<Visitor> {
    let fit = |v: &Visitor| !v.id.is_empty() && v.id != in_use && now.saturating_sub(v.at) < VISITOR_KEPT;
    let mut out: Vec<Visitor> = Vec::new();
    for v in rest.iter().filter(|v| fit(v) && v.id != added.id) {
        if !out.iter().any(|o| o.id == v.id) {
            out.push(v.clone());
        }
    }
    out.sort_by_key(|v| v.at);
    if fit(&added) {
        out.truncate(SPARES - 1);
        out.push(added);
        out.sort_by_key(|v| v.at);
    }
    out.truncate(SPARES);
    out
}

pub struct Api {
    file: PathBuf,
    web: tokio::sync::Mutex<Option<Web>>,
    account: RwLock<Option<Arc<Session>>>,
    /// See [`Api::epoch`].
    epoch: std::sync::atomic::AtomicU64,
    /// IANA time zone and its current UTC offset in minutes.
    tz: (String, i32),
    /// Through a proxy, where it connects from was checked this run (a cached visitor
    /// ID may be from another address), and whether YouTube Music is offered there.
    checked: std::sync::atomic::AtomicBool,
    unavailable: std::sync::atomic::AtomicBool,
    /// When reading the page last failed (unix seconds): offline, every call would
    /// otherwise fetch it again first.
    failed_at: std::sync::atomic::AtomicU64,
    /// A signed-in request was answered as signed out (see `take_signed_out`).
    signed_out: std::sync::atomic::AtomicBool,
    /// YouTube refuses the odd signed-in request (403) and takes it when sent again a
    /// moment later; each request retries on its own (`retry_signed_in`). Only a run of
    /// refusals with nothing taken in between means it's limiting the account: then every
    /// signed-in request waits until this (unix ms).
    paused_until: std::sync::atomic::AtomicU64,
    /// Signed-in refusals since the last request YouTube took.
    refusals: std::sync::atomic::AtomicU64,
    /// When the session cookies were last rotated (unix ms).
    rotated_at: std::sync::atomic::AtomicU64,
    /// When a new visitor ID was last asked for to try in place of refused ones (unix seconds).
    visitor_asked_at: std::sync::atomic::AtomicU64,
}

/// music.youtube.com's "not available in your area" page, served to addresses in a
/// country without YouTube Music (most Tor exits): the API then answers with no songs.
#[derive(Debug)]
struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("YouTube Music isn't available where your proxy connects from. Try another proxy or server (Settings › Network)")
    }
}

impl std::error::Error for Unavailable {}

impl Api {
    pub fn new(data_dir: &Path) -> Self {
        let file = data_dir.join("ytmapi.json");
        let web = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Web>(&b).ok());
        Self {
            file,
            web: tokio::sync::Mutex::new(web),
            account: RwLock::new(Session::load(data_dir).map(Arc::new)),
            epoch: Default::default(),
            tz: local_tz(),
            checked: Default::default(),
            unavailable: Default::default(),
            failed_at: Default::default(),
            signed_out: Default::default(),
            paused_until: Default::default(),
            refusals: Default::default(),
            rotated_at: Default::default(),
            visitor_asked_at: Default::default(),
        }
    }

    pub fn account(&self) -> Option<Arc<Session>> {
        self.account.read().unwrap().clone()
    }

    /// Which sign-in and channel requests go as: changes with each sign-in, sign-out
    /// and channel switch, so an answer asked for before one can be told apart.
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Relaxed)
    }

    /// Sign in: save the session and use it. Under the session's lock, like every
    /// save, so an older copy can't be saved over it. False when it couldn't be saved.
    pub fn sign_in(&self, s: Session) -> bool {
        let mut slot = self.account.write().unwrap();
        let saved = self.file.parent().is_some_and(|dir| s.save(dir));
        *slot = Some(Arc::new(s));
        self.epoch.fetch_add(1, Relaxed);
        saved
    }

    /// Sign out: forget the session, saved copy included, under its lock.
    pub fn sign_out(&self) {
        let mut slot = self.account.write().unwrap();
        if let Some(dir) = self.file.parent() {
            Session::remove(dir);
        }
        *slot = None;
        self.epoch.fetch_add(1, Relaxed);
    }

    /// Whether a signed-in request came back signed out since the last call: Google
    /// may have revoked the session.
    pub fn take_signed_out(&self) -> bool {
        self.signed_out.swap(false, Relaxed)
    }

    /// Fetch fresh session cookies, as an open YouTube tab does. Fails with
    /// [`webmusic::Revoked`] when Google has signed the session out.
    pub async fn rotate(&self) -> anyhow::Result<()> {
        let Some(account) = self.account() else { return Ok(()) };
        // Not twice within a minute (the session check right after the 10-minute one):
        // Google answers that with 429, as Gemini-API notes, and the cookies are fresh.
        let now = now_ms();
        if now.saturating_sub(self.rotated_at.load(Relaxed)) < 60_000 {
            return Ok(());
        }
        self.take_in_replaced();
        let account = self.account().unwrap_or(account);
        let set = account.rotate(&crate::proxy::http()).await?;
        self.rotated_at.store(now, Relaxed);
        self.keep(&account, set.iter().map(String::as_str));
        Ok(())
    }

    /// Take in the cookies Google replaced while answering requests made outside the API
    /// (the Premium check, the web player).
    fn take_in_replaced(&self) {
        let Some(account) = self.account() else { return };
        let lines = account.take_replaced();
        if !lines.is_empty() {
            self.keep(&account, lines.iter().map(String::as_str));
        }
    }

    /// Fill in the signed-in browser's visitor ID for a session from before it was kept.
    pub async fn ensure_visitor(&self) {
        let Some(account) = self.account().filter(|a| a.visitor_data.is_none()) else { return };
        match self.session_from_cookie(&account.cookie).await {
            Ok(fresh) => {
                let mut slot = self.account.write().unwrap();
                if let Some(cur) = slot.as_ref().filter(|s| s.same_login(&account)) {
                    let mut next = (**cur).clone();
                    next.visitor_data = fresh.visitor_data;
                    if let Some(dir) = self.file.parent() {
                        next.save(dir);
                    }
                    *slot = Some(Arc::new(next));
                }
            }
            Err(e) => log::info!("couldn't read the account's visitor ID: {e:#}"),
        }
    }

    /// Wait out a pause YouTube's refusals started (see `paused_until`).
    async fn wait_if_paused(&self) {
        // Until it's over: a refusal meanwhile makes it longer.
        loop {
            let (until, now) = (self.paused_until.load(Relaxed), now_ms());
            if until <= now {
                return;
            }
            tokio::time::sleep(Duration::from_millis(until - now)).await;
        }
    }

    /// A signed-in request was refused. A few in a row are normal (each is sent again);
    /// a long run pauses them all, longer while it goes on (5 s, doubling up to 40 s).
    /// Pausing on every refusal made one stray 403 hold up the whole app for seconds.
    fn refused(&self, endpoint: &str) {
        const RUN: u64 = 6;
        let n = self.refusals.fetch_add(1, Relaxed) + 1;
        if n < RUN {
            return;
        }
        let ms = 5_000 << (n - RUN).min(3);
        let until = now_ms() + ms;
        if self.paused_until.fetch_max(until, Relaxed) < until {
            log::info!("{endpoint}: YouTube Music is limiting this account's requests; pausing them for {} s", ms / 1000);
        }
    }

    /// Whether signed-in requests are paused because YouTube is limiting the account.
    pub fn limited(&self) -> bool {
        self.paused_until.load(Relaxed) > now_ms()
    }

    /// Keep the cookies Google replaced while answering a request made as `used`.
    pub fn keep<'a>(&self, used: &Session, set_cookies: impl IntoIterator<Item = &'a str>) {
        let mut slot = self.account.write().unwrap();
        // Onto the current session: another request may have updated it meanwhile.
        let Some(new) = slot.as_ref().filter(|s| s.same_login(used)).and_then(|s| s.updated(set_cookies)) else { return };
        // Saved before the lock goes, so saves land in the order the session changed.
        if let Some(dir) = self.file.parent() {
            new.save(dir);
        }
        *slot = Some(Arc::new(new));
    }

    /// The cached client version and visitor ID, read from music.youtube.com when
    /// missing, a day old, or `fresh` (a request was refused with the current ones).
    async fn web(&self, fresh: bool) -> Web {
        let mut slot = self.web.lock().await;
        let now = now_secs();
        // Tor changes exit every ten minutes or so, so check about as often there.
        let refresh = if crate::proxy::can_switch_exit() { 9 * 60 } else { REFRESH.as_secs() };
        let unchecked = crate::proxy::active().resolve().is_some() && !self.checked.load(Relaxed);
        let stale = unchecked || slot.as_ref().is_none_or(|w| fresh || now.saturating_sub(w.at) > refresh || w.visitor_data.is_empty());
        let backing_off = now.saturating_sub(self.failed_at.load(Relaxed)) < 30;
        if stale && !(backing_off && !unchecked) {
            let mut switched = false;
            loop {
                match self.read_web().await {
                    Ok(page) => {
                        // The version is the page's; the visitor ID stays unless it was
                        // refused, or may be another address's (a proxy, not yet checked).
                        let w = match slot.as_ref() {
                            Some(old) => old.renewed(page, fresh || unchecked, crate::proxy::can_switch_exit(), now),
                            None => Web { visitor_at: now, ..page },
                        };
                        let _ = std::fs::write(&self.file, serde_json::to_vec(&w).unwrap_or_default());
                        *slot = Some(w);
                        self.unavailable.store(false, Relaxed);
                    }
                    Err(e) if e.is::<Unavailable>() => {
                        // Once per check: a working exit that fails again right away won't be fixed by more.
                        if !std::mem::replace(&mut switched, true) && crate::proxy::new_circuit(offered_through).await {
                            continue;
                        }
                        log::warn!("{e}");
                        self.unavailable.store(true, Relaxed);
                    }
                    Err(e) => {
                        log::warn!("couldn't read music.youtube.com: {e:#}");
                        self.failed_at.store(now, Relaxed);
                    }
                }
                break;
            }
            self.checked.store(true, Relaxed);
        }
        slot.clone().unwrap_or_else(|| Web { version: FALLBACK_VERSION.into(), ..Default::default() })
    }

    async fn read_web(&self) -> anyhow::Result<Web> {
        let resp = crate::proxy::http()
            .get(ORIGIN)
            .header("User-Agent", webmusic::UA)
            .header("Cookie", CONSENT)
            .timeout(Duration::from_secs(20))
            .send()
            .await?
            .error_for_status()?;
        // The visitor ID also arrives as a cookie; the page's ytcfg has it too.
        let cookie = resp.headers().get_all("set-cookie").iter().find_map(|c| {
            let v = c.to_str().ok()?.strip_prefix("__Secure-YEC=")?.split(';').next()?;
            (!v.is_empty()).then(|| v.to_owned())
        });
        let html = resp.text().await?;
        // The full page carries its region; the "not available" one is a short stub.
        if !html.contains("\"INNERTUBE_CONTEXT_GL\"") && html.len() < 100_000 {
            anyhow::bail!(Unavailable);
        }
        let visitor_data = cookie
            .or_else(|| between(&html, "\"VISITOR_DATA\":\"", "\"").map(str::to_owned))
            .ok_or_else(|| anyhow::anyhow!("no visitor data on the page"))?;
        let version = between(&html, "\"INNERTUBE_CLIENT_VERSION\":\"", "\"")
            .or_else(|| between(&html, "\"INNERTUBE_CONTEXT_CLIENT_VERSION\":\"", "\""))
            .unwrap_or(FALLBACK_VERSION)
            .to_owned();
        log::info!("music.youtube.com client {version}");
        Ok(Web { version, visitor_data, at: now_secs(), ..Default::default() })
    }

    /// The other visitor IDs this install has, to try when the one in use is refused.
    pub async fn spare_visitors(&self) -> Vec<String> {
        self.web.lock().await.as_ref().map(|w| w.spares.iter().map(|v| v.id.clone()).collect()).unwrap_or_default()
    }

    /// A spare ID got what the one in use was refused: it is the one in use from now on.
    pub async fn prefer_visitor(&self, id: &str) {
        let mut slot = self.web.lock().await;
        if let Some(w) = slot.as_mut()
            && w.promote(id, now_secs())
        {
            let _ = std::fs::write(&self.file, serde_json::to_vec(w).unwrap_or_default());
        }
    }

    /// A new visitor ID to try where every one known was refused, kept as a spare. `None`
    /// when one was asked for a short while ago (see `NEW_VISITOR_EVERY`), or the page
    /// can't be read.
    pub async fn new_visitor(&self) -> Option<String> {
        let now = now_secs();
        if now.saturating_sub(self.visitor_asked_at.load(Relaxed)) < NEW_VISITOR_EVERY {
            return None;
        }
        self.visitor_asked_at.store(now, Relaxed);
        let page = self.read_web().await.inspect_err(|e| log::warn!("couldn't read music.youtube.com for a new visitor ID: {e:#}")).ok()?;
        let mut slot = self.web.lock().await;
        let w = slot.as_mut()?;
        if page.visitor_data.is_empty() || page.visitor_data == w.visitor_data {
            return None;
        }
        w.spare(page.visitor_data.clone(), now);
        let _ = std::fs::write(&self.file, serde_json::to_vec(w).unwrap_or_default());
        Some(page.visitor_data)
    }

    /// An anonymous visitor ID (the visionOS player needs one too).
    pub async fn visitor_data(&self, fresh: bool) -> anyhow::Result<String> {
        let w = self.web(fresh).await;
        anyhow::ensure!(!w.visitor_data.is_empty(), "couldn't get a YouTube visitor ID");
        Ok(w.visitor_data)
    }

    /// POST `body` to `/youtubei/v1/<endpoint>`. `auth`: as the signed-in account, when
    /// there is one; otherwise anonymously as the visitor.
    pub async fn call(&self, endpoint: &str, body: Value, auth: bool) -> anyhow::Result<Value> {
        let account = if auth { self.account() } else { None };
        match self.call_once(endpoint, &body, account.as_deref(), false).await {
            Err(e) if account.is_none() && is_retryable(&e) => self.retry_anonymous(endpoint, &body, e).await,
            Err(e) if account.is_some() && is_refused(&e) => self.retry_signed_in(endpoint, &body, account.as_deref(), e).await,
            r => r,
        }
    }

    /// Like `call`, but a signed-in account is required.
    pub async fn call_signed_in(&self, endpoint: &str, body: Value) -> anyhow::Result<Value> {
        let account = self.account().ok_or_else(|| anyhow::anyhow!("sign in first"))?;
        self.call_as(endpoint, body, &account).await
    }

    /// Like `call_signed_in`, as the Google account's own channel whichever channel the
    /// app acts as.
    pub async fn call_as_google_account(&self, endpoint: &str, body: Value) -> anyhow::Result<Value> {
        let account = self.account().ok_or_else(|| anyhow::anyhow!("sign in first"))?;
        self.call_as(endpoint, body, &account.on_channel(None)).await
    }

    async fn call_as(&self, endpoint: &str, body: Value, account: &Session) -> anyhow::Result<Value> {
        match self.call_once(endpoint, &body, Some(account), false).await {
            Err(e) if is_refused(&e) => self.retry_signed_in(endpoint, &body, Some(account), e).await,
            r => r,
        }
    }

    /// Act as another of the signed-in account's channels from now on (`None`: its own),
    /// and save that. Only if requests still go as at `epoch`, when the channel was picked:
    /// another sign-in since has other channels. The new epoch.
    pub fn switch_channel(&self, page_id: Option<String>, epoch: u64) -> anyhow::Result<u64> {
        let mut slot = self.account.write().unwrap();
        anyhow::ensure!(self.epoch() == epoch, "The account changed meanwhile; pick the channel again");
        let next = slot.as_ref().ok_or_else(|| anyhow::anyhow!("sign in first"))?.on_channel(page_id);
        // Not switched unless it's kept: the next launch would be on the old channel.
        anyhow::ensure!(self.file.parent().is_some_and(|dir| next.save(dir)), "Couldn't save the channel choice");
        *slot = Some(Arc::new(next));
        Ok(self.epoch.fetch_add(1, Relaxed) + 1)
    }

    /// YouTube refuses the odd anonymous request (403) too, at random: the same one goes
    /// through a moment later, with the same visitor ID (a new one is refused as often).
    /// So send it again shortly, up to three times, and read music.youtube.com for a
    /// fresh visitor ID and client version only when the request itself looks stale
    /// (400) or for the last try. Reading the page (about 1 MB, one at a time) for every
    /// refusal held a whole transfer up.
    async fn retry_anonymous(&self, endpoint: &str, body: &Value, e: anyhow::Error) -> anyhow::Result<Value> {
        let mut last = e;
        for (i, wait) in [500, 1_500, 3_000].into_iter().enumerate() {
            let stale = last.downcast_ref::<ApiError>().is_some_and(|a| a.status == 400);
            let fresh = stale || i == 2;
            log::debug!("{endpoint}: {last:#}; trying again{}", if fresh { " with a fresh visitor ID" } else { "" });
            tokio::time::sleep(Duration::from_millis(wait + now_ms() % 300)).await;
            match self.call_once(endpoint, body, None, fresh).await {
                Err(e) if is_retryable(&e) => last = e,
                r => return r,
            }
        }
        Err(last)
    }

    /// YouTube refuses the odd signed-in request (403) and takes the same one a moment
    /// later. A refused request changed nothing, so it's safe to send again: up to three
    /// more times, 0.7, 2 and 4 s apart (a little jitter so parallel ones don't line up),
    /// as yt-dlp retries; longer only if they're all being refused (`refused`).
    async fn retry_signed_in(&self, endpoint: &str, body: &Value, account: Option<&Session>, e: anyhow::Error) -> anyhow::Result<Value> {
        let mut last = e;
        for wait in [700, 2_000, 4_000] {
            log::debug!("{endpoint}: {last:#}; trying again");
            tokio::time::sleep(Duration::from_millis(wait + now_ms() % 300)).await;
            match self.call_once(endpoint, body, account, false).await {
                Err(e) if is_refused(&e) => last = e,
                r => return r,
            }
        }
        Err(last)
    }

    async fn call_once(&self, endpoint: &str, body: &Value, account: Option<&Session>, fresh: bool) -> anyhow::Result<Value> {
        let mut web = self.web(fresh).await;
        if account.is_some() {
            self.wait_if_paused().await;
            self.take_in_replaced();
        }
        // The current cookies (another request may have taken new ones since), acting as
        // the channel this request was made for.
        let current = account.and_then(|a| {
            let c = self.account().filter(|c| c.same_login(a))?;
            Some(if c.channel() == a.channel() { c } else { Arc::new(c.on_channel(a.channel().map(str::to_owned))) })
        });
        let account = current.as_deref().or(account);
        // Signed in, the account's own visitor ID, as the site sends.
        if let Some(v) = account.and_then(|a| a.visitor_data.clone()) {
            web.visitor_data = v;
        }
        anyhow::ensure!(!self.unavailable.load(Relaxed), Unavailable);
        let mut payload = body.clone();
        payload["context"] = json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": web.version,
                "platform": "DESKTOP",
                "originalUrl": ORIGIN,
                "visitorData": web.visitor_data,
                "hl": "en",
                "gl": "US",
                "timeZone": self.tz.0,
                "utcOffsetMinutes": self.tz.1,
            },
            "request": {"useSsl": true},
            "user": {"lockedSafetyMode": false},
        });
        let mut req = crate::proxy::http()
            .post(format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("User-Agent", webmusic::UA)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", ORIGIN)
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", &web.version)
            .timeout(Duration::from_secs(15));
        if !web.visitor_data.is_empty() {
            req = req.header("X-Goog-Visitor-Id", &web.visitor_data);
        }
        req = match account {
            Some(a) => a.sign(req, ORIGIN)?,
            None => req.header("Cookie", CONSENT),
        };
        let resp = req.json(&payload).send().await?;
        if let Some(a) = account {
            self.keep(a, resp.headers().get_all("set-cookie").iter().filter_map(|c| c.to_str().ok()));
        }
        let status = resp.status();
        let text = resp.text().await?;
        if status.is_success() {
            if account.is_some() {
                self.refusals.store(0, Relaxed);
            }
        } else {
            let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_owned));
            let e = ApiError { status: status.as_u16(), msg: msg.unwrap_or_default() };
            if account.is_some() && is_throttled(&e) {
                self.refused(endpoint);
            }
            anyhow::bail!(e);
        }
        let v: Value = serde_json::from_str(&text)?;
        if account.is_some() && logged_out(&v) {
            log::warn!("{endpoint}: signed-in request answered as signed out");
            self.signed_out.store(true, Relaxed);
        }
        Ok(v)
    }

    /// GET `url` as the signed-in account, the way the web player sends its stats pings.
    pub async fn get_signed_in(&self, url: &str, query: &[(&str, &str)]) -> anyhow::Result<()> {
        let account = self.account().ok_or_else(|| anyhow::anyhow!("sign in first"))?;
        let req = crate::proxy::http()
            .get(url)
            .query(query)
            .header("User-Agent", webmusic::UA)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", ORIGIN)
            .timeout(Duration::from_secs(15));
        let resp = account.sign(req, ORIGIN)?.send().await?;
        self.keep(&account, resp.headers().get_all("set-cookie").iter().filter_map(|c| c.to_str().ok()));
        resp.error_for_status()?;
        Ok(())
    }

    /// Check a signed-in cookie with YouTube and read which account/channel it is for.
    pub async fn session_from_cookie(&self, cookie: &str) -> anyhow::Result<Session> {
        let resp = crate::proxy::http()
            .get("https://www.youtube.com/results?search_query=")
            .header("User-Agent", webmusic::UA)
            .header("Cookie", cookie)
            .timeout(Duration::from_secs(15))
            .send()
            .await?;
        // Checking the current session: keep what Google replaced while answering.
        if let Some(a) = self.account().filter(|a| a.cookie == cookie) {
            self.keep(&a, resp.headers().get_all("set-cookie").iter().filter_map(|c| c.to_str().ok()));
        }
        let html = resp.error_for_status()?.text().await?;
        anyhow::ensure!(html.contains("\"USER_SESSION_ID\":\""), NotSignedIn);
        // `datasyncId` is "<page>||<user>" for a brand channel and "<user>||" for the
        // account's own channel; requests for a brand channel name it in X-Goog-PageId.
        let page_id = between(&html, "\"datasyncId\":\"", "\"").and_then(|d| {
            let (page, user) = d.split_once("||")?;
            (!user.is_empty()).then(|| page.to_owned())
        });
        let session_index = between(&html, "\"SESSION_INDEX\":\"", "\"").and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut session = Session::new(cookie.to_owned(), session_index, page_id);
        session.visitor_data = between(&html, "\"VISITOR_DATA\":\"", "\"").filter(|v| !v.is_empty()).map(str::to_owned);
        Ok(session)
    }
}

/// youtube.com, loaded with the cookies, didn't show a signed-in page.
#[derive(Debug)]
pub struct NotSignedIn;

impl std::fmt::Display for NotSignedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("YouTube didn't recognise a signed-in session in those cookies")
    }
}

impl std::error::Error for NotSignedIn {}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Whether YouTube answered as signed out.
pub fn logged_out(v: &Value) -> bool {
    v["responseContext"]["serviceTrackingParams"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["params"].as_array().into_iter().flatten())
        .any(|p| p["key"] == "logged_in" && p["value"] == "0")
}

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub msg: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.status, self.msg.is_empty()) {
            (401, _) => f.write_str("YouTube Music signed this session out; sign in again"),
            (_, true) => write!(f, "YouTube Music returned HTTP {}", self.status),
            (_, false) => write!(f, "YouTube Music returned HTTP {}: {}", self.status, self.msg),
        }
    }
}

impl std::error::Error for ApiError {}

fn is_retryable(e: &anyhow::Error) -> bool {
    match e.downcast_ref::<ApiError>() {
        Some(a) => a.status == 400 || a.status == 403 || a.status == 429 || a.status >= 500,
        None => e.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_timeout() || r.is_connect()),
    }
}

/// Whether music.youtube.com is offered through `http`: its "not available in your
/// area" stub is a couple of KB, so a few KB of the page tell.
pub async fn offered_through(http: &reqwest::Client) -> bool {
    let Ok(mut resp) = http.get(ORIGIN).header("User-Agent", webmusic::UA).header("Cookie", CONSENT).timeout(Duration::from_secs(15)).send().await else {
        return false;
    };
    let mut head = Vec::new();
    while head.len() < 16 * 1024 {
        match resp.chunk().await {
            Ok(Some(b)) => head.extend_from_slice(&b),
            Ok(None) => return false,
            Err(_) => return false,
        }
    }
    resp.status().is_success()
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The text between `start` and the next `end`.
fn is_refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(is_throttled)
}

/// A 403 while YouTube limits requests comes with no message; one that says the caller
/// lacks permission (someone else's playlist, say) won't change by waiting.
fn is_throttled(e: &ApiError) -> bool {
    e.status == 403 && !e.msg.to_ascii_lowercase().contains("permission")
}

pub fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)?;
    Some(&s[i..i + j])
}

/// The system's IANA time zone and current UTC offset, sent with every request the
/// way the web client does (YouTube Music uses them for "Today", history and charts).
fn local_tz() -> (String, i32) {
    let name = localzone::get_local_zone().unwrap_or_else(|| "UTC".into());
    (name, utc_offset_minutes())
}

#[cfg(windows)]
pub(crate) fn utc_offset_minutes() -> i32 {
    #[repr(C)]
    struct SystemTime([u16; 8]);
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    unsafe extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    // SAFETY: a plain out-parameter struct with the documented layout.
    unsafe {
        let mut info: TimeZoneInformation = std::mem::zeroed();
        match GetTimeZoneInformation(&mut info) {
            1 => -(info.bias + info.standard_bias),
            2 => -(info.bias + info.daylight_bias),
            0 => -info.bias,
            _ => 0,
        }
    }
}

#[cfg(unix)]
pub(crate) fn utc_offset_minutes() -> i32 {
    // SAFETY: localtime_r fills the out-parameter from a valid time_t.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() { 0 } else { (tm.tm_gmtoff / 60) as i32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 3600;

    fn web(id: &str, made: u64) -> Web {
        Web { version: "1.0".into(), visitor_data: id.into(), at: made, visitor_at: made, spares: Vec::new() }
    }

    fn page(id: &str) -> Web {
        Web { version: "2.0".into(), visitor_data: id.into(), ..Default::default() }
    }

    fn ids(w: &Web) -> Vec<&str> {
        w.spares.iter().map(|v| v.id.as_str()).collect()
    }

    #[test]
    fn a_days_refresh_takes_the_new_version_and_keeps_the_visitor() {
        let now = 10 * DAY;
        let w = web("old", now - DAY - 1).renewed(page("new"), false, false, now);
        assert_eq!((w.version.as_str(), w.at), ("2.0", now), "the version is the page's");
        assert_eq!((w.visitor_data.as_str(), w.visitor_at), ("old", now - DAY - 1), "the visitor is the one YouTube knows");
        assert!(w.spares.is_empty(), "and the page's own is not kept");
    }

    #[test]
    fn a_refused_visitor_is_replaced_and_kept_as_a_spare() {
        let now = 10 * DAY;
        let w = web("old", now - 3 * DAY).renewed(page("new"), true, false, now);
        assert_eq!((w.visitor_data.as_str(), w.visitor_at), ("new", now));
        assert_eq!(w.spares, [Visitor { id: "old".into(), at: now - 3 * DAY }]);
    }

    #[test]
    fn a_file_from_before_dates_its_visitor_by_when_it_was_read() {
        let old: Web = serde_json::from_str(r#"{"version":"1.0","visitor_data":"old","at":777}"#).unwrap();
        assert_eq!(old.visitor_since(), 777);
        let w = old.renewed(page("new"), false, false, 777 + DAY + 5);
        assert_eq!((w.visitor_data.as_str(), w.visitor_at), ("old", 777));
    }

    #[test]
    fn a_very_old_visitor_or_none_at_all_takes_the_pages() {
        let now = 400 * DAY;
        let aged = web("old", now - VISITOR_KEPT - 1).renewed(page("new"), false, false, now);
        assert_eq!(aged.visitor_data, "new");
        assert!(aged.spares.is_empty(), "one kept too long is not a spare either");
        let none = web("", now - DAY).renewed(page("new"), false, false, now);
        assert_eq!((none.visitor_data.as_str(), none.visitor_at), ("new", now));
        assert!(none.spares.is_empty());
        // A page that gave no visitor leaves the one there is.
        assert_eq!(web("old", now - DAY).renewed(page(""), true, false, now).visitor_data, "old");
    }

    #[test]
    fn through_tor_every_address_gets_its_own_visitor_and_no_spares() {
        let now = 10 * DAY;
        let mut before = web("old", now - 600);
        before.spares = vec![Visitor { id: "older".into(), at: now - DAY }];
        let w = before.renewed(page("new"), false, true, now);
        assert_eq!(w.visitor_data, "new");
        assert!(w.spares.is_empty());
    }

    #[test]
    fn a_spare_that_passes_becomes_the_one_in_use() {
        let now = 10 * DAY;
        let mut w = web("flagged", now - DAY);
        w.spares = vec![Visitor { id: "trusted".into(), at: now - 9 * DAY }];
        assert!(w.promote("trusted", now));
        assert_eq!((w.visitor_data.as_str(), w.visitor_at), ("trusted", now - 9 * DAY));
        assert_eq!(w.spares, [Visitor { id: "flagged".into(), at: now - DAY }]);
        assert!(!w.promote("unknown", now), "only a spare can be promoted");
        assert_eq!(w.visitor_data, "trusted");
    }

    #[test]
    fn spares_are_tried_oldest_first_and_the_oldest_is_never_the_one_dropped() {
        let now = 100 * DAY;
        let mut w = web("in use", now - 5 * DAY);
        w.spare("a".into(), now - 50 * DAY);
        w.spare("b".into(), now - 2 * DAY);
        assert_eq!(ids(&w), ["a", "b"], "oldest first");
        // A new one takes the place of the youngest: the long-known one stays.
        w.spare("c".into(), now);
        assert_eq!(ids(&w), ["a", "c"]);
        // Never twice, never the one in use, never an empty one.
        w.spare("a".into(), now);
        w.spare("in use".into(), now);
        w.spare(String::new(), now);
        assert_eq!(ids(&w).len(), 2);
        assert!(!ids(&w).contains(&"in use") && !ids(&w).contains(&""));
        assert!(ids(&w).contains(&"c"));
    }

    #[test]
    fn stray_refusals_dont_pause_everything() {
        let api = Api::new(&std::env::temp_dir().join("ytm-rs-pause-test"));
        for _ in 0..5 {
            api.refused("search");
        }
        assert!(!api.limited(), "a few refusals only retry the requests refused");
        api.refused("search");
        assert!(api.limited(), "a long run pauses them all");
        let wait = api.paused_until.load(Relaxed) - now_ms();
        assert!((4_000..=5_000).contains(&wait), "{wait}");
        // Nothing past 40 s, however long it goes on.
        for _ in 0..10 {
            api.refused("search");
        }
        assert!(api.paused_until.load(Relaxed) - now_ms() <= 40_000);
        // Not permission errors.
        assert!(!is_throttled(&ApiError { status: 403, msg: "The caller does not have permission".into() }));
        assert!(is_throttled(&ApiError { status: 403, msg: String::new() }));
    }

    #[test]
    fn between_finds_ytcfg_values() {
        let html = r#"ytcfg.set({"INNERTUBE_CLIENT_VERSION":"1.20261006.10.00","VISITOR_DATA":"Cgt4eXo%3D"});"#;
        assert_eq!(between(html, "\"INNERTUBE_CLIENT_VERSION\":\"", "\""), Some("1.20261006.10.00"));
        assert_eq!(between(html, "\"VISITOR_DATA\":\"", "\""), Some("Cgt4eXo%3D"));
        assert_eq!(between(html, "\"MISSING\":\"", "\""), None);
    }
}
