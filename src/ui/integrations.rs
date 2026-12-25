//! Last.fm and ListenBrainz, the system media controls, the app icon, updates and the tray.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::{App, dev_var, notes, updatable};
use crate::scrobble::{Listen, Tell};

impl App {
    /// Tell Last.fm and ListenBrainz what's playing, and that it was listened to once it
    /// has played half its length or 4 minutes (songs under 30 s don't count; see
    /// `scrobble::counts`). Runs every frame, and while the app is away.
    pub(super) fn sync_scrobbles(&mut self) {
        self.take_connections();
        let listenbrainz = crate::listenbrainz::connected();
        if self.lastfm_user.is_none() && !listenbrainz {
            return;
        }
        let Some(t) = self.playing_track().filter(|_| self.playing() && !self.buffering) else { return };
        let pos = self.audio.status.position();
        let dur = Duration::from_millis(self.audio.status.duration_ms.load(Ordering::Relaxed));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
        let play = Listen {
            artist: t.artists.first().map(|a| a.name.clone()).unwrap_or_default(),
            track: t.title.clone(),
            album: t.album.as_ref().map(|a| a.name.clone()),
            duration: (!dur.is_zero()).then_some(dur.as_secs() as u32),
            timestamp: now - self.heard(pos).as_secs() as i64,
        };
        if play.artist.is_empty() {
            return;
        }
        if self.lastfm_user.is_some() {
            let (http, play) = (self.backend.http(), play.clone());
            match self.lastfm_told.next(self.generation, dur, pos) {
                Tell::NowPlaying => self.backend.spawn(async move { crate::lastfm::now_playing(&http, &play).await }),
                Tell::Listened => self.backend.spawn(async move { crate::lastfm::scrobble(&http, play).await }),
                Tell::Nothing => {}
            }
        }
        if listenbrainz {
            let http = self.backend.http();
            match self.listenbrainz_told.next(self.generation, dur, pos) {
                Tell::NowPlaying => self.backend.spawn(async move { crate::listenbrainz::now_playing(&http, &play).await }),
                Tell::Listened => self.backend.spawn(async move { crate::listenbrainz::listened(&http, play).await }),
                Tell::Nothing => {}
            }
        }
    }

    /// What a Last.fm sign-in or a ListenBrainz token check that was under way came to.
    fn take_connections(&mut self) {
        let result = self.lastfm_result.lock().unwrap().take();
        if let Some(r) = result {
            match r {
                Ok(name) => {
                    self.toast(format!("Scrobbling to Last.fm as {name}"));
                    self.lastfm_user = Some(name);
                    self.lastfm_told.forget();
                }
                Err(e) => self.toast(format!("Last.fm sign-in failed: {e}")),
            }
        }
        let result = self.listenbrainz_result.lock().unwrap_or_else(|e| e.into_inner()).take();
        match result {
            Some(Ok(name)) => {
                self.toast(format!("Sending your listens to ListenBrainz as {name}"));
                // The token is kept where the sign-ins are; the box has no more use for it.
                self.listenbrainz_token.clear();
                self.listenbrainz_error = None;
                self.listenbrainz_told.forget();
            }
            Some(Err(said)) => self.listenbrainz_error = Some(said),
            None => {}
        }
    }

    pub(super) fn lastfm_sign_in(&mut self) {
        if self.lastfm_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (busy, result, http, backend) = (self.lastfm_busy.clone(), self.lastfm_result.clone(), self.backend.http(), self.backend.clone());
        self.backend.spawn(async move {
            let r = crate::lastfm::sign_in(&http).await.map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            busy.store(false, Ordering::Relaxed);
            backend.wake();
        });
    }

    pub(super) fn lastfm_sign_out(&mut self) {
        crate::lastfm::sign_out();
        self.lastfm_user = None;
        self.lastfm_told.forget();
    }

    /// Check the token typed in Settings with ListenBrainz, and keep it if it is someone's.
    pub(super) fn listenbrainz_connect(&mut self) {
        if self.listenbrainz_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        self.listenbrainz_error = None;
        let (busy, result, http, backend, token) = (self.listenbrainz_busy.clone(), self.listenbrainz_result.clone(), self.backend.http(), self.backend.clone(), self.listenbrainz_token.clone());
        self.backend.spawn(async move {
            let r = crate::listenbrainz::connect(&http, &token).await;
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            busy.store(false, Ordering::Relaxed);
            backend.wake();
        });
    }

    pub(super) fn listenbrainz_disconnect(&mut self) {
        crate::listenbrainz::disconnect();
        self.listenbrainz_told.forget();
    }

    /// Update checks: shortly after launch, then every six hours. A downloaded update is
    /// only offered as a notice; nothing installs until the user restarts for it.
    pub(super) fn tick_updates(&mut self, ctx: &egui::Context, now: f64) {
        use crate::update::{State, Updater};
        if !crate::update::CONFIGURED {
            return;
        }
        if self.updater.is_none() {
            let c = ctx.clone();
            self.updater = Some(Updater::new(self.backend.data_dir(), move || c.request_repaint()));
        }
        let Some(u) = self.updater.clone() else { return };
        let due = match self.update_checked {
            None => now > 8.0,
            Some(t) => now - t > 6.0 * 3600.0 && !matches!(u.state(), State::Ready { .. } | State::Available { .. }),
        };
        let enabled = updatable() && dev_var("YTM_BACKGROUND").is_none_or(|_| dev_var("YTM_UPDATE_FORCE").is_some() || dev_var("YTM_UPDATE_FEED").is_some());
        if enabled && due {
            self.update_checked = Some(now);
            u.check();
        } else if enabled {
            // An idle app doesn't repaint on its own: wake up when the next check is due.
            let next = self.update_checked.map_or(8.0, |t| t + 6.0 * 3600.0);
            ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.5) + 0.1));
        }
        // A phone's download has arrived: hand it to the installer once, by itself.
        if let State::Fetched { version, url, apk } = u.state()
            && self.update_handed.as_deref() != Some(version.as_str())
        {
            self.update_handed = Some(version.clone());
            self.install_update(&version, &url, &apk);
        }
        if let State::Ready { version, .. } = u.state()
            && !self.update_announced
        {
            self.update_announced = true;
            self.notes_dialog = Some(notes::NotesDialog { version, ready: true });
        }
    }

    /// Downloaded playlists: shortly after launch and every six hours, ask for each one's
    /// songs as they are now, so the ones added since get downloaded (see `playlist_sync`).
    /// Not offline, and only when the setting is on.
    pub(super) fn tick_playlist_sync(&mut self, ctx: &egui::Context, now: f64) {
        if !self.sync_playlists {
            return;
        }
        if crate::playlist_sync::due(now, self.sync_checked) {
            if crate::platform::network() == crate::platform::Network::Offline {
                // Nothing to ask over; try again in a minute.
                ctx.request_repaint_after(Duration::from_secs(60));
                return;
            }
            self.sync_checked = Some(now);
            for kept in crate::downloads::kept_playlists() {
                self.backend.request(crate::backend::Req::SyncPlaylist { id: kept.id });
            }
        }
        // An idle app doesn't repaint on its own: wake up when the next look is due.
        let wait = (crate::playlist_sync::next_at(self.sync_checked) - now).max(1.0);
        ctx.request_repaint_after(Duration::from_secs_f64(wait.min(3600.0)));
    }

    /// Close the app so the downloaded update installs, then relaunch it.
    pub(super) fn restart_to_update(&mut self, ctx: &egui::Context) {
        self.restart_for_update = true;
        self.quit(ctx);
    }

    /// Close and start again, e.g. so a new proxy setting takes effect.
    pub(super) fn restart(&mut self, ctx: &egui::Context) {
        self.restart_app = true;
        self.quit(ctx);
    }

    /// Close the app for real, even with "Close to tray" on.
    pub(super) fn quit(&mut self, ctx: &egui::Context) {
        self.exiting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// "Close to tray": × hides the window behind a tray icon; the icon brings it
    /// back or quits. eframe keeps running `logic` while the window is hidden.
    pub(super) fn tray_window(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.close_to_tray && !self.exiting {
            let c = ctx.clone();
            match crate::tray::Tray::new(crate::appicon::get(self.app_icon), move || c.request_repaint()) {
                Ok(t) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    self.tray = Some(t);
                }
                // Without an icon there'd be no way back: just close.
                Err(e) => log::warn!("tray icon unavailable: {e:#}"),
            }
        }
        if self.tray.is_none() {
            return;
        }
        // The first click decides; the icon goes away with it.
        match crate::tray::take().into_iter().next() {
            Some(crate::tray::Cmd::Show) => self.show_window(ctx),
            Some(crate::tray::Cmd::Quit) => {
                self.tray = None;
                self.quit(ctx);
            }
            None => {}
        }
    }

    /// Bring the window back (from the tray, or minimized) and to the front.
    pub(super) fn show_window(&mut self, ctx: &egui::Context) {
        self.tray = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Download the media controls' cover through our own client, into a file.
    pub(super) fn fetch_media_cover(&self, video_id: String, url: String) {
        let (slot, b) = (self.media_cover.clone(), self.backend.clone());
        let dir = self.backend.data_dir().join("media-cover");
        self.backend.spawn(async move {
            let res = async {
                let bytes = b.http().get(&url).send().await?.error_for_status()?.bytes().await?;
                // A new name per song, so Windows doesn't show a cached older cover.
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir)?;
                let path = dir.join(format!("{video_id}.jpg"));
                std::fs::write(&path, &bytes)?;
                anyhow::Ok(path)
            }
            .await;
            match res {
                Ok(path) => {
                    *slot.lock().unwrap() = Some((video_id, format!("file://{}", path.display())));
                    b.wake();
                }
                Err(e) => log::debug!("media cover: {e:#}"),
            }
        });
    }
}

impl App {
    /// Hand a downloaded update to the phone's installer, which asks before installing.
    /// A phone that has not yet been told this app may install opens that setting first.
    pub(super) fn install_update(&mut self, version: &str, url: &str, apk: &std::path::Path) {
        match crate::platform::install_apk(apk) {
            Ok(()) => {}
            Err(e) if e == "allow" => self.toast(format!("Allow Aoto to install apps, then tap the update again to install {version}.")),
            Err(e) => {
                // The installer could not be started: the browser can still fetch it.
                log::warn!("update: couldn't start the installer: {e}");
                self.toast("Couldn't start the installer. Opening the download in your browser instead.");
                #[cfg(target_os = "android")]
                crate::platform::open_url(url);
                #[cfg(not(target_os = "android"))]
                let _ = url;
            }
        }
    }
}
