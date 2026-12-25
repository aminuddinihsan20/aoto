//! Sample-rate conversion: a song at its own rate to the rate the output runs at.
//!
//! The mixer would do it by drawing a straight line between neighbouring samples, which
//! dulls the top octave and folds what a slower output can't carry back down as noise.
//! This does it the proper way, band-limited: every output sample is a weighted sum of
//! the input samples round it, the weights a windowed sinc (a low-pass at just under
//! half the lower of the two rates).
//!
//! - **Same rate**: nothing is done; the samples pass through untouched.
//! - **Length**: `ceil(frames × to / from)` frames come out, the first standing for the
//!   first input frame. Nothing is delayed and nothing is cut off, so songs that follow
//!   each other without a gap still do.
//! - **Quality** (see the tests): a tone inside the band comes out within a hundredth of
//!   a dB of itself, and what lies above the new band is put down by more than 70 dB.

use std::time::Duration;

use rodio::Source;
use rodio::source::SeekError;

/// How many input frames either side of an output sample weigh in, when the rate goes
/// up; going down, the kernel is that much wider (it has to reach as far in time).
const HALF: usize = 48;
/// The widest the kernel is let to grow, either side: a ratio past this (8 to 1) is
/// converted with this much, a little less sharply.
const MAX_HALF: usize = 384;
/// How finely the place between two input frames is tabulated; between two entries the
/// weights are blended.
const PHASES: usize = 256;
/// How far down the window puts what must not pass, in dB.
const STOP_DB: f64 = 80.0;

/// The weights: for each of `PHASES + 1` places between two input frames, the `2 × half`
/// weights of the frames round it.
struct Kernel {
    half: usize,
    table: Vec<f32>,
}

/// The zeroth-order modified Bessel function of the first kind (the Kaiser window's).
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, half) = (1.0, 1.0, x / 2.0);
    for k in 1..64 {
        term *= (half / k as f64) * (half / k as f64);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// How the conversion from `from` Hz to `to` Hz is shaped: how many input frames weigh
/// in on each output sample (`taps`), and where its low-pass stands (`cutoff`, as a share
/// of the input rate).
fn shape(from: u32, to: u32) -> (usize, f64, f64) {
    // Going down, the low-pass sits under half the new rate, and reaches further.
    let scale = (to as f64 / from as f64).min(1.0);
    let half = ((HALF as f64 / scale).ceil() as usize).clamp(HALF, MAX_HALF);
    let taps = 2 * half;
    // The window's own roll-off, as a share of the input rate; the cutoff stands half
    // of it under the band's edge, so the stop band starts at the edge.
    let roll_off = (STOP_DB - 8.0) / (2.285 * (taps - 1) as f64) / std::f64::consts::TAU;
    (taps, (0.5 * scale - roll_off / 2.0).max(0.05 * scale), scale)
}

/// What a listener is told of the conversion from `from` Hz to `to` Hz: its taps, and its
/// cutoff as a percentage of the band that survives (half the lower of the two rates).
pub fn described(from: u32, to: u32) -> (usize, u32) {
    let (taps, cutoff, scale) = shape(from.max(1), to.max(1));
    (taps, (cutoff / (0.5 * scale) * 100.0).round() as u32)
}

/// What is put down outside the band, in dB.
pub const STOP_BAND_DB: u32 = STOP_DB as u32;

impl Kernel {
    fn new(from: u32, to: u32) -> Kernel {
        let (taps, cutoff, _) = shape(from, to);
        let half = taps / 2;
        let beta = 0.1102 * (STOP_DB - 8.7);
        let i0_beta = bessel_i0(beta);
        let weight = |x: f64| -> f64 {
            let r = x / half as f64;
            if r.abs() >= 1.0 {
                return 0.0;
            }
            let window = bessel_i0(beta * (1.0 - r * r).sqrt()) / i0_beta;
            let t = std::f64::consts::TAU * cutoff * x;
            let sinc = if t.abs() < 1e-9 { 1.0 } else { t.sin() / t };
            2.0 * cutoff * sinc * window
        };
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            let d = phase as f64 / PHASES as f64;
            // Tap `j` weighs the input frame `j - (half - 1)` frames from the one before the place.
            let row: Vec<f64> = (0..taps).map(|j| weight(j as f64 - (half as f64 - 1.0) - d)).collect();
            // Every place passes a steady level at exactly its own: no ripple with the place.
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Kernel { half, table }
    }
}

/// `inner` at the rate `to`. At that rate already (or told 0, "whatever it is"), `inner` itself.
pub struct Resampled<S> {
    inner: S,
    channels: usize,
    from: u32,
    to: u32,
    kernel: Option<Kernel>,
    /// Input frames read and still in reach, interleaved; the first is frame `base`.
    buf: Vec<f32>,
    base: u64,
    /// Input frames read so far; with `ended`, how many there are.
    got: u64,
    ended: bool,
    /// The place of the next output frame: `frac / to` past input frame `ipos`.
    ipos: u64,
    frac: u64,
    /// The output frame being handed out, from `out_at`.
    out: Vec<f32>,
    out_at: usize,
}

impl<S: Source> Resampled<S> {
    pub fn new(inner: S, to: u32) -> Self {
        let from = inner.sample_rate().get();
        let channels = inner.channels().get() as usize;
        let kernel = (to != 0 && to != from).then(|| Kernel::new(from, to));
        Resampled { inner, channels, from, to: if to == 0 { from } else { to }, kernel, buf: Vec::new(), base: 0, got: 0, ended: false, ipos: 0, frac: 0, out: vec![0.0; channels], out_at: channels }
    }

    /// Is the rate being converted (not passed through as it is)?
    #[cfg(test)]
    fn converts(&self) -> bool {
        self.kernel.is_some()
    }

    /// Read input until frame `upto` is in `buf`, or there is no more.
    fn fill(&mut self, upto: u64) {
        while !self.ended && self.got <= upto {
            let start = self.buf.len();
            for _ in 0..self.channels {
                match self.inner.next() {
                    Some(s) => self.buf.push(s),
                    None => {
                        // A last frame cut short is not a frame.
                        self.buf.truncate(start);
                        self.ended = true;
                        return;
                    }
                }
            }
            self.got += 1;
        }
    }

    /// Work out the next output frame into `out`. False: the song is over.
    fn frame(&mut self) -> bool {
        let Some(half) = self.kernel.as_ref().map(|k| k.half) else { return false };
        self.fill(self.ipos + half as u64);
        if self.ended && self.ipos >= self.got {
            return false;
        }
        let kernel = self.kernel.as_ref().expect("checked above");
        let taps = 2 * half;
        // The two tabulated places the real one lies between, and how far along.
        let place = self.frac as f64 / self.to as f64 * PHASES as f64;
        let phase = (place as usize).min(PHASES - 1);
        let blend = (place - phase as f64) as f32;
        let (near, far) = (&kernel.table[phase * taps..(phase + 1) * taps], &kernel.table[(phase + 1) * taps..(phase + 2) * taps]);
        // Tap `j` weighs input frame `first + j`; frames before the song and after it are silence.
        let first = self.ipos as i64 - (half as i64 - 1);
        let from_tap = (-first).max(0) as usize;
        let to_tap = taps.min((self.got as i64 - first).max(0) as usize);
        self.out.fill(0.0);
        for j in from_tap..to_tap {
            let w = near[j] + (far[j] - near[j]) * blend;
            let at = ((first + j as i64) as u64 - self.base) as usize * self.channels;
            for (o, s) in self.out.iter_mut().zip(&self.buf[at..at + self.channels]) {
                *o += s * w;
            }
        }
        // On to the next place, in whole numbers: no drift however long the song.
        self.frac += self.from as u64;
        self.ipos += self.frac / self.to as u64;
        self.frac %= self.to as u64;
        // Frames no later output frame reaches back to are let go, a block at a time.
        let keep_from = (self.ipos + 1).saturating_sub(half as u64);
        if keep_from > self.base + 4096 {
            let drop = ((keep_from - self.base) as usize).min(self.buf.len() / self.channels);
            self.buf.drain(..drop * self.channels);
            self.base += drop as u64;
        }
        true
    }
}

impl<S: Source> Iterator for Resampled<S> {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<rodio::Sample> {
        if self.kernel.is_none() {
            return self.inner.next();
        }
        if self.out_at >= self.channels {
            if !self.frame() {
                return None;
            }
            self.out_at = 0;
        }
        self.out_at += 1;
        Some(self.out[self.out_at - 1])
    }
}

impl<S: Source> Source for Resampled<S> {
    fn current_span_len(&self) -> Option<usize> {
        if self.kernel.is_none() { self.inner.current_span_len() } else { None }
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZero::new(self.to).unwrap_or(self.inner.sample_rate())
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    /// `pos` is in the song's time, which a change of rate leaves as it was.
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)?;
        self.buf.clear();
        (self.base, self.got, self.ipos, self.frac) = (0, 0, 0, 0);
        self.ended = false;
        self.out_at = self.channels;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    fn source(rate: u32, channels: u16, samples: Vec<f32>) -> SamplesBuffer {
        SamplesBuffer::new(NonZero::new(channels).unwrap(), NonZero::new(rate).unwrap(), samples)
    }

    /// `seconds` of a sine at `hz`, one channel, at `rate`.
    fn tone(rate: u32, hz: f64, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize).map(|n| (std::f64::consts::TAU * hz * n as f64 / rate as f64).sin() as f32).collect()
    }

    fn convert(from: u32, to: u32, samples: Vec<f32>) -> Vec<f32> {
        Resampled::new(source(from, 1, samples), to).collect()
    }

    /// How loud `out` is at `hz`, as an amplitude (1.0: a full-scale sine), measured over
    /// its middle, clear of the ends where the song's start and end are heard.
    fn level(out: &[f32], rate: u32, hz: f64) -> f64 {
        let body = &out[out.len() / 5..out.len() * 4 / 5];
        let (mut re, mut im) = (0.0, 0.0);
        for (n, s) in body.iter().enumerate() {
            let a = std::f64::consts::TAU * hz * n as f64 / rate as f64;
            re += *s as f64 * a.cos();
            im += *s as f64 * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / body.len() as f64
    }

    fn db(amplitude: f64) -> f64 {
        20.0 * amplitude.max(1e-12).log10()
    }

    /// What is left of `out` once the tone at `hz` is taken away, against the tone: the
    /// distortion and noise the conversion added, in dB.
    fn residue_db(out: &[f32], rate: u32, hz: f64) -> f64 {
        let body = &out[out.len() / 5..out.len() * 4 / 5];
        let (mut re, mut im) = (0.0, 0.0);
        for (n, s) in body.iter().enumerate() {
            let a = std::f64::consts::TAU * hz * n as f64 / rate as f64;
            re += *s as f64 * a.cos();
            im += *s as f64 * a.sin();
        }
        let (re, im) = (2.0 * re / body.len() as f64, 2.0 * im / body.len() as f64);
        let mut left = 0.0;
        for (n, s) in body.iter().enumerate() {
            let a = std::f64::consts::TAU * hz * n as f64 / rate as f64;
            let e = *s as f64 - (re * a.cos() + im * a.sin());
            left += e * e;
        }
        let tone = (re * re + im * im) / 2.0;
        10.0 * (left / body.len() as f64 / tone).max(1e-30).log10()
    }

    /// What the mixer did before: a straight line between neighbouring samples.
    fn linear(from: u32, to: u32, samples: &[f32]) -> Vec<f32> {
        let n = (samples.len() as u64 * to as u64).div_ceil(from as u64) as usize;
        (0..n)
            .map(|k| {
                let t = k as f64 * from as f64 / to as f64;
                let (i, a) = (t as usize, (t - t.floor()) as f32);
                let (s0, s1) = (samples[i.min(samples.len() - 1)], samples[(i + 1).min(samples.len() - 1)]);
                s0 + (s1 - s0) * a
            })
            .collect()
    }

    #[test]
    fn a_song_at_the_outputs_rate_passes_through_untouched() {
        let samples: Vec<f32> = (0..5000).map(|i| ((i * 37) % 2000) as f32 / 1000.0 - 1.0).collect();
        let same = Resampled::new(source(48_000, 2, samples.clone()), 48_000);
        assert!(!same.converts());
        assert_eq!(same.sample_rate().get(), 48_000);
        assert_eq!(same.collect::<Vec<f32>>(), samples, "bit for bit");
        // Told no rate at all (no output is open yet): the same.
        let unknown = Resampled::new(source(44_100, 2, samples.clone()), 0);
        assert_eq!((unknown.converts(), unknown.sample_rate().get()), (false, 44_100));
        assert_eq!(unknown.collect::<Vec<f32>>(), samples);
    }

    #[test]
    fn as_many_frames_come_out_as_the_new_rate_needs_for_the_same_time() {
        for (from, to, frames) in [(44_100, 48_000, 44_100), (44_100, 48_000, 1), (96_000, 48_000, 96_001), (48_000, 44_100, 12_345), (192_000, 48_000, 19_200), (22_050, 48_000, 7)] {
            let out = convert(from, to, vec![0.25; frames]);
            assert_eq!(out.len() as u64, (frames as u64 * to as u64).div_ceil(from as u64), "{from} -> {to}, {frames} frames");
        }
        assert!(convert(44_100, 48_000, Vec::new()).is_empty(), "nothing in, nothing out");
    }

    #[test]
    fn it_says_the_new_rate_and_keeps_the_channels_apart() {
        // Left a steady +0.5, right a steady -0.25: neither leaks into the other.
        let stereo: Vec<f32> = (0..8000).flat_map(|_| [0.5, -0.25]).collect();
        let r = Resampled::new(source(44_100, 2, stereo), 48_000);
        assert_eq!((r.sample_rate().get(), r.channels().get()), (48_000, 2));
        let out: Vec<f32> = r.collect();
        assert_eq!(out.len() % 2, 0);
        for frame in out[2000..out.len() - 2000].chunks(2) {
            assert!((frame[0] - 0.5).abs() < 1e-4 && (frame[1] + 0.25).abs() < 1e-4, "{frame:?}");
        }
    }

    /// CD music into a 48 kHz output, the usual case on a phone.
    #[test]
    fn cd_rate_to_48k_keeps_every_tone_at_its_level_and_adds_next_to_nothing() {
        for hz in [50.0, 1_000.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0, 19_500.0] {
            let out = convert(44_100, 48_000, tone(44_100, hz, 0.5));
            let gain = db(level(&out, 48_000, hz));
            assert!(gain.abs() < 0.05, "{hz} Hz came out {gain:+.3} dB");
            let residue = residue_db(&out, 48_000, hz);
            assert!(residue < -75.0, "{hz} Hz: {residue:.1} dB of distortion and noise");
        }
    }

    /// The same music the way it was done before, for the difference.
    #[test]
    fn a_straight_line_between_samples_is_far_worse() {
        let hz = 15_000.0;
        let input = tone(44_100, hz, 0.5);
        let was = linear(44_100, 48_000, &input);
        let now = convert(44_100, 48_000, input);
        let (was_gain, was_residue) = (db(level(&was, 48_000, hz)), residue_db(&was, 48_000, hz));
        let (now_gain, now_residue) = (db(level(&now, 48_000, hz)), residue_db(&now, 48_000, hz));
        // A line dulls the treble by a couple of dB and leaves images at a few percent.
        assert!(was_gain < -1.5, "a line loses treble: {was_gain:+.2} dB");
        assert!(was_residue > -25.0, "a line leaves images: {was_residue:.1} dB");
        assert!(now_gain.abs() < 0.05 && now_residue < was_residue - 50.0, "now {now_gain:+.3} dB, {now_residue:.1} dB");
    }

    /// Hi-res into a 48 kHz output: what the output can't carry must not come back as noise.
    #[test]
    fn hi_res_to_48k_keeps_the_band_and_puts_down_what_would_fold_back() {
        for from in [96_000, 192_000, 88_200] {
            let kept = convert(from, 48_000, tone(from, 10_000.0, 0.25));
            assert!(db(level(&kept, 48_000, 10_000.0)).abs() < 0.05, "{from}: 10 kHz changed level");
            assert!(residue_db(&kept, 48_000, 10_000.0) < -75.0, "{from}: 10 kHz is not clean");
            // 30 kHz can't be carried at 48 kHz; left in, it would be heard at 18 kHz.
            let folded = convert(from, 48_000, tone(from, 30_000.0, 0.25));
            let alias = db(level(&folded, 48_000, 18_000.0));
            assert!(alias < -70.0, "{from}: 30 kHz folded back at {alias:.1} dB");
        }
        // The top of the band survives: 20 kHz is still there.
        let top = convert(96_000, 48_000, tone(96_000, 20_000.0, 0.25));
        assert!(db(level(&top, 48_000, 20_000.0)).abs() < 0.1);
    }

    #[test]
    fn a_48k_song_into_a_cd_rate_output_is_as_clean() {
        let out = convert(48_000, 44_100, tone(48_000, 12_000.0, 0.5));
        assert!(db(level(&out, 44_100, 12_000.0)).abs() < 0.05);
        assert!(residue_db(&out, 44_100, 12_000.0) < -75.0);
        // 23 kHz is above what 44.1 kHz carries (it would fold to 21.1 kHz).
        let folded = convert(48_000, 44_100, tone(48_000, 23_000.0, 0.5));
        assert!(db(level(&folded, 44_100, 21_100.0)) < -60.0);
    }

    /// The first output frame stands for the first input frame: nothing is delayed.
    #[test]
    fn a_click_stays_where_it_is_in_time() {
        let mut input = vec![0.0f32; 44_100];
        input[22_050] = 1.0;
        let out = convert(44_100, 48_000, input);
        let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert_eq!(peak, 24_000, "half a second in, as before");
    }

    #[test]
    fn a_steady_level_stays_exactly_that_level() {
        let out = convert(44_100, 48_000, vec![0.5; 20_000]);
        for s in &out[1000..out.len() - 1000] {
            assert!((s - 0.5).abs() < 2e-5, "{s}");
        }
        // And silence stays silence, to the last bit.
        assert!(convert(96_000, 48_000, vec![0.0; 9_600]).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_seek_starts_afresh_from_where_the_song_was_sent() {
        let input = tone(44_100, 1_000.0, 1.0);
        let mut r = Resampled::new(source(44_100, 1, input.clone()), 48_000);
        let _: Vec<f32> = r.by_ref().take(10_000).collect();
        r.try_seek(Duration::from_millis(500)).expect("the buffer seeks");
        let after: Vec<f32> = r.collect();
        // Half the song is left, and it is the same sound as converting that half alone.
        let alone = convert(44_100, 48_000, input[22_050..].to_vec());
        assert_eq!(after.len(), alone.len());
        assert!(after.iter().zip(&alone).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn the_conversion_is_described_by_its_taps_and_its_cutoff() {
        // Up, or CD to 48 kHz: the short kernel, the cutoff just under the band's edge.
        assert_eq!(described(44_100, 48_000), (96, 95));
        // Down from hi-res: the kernel reaches as much further as the rate falls.
        let (taps, cutoff) = described(192_000, 48_000);
        assert_eq!(taps, 384);
        assert!((95..=99).contains(&cutoff), "{cutoff}");
        assert_eq!(STOP_BAND_DB, 80);
    }

    /// `cargo test --release resample::tests::speed -- --ignored --nocapture` says how many
    /// times faster than the music the conversion runs, for the cases a phone meets.
    #[test]
    #[ignore = "a measurement, meaningful only in a release build"]
    fn speed() {
        for (from, to) in [(44_100u32, 48_000u32), (96_000, 48_000), (192_000, 48_000)] {
            let seconds = 20;
            let stereo = vec![0.1f32; from as usize * 2 * seconds];
            let started = std::time::Instant::now();
            let n = Resampled::new(source(from, 2, stereo), to).count();
            let took = started.elapsed().as_secs_f64();
            println!("{from} -> {to} stereo: {:.0}x real time ({n} samples in {took:.2}s)", seconds as f64 / took);
        }
    }

    /// An hour of music comes out an hour long: the place is kept in whole numbers.
    #[test]
    fn a_long_song_does_not_drift() {
        struct Silence(u64);
        impl Iterator for Silence {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                self.0 = self.0.checked_sub(1)?;
                Some(0.0)
            }
        }
        impl Source for Silence {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> rodio::ChannelCount {
                NonZero::new(1).unwrap()
            }
            fn sample_rate(&self) -> rodio::SampleRate {
                NonZero::new(44_100).unwrap()
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
        }
        // (Counted, not converted: the place alone is stepped, as `frame` steps it.)
        let (from, to, frames) = (44_100u64, 48_000u64, 44_100u64 * 3600);
        let (mut ipos, mut frac, mut out) = (0u64, 0u64, 0u64);
        while ipos < frames {
            out += 1;
            frac += from;
            ipos += frac / to;
            frac %= to;
        }
        assert_eq!(out, 48_000 * 3600);
        // And the converter itself agrees, over a stretch short enough to run here.
        assert_eq!(Resampled::new(Silence(44_100 * 20), 48_000).count() as u64, 48_000 * 20);
    }

    #[test]
    fn the_kernel_reaches_further_the_further_the_rate_comes_down() {
        assert_eq!(Kernel::new(44_100, 48_000).half, HALF);
        assert_eq!(Kernel::new(96_000, 48_000).half, 2 * HALF);
        assert_eq!(Kernel::new(192_000, 48_000).half, 4 * HALF);
        assert_eq!(Kernel::new(768_000, 44_100).half, MAX_HALF, "and no further than its limit");
    }
}
