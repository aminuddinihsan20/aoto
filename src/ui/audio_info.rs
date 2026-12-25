//! Audio info: the path a song takes from its file to the ears, stage by stage, as the
//! player really does it (the track, its decoder, what is done to the sound, the
//! conversion to the output's rate, and the output itself).

use egui::{Sense, Ui, pos2, vec2};

use super::{App, m3, sheet};
use crate::material::{self, Type};

/// One stage of the path: its name and what there is to say about it.
#[derive(Debug, PartialEq)]
pub(super) struct Stage {
    pub title: &'static str,
    pub lines: Vec<String>,
}

/// What the path is made from: the stream's numbers, the listener's sound settings and
/// what the output said about itself. Only what the app knows: nothing here is guessed.
pub(super) struct Facts<'a> {
    pub stats: &'a crate::stream::Stats,
    /// Present for a lossless or addon stream: its mark and where it is from.
    pub info: Option<&'a crate::hires::Info>,
    pub gapless: bool,
    /// The equalizer's preset and each band's gain in dB, when it is switched on.
    pub eq: Option<(&'static str, [f32; crate::eq::BANDS.len()])>,
    /// The bass boost, 0 to 1 (with the equalizer on).
    pub bass: f32,
    pub spatial: Option<&'static str>,
    pub normalize: bool,
    pub speed: f32,
    pub keep_pitch: bool,
    /// Automix, or a crossfade of so many seconds.
    pub between: Option<String>,
    /// The phone's media volume as steps out of the most, where the output has steps.
    pub volume: Option<(u32, u32)>,
    /// What the sound is handed to ("AAudio").
    pub api: &'static str,
    /// The output's sample rate; 0 while none is open.
    pub output_rate: u32,
    /// The samples handed over: their bits and whether they are floats.
    pub output_format: Option<(u32, bool)>,
    pub buffer_ms: Option<u32>,
    /// The same buffer in frames, when the app asked for one.
    pub buffer_frames: Option<u32>,
    /// How far the equalizer turns everything down to make room for its boosts, in dB (0: not at all).
    pub preamp_db: f32,
    /// The rate the phone's own mixer runs at, where that is known to be the device's
    /// (the speaker, a wire); 0 where it isn't known.
    pub mixer_rate: u32,
    /// The rates and the deepest samples the device takes, as the phone lists them (empty, 0: it lists none).
    pub device_rates: Vec<u32>,
    pub device_bits: u32,
    /// What the phone says its output takes to play the sound (ms); 0 when it says nothing.
    pub device_delay_ms: u32,
    /// The system behind the output brings the sound to the device's rate itself (a
    /// phone): the rate stated is the one handed over, not always the device's.
    pub system_converts: bool,
    pub latency_ms: u32,
    /// The device: what kind it is and its name ("Bluetooth · Buds").
    pub device: String,
    pub bluetooth: bool,
    /// What the output does to a lossless song, where there is something to say.
    pub output_note: Option<&'static str>,
}

fn rate_text(hz: u32) -> String {
    if hz % 1000 == 0 { format!("{} kHz", hz / 1000) } else { format!("{:.1} kHz", hz as f64 / 1000.0) }
}

fn channels_text(n: u16) -> String {
    match n {
        1 => "Mono".to_owned(),
        2 => "Stereo".to_owned(),
        _ => format!("{n} channels"),
    }
}

/// A gain in dB with its sign: `+6`, `−2.5`, `0`.
fn db_text(db: f32) -> String {
    let rounded = (db * 10.0).round() / 10.0;
    let digits = if rounded.fract() == 0.0 { format!("{:.0}", rounded.abs()) } else { format!("{:.1}", rounded.abs()) };
    match rounded {
        r if r > 0.0 => format!("+{digits}"),
        r if r < 0.0 => format!("\u{2212}{digits}"),
        _ => "0".to_owned(),
    }
}

/// A band's frequency: `60 Hz`, `2.4 kHz`.
fn hz_text(hz: f32) -> String {
    if hz < 1000.0 {
        format!("{hz:.0} Hz")
    } else if (hz / 1000.0).fract() == 0.0 {
        format!("{:.0} kHz", hz / 1000.0)
    } else {
        format!("{:.1} kHz", hz / 1000.0)
    }
}

/// How far volume normalization turns this song down, in dB (a positive number), if it does.
fn normalized_by(f: &Facts) -> Option<f32> {
    f.stats.loudness_db.filter(|db| f.normalize && *db > 0.0)
}

/// Everything between the file and the output that changes the samples, by name. Empty:
/// what the output is handed is exactly what the file holds.
pub(super) fn changes(f: &Facts) -> Vec<String> {
    let s = f.stats;
    let mut all = Vec::new();
    if f.eq.is_some_and(|(_, bands)| bands.iter().any(|db| db.abs() > 0.05)) {
        all.push("equalizer".to_owned());
    }
    if f.eq.is_some() && f.bass > 0.005 {
        all.push("bass boost".to_owned());
    }
    if f.spatial.is_some() {
        all.push("spatial audio".to_owned());
    }
    if normalized_by(f).is_some() {
        all.push("volume normalization".to_owned());
    }
    if (f.speed - 1.0).abs() > 0.001 {
        all.push("speed".to_owned());
    }
    if f.output_rate != 0 && f.output_rate != s.sample_rate {
        all.push("resampling".to_owned());
    }
    all
}

/// The path, in the order the sound takes it.
/// Rates in a row, as a listener reads them: "44.1, 48 kHz".
fn rates_text(rates: &[u32]) -> String {
    let numbers: Vec<String> = rates.iter().map(|r| rate_text(*r).trim_end_matches(" kHz").to_owned()).collect();
    format!("{} kHz", numbers.join(", "))
}

/// The path, in the order the sound takes it. One fact to a line.
pub(super) fn stages(f: &Facts) -> Vec<Stage> {
    let s = f.stats;
    // The track: what the file or stream is.
    let mut what = vec![match s.container {
        Some(container) => format!("{} in {container}", s.codec),
        None => s.codec.clone(),
    }];
    what.push(channels_text(s.channels));
    // A lossless file's own bitrate is what its size says; a lossy stream has just the one.
    what.extend(s.file_kbps.or(s.bitrate_kbps).map(|k| format!("{k} kbps")));
    let mut track = vec![what.join(" · "), rate_text(s.sample_rate)];
    track.extend(s.bit_depth.map(|b| format!("{b}-bit")));
    track.push(match f.info {
        Some(i) if i.source.is_empty() => i.badge().to_owned(),
        Some(i) => format!("{} · {}", i.badge(), i.source),
        // No mark: a lossy file from the phone, or what YouTube Music streams.
        None => format!("Lossy · {}", s.origin.as_deref().unwrap_or("YouTube Music")),
    });
    track.push(if f.gapless { "Gapless: on".to_owned() } else { "Gapless: off".to_owned() });

    // The decoder: everything after it is 32-bit float.
    let decoder = vec![s.decoder.to_owned(), match s.bit_depth {
        Some(bits) => format!("{bits}-bit → 32-bit float"),
        None => "To 32-bit float".to_owned(),
    }];

    // To the output's rate first, when it is not the song's; everything after runs at that.
    let resample = if f.output_rate == 0 {
        vec!["No output is open".to_owned()]
    } else if f.output_rate == s.sample_rate {
        vec![format!("None: the output runs at {} too", rate_text(s.sample_rate))]
    } else {
        let (taps, cutoff) = crate::resample::described(s.sample_rate, f.output_rate);
        vec![
            format!("{} → {}", rate_text(s.sample_rate), rate_text(f.output_rate)),
            format!("Aoto's own, high quality: windowed sinc, {taps} taps"),
            format!("Cutoff: {cutoff}% · {} dB down outside the band", crate::resample::STOP_BAND_DB),
            "No delay".to_owned(),
        ]
    };
    let dsp_rate = if f.output_rate == 0 { s.sample_rate } else { f.output_rate };

    // What is done to the sound, at the output's rate.
    let mut dsp = vec![format!("{} · 32-bit float", rate_text(dsp_rate))];
    match f.eq {
        Some((preset, bands)) => {
            dsp.push(format!("Equalizer: {preset} · 7 bands, Q 1.0"));
            let band = |i: usize| format!("{} {}", hz_text(crate::eq::BANDS[i]), db_text(bands[i]));
            dsp.push((0..4).map(band).collect::<Vec<_>>().join(" · "));
            dsp.push((4..bands.len()).map(band).collect::<Vec<_>>().join(" · ") + " dB");
            if f.bass > 0.005 {
                dsp.push(format!("Bass boost: {:.0}% (a shelf at 100 Hz, {} dB)", f.bass * 100.0, db_text(f.bass * 9.0)));
            }
            if f.preamp_db > 0.05 {
                dsp.push(format!("Preamp: {} dB (room for the boost, so nothing clips)", db_text(-f.preamp_db)));
            } else {
                dsp.push("Preamp: 0 dB".to_owned());
            }
        }
        None => dsp.push("Equalizer: off".to_owned()),
    }
    dsp.push(match f.spatial {
        Some(level) => format!("Spatial audio: {level}"),
        None => "Spatial audio: off".to_owned(),
    });
    dsp.push(match (f.normalize, normalized_by(f)) {
        (false, _) => "Volume normalization: off".to_owned(),
        (true, Some(db)) => format!("Volume normalization: {} dB", db_text(-db)),
        (true, None) => "Volume normalization: on, this song is left as it is".to_owned(),
    });
    if (f.speed - 1.0).abs() > 0.001 {
        dsp.push(format!("Speed: {}, {}", crate::speed::label(f.speed), if f.keep_pitch { "pitch kept" } else { "pitch follows" }));
    }
    dsp.push(f.between.clone().unwrap_or_else(|| "Crossfade: off".to_owned()));
    dsp.push("No limiter: a boost turns the whole song down instead".to_owned());

    let mut volume = vec!["Aoto plays at full: the phone's volume does the rest".to_owned()];
    volume.extend(f.volume.filter(|(_, most)| *most > 0).map(|(now, most)| format!("Phone volume: {now} of {most}")));

    // Where the phone says something of the device's rate, that is said under the device.
    let device_states_rate = f.mixer_rate > 0 || f.bluetooth;
    let mut output = vec![f.api.to_owned()];
    if f.output_rate > 0 {
        output.push(match f.output_format {
            Some((bits, true)) => format!("{} · {bits}-bit float", rate_text(f.output_rate)),
            Some((bits, false)) => format!("{} · 32-bit float → {bits}-bit", rate_text(f.output_rate)),
            None => rate_text(f.output_rate),
        });
        output.extend(match (f.buffer_ms, f.buffer_frames) {
            (Some(ms), Some(frames)) => Some(format!("Buffer: {ms} ms ({frames} frames)")),
            (Some(ms), None) => Some(format!("Buffer: {ms} ms")),
            (None, _) => None,
        });
        output.push(format!("Latency: about {} ms", f.latency_ms));
        if f.system_converts && !device_states_rate {
            output.push("Opened at the song's own rate. If the device runs at another, Android converts it on the way there".to_owned());
        }
    }

    let mut device = vec![f.device.clone()];
    if f.bluetooth {
        device.push("Codec: the phone picks it (LDAC, aptX, AAC or SBC, as set in its Bluetooth settings). It works as usual; Aoto just can't read which one is in use".to_owned());
    }
    device.extend(f.output_note.map(str::to_owned));
    // Whether Android converts after the app, said outright where the phone states the rate.
    let android_converts = f.output_rate > 0 && f.mixer_rate > 0 && f.mixer_rate != f.output_rate;
    if f.output_rate > 0 && f.mixer_rate > 0 {
        device.push(if android_converts {
            format!("The phone mixes at {}: Android converts {} → {} here", rate_text(f.mixer_rate), rate_text(f.output_rate), rate_text(f.mixer_rate))
        } else {
            format!("The phone mixes at {} too: nothing is converted on the way", rate_text(f.mixer_rate))
        });
    } else if f.output_rate > 0 && f.bluetooth && f.system_converts {
        device.push("Runs at the rate set for Bluetooth on the phone. When the song's is another, Android converts it; Aoto can't read which rate that is".to_owned());
    }
    match (f.device_rates.is_empty(), f.device_bits) {
        (false, 0) => device.push(format!("Takes {}", rates_text(&f.device_rates))),
        (false, bits) => device.push(format!("Takes {} · up to {bits}-bit", rates_text(&f.device_rates))),
        (true, 0) => {}
        (true, bits) => device.push(format!("Takes up to {bits}-bit")),
    }
    if f.device_delay_ms > 0 {
        device.push(format!("Takes about {} ms to play, as the phone states it. The lyrics wait for it", f.device_delay_ms));
    }

    // What all of that comes to: is what is handed to the output still what the file holds?
    let changed = changes(f);
    let lossless = f.info.is_some_and(|i| i.lossless());
    let mut fidelity = vec![match (lossless, changed.is_empty()) {
        (true, true) => "Exact: the output is handed what the file holds".to_owned(),
        (true, false) => "Lossless file, changed on the way".to_owned(),
        (false, true) => "Lossy source, played as it is".to_owned(),
        (false, false) => "Lossy source, changed on the way".to_owned(),
    }];
    if !changed.is_empty() {
        fidelity.push(format!("Changed by: {}", changed.join(", ")));
    }
    // And how many times the sample rate is converted before the device, by whom.
    if f.output_rate > 0 {
        let by_aoto = f.output_rate != s.sample_rate;
        fidelity.push(if f.bluetooth && f.system_converts {
            // Over Bluetooth the phone doesn't state the link's rate: only the app's part is known.
            format!("Sample rate conversions: {} by Aoto. Android's, for Bluetooth, isn't known", if by_aoto { "1" } else { "none" })
        } else {
            match (by_aoto, android_converts) {
                (false, false) => "Sample rate conversions: none".to_owned(),
                (true, false) => "Sample rate conversions: 1, by Aoto".to_owned(),
                (false, true) => "Sample rate conversions: 1, by Android in the phone's mixer".to_owned(),
                (true, true) => "Sample rate conversions: 2, by Aoto and then by Android".to_owned(),
            }
        });
    }

    vec![
        Stage { title: "Track", lines: track },
        Stage { title: "Decoder", lines: decoder },
        Stage { title: "Resampler", lines: resample },
        Stage { title: "DSP", lines: dsp },
        Stage { title: "Volume", lines: volume },
        Stage { title: "Output", lines: output },
        Stage { title: "Output device", lines: device },
        Stage { title: "Fidelity", lines: fidelity },
    ]
}

/// The facts as the app has them now, once the decoder has said what it reads.
fn facts(app: &App) -> Option<(crate::stream::Stats, Option<crate::hires::Info>)> {
    let (_, stats) = app.stream_stats.as_ref()?;
    Some((stats.clone(), app.audio_info.as_ref().map(|(_, i)| i.clone())))
}

/// Dev hook: YTM_AUDIO_INFO opens the sheet, for screenshots.
pub(super) fn dev_hooks(app: &mut App) {
    app.audio_info_sheet = super::dev_var("YTM_AUDIO_INFO").is_some();
}

/// What the sound is handed to on this system.
fn api() -> &'static str {
    if cfg!(target_os = "android") { "AAudio (Android's low-latency output)" } else { "The system's audio output" }
}

pub(super) fn sheet(app: &mut App, ctx: &egui::Context) {
    let mut open = app.audio_info_sheet;
    let now = facts(app);
    let out = crate::playon::output();
    let lossless = now.as_ref().is_some_and(|(_, i)| i.as_ref().is_some_and(|i| i.lossless() && !i.atmos));
    // The path is longer than a short screen: it scrolls inside the sheet.
    let room = (ctx.content_rect().height() * 0.72 - 60.0).max(240.0);
    sheet::show(ctx, "audio-info", &mut open, |ui| {
        m3::sheet_header(ui, "Audio info", "From the file to your ears");
        let Some((stats, info)) = &now else {
            let m = material::scheme();
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            m3::text(ui, pos2(r.left() + 8.0, r.top() + 12.0), "Nothing is playing yet.", Type::BodyLarge, m.on_surface_variant, r.width() - 16.0);
            return;
        };
        let device = if out.name.is_empty() { out.detail().to_owned() } else { format!("{} · {}", out.detail(), out.name) };
        let between = if app.automix { Some("Automix between songs".to_owned()) } else { app.crossfade.then(|| format!("Crossfade: {} s", app.crossfade_secs)) };
        let status = &app.audio.status;
        let hardware = crate::playon::hardware();
        let f = Facts {
            stats,
            info: info.as_ref(),
            gapless: app.gapless,
            eq: app.eq.enabled.then(|| (app.eq.preset.name(), app.eq.bands())),
            bass: if app.eq.enabled { app.eq.bass } else { 0.0 },
            spatial: app.spatial.then(|| app.spatial_level.label()),
            normalize: app.normalize,
            speed: app.speed,
            keep_pitch: app.keep_pitch,
            between,
            volume: crate::platform::phone().then_some((out.volume, out.max_volume)),
            api: api(),
            output_rate: status.output_rate(),
            output_format: status.output_format(),
            buffer_ms: status.output_buffer_ms(),
            buffer_frames: status.output_buffer_frames(),
            preamp_db: if app.eq.enabled { crate::eq::Curve::new(&app.eq.settings(), status.output_rate().max(44_100)).headroom_db() } else { 0.0 },
            // The mixer's rate is the device's for the speaker and a wire; a Bluetooth
            // link and a USB device run at a rate of their own that Android doesn't state.
            mixer_rate: if matches!(out.kind, crate::playon::Kind::Phone | crate::playon::Kind::Wired) { hardware.mix_rate } else { 0 },
            device_rates: hardware.rates.clone(),
            device_bits: hardware.bits,
            device_delay_ms: crate::playon::output_delay_ms(),
            system_converts: cfg!(target_os = "android"),
            latency_ms: status.latency().as_millis() as u32,
            device,
            bluetooth: out.kind == crate::playon::Kind::Bluetooth,
            output_note: lossless.then(|| out.kind.lossless_note()).flatten(),
        };
        let all = stages(&f);
        egui::ScrollArea::vertical().max_height(room).show(ui, |ui| contents(ui, &all));
    });
    app.audio_info_sheet = open;
}

/// The stages down the sheet: a dot for each on a line that runs through them all.
fn contents(ui: &mut Ui, stages: &[Stage]) {
    let m = material::scheme();
    let w = ui.available_width();
    let text_left = 36.0;
    let mut dots = Vec::with_capacity(stages.len());
    for stage in stages {
        let title = m3::galley(ui, stage.title, Type::TitleMedium, m.on_surface, w - text_left - 8.0);
        let lines: Vec<_> = stage.lines.iter().map(|l| m3::galley_wrapped(ui, l, Type::BodyMedium, m.on_surface_variant, w - text_left - 8.0, 3)).collect();
        let height = title.size().y + lines.iter().map(|g| g.size().y).sum::<f32>() + 14.0;
        let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
        dots.push(pos2(rect.left() + 18.0, rect.top() + title.size().y / 2.0));
        let mut y = rect.top();
        ui.painter().galley(pos2(rect.left() + text_left, y), title.clone(), m.on_surface);
        y += title.size().y;
        for g in lines {
            let h = g.size().y;
            ui.painter().galley(pos2(rect.left() + text_left, y), g, m.on_surface_variant);
            y += h;
        }
    }
    // The line through the stages, then a dot on it at each.
    if let (Some(first), Some(last)) = (dots.first(), dots.last()) {
        ui.painter().line_segment([*first, *last], egui::Stroke::new(2.0, m.outline_variant));
    }
    let look = material::style();
    for (i, dot) in dots.iter().enumerate() {
        let fill = if i == 0 { look.accent } else { m.surface_container_highest };
        ui.painter().circle_filled(*dot, 7.0, fill);
        ui.painter().circle_stroke(*dot, 7.0, egui::Stroke::new(1.5, m.outline));
    }
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Stats;

    fn flac() -> Stats {
        Stats { codec: "FLAC".into(), bit_depth: Some(16), sample_rate: 44_100, channels: 2, bitrate_kbps: Some(1411), file_kbps: Some(966), container: None, decoder: "Symphonia", origin: None, loudness_db: None }
    }

    fn opus() -> Stats {
        Stats { codec: "Opus".into(), bit_depth: None, sample_rate: 48_000, channels: 2, bitrate_kbps: Some(133), file_kbps: Some(133), container: Some("WebM"), decoder: "Opus (built in)", origin: None, loudness_db: Some(5.2) }
    }

    /// Nothing switched on, into an output at 48 kHz.
    fn plain(stats: &Stats) -> Facts<'_> {
        Facts {
            stats,
            info: None,
            gapless: true,
            eq: None,
            bass: 0.0,
            spatial: None,
            normalize: false,
            speed: 1.0,
            keep_pitch: true,
            between: None,
            volume: Some((9, 15)),
            api: "AAudio",
            output_rate: 48_000,
            output_format: Some((32, true)),
            buffer_ms: Some(46),
            buffer_frames: Some(2048),
            preamp_db: 0.0,
            mixer_rate: 0,
            device_rates: Vec::new(),
            device_bits: 0,
            device_delay_ms: 0,
            system_converts: false,
            latency_ms: 56,
            device: "Wired".into(),
            bluetooth: false,
            output_note: None,
        }
    }

    fn lossless() -> crate::hires::Info {
        crate::probe::probe(b"fLaC").unwrap().info("This phone", 1, 0)
    }

    fn lines<'a>(stages: &'a [Stage], title: &str) -> &'a [String] {
        &stages.iter().find(|s| s.title == title).unwrap().lines
    }

    #[test]
    fn the_path_runs_in_the_order_the_sound_takes_it() {
        let s = flac();
        let titles: Vec<_> = stages(&plain(&s)).iter().map(|s| s.title).collect();
        // The song is brought to the output's rate first; the sound is changed at that rate.
        assert_eq!(titles, ["Track", "Decoder", "Resampler", "DSP", "Volume", "Output", "Output device", "Fidelity"]);
    }

    #[test]
    fn a_flac_file_states_its_own_bitrate_and_depth() {
        let s = flac();
        let info = lossless();
        let st = stages(&Facts { info: Some(&info), ..plain(&s) });
        assert_eq!(lines(&st, "Track"), ["FLAC · Stereo · 966 kbps", "44.1 kHz", "16-bit", "Lossless · This phone", "Gapless: on"]);
        assert_eq!(lines(&st, "Decoder"), ["Symphonia", "16-bit → 32-bit float"]);
    }

    #[test]
    fn a_youtube_stream_is_said_to_be_lossy() {
        let s = opus();
        let st = stages(&Facts { gapless: false, ..plain(&s) });
        assert_eq!(lines(&st, "Track"), ["Opus in WebM · Stereo · 133 kbps", "48 kHz", "Lossy · YouTube Music", "Gapless: off"]);
        assert_eq!(lines(&st, "Decoder"), ["Opus (built in)", "To 32-bit float"]);
    }

    #[test]
    fn a_lossy_file_from_the_phone_is_not_said_to_come_from_youtube() {
        let s = Stats { codec: "Vorbis".into(), container: Some("Ogg"), origin: Some("This phone".into()), bit_depth: None, ..flac() };
        assert_eq!(lines(&stages(&plain(&s)), "Track").iter().rev().nth(1).unwrap(), "Lossy · This phone");
    }

    #[test]
    fn the_resampler_is_named_with_its_kind_only_when_the_rates_differ() {
        let s = flac();
        assert_eq!(lines(&stages(&plain(&s)), "Resampler"), ["44.1 kHz → 48 kHz", "Aoto's own, high quality: windowed sinc, 96 taps", "Cutoff: 95% · 80 dB down outside the band", "No delay"]);
        assert_eq!(lines(&stages(&Facts { output_rate: 44_100, ..plain(&s) }), "Resampler"), ["None: the output runs at 44.1 kHz too"]);
        assert_eq!(lines(&stages(&Facts { output_rate: 0, ..plain(&s) }), "Resampler"), ["No output is open"]);
    }

    #[test]
    fn the_dsp_stage_says_what_is_off_and_details_what_is_on() {
        let s = flac();
        assert_eq!(
            lines(&stages(&plain(&s)), "DSP"),
            ["48 kHz · 32-bit float", "Equalizer: off", "Spatial audio: off", "Volume normalization: off", "Crossfade: off", "No limiter: a boost turns the whole song down instead"]
        );
        let bands = [6.0, 4.0, 1.5, 0.0, 0.0, -2.5, 0.0];
        let all = Facts { eq: Some(("Bass boost", bands)), bass: 0.5, preamp_db: 7.4, spatial: Some("Strong"), normalize: true, speed: 1.25, between: Some("Crossfade: 5 s".into()), ..plain(&s) };
        assert_eq!(
            lines(&stages(&all), "DSP"),
            [
                "48 kHz · 32-bit float",
                "Equalizer: Bass boost · 7 bands, Q 1.0",
                "60 Hz +6 · 150 Hz +4 · 400 Hz +1.5 · 1 kHz 0",
                "2.4 kHz 0 · 6 kHz \u{2212}2.5 · 15 kHz 0 dB",
                "Bass boost: 50% (a shelf at 100 Hz, +4.5 dB)",
                "Preamp: \u{2212}7.4 dB (room for the boost, so nothing clips)",
                "Spatial audio: Strong",
                "Volume normalization: on, this song is left as it is",
                "Speed: 1.25×, pitch kept",
                "Crossfade: 5 s",
                "No limiter: a boost turns the whole song down instead",
            ]
        );
    }

    #[test]
    fn normalization_says_by_how_much_it_turns_a_loud_song_down() {
        let s = opus();
        assert_eq!(lines(&stages(&Facts { normalize: true, ..plain(&s) }), "DSP")[3], "Volume normalization: \u{2212}5.2 dB");
        // A song quieter than the target is not turned up.
        let quiet = Stats { loudness_db: Some(-3.0), ..opus() };
        assert_eq!(lines(&stages(&Facts { normalize: true, ..plain(&quiet) }), "DSP")[3], "Volume normalization: on, this song is left as it is");
    }

    #[test]
    fn the_volume_and_the_output_say_what_they_are() {
        let s = flac();
        let st = stages(&plain(&s));
        assert_eq!(lines(&st, "Volume"), ["Aoto plays at full: the phone's volume does the rest", "Phone volume: 9 of 15"]);
        assert_eq!(lines(&st, "Output"), ["AAudio", "48 kHz · 32-bit float", "Buffer: 46 ms (2048 frames)", "Latency: about 56 ms"]);
        let ints = stages(&Facts { output_format: Some((16, false)), buffer_ms: None, buffer_frames: None, volume: None, ..plain(&s) });
        assert_eq!(lines(&ints, "Output"), ["AAudio", "48 kHz · 32-bit float → 16-bit", "Latency: about 56 ms"]);
        assert_eq!(lines(&ints, "Volume").len(), 1, "no steps to state on a desktop");
    }

    #[test]
    fn a_phone_owns_up_to_android_converting_after_the_app() {
        let s = flac();
        let st = stages(&Facts { system_converts: true, ..plain(&s) });
        assert_eq!(lines(&st, "Output").last().unwrap(), "Opened at the song's own rate. If the device runs at another, Android converts it on the way there");
        assert_eq!(lines(&stages(&plain(&s)), "Output").len(), 4);
    }

    #[test]
    fn the_device_says_where_android_converts_and_what_it_takes() {
        let s = flac();
        // A CD-rate song handed over as it is, on a phone whose mixer runs at 48 kHz.
        let phone = Facts { output_rate: 44_100, mixer_rate: 48_000, system_converts: true, device: "Phone speaker".into(), ..plain(&s) };
        let st = stages(&phone);
        assert_eq!(lines(&st, "Output device"), ["Phone speaker", "The phone mixes at 48 kHz: Android converts 44.1 kHz \u{2192} 48 kHz here"]);
        assert_eq!(lines(&st, "Fidelity").last().unwrap(), "Sample rate conversions: 1, by Android in the phone's mixer");
        assert!(!lines(&st, "Output").iter().any(|l| l.contains("If the device runs at another")), "said outright under the device instead");
        // The song at the mixer's own rate: nothing converts anywhere.
        let same = stages(&Facts { stats: &Stats { sample_rate: 48_000, ..flac() }, output_rate: 48_000, mixer_rate: 48_000, system_converts: true, ..plain(&s) });
        assert_eq!(lines(&same, "Output device")[1], "The phone mixes at 48 kHz too: nothing is converted on the way");
        assert_eq!(lines(&same, "Fidelity").last().unwrap(), "Sample rate conversions: none");
        // Both convert: the app to its output's rate, Android to the mixer's.
        let both = stages(&Facts { output_rate: 96_000, mixer_rate: 48_000, system_converts: true, ..plain(&s) });
        assert_eq!(lines(&both, "Fidelity").last().unwrap(), "Sample rate conversions: 2, by Aoto and then by Android");
        // What the device takes, as the phone lists it.
        let buds = Facts { device: "Bluetooth \u{b7} Buds".into(), bluetooth: true, system_converts: true, output_rate: 44_100, device_rates: vec![44_100, 48_000], device_bits: 16, ..plain(&s) };
        let st = stages(&buds);
        assert!(lines(&st, "Output device").contains(&"Takes 44.1, 48 kHz \u{b7} up to 16-bit".to_owned()), "{:?}", lines(&st, "Output device"));
        assert!(lines(&st, "Output device").iter().any(|l| l.starts_with("Runs at the rate set for Bluetooth")));
        assert_eq!(lines(&st, "Fidelity").last().unwrap(), "Sample rate conversions: none by Aoto. Android's, for Bluetooth, isn't known");
        let converted = stages(&Facts { output_rate: 48_000, ..buds });
        assert_eq!(lines(&converted, "Fidelity").last().unwrap(), "Sample rate conversions: 1 by Aoto. Android's, for Bluetooth, isn't known");
        // Nothing listed, nothing said.
        assert_eq!(lines(&stages(&plain(&s)), "Output device"), ["Wired"]);
        assert_eq!(lines(&stages(&Facts { device_bits: 24, ..plain(&s) }), "Output device"), ["Wired", "Takes up to 24-bit"]);
    }

    #[test]
    fn a_device_that_takes_its_time_says_how_long() {
        let s = flac();
        let st = stages(&Facts { device: "Bluetooth \u{b7} Buds".into(), bluetooth: true, device_delay_ms: 240, ..plain(&s) });
        assert_eq!(lines(&st, "Output device").last().unwrap(), "Takes about 240 ms to play, as the phone states it. The lyrics wait for it");
        assert_eq!(lines(&stages(&plain(&s)), "Output device"), ["Wired"], "nothing stated: nothing said");
    }

    #[test]
    fn a_bluetooth_device_owns_up_to_the_codec_being_unknown() {
        let s = flac();
        let st = stages(&Facts { device: "Bluetooth · Buds".into(), bluetooth: true, output_note: Some("Bluetooth compresses it."), ..plain(&s) });
        assert_eq!(lines(&st, "Output device"), ["Bluetooth · Buds", "Codec: the phone picks it (LDAC, aptX, AAC or SBC, as set in its Bluetooth settings). It works as usual; Aoto just can't read which one is in use", "Bluetooth compresses it."]);
        assert_eq!(lines(&stages(&plain(&s)), "Output device"), ["Wired"]);
    }

    #[test]
    fn fidelity_says_whether_the_output_gets_what_the_file_holds() {
        let s = flac();
        let info = lossless();
        // A lossless file, nothing switched on, an output at the song's own rate.
        let exact = Facts { info: Some(&info), output_rate: 44_100, ..plain(&s) };
        assert!(changes(&exact).is_empty());
        assert_eq!(lines(&stages(&exact), "Fidelity"), ["Exact: the output is handed what the file holds", "Sample rate conversions: none"]);
        // The same file into a 48 kHz output, with the equalizer on.
        let changed = Facts { info: Some(&info), eq: Some(("Vocal", [0.0, 0.0, 2.5, 4.0, 3.5, 1.0, -1.5])), ..plain(&s) };
        assert_eq!(lines(&stages(&changed), "Fidelity"), ["Lossless file, changed on the way", "Changed by: equalizer, resampling", "Sample rate conversions: 1, by Aoto"]);
        // A stream is lossy whatever is done to it.
        let stream = opus();
        assert_eq!(lines(&stages(&plain(&stream)), "Fidelity"), ["Lossy source, played as it is", "Sample rate conversions: none"]);
    }

    #[test]
    fn only_what_really_alters_the_samples_counts_as_a_change() {
        let s = opus();
        // A flat equalizer and normalization with nothing to turn down change nothing.
        let quiet = Stats { loudness_db: None, ..opus() };
        assert!(changes(&Facts { eq: Some(("Flat", [0.0; 7])), normalize: true, ..plain(&quiet) }).is_empty());
        let all = Facts { eq: Some(("Custom", [1.0; 7])), bass: 0.3, spatial: Some("Light"), normalize: true, speed: 0.75, output_rate: 44_100, ..plain(&s) };
        assert_eq!(changes(&all), ["equalizer", "bass boost", "spatial audio", "volume normalization", "speed", "resampling"]);
    }
}
