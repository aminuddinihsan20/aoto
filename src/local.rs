//! Music from folders the listener chose (Android: Storage Access Framework folders).
//!
//! Only chosen folders are looked at, never the whole phone, so ringtones and system
//! sounds don't turn up. Each folder is a collection of its own (say "Japanese" and
//! "English"), listed on its own page. Files are read by the activity (a `content://`
//! address is not a path), so a song is copied to the app's cache when it is played.
//!
//! `local.json` in the data dir keeps the folders and what was found in them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::{Link, Track};
use crate::platform::LocalFile;
use crate::stream::Shared;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    /// The folder's `content://` address.
    pub uri: String,
    /// What Android calls it, like `primary:Music/Japanese`.
    pub label: String,
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub uri: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    /// The picture the file carries, saved on the phone (a path); empty when it has none.
    #[serde(default)]
    pub cover: String,
    /// When the file was last changed, in ms since 1970 (0: not known).
    #[serde(default)]
    pub modified_ms: u64,
}

/// A folder as the pages list it.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderInfo {
    pub uri: String,
    pub name: String,
    pub songs: usize,
    /// The picture of the first of its songs that has one.
    pub cover: Vec<crate::model::Thumb>,
}

#[derive(Default)]
struct Library {
    folders: Vec<Folder>,
    /// Where it is saved (the data dir's local.json); empty before `init`.
    file: PathBuf,
}

static LIBRARY: LazyLock<RwLock<Library>> = LazyLock::new(|| RwLock::new(Library::default()));

/// "Japanese" from `primary:Music/Japanese`: the last part of the folder's label.
pub fn folder_name(label: &str) -> String {
    let after_volume = label.rsplit_once(':').map_or(label, |(_, path)| path);
    let name = after_volume.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if name.is_empty() { label.to_owned() } else { name.to_owned() }
}

/// The id a file's song has in queues and downloads: the same file always the same id.
pub fn song_id(uri: &str) -> String {
    // FNV-1a: stable across runs and platforms, unlike the std hasher.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in uri.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("local:{h:016x}")
}

pub fn is_local(id: &str) -> bool {
    id.starts_with("local:")
}

/// A saved picture as a song's cover (none for an empty path). The activity saves them
/// square-ish and at most 600 pixels a side.
fn cover_of(path: &str) -> Vec<crate::model::Thumb> {
    if path.is_empty() {
        return Vec::new();
    }
    vec![crate::model::Thumb { url: format!("file://{path}"), width: 600, height: 600 }]
}

fn track_of(f: &File) -> Track {
    Track {
        id: song_id(&f.uri),
        title: f.title.clone(),
        artists: if f.artist.is_empty() { Vec::new() } else { vec![Link { name: f.artist.clone(), id: None }] },
        album: (!f.album.is_empty()).then(|| Link { name: f.album.clone(), id: None }),
        duration: (f.duration_ms > 0).then_some((f.duration_ms / 1000) as u32),
        thumbs: cover_of(&f.cover),
        track_nr: None,
        plays: None,
        music_video: false,
    }
}

/// An album across all the folders.
#[derive(Clone, Debug, PartialEq)]
pub struct AlbumInfo {
    /// Stands for the album in addresses (see [`album_key`]).
    pub key: String,
    pub name: String,
    pub artist: String,
    pub songs: usize,
    /// The id of one of its songs, to take a name-matched look from.
    pub first_song: String,
    /// The picture of the first of its songs that has one.
    pub cover: Vec<crate::model::Thumb>,
}

/// An artist across all the folders.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtistInfo {
    pub name: String,
    pub songs: usize,
    pub albums: usize,
    /// The picture of the first of their songs that has one.
    pub cover: Vec<crate::model::Thumb>,
}

/// An artist is their name, ignoring case and the space round it.
fn artist_key(artist: &str) -> String {
    artist.trim().to_lowercase()
}

/// An album is its name and its artist, ignoring case.
pub fn album_key(album: &str, artist: &str) -> String {
    format!("{}\u{1f}{}", album.trim().to_lowercase(), artist.trim().to_lowercase())
}

fn sort_key(f: &File) -> (String, String, String) {
    (f.artist.to_lowercase(), f.album.to_lowercase(), f.title.to_lowercase())
}

impl Library {
    fn add(&mut self, uri: &str, label: &str) -> bool {
        if self.folders.iter().any(|f| f.uri == uri) {
            return false;
        }
        self.folders.push(Folder { uri: uri.to_owned(), label: label.to_owned(), files: Vec::new() });
        true
    }

    fn remove(&mut self, uri: &str) {
        self.folders.retain(|f| f.uri != uri);
    }

    fn set_files(&mut self, uri: &str, found: &[LocalFile]) {
        let Some(folder) = self.folders.iter_mut().find(|f| f.uri == uri) else { return };
        folder.files = found
            .iter()
            .map(|f| File { uri: f.uri.clone(), title: f.title.clone(), artist: f.artist.clone(), album: f.album.clone(), duration_ms: f.duration_ms, cover: f.cover.clone(), modified_ms: f.modified_ms })
            .collect();
        // By artist, album, then title: a folder reads like a shelf.
        folder.files.sort_by_cached_key(sort_key);
    }

    /// Every folder's songs as one list, by artist, album and title.
    fn all_tracks(&self) -> Vec<Track> {
        let mut files: Vec<&File> = self.folders.iter().flat_map(|f| f.files.iter()).collect();
        files.sort_by_cached_key(|f| sort_key(f));
        files.into_iter().map(track_of).collect()
    }

    /// The albums across all folders: songs with the same album name and artist are one
    /// album, wherever they are kept. Songs without an album belong to none.
    fn albums(&self) -> Vec<AlbumInfo> {
        let mut found: Vec<AlbumInfo> = Vec::new();
        for f in self.folders.iter().flat_map(|f| f.files.iter()).filter(|f| !f.album.is_empty()) {
            let key = album_key(&f.album, &f.artist);
            match found.iter_mut().find(|a| a.key == key) {
                Some(a) => {
                    a.songs += 1;
                    if a.cover.is_empty() {
                        a.cover = cover_of(&f.cover);
                    }
                }
                None => found.push(AlbumInfo { key, name: f.album.clone(), artist: f.artist.clone(), songs: 1, first_song: song_id(&f.uri), cover: cover_of(&f.cover) }),
            }
        }
        found.sort_by_cached_key(|a| (a.artist.to_lowercase(), a.name.to_lowercase()));
        found
    }

    /// Every artist a file names, by name; songs that name none are not under one.
    fn artists(&self) -> Vec<ArtistInfo> {
        let mut found: Vec<(String, ArtistInfo, Vec<String>)> = Vec::new();
        for f in self.folders.iter().flat_map(|f| f.files.iter()).filter(|f| !f.artist.trim().is_empty()) {
            let key = artist_key(&f.artist);
            let at = match found.iter().position(|(k, ..)| *k == key) {
                Some(at) => at,
                None => {
                    found.push((key, ArtistInfo { name: f.artist.trim().to_owned(), songs: 0, albums: 0, cover: Vec::new() }, Vec::new()));
                    found.len() - 1
                }
            };
            let (_, info, albums) = &mut found[at];
            info.songs += 1;
            if info.cover.is_empty() {
                info.cover = cover_of(&f.cover);
            }
            let album = f.album.trim().to_lowercase();
            if !album.is_empty() && !albums.contains(&album) {
                albums.push(album);
            }
        }
        let mut all: Vec<ArtistInfo> = found.into_iter().map(|(_, info, albums)| ArtistInfo { albums: albums.len(), ..info }).collect();
        all.sort_by_cached_key(|a| a.name.to_lowercase());
        all
    }

    /// One artist's songs, album by album.
    fn artist_tracks(&self, artist: &str) -> Vec<Track> {
        let key = artist_key(artist);
        let mut files: Vec<&File> = self.folders.iter().flat_map(|f| f.files.iter()).filter(|f| artist_key(&f.artist) == key).collect();
        files.sort_by_cached_key(|f| (f.album.to_lowercase(), f.title.to_lowercase()));
        files.into_iter().map(track_of).collect()
    }

    /// One album's songs, in track order as the files sort.
    fn album_tracks(&self, key: &str) -> Vec<Track> {
        let mut files: Vec<&File> = self.folders.iter().flat_map(|f| f.files.iter()).filter(|f| !f.album.is_empty() && album_key(&f.album, &f.artist) == key).collect();
        files.sort_by_cached_key(|f| f.title.to_lowercase());
        files.into_iter().map(track_of).collect()
    }

    fn save(&self) {
        if self.file.as_os_str().is_empty() {
            return;
        }
        if let Ok(json) = serde_json::to_vec(&self.folders) {
            let _ = std::fs::write(&self.file, json);
        }
    }
}

/// Load the folders saved last time.
pub fn init(data_dir: &Path) {
    let file = data_dir.join("local.json");
    let folders = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut lib = LIBRARY.write().unwrap_or_else(|e| e.into_inner());
    lib.folders = folders;
    lib.file = file;
}

pub fn folders() -> Vec<FolderInfo> {
    let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
    lib.folders.iter().map(|f| FolderInfo { uri: f.uri.clone(), name: folder_name(&f.label), songs: f.files.len(), cover: f.files.iter().find(|x| !x.cover.is_empty()).map(|x| cover_of(&x.cover)).unwrap_or_default() }).collect()
}

/// The songs of one folder, in its order.
pub fn tracks(folder_uri: &str) -> Vec<Track> {
    let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
    lib.folders.iter().find(|f| f.uri == folder_uri).map(|f| f.files.iter().map(track_of).collect()).unwrap_or_default()
}

/// All the songs of every added folder, as one list.
pub fn all_tracks() -> Vec<Track> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).all_tracks()
}

pub fn albums() -> Vec<AlbumInfo> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).albums()
}

/// When each song's file was last changed (ms since 1970), by the song's id.
pub fn modified() -> std::collections::HashMap<String, u64> {
    let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
    lib.folders.iter().flat_map(|f| f.files.iter()).map(|f| (song_id(&f.uri), f.modified_ms)).collect()
}

/// How a list of the phone's songs is ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// As the page gives them (a folder's shelf order, an album's).
    #[default]
    Default,
    Title,
    Artist,
    /// Newest file first.
    Recent,
}

impl Order {
    pub const ALL: [Order; 4] = [Order::Default, Order::Title, Order::Artist, Order::Recent];

    pub fn label(self) -> &'static str {
        match self {
            Order::Default => "Default",
            Order::Title => "Title",
            Order::Artist => "Artist",
            Order::Recent => "Recently added",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Order::Default => "default",
            Order::Title => "title",
            Order::Artist => "artist",
            Order::Recent => "recent",
        }
    }

    pub fn from_code(code: &str) -> Order {
        Order::ALL.into_iter().find(|o| o.code() == code).unwrap_or_default()
    }
}

/// `songs` with only those `query` finds (in a title, an artist or an album, whatever the
/// case; every word of it somewhere), in `order`. `modified`: each song's file time.
pub fn arrange(mut songs: Vec<Track>, query: &str, order: Order, modified: &std::collections::HashMap<String, u64>) -> Vec<Track> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if !words.is_empty() {
        songs.retain(|t| {
            let text = format!("{} {} {}", t.title, t.artist_line(), t.album.as_ref().map_or("", |a| a.name.as_str())).to_lowercase();
            words.iter().all(|w| text.contains(w))
        });
    }
    match order {
        Order::Default => {}
        Order::Title => songs.sort_by_cached_key(|t| t.title.to_lowercase()),
        Order::Artist => songs.sort_by_cached_key(|t| (t.artist_line().to_lowercase(), t.title.to_lowercase())),
        // (A stable sort: files of the same moment keep the order they came in.)
        Order::Recent => songs.sort_by_key(|t| std::cmp::Reverse(modified.get(&t.id).copied().unwrap_or(0))),
    }
    songs
}

pub fn artists() -> Vec<ArtistInfo> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).artists()
}

pub fn artist_tracks(artist: &str) -> Vec<Track> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).artist_tracks(artist)
}

pub fn album_tracks(key: &str) -> Vec<Track> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).album_tracks(key)
}

/// The name of a folder, for headings.
pub fn name_of(folder_uri: &str) -> Option<String> {
    let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
    lib.folders.iter().find(|f| f.uri == folder_uri).map(|f| folder_name(&f.label))
}

/// Remember a chosen folder; false when it already was one.
pub fn add_folder(uri: &str, label: &str) -> bool {
    let mut lib = LIBRARY.write().unwrap_or_else(|e| e.into_inner());
    let added = lib.add(uri, label);
    lib.save();
    added
}

pub fn remove_folder(uri: &str) {
    let mut lib = LIBRARY.write().unwrap_or_else(|e| e.into_inner());
    lib.remove(uri);
    lib.save();
}

/// Look in the folder again (the activity lists it): blocks while it does, so run it on a
/// thread of its own. Answers how many songs it has now.
pub fn rescan(folder_uri: &str) -> Result<usize, String> {
    let text = crate::platform::call("scan", folder_uri, Duration::from_secs(10 * 60))?;
    let found = LocalFile::parse_list(&text);
    let mut lib = LIBRARY.write().unwrap_or_else(|e| e.into_inner());
    lib.set_files(folder_uri, &found);
    lib.save();
    Ok(found.len())
}

/// The lyrics a local song's file carries: a `.lrc` file beside it first (the listener
/// put it there on purpose), else what is in its tag. Blocks while the phone hands the
/// file over, so run it off the UI thread. `None` when `id` isn't a local song or has none.
pub fn lyrics(id: &str) -> Option<crate::lyrics::Lyrics> {
    if !is_local(id) {
        return None;
    }
    let (uri, duration_ms) = {
        let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
        let file = lib.folders.iter().flat_map(|f| f.files.iter()).find(|f| song_id(&f.uri) == id)?;
        (file.uri.clone(), file.duration_ms as i32)
    };
    let beside = crate::platform::call("sidecar-lrc", &uri, Duration::from_secs(20)).ok().filter(|t| !t.trim().is_empty());
    let text = beside.or_else(|| {
        let path = crate::platform::call("fetch", &uri, Duration::from_secs(120)).ok()?;
        crate::file_lyrics::in_tag(&std::fs::read(path).ok()?)
    })?;
    let found = crate::file_lyrics::lyrics(&text, duration_ms);
    log::info!("{id}: lyrics from the file: {}", found.as_ref().map_or("none it can use", |l| l.provider.key()));
    found
}

/// A local song's audio, as a complete buffer for playback, or `None` when `id` isn't one.
pub fn open(id: &str) -> Option<Arc<Shared>> {
    if !is_local(id) {
        return None;
    }
    let (uri, duration_ms) = {
        let lib = LIBRARY.read().unwrap_or_else(|e| e.into_inner());
        let file = lib.folders.iter().flat_map(|f| f.files.iter()).find(|f| song_id(&f.uri) == id)?;
        (file.uri.clone(), file.duration_ms)
    };
    let path = match crate::platform::call("fetch", &uri, Duration::from_secs(120)) {
        Ok(p) => p,
        Err(e) => {
            log::warn!("{id}: couldn't read the file: {e}");
            return None;
        }
    };
    let data = std::fs::read(path).ok()?;
    log::info!("{id}: playing a local file");
    // Whatever the file is (FLAC, MP3, …), it says so itself; it is decoded as before.
    Some(Shared::from_file(data, duration_ms, None, crate::stream::Format::Aac, "This phone"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(uri: &str, title: &str, artist: &str) -> LocalFile {
        LocalFile { uri: uri.into(), title: title.into(), artist: artist.into(), album: String::new(), duration_ms: 200_000, size: 1, cover: String::new(), modified_ms: 0 }
    }

    fn lib_with_two_folders() -> Library {
        let mut lib = Library::default();
        lib.add("content://t/jp", "primary:Music/Japanese");
        lib.add("content://t/en", "primary:Music/English");
        let song = |uri: &str, title: &str, artist: &str, album: &str| LocalFile { uri: uri.into(), title: title.into(), artist: artist.into(), album: album.into(), duration_ms: 1000, size: 1, cover: String::new(), modified_ms: 0 };
        lib.set_files("content://t/jp", &[song("jp1", "Tabun", "YOASOBI", "THE BOOK"), song("jp2", "Yoru ni Kakeru", "YOASOBI", "THE BOOK"), song("jp3", "Single", "Aimer", "")]);
        lib.set_files("content://t/en", &[song("en1", "Hello", "Adele", "25"), song("en2", "Easy On Me", "Adele", "30"), song("en3", "Other", "X", "THE BOOK")]);
        lib
    }

    #[test]
    fn songs_are_found_by_any_of_their_words_and_put_in_the_order_asked() {
        let song = |id: &str, title: &str, artist: &str, album: &str| Track { id: id.into(), title: title.into(), artists: vec![Link { name: artist.into(), id: None }], album: Some(Link { name: album.into(), id: None }), duration: None, thumbs: Vec::new(), track_nr: None, plays: None, music_video: false };
        let all = vec![song("1", "Tabun", "YOASOBI", "THE BOOK"), song("2", "Dear God", "Avenged Sevenfold", "Avenged Sevenfold"), song("3", "ao no waltz", "Eve", "Kaizin"), song("4", "Idol", "YOASOBI", "THE BOOK 3")];
        let times = std::collections::HashMap::from([("1".to_owned(), 100), ("2".to_owned(), 400), ("3".to_owned(), 300)]);
        let titles = |q: &str, o: Order| arrange(all.clone(), q, o, &times).into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert_eq!(titles("", Order::Default), ["Tabun", "Dear God", "ao no waltz", "Idol"], "as they came");
        assert_eq!(titles("", Order::Title), ["ao no waltz", "Dear God", "Idol", "Tabun"], "whatever the case");
        assert_eq!(titles("", Order::Artist), ["Dear God", "ao no waltz", "Idol", "Tabun"]);
        assert_eq!(titles("", Order::Recent), ["Dear God", "ao no waltz", "Tabun", "Idol"], "newest first, the undated last");
        // In a title, an artist or an album; every word has to be somewhere.
        assert_eq!(titles("yoasobi", Order::Title), ["Idol", "Tabun"]);
        assert_eq!(titles("BOOK 3", Order::Default), ["Idol"]);
        assert_eq!(titles("  dear   sevenfold ", Order::Default), ["Dear God"]);
        assert!(titles("nothing like it", Order::Default).is_empty());
        assert_eq!(Order::from_code("recent"), Order::Recent);
        assert_eq!(Order::from_code("?"), Order::Default);
    }

    #[test]
    fn artists_are_listed_by_name_with_their_songs_albums_and_a_cover() {
        let mut lib = Library::default();
        lib.folders.push(Folder { uri: "content://tree/a".into(), label: "primary:Music".into(), files: Vec::new() });
        let song = |uri: &str, title: &str, artist: &str, album: &str, cover: &str| LocalFile { uri: uri.into(), title: title.into(), artist: artist.into(), album: album.into(), duration_ms: 1000, size: 1, cover: cover.into(), modified_ms: 0 };
        lib.set_files(
            "content://tree/a",
            &[
                song("u1", "Idol", "YOASOBI", "THE BOOK 3", ""),
                song("u2", "Tabun", "yoasobi ", "THE BOOK", "/c/tabun.jpg"),
                song("u3", "Gunjou", "YOASOBI", "THE BOOK", ""),
                song("u4", "Kaikai Kitan", "Eve", "Kaizin", "/c/eve.jpg"),
                song("u5", "Untitled", "", "", "/c/x.jpg"),
            ],
        );
        let artists = lib.artists();
        assert_eq!(artists.iter().map(|a| (a.name.as_str(), a.songs, a.albums)).collect::<Vec<_>>(), [("Eve", 1, 1), ("YOASOBI", 3, 2)], "a song naming no artist is under none");
        assert_eq!(artists[1].cover[0].url, "file:///c/tabun.jpg", "the first of their songs that has a picture");
        // Their songs, album by album, whatever the case their name was written in.
        let titles: Vec<String> = lib.artist_tracks("yoasobi").into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Gunjou", "Tabun", "Idol"]);
        // An album wears the picture of whichever of its songs has one.
        let book = lib.albums().into_iter().find(|a| a.name == "THE BOOK").unwrap();
        assert_eq!((book.songs, book.cover[0].url.as_str()), (2, "file:///c/tabun.jpg"));
    }

    #[test]
    fn a_file_that_carries_a_picture_shows_it_as_its_cover_and_as_its_folders() {
        let mut lib = Library::default();
        lib.folders.push(Folder { uri: "content://tree/music".into(), label: "primary:Music/Rock".into(), files: Vec::new() });
        let mut bare = found("content://t/1", "Afterlife", "Avenged Sevenfold");
        let mut pictured = found("content://t/2", "Dear God", "Avenged Sevenfold");
        pictured.cover = "/data/files/covers/ab12_49000000.jpg".into();
        bare.cover = String::new();
        lib.set_files("content://tree/music", &[bare, pictured]);
        let tracks: Vec<Track> = lib.folders[0].files.iter().map(track_of).collect();
        assert!(tracks[0].thumbs.is_empty(), "a file with no picture has no cover");
        assert_eq!(tracks[1].thumbs[0].url, "file:///data/files/covers/ab12_49000000.jpg");
        // The folder wears the first picture any of its songs has.
        let first = lib.folders[0].files.iter().find(|f| !f.cover.is_empty()).map(|f| cover_of(&f.cover)).unwrap_or_default();
        assert_eq!(first[0].url, "file:///data/files/covers/ab12_49000000.jpg");
    }

    /// A library saved by a version that knew no pictures still loads.
    #[test]
    fn a_library_saved_before_covers_still_loads() {
        let old = r#"{"uri":"content://t/1","title":"Tabun","artist":"YOASOBI","album":"THE BOOK","duration_ms":261500}"#;
        let f: File = serde_json::from_str(old).expect("the old record reads");
        assert_eq!((f.title.as_str(), f.cover.as_str()), ("Tabun", ""));
    }

    #[test]
    fn every_folders_songs_are_listed_together() {
        let lib = lib_with_two_folders();
        let titles: Vec<String> = lib.all_tracks().into_iter().map(|t| t.title).collect();
        assert_eq!(titles.len(), 6);
        assert_eq!(titles, ["Hello", "Easy On Me", "Single", "Other", "Tabun", "Yoru ni Kakeru"], "Adele (25, 30), Aimer, X, YOASOBI");
    }

    #[test]
    fn albums_gather_songs_across_folders_by_name_and_artist() {
        let lib = lib_with_two_folders();
        let albums = lib.albums();
        let names: Vec<(&str, &str, usize)> = albums.iter().map(|a| (a.name.as_str(), a.artist.as_str(), a.songs)).collect();
        assert!(names.contains(&("THE BOOK", "YOASOBI", 2)));
        assert!(names.contains(&("25", "Adele", 1)));
        // The same title by another artist is another album.
        assert!(names.contains(&("THE BOOK", "X", 1)));
        assert!(!names.iter().any(|(n, _, _)| n.is_empty()), "songs without an album are not an album");
    }

    #[test]
    fn an_albums_songs_come_back_by_its_key() {
        let lib = lib_with_two_folders();
        let key = album_key("THE BOOK", "YOASOBI");
        let titles: Vec<String> = lib.album_tracks(&key).into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Tabun", "Yoru ni Kakeru"]);
        assert!(lib.album_tracks("no such album").is_empty());
    }

    #[test]
    fn a_folder_is_named_by_the_last_part_of_its_label() {
        assert_eq!(folder_name("primary:Music/Japanese"), "Japanese");
        assert_eq!(folder_name("primary:Music/Musik Inggris/"), "Musik Inggris");
        assert_eq!(folder_name("1234-ABCD:Lagu"), "Lagu");
        assert_eq!(folder_name("primary:"), "primary:");
        assert_eq!(folder_name("Downloads"), "Downloads");
    }

    #[test]
    fn a_files_song_id_is_stable_and_marked_local() {
        let a = song_id("content://x/tree/primary%3AMusic/document/primary%3AMusic%2Fa.mp3");
        assert_eq!(a, song_id("content://x/tree/primary%3AMusic/document/primary%3AMusic%2Fa.mp3"));
        assert_ne!(a, song_id("content://x/tree/primary%3AMusic/document/primary%3AMusic%2Fb.mp3"));
        assert!(is_local(&a) && !is_local("dQw4w9WgXcQ"));
    }

    #[test]
    fn the_same_folder_is_added_once_and_removed_cleanly() {
        let mut lib = Library::default();
        assert!(lib.add("content://t/jp", "primary:Music/Japanese"));
        assert!(lib.add("content://t/en", "primary:Music/English"));
        assert!(!lib.add("content://t/jp", "primary:Music/Japanese"), "a folder chosen twice is one folder");
        lib.remove("content://t/jp");
        assert_eq!(lib.folders.iter().map(|f| f.uri.as_str()).collect::<Vec<_>>(), ["content://t/en"]);
    }

    #[test]
    fn each_folder_keeps_its_own_songs() {
        let mut lib = Library::default();
        lib.add("content://t/jp", "primary:Music/Japanese");
        lib.add("content://t/en", "primary:Music/English");
        lib.set_files("content://t/jp", &[found("content://t/jp/1", "Tabun", "YOASOBI")]);
        lib.set_files("content://t/en", &[found("content://t/en/1", "Hello", "Adele"), found("content://t/en/2", "Easy On Me", "Adele")]);
        let counts: Vec<usize> = lib.folders.iter().map(|f| f.files.len()).collect();
        assert_eq!(counts, [1, 2]);
        lib.set_files("content://nowhere", &[found("x", "y", "z")]);
        assert_eq!(lib.folders.len(), 2, "files for a folder that isn't there go nowhere");
    }

    #[test]
    fn a_folder_reads_by_artist_then_title() {
        let mut lib = Library::default();
        lib.add("t", "primary:A");
        lib.set_files("t", &[found("3", "Zebra", "Beck"), found("1", "Mad", "adele"), found("2", "Easy", "Adele")]);
        let titles: Vec<&str> = lib.folders[0].files.iter().map(|f| f.title.as_str()).collect();
        assert_eq!(titles, ["Easy", "Mad", "Zebra"]);
    }

    #[test]
    fn a_file_becomes_a_song_with_what_its_tags_say() {
        let f = File { uri: "content://t/1".into(), title: "Tabun".into(), artist: "YOASOBI".into(), album: "THE BOOK".into(), duration_ms: 261_500, cover: "/data/covers/a.jpg".into(), modified_ms: 0 };
        let t = track_of(&f);
        assert_eq!((t.title.as_str(), t.artist_line().as_str(), t.duration), ("Tabun", "YOASOBI", Some(261)));
        assert_eq!(t.album.map(|a| a.name), Some("THE BOOK".to_owned()));
        let bare = track_of(&File { uri: "u".into(), title: "x".into(), artist: String::new(), album: String::new(), duration_ms: 0, cover: String::new(), modified_ms: 0 });
        assert!(bare.artists.is_empty() && bare.album.is_none() && bare.duration.is_none());
    }

    #[test]
    fn the_library_is_saved_and_loaded_again() {
        let dir = std::env::temp_dir().join(format!("aoto-local-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = Library { folders: Vec::new(), file: dir.join("local.json") };
        lib.add("content://t/jp", "primary:Music/Japanese");
        lib.set_files("content://t/jp", &[found("content://t/jp/1", "Tabun", "YOASOBI")]);
        lib.save();
        let back: Vec<Folder> = serde_json::from_slice(&std::fs::read(dir.join("local.json")).unwrap()).unwrap();
        assert_eq!(back, lib.folders);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
