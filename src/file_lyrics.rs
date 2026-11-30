//! Lyrics a music file carries itself: in its tag (FLAC and Ogg comments, an MP3's ID3v2
//! frame, an MP4's `©lyr` atom), or in a `.lrc` file beside it. Timed (LRC) text plays
//! in time with the song; anything else is shown as plain text.

use crate::lyrics::{Lyrics, Provider};

/// A little-endian length-prefixed list of `KEY=value` comments (Vorbis comments),
/// starting at the vendor string. The value of the first of `keys` there is.
fn vorbis_comment(block: &[u8], keys: &[&str]) -> Option<String> {
    let u32_at = |at: usize| block.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut at = 4 + u32_at(0)?;
    let count = u32_at(at)?;
    at += 4;
    let mut found: Vec<(usize, String)> = Vec::new();
    for _ in 0..count.min(4096) {
        let len = u32_at(at)?;
        let entry = block.get(at + 4..at + 4 + len)?;
        at += 4 + len;
        let Some(eq) = entry.iter().position(|b| *b == b'=') else { continue };
        let key = String::from_utf8_lossy(&entry[..eq]).to_ascii_uppercase();
        if let Some(rank) = keys.iter().position(|k| *k == key) {
            found.push((rank, String::from_utf8_lossy(&entry[eq + 1..]).into_owned()));
        }
    }
    found.into_iter().filter(|(_, v)| !v.trim().is_empty()).min_by_key(|(rank, _)| *rank).map(|(_, v)| v)
}

/// The comment keys lyrics go under, the timed ones first.
const KEYS: [&str; 4] = ["SYNCEDLYRICS", "LYRICS", "UNSYNCEDLYRICS", "UNSYNCED LYRICS"];

fn flac(data: &[u8]) -> Option<String> {
    let mut at = 4;
    loop {
        let head = data.get(at..at + 4)?;
        let len = (head[1] as usize) << 16 | (head[2] as usize) << 8 | head[3] as usize;
        if head[0] & 0x7f == 4 {
            return vorbis_comment(data.get(at + 4..at + 4 + len)?, &KEYS);
        }
        if head[0] & 0x80 != 0 {
            return None;
        }
        at += 4 + len;
    }
}

/// A size written as four 7-bit bytes (ID3v2's).
fn syncsafe(b: &[u8]) -> usize {
    b.iter().fold(0, |n, x| (n << 7) | (*x & 0x7f) as usize)
}

/// Text as an ID3v2 frame encodes it: Latin-1, UTF-16 (with a mark, or big-endian) or UTF-8.
fn id3_text(encoding: u8, bytes: &[u8]) -> String {
    let utf16 = |b: &[u8], big: bool| {
        let units: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match encoding {
        1 => match bytes {
            [0xfe, 0xff, rest @ ..] => utf16(rest, true),
            [0xff, 0xfe, rest @ ..] => utf16(rest, false),
            _ => utf16(bytes, false),
        },
        2 => utf16(bytes, true),
        3 => String::from_utf8_lossy(bytes).into_owned(),
        _ => bytes.iter().map(|b| *b as char).collect(),
    }
}

/// An ID3v2 tag's unsynchronised lyrics (`USLT`, or `ULT` in version 2.2).
fn id3(data: &[u8]) -> Option<String> {
    if data.len() < 10 || &data[..3] != b"ID3" {
        return None;
    }
    let version = data[3];
    let end = (10 + syncsafe(&data[6..10])).min(data.len());
    let (id_len, head_len) = if version == 2 { (3, 6) } else { (4, 10) };
    let mut at = 10;
    while at + head_len <= end {
        let id = &data[at..at + id_len];
        if id[0] == 0 {
            break;
        }
        let size = match version {
            2 => (data[at + 3] as usize) << 16 | (data[at + 4] as usize) << 8 | data[at + 5] as usize,
            4 => syncsafe(&data[at + 4..at + 8]),
            _ => u32::from_be_bytes([data[at + 4], data[at + 5], data[at + 6], data[at + 7]]) as usize,
        };
        let body = data.get(at + head_len..at + head_len + size)?;
        if (id == b"USLT" || id == b"ULT") && body.len() > 4 {
            // Encoding, a three-letter language, a description that ends in a zero, the text.
            let (encoding, rest) = (body[0], &body[4..]);
            let wide = matches!(encoding, 1 | 2);
            let after = if wide {
                rest.chunks_exact(2).position(|c| c == [0, 0]).map(|i| (i + 1) * 2)
            } else {
                rest.iter().position(|b| *b == 0).map(|i| i + 1)
            };
            let text = id3_text(encoding, &rest[after.unwrap_or(0)..]);
            let text = text.trim_matches('\0').to_owned();
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
        at += head_len + size;
    }
    None
}

/// An MP4's `©lyr` atom: found by its name, its text in the `data` atom inside it. The
/// tags may stand at either end of the file.
fn mp4(data: &[u8]) -> Option<String> {
    const REACH: usize = 4 << 20;
    let look = |part: &[u8]| -> Option<String> {
        let at = part.windows(4).position(|w| w == b"\xa9lyr")?;
        // The atom's size stands before its name; inside: size, "data", type, locale, text.
        let size = u32::from_be_bytes(part.get(at.checked_sub(4)?..at)?.try_into().ok()?) as usize;
        let inner = part.get(at + 4..(at - 4 + size).min(part.len()))?;
        (inner.get(4..8)? == b"data").then(|| String::from_utf8_lossy(inner.get(16..).unwrap_or(&[])).into_owned()).filter(|t| !t.trim().is_empty())
    };
    look(&data[..data.len().min(REACH)]).or_else(|| look(&data[data.len().saturating_sub(REACH)..]))
}

/// An Ogg file's comments (Vorbis or Opus): in its first pages, after the codec's mark.
fn ogg(data: &[u8]) -> Option<String> {
    let head = &data[..data.len().min(1 << 20)];
    let find = |mark: &[u8]| head.windows(mark.len()).position(|w| w == mark).map(|at| at + mark.len());
    let at = find(b"\x03vorbis").or_else(|| find(b"OpusTags"))?;
    vorbis_comment(&head[at..], &KEYS)
}

/// The lyrics in `data`'s own tag, as their text.
pub fn in_tag(data: &[u8]) -> Option<String> {
    let text = if data.starts_with(b"fLaC") {
        flac(data)
    } else if data.starts_with(b"ID3") {
        // (A FLAC file some tagger put an ID3 tag in front of keeps its own comments too.)
        id3(data).or_else(|| {
            let after = 10 + syncsafe(data.get(6..10)?);
            data.get(after..).filter(|rest| rest.starts_with(b"fLaC")).and_then(flac)
        })
    } else if data.get(4..8) == Some(b"ftyp") {
        mp4(data)
    } else if data.starts_with(b"OggS") {
        ogg(data)
    } else {
        None
    };
    text.map(|t| t.replace("\r\n", "\n").replace('\r', "\n")).filter(|t| !t.trim().is_empty())
}

/// Does `text` carry line times (`[01:23.45]`)?
fn timed(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim_start().as_bytes();
        l.len() >= 7 && l[0] == b'[' && l[1].is_ascii_digit() && l.iter().take(12).any(|b| *b == b':') && l.iter().take(14).any(|b| *b == b']')
    })
}

/// `text` (a tag's or a `.lrc` file's) as lyrics to show: timed when it carries times.
pub fn lyrics(text: &str, duration_ms: i32) -> Option<Lyrics> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return None;
    }
    if timed(text) {
        let lines = crate::lyrics::parse_lrc(text, duration_ms);
        if let Some(l) = Lyrics::new(Provider::FileSynced, lines, None, Vec::new()) {
            return Some(l);
        }
    }
    let plain: Vec<&str> = text.lines().map(str::trim_end).collect();
    Lyrics::new(Provider::FilePlain, crate::lyrics::parse_plain(&plain.join("\n")), None, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Sync;

    const LRC: &str = "[00:01.00]Hujan turun\n[00:05.50]di kota ini";

    #[test]
    fn a_flac_files_lyrics_are_read_from_its_comments() {
        // The app's own tag writer puts them there: what it writes, this reads back.
        let file = crate::flac_tags::tests::flac(2000, &[], &[]);
        let artists = vec!["Senja Kala".to_owned()];
        let tagged = crate::flac_tags::write(&file, &crate::flac_tags::Tags { title: "Hujan", artists: &artists, album: None, track_nr: None, cover: None, lyrics: Some(LRC) }).unwrap();
        assert_eq!(in_tag(&tagged).as_deref(), Some(LRC));
        assert_eq!(in_tag(&file), None, "a file without lyrics has none");
    }

    #[test]
    fn timed_comments_win_over_plain_ones_and_keys_ignore_case() {
        let comment = |entries: &[&str]| {
            let mut b = 3u32.to_le_bytes().to_vec();
            b.extend(b"abc");
            b.extend((entries.len() as u32).to_le_bytes());
            for e in entries {
                b.extend((e.len() as u32).to_le_bytes());
                b.extend(e.as_bytes());
            }
            b
        };
        assert_eq!(vorbis_comment(&comment(&["TITLE=x", "lyrics=plain words", "SYNCEDLYRICS=[00:01.00]timed"]), &KEYS).as_deref(), Some("[00:01.00]timed"));
        assert_eq!(vorbis_comment(&comment(&["UnsyncedLyrics=la la"]), &KEYS).as_deref(), Some("la la"));
        assert_eq!(vorbis_comment(&comment(&["TITLE=x", "LYRICS=  "]), &KEYS), None, "an empty one is none");
        assert_eq!(vorbis_comment(&[1, 2], &KEYS), None, "cut short");
    }

    /// An ID3v2 tag holding one USLT frame, in the encoding and version asked.
    fn id3_tag(version: u8, encoding: u8, text: &[u8]) -> Vec<u8> {
        let mut body = vec![encoding, b'e', b'n', b'g'];
        body.extend(if matches!(encoding, 1 | 2) { vec![0, 0] } else { vec![0] });
        body.extend(text);
        let mut frame = b"USLT".to_vec();
        let n = body.len() as u32;
        frame.extend(if version == 4 { [(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f] } else { n.to_be_bytes() });
        frame.extend([0, 0]);
        frame.extend(body);
        let mut tag = vec![b'I', b'D', b'3', version, 0, 0];
        let n = frame.len() as u32;
        tag.extend([(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]);
        tag.extend(frame);
        tag.extend([0xff, 0xfb, 0x90, 0x00]);
        tag
    }

    #[test]
    fn an_mp3s_lyrics_are_read_in_every_encoding() {
        assert_eq!(in_tag(&id3_tag(3, 0, b"Halo dunia")).as_deref(), Some("Halo dunia"));
        assert_eq!(in_tag(&id3_tag(4, 3, "こんにちは\nsekai".as_bytes())).as_deref(), Some("こんにちは\nsekai"));
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("Lirik\r\nbaris dua".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(in_tag(&id3_tag(3, 1, &utf16)).as_deref(), Some("Lirik\nbaris dua"), "and line ends are made plain");
        assert_eq!(in_tag(b"ID3\x03\x00\x00\x00\x00\x00\x00\xff\xfb"), None, "a tag with no lyrics frame");
    }

    #[test]
    fn an_mp4s_lyrics_are_read_from_its_lyr_atom() {
        let text = "[00:02.00]satu\n[00:04.00]dua";
        let mut data_atom = ((16 + text.len()) as u32).to_be_bytes().to_vec();
        data_atom.extend(b"data\x00\x00\x00\x01\x00\x00\x00\x00");
        data_atom.extend(text.as_bytes());
        let mut file = b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00....moov....ilst".to_vec();
        file.extend(((8 + data_atom.len()) as u32).to_be_bytes());
        file.extend(b"\xa9lyr");
        file.extend(data_atom);
        file.extend(b"\x00\x00\x00\x08free");
        assert_eq!(in_tag(&file).as_deref(), Some(text));
        assert_eq!(in_tag(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00....moov"), None);
    }

    #[test]
    fn text_with_times_plays_in_time_and_text_without_is_plain() {
        let synced = lyrics(LRC, 60_000).unwrap();
        assert_eq!((synced.provider, synced.sync), (Provider::FileSynced, Sync::Line));
        assert_eq!(synced.lines.iter().map(|l| (l.start, l.text.as_str())).collect::<Vec<_>>()[..2], [(1000, "Hujan turun"), (5500, "di kota ini")]);
        let plain = lyrics("Hujan turun\ndi kota ini\n", 60_000).unwrap();
        assert_eq!((plain.provider, plain.sync), (Provider::FilePlain, Sync::None));
        assert_eq!(plain.lines[0].text, "Hujan turun");
        // A byte-order mark at the head of a .lrc file is not part of the first line.
        assert_eq!(lyrics(&format!("\u{feff}{LRC}"), 60_000).unwrap().provider, Provider::FileSynced);
        assert!(lyrics("   \n", 60_000).is_none(), "nothing is no lyrics");
    }

    #[test]
    fn anything_else_has_no_lyrics_and_nothing_breaks_on_a_damaged_file() {
        assert_eq!(in_tag(b""), None);
        assert_eq!(in_tag(b"RIFF....WAVE"), None);
        for cut in [4usize, 9, 20, 40] {
            let file = crate::flac_tags::tests::flac(500, &["LYRICS=la la la"], &[]);
            let _ = in_tag(&file[..cut.min(file.len())]);
        }
        let _ = in_tag(b"ID3\x04\x00\x00\x7f\x7f\x7f\x7fUSLT\x7f\x7f\x7f\x7f");
        let _ = in_tag(b"OggS\x00\x02........\x03vorbis\xff\xff\xff\xff");
    }
}
