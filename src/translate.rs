//! Romanization and translation of lyric lines, the way the better-lyrics extension gets
//! them (translation.ts): Unison's translate endpoint first, which answers both at once,
//! then Google Translate's keyless `gtx` endpoint for whatever is still missing. Lyrics
//! that ship their own (Apple-style TTML) use those instead; see the renderer.
//! Results are cached on disk per song, source and target language.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const UNISON_TRANSLATE: &str = "https://unison.betterlyrics.org/translate";
/// Same API under two client IDs. Google sometimes answers the first with a 429
/// "automated queries" page for a while; the Chrome dictionary extension's client
/// keeps working when it does.
const ENDPOINTS: [(&str, &str); 2] = [
    ("https://translate.googleapis.com/translate_a/single", "gtx"),
    ("https://clients5.google.com/translate_a/single", "dict-chrome-ex"),
];
const BATCH_SEPARATOR: &str = "\n\n;\n\n";

/// Per-line extras, index-aligned with the lines they were asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Extras {
    pub roman: Vec<Option<String>>,
    pub trans: Vec<Option<String>>,
    /// Everything asked for was answered. False: a service refused or was out of reach
    /// (they limit how often they are asked), so what is missing may come at another try.
    /// Only a complete answer is kept on disk, so one read back from there is complete.
    #[serde(default = "complete")]
    pub complete: bool,
}

fn complete() -> bool {
    true
}

impl Extras {
    /// How many lines have a translation, and how many a romanization.
    pub fn filled(&self) -> usize {
        self.trans.iter().flatten().count() + self.roman.iter().flatten().count()
    }
}

/// The waits before asking again for a translation that came back incomplete (seconds):
/// the services' limits pass in about this long. After the last, the song stays as it is.
pub const RETRY_AFTER: [f64; 3] = [12.0, 40.0, 120.0];

/// How long to wait before asking again, after an answer that was `complete` or not and
/// `tries` askings-again so far. `None`: no more asking (it is complete, or it was tried enough).
pub fn retry_after(tries: usize, complete: bool) -> Option<f64> {
    if complete { None } else { RETRY_AFTER.get(tries).copied() }
}

pub struct Client {
    http: reqwest::Client,
    dir: PathBuf,
}

impl Client {
    pub fn new(http: reqwest::Client, data_dir: &Path) -> Self {
        Self { http, dir: data_dir.join("translations") }
    }

    /// Romanization (non-Latin lines only) and translation into `target` for `lines`.
    /// `cache_key` names the song and source; `lang` is the language the lyrics say they're in.
    pub async fn extras(&self, cache_key: &str, lines: &[String], lang: Option<&str>, target: &str) -> Option<Extras> {
        let file = self.dir.join(format!("{}.json", safe_name(&format!("{cache_key}_{target}"))));
        if let Some(e) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Extras>(&b).ok())
            && e.roman.len() == lines.len()
        {
            return Some(e);
        }
        // Distinct non-empty lines only; choruses repeat.
        let mut uniq: Vec<&str> = Vec::new();
        for l in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty() && *l != "♪") {
            if !uniq.contains(&l) {
                uniq.push(l);
            }
        }
        if uniq.is_empty() {
            return None;
        }
        let mut roman: Vec<Option<String>> = vec![None; uniq.len()];
        let mut trans: Vec<Option<String>> = vec![None; uniq.len()];
        let mut complete = true;
        // Unison refusing matters only when Google isn't asked for the rest (see below).
        let mut unison_failed = false;

        match self.unison(&uniq, lang, target).await {
            Ok(rows) => {
                for (i, (t, r)) in rows.into_iter().enumerate() {
                    if let Some(t) = t.filter(|t| !t.eq_ignore_ascii_case(uniq[i])) {
                        trans[i] = Some(t);
                    }
                    if let Some(r) = r.filter(|r| non_latin(uniq[i]) && !r.eq_ignore_ascii_case(uniq[i])) {
                        roman[i] = Some(r);
                    }
                }
            }
            Err(e) => {
                unison_failed = true;
                log::info!("unison translate: {e:#}");
            }
        }

        // Google for the rest.
        let need_roman: Vec<usize> = (0..uniq.len()).filter(|&i| roman[i].is_none() && non_latin(uniq[i])).collect();
        if !need_roman.is_empty() {
            let texts: Vec<&str> = need_roman.iter().map(|&i| uniq[i]).collect();
            let rl = romanization_language(lang, &texts);
            match self.romanize(&texts, &rl).await {
                Ok(out) => {
                    for (k, &i) in need_roman.iter().enumerate() {
                        roman[i] = out.get(k).cloned().flatten().filter(|r| !r.eq_ignore_ascii_case(uniq[i]));
                    }
                }
                Err(e) => {
                    complete = false;
                    log::warn!("romanization failed: {e:#}");
                }
            }
        }
        let need_trans: Vec<usize> = (0..uniq.len()).filter(|&i| trans[i].is_none()).collect();
        if !need_trans.is_empty() && lang.is_none_or(|l| !same_lang(l, target) || need_trans.iter().any(|&i| non_latin(uniq[i]))) {
            // Non-Latin lines first, like the extension, so one language leads detection.
            let mut order = need_trans.clone();
            order.sort_by_key(|&i| !non_latin(uniq[i]));
            let texts: Vec<&str> = order.iter().map(|&i| uniq[i]).collect();
            match self.translate(&texts, target).await {
                Ok(out) => {
                    for (k, &i) in order.iter().enumerate() {
                        trans[i] = out.get(k).cloned().flatten().filter(|t| !t.eq_ignore_ascii_case(uniq[i]));
                    }
                }
                Err(e) => {
                    complete = false;
                    log::warn!("translation failed: {e:#}");
                }
            }
        } else if !need_trans.is_empty() && unison_failed {
            // Nobody was asked after all: not an answer to keep.
            complete = false;
        }

        let pick = |table: &[Option<String>], l: &str| uniq.iter().position(|u| *u == l.trim()).and_then(|i| table[i].clone());
        let e = Extras { roman: lines.iter().map(|l| pick(&roman, l)).collect(), trans: lines.iter().map(|l| pick(&trans, l)).collect(), complete };
        if complete {
            let _ = std::fs::create_dir_all(&self.dir);
            let _ = std::fs::write(&file, serde_json::to_vec(&e).unwrap_or_default());
        }
        Some(e)
    }

    /// Unison answers translation and romanization for every line in one request.
    async fn unison(&self, lines: &[&str], lang: Option<&str>, target: &str) -> anyhow::Result<Vec<(Option<String>, Option<String>)>> {
        let mut body = serde_json::json!({ "lines": lines, "to": target });
        if let Some(l) = lang {
            body["from"] = l.into();
        }
        let v: Value = self.http.post(UNISON_TRANSLATE).json(&body).timeout(Duration::from_secs(15)).send().await?.error_for_status()?.json().await?;
        let rows = v["lines"].as_array().ok_or_else(|| anyhow::anyhow!("{}", v["error"].as_str().unwrap_or("no lines")))?;
        anyhow::ensure!(rows.len() == lines.len(), "unison answered {} lines for {}", rows.len(), lines.len());
        Ok(rows
            .iter()
            .map(|r| {
                let t = r["translation"].as_str().filter(|_| r["needsTranslation"].as_bool().unwrap_or(true)).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
                let ro = r["romanization"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
                (t, ro)
            })
            .collect())
    }

    async fn call(&self, query: &[(&str, &str)], text: &str) -> anyhow::Result<Value> {
        let mut last = None;
        for (url, client) in ENDPOINTS {
            let mut q = vec![("client", client)];
            q.extend_from_slice(query);
            // Whatever goes wrong with one (refused, or never reached), the other is tried.
            let answer = async { self.http.post(url).query(&q).form(&[("q", text)]).timeout(Duration::from_secs(15)).send().await?.error_for_status()?.json::<Value>().await }.await;
            match answer {
                Ok(v) => return Ok(v),
                Err(e) => {
                    log::info!("google translate ({client}): {e:#}");
                    last = Some(e);
                }
            }
        }
        Err(last.expect("at least one endpoint").into())
    }

    /// Romanization comes back as one run-on string, so lines are joined with a numeric
    /// separator that survives (`romanizeBatch`).
    async fn romanize(&self, lines: &[&str], lang: &str) -> anyhow::Result<Vec<Option<String>>> {
        let mut sep = "0000".to_owned();
        while lines.iter().any(|l| l.contains(&sep)) {
            sep.push('0');
        }
        let latn = format!("{lang}-Latn");
        let v = self.call(&[("sl", lang), ("tl", &latn), ("dt", "t"), ("dt", "rm")], &lines.join(&format!(" {sep} "))).await?;
        let mut full = String::new();
        for part in v[0].as_array().into_iter().flatten() {
            if let Some(r) = part[3].as_str().or_else(|| part[2].as_str()) {
                full.push_str(r);
            }
        }
        let out: Vec<Option<String>> = full.split(sep.as_str()).map(|s| Some(s.trim().to_owned()).filter(|s| !s.is_empty())).collect();
        anyhow::ensure!(out.len() == lines.len(), "romanization split into {} parts, expected {}", out.len(), lines.len());
        Ok(out)
    }

    /// `translateBatch`'s Google pass: lines joined with a separator Google keeps.
    async fn translate(&self, lines: &[&str], target: &str) -> anyhow::Result<Vec<Option<String>>> {
        let v = self.call(&[("sl", "auto"), ("tl", target), ("dt", "t")], &lines.join(BATCH_SEPARATOR)).await?;
        let text: String = v[0].as_array().into_iter().flatten().filter_map(|s| s[0].as_str()).collect();
        let mut out: Vec<String> = text.split(BATCH_SEPARATOR).map(str::to_owned).collect();
        if out.len() < lines.len() {
            let semi: Vec<String> = text.split(';').filter(|l| !l.trim().is_empty()).map(str::to_owned).collect();
            let nl: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_owned).collect();
            if semi.len() == lines.len() {
                out = semi;
            } else if nl.len() == lines.len() {
                out = nl;
            } else if out.len() == 1 && lines.len() > 1 {
                anyhow::bail!("translation failed to split: expected {}, got 1", lines.len());
            }
        }
        Ok((0..lines.len()).map(|i| out.get(i).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())).collect())
    }
}

fn safe_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect()
}

fn same_lang(a: &str, b: &str) -> bool {
    let base = |s: &str| s.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    base(a) == base(b)
}

/// Languages Google romanizes (`ROMANIZATION_LANGUAGES`).
const ROMANIZATION_LANGUAGES: &[&str] = &["ja", "ko", "zh", "ru", "hi", "ar", "th", "el", "he", "bn", "ta", "te", "ml", "kn", "gu", "pa", "si", "my", "ka", "km", "lo", "uk", "bg", "sr", "fa", "ur"];

/// `resolveRomanizationLanguage`: the lyrics' language if Google romanizes it, else
/// the script most lines are written in.
fn romanization_language(lang: Option<&str>, lines: &[&str]) -> String {
    if let Some(l) = lang.filter(|l| ROMANIZATION_LANGUAGES.iter().any(|r| same_lang(l, r))) {
        return l.to_owned();
    }
    let mut tally: Vec<(&str, usize)> = Vec::new();
    for l in lines {
        if let Some(d) = script_language(l) {
            match tally.iter_mut().find(|(k, _)| *k == d) {
                Some((_, n)) => *n += 1,
                None => tally.push((d, 1)),
            }
        }
    }
    tally.into_iter().max_by_key(|(_, n)| *n).map_or("auto".to_owned(), |(k, _)| k.to_owned())
}

/// `detectNonLatinLanguage`: the language a script points to, in the same order.
#[allow(clippy::single_range_in_vec_init)]
pub fn script_language(s: &str) -> Option<&'static str> {
    let has = |r: &[std::ops::RangeInclusive<u32>]| s.chars().any(|c| r.iter().any(|r| r.contains(&(c as u32))));
    let table: &[(&[std::ops::RangeInclusive<u32>], &str)] = &[
        (&[0x3040..=0x309F, 0x30A0..=0x30FF, 0x31F0..=0x31FF, 0xFF66..=0xFF9F], "ja"),
        (&[0xAC00..=0xD7AF, 0x1100..=0x11FF, 0x3130..=0x318F], "ko"),
        (&[0x4E00..=0x9FFF, 0x3400..=0x4DBF, 0xF900..=0xFAFF, 0x20000..=0x2A6DF], "zh"),
        (&[0x0400..=0x04FF, 0x0500..=0x052F], "ru"),
        (&[0x0900..=0x097F], "hi"),
        (&[0x0600..=0x06FF, 0x0750..=0x077F], "ar"),
        (&[0x0E00..=0x0E7F], "th"),
        (&[0x0370..=0x03FF], "el"),
        (&[0x0590..=0x05FF], "he"),
        (&[0x0980..=0x09FF], "bn"),
        (&[0x0B80..=0x0BFF], "ta"),
        (&[0x0C00..=0x0C7F], "te"),
        (&[0x0D00..=0x0D7F], "ml"),
        (&[0x0C80..=0x0CFF], "kn"),
        (&[0x0A80..=0x0AFF], "gu"),
        (&[0x0A00..=0x0A7F], "pa"),
        (&[0x0D80..=0x0DFF], "si"),
        (&[0x1000..=0x109F], "my"),
        (&[0x10A0..=0x10FF], "ka"),
        (&[0x1780..=0x17FF], "km"),
        (&[0x0E80..=0x0EFF], "lo"),
    ];
    table.iter().find(|(r, _)| has(r)).map(|(_, l)| *l)
}

/// Whether a line has letters outside the Latin script (kana, hangul, Cyrillic, ...).
pub fn non_latin(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic() && !matches!(c as u32, 0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_kept_on_disk_before_is_a_complete_one() {
        let old: Extras = serde_json::from_str(r#"{"roman":[null,"a"],"trans":["b",null]}"#).unwrap();
        assert!(old.complete);
        assert_eq!(old.filled(), 2);
        let partial = Extras { roman: vec![None], trans: vec![None], complete: false };
        let back: Extras = serde_json::from_slice(&serde_json::to_vec(&partial).unwrap()).unwrap();
        assert!(!back.complete && back.filled() == 0);
    }

    #[test]
    fn asking_again_waits_longer_each_time() {
        assert!(RETRY_AFTER.windows(2).all(|w| w[0] < w[1]));
        assert!(RETRY_AFTER[0] >= 10.0, "not at once: a limit that was just hit is still on");
    }

    #[test]
    fn only_an_incomplete_answer_is_asked_for_again_and_not_forever() {
        assert_eq!(retry_after(0, true), None, "complete: nothing more to ask");
        assert_eq!(retry_after(0, false), Some(RETRY_AFTER[0]));
        assert_eq!(retry_after(2, false), Some(RETRY_AFTER[2]));
        assert_eq!(retry_after(RETRY_AFTER.len(), false), None, "tried enough: the song stays as it is");
    }

    /// The services as the app reaches them, with made-up lines: who answers what.
    /// `cargo test --lib live_translation_services -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_translation_services() {
        let dir = std::env::temp_dir().join(format!("aoto-test-translate-{}", std::process::id()));
        let client = Client::new(crate::proxy::http(), &dir);
        let cases: [(&str, Option<&str>, &str, &[&str]); 4] = [
            ("id -> en", None, "en", &["Aku menunggu bintang di langit malam", "Kamu mencari hujan di bulan Desember", "Jangan pergi dariku"]),
            ("id -> en (said to be id)", Some("id"), "en", &["Aku menunggu bintang di langit malam", "Kamu mencari hujan di bulan Desember", "Jangan pergi dariku"]),
            ("en -> id", Some("en"), "id", &["I wait for the stars in the night sky", "You look for the rain in December", "Do not leave me"]),
            ("ja -> en", Some("ja"), "en", &["毎晩あなたが恋しい", "行かないで", "雨がこの街に降る"]),
        ];
        for (name, lang, target, lines) in cases {
            match client.unison(lines, lang, target).await {
                Ok(rows) => println!("{name}: unison {:?}", rows.iter().map(|(t, _)| t.clone().unwrap_or_else(|| "-".into())).collect::<Vec<_>>()),
                Err(e) => println!("{name}: unison FAILED: {e:#}"),
            }
            match client.translate(lines, target).await {
                Ok(out) => println!("{name}: google {:?}", out.iter().map(|t| t.clone().unwrap_or_else(|| "-".into())).collect::<Vec<_>>()),
                Err(e) => println!("{name}: google FAILED: {e:#}"),
            }
            let owned: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
            let all = client.extras(&format!("case_{}", name.len()), &owned, lang, target).await;
            println!("{name}: shown {:?}", all.map(|e| e.trans.iter().map(|t| t.clone().unwrap_or_else(|| "-".into())).collect::<Vec<_>>()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
