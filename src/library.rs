//! The music library: every audio file under the configured folders, with
//! what its tags say (or, for files with weak tags, what its name says).
//!
//! Scanning runs in a thread of its own and reports its progress over a
//! channel; files whose modification time did not change since the last scan
//! are not read again. The result is cached as JSON between runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Extensions of the files the player can decode.
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "oga", "m4a", "mp4", "aac", "wav"];

/// The album of tracks that name none.
pub const UNKNOWN_ALBUM: &str = "Unknown Album";
/// The artist of tracks that name none, and whose names do not either.
pub const UNKNOWN_ARTIST: &str = "Unknown Artist";

/// A song of the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    /// The album's artist, when its tags name one.
    #[serde(default)]
    pub album_artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<u16>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    /// Length in seconds.
    pub duration: f64,
    /// Size of the file in bytes.
    pub size: u64,
    /// Modification time of the file, in seconds since the epoch.
    pub mtime: u64,
    /// When it entered the library, in seconds since the epoch (on the first
    /// scan, its modification time: the best guess of when it was got).
    pub added: u64,
}

impl Track {
    /// The artist an album is filed under: its album artist, if any.
    pub fn browse_artist(&self) -> &str {
        if self.album_artist.is_empty() { &self.artist } else { &self.album_artist }
    }
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What a scan says while it runs.
pub enum ScanMsg {
    /// Files read so far, of how many.
    Progress(usize, usize),
    /// The library found, sorted.
    Done(Vec<Track>),
}

/// Where the library is cached between runs.
pub fn cache_path() -> PathBuf {
    crate::store::data_dir().join("library.json")
}

/// The library of the last run, if it was cached.
pub fn load_cache(path: &Path) -> Vec<Track> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_cache(path: &Path, tracks: &[Track]) -> Result<(), String> {
    crate::store::write_atomic(path, &serde_json::to_vec(tracks).map_err(|e| e.to_string())?)
}

/// Whether `path` names a file the player can decode.
pub fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Scans `dirs` for audio files, reusing what `old` knows of the files that
/// did not change, and sends its progress and result to `tx`.
pub fn scan(dirs: Vec<PathBuf>, old: Vec<Track>, tx: Sender<ScanMsg>, wake: impl Fn() + Send + Sync) {
    let mut files: Vec<PathBuf> = vec![];
    for dir in &dirs {
        for entry in walkdir::WalkDir::new(dir).follow_links(true).into_iter().filter_map(Result::ok) {
            if entry.file_type().is_file() && is_audio(entry.path()) {
                files.push(entry.into_path());
            }
        }
    }
    files.sort();
    files.dedup();
    let total = files.len();
    let _ = tx.send(ScanMsg::Progress(0, total));
    wake();
    let root_of = |path: &Path| dirs.iter().find(|d| path.starts_with(d)).map(PathBuf::as_path);
    let root_of = &root_of;
    let old: HashMap<PathBuf, Track> = old.into_iter().map(|t| (t.path.clone(), t)).collect();
    let done = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = files.len().div_ceil(threads).max(1);
    let mut tracks: Vec<Track> = std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                let (old, done, tx, wake) = (&old, &done, &tx, &wake);
                s.spawn(move || {
                    let mut out = vec![];
                    for path in part {
                        let meta = std::fs::metadata(path).ok();
                        let mtime = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                        let size = meta.map_or(0, |m| m.len());
                        let track = match old.get(path) {
                            Some(t) if t.mtime == mtime && t.size == size => t.clone(),
                            Some(t) => Track { added: t.added, ..read_track(path, root_of(path), mtime, size) },
                            None => read_track(path, root_of(path), mtime, size),
                        };
                        out.push(track);
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if n % 25 == 0 {
                            let _ = tx.send(ScanMsg::Progress(n, total));
                            wake();
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    sort_natural(&mut tracks);
    let _ = tx.send(ScanMsg::Done(tracks));
    wake();
}

/// Sorts tracks as a library lists them: by artist, album, disc and number.
pub fn sort_natural(tracks: &mut [Track]) {
    tracks.sort_by(natural_cmp);
}

pub fn natural_cmp(a: &Track, b: &Track) -> std::cmp::Ordering {
    fold(a.browse_artist())
        .cmp(&fold(b.browse_artist()))
        .then_with(|| fold(&a.album).cmp(&fold(&b.album)))
        .then_with(|| a.disc_no.unwrap_or(1).cmp(&b.disc_no.unwrap_or(1)))
        .then_with(|| a.track_no.unwrap_or(u32::MAX).cmp(&b.track_no.unwrap_or(u32::MAX)))
        .then_with(|| fold(&a.title).cmp(&fold(&b.title)))
}

/// `s` as sorting and searching compare it: lowercase, without a leading
/// "the ".
pub fn fold(s: &str) -> String {
    let lower = s.to_lowercase();
    match lower.strip_prefix("the ") {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => lower,
    }
}

/// A track read from the file at `path` (under the library folder `root`):
/// its tags, and what its name and folders say where they say nothing.
pub fn read_track(path: &Path, root: Option<&Path>, mtime: u64, size: u64) -> Track {
    use lofty::prelude::*;
    let mut t = Track {
        path: path.to_path_buf(),
        title: String::new(),
        artist: String::new(),
        album_artist: String::new(),
        album: String::new(),
        genre: String::new(),
        year: None,
        track_no: None,
        disc_no: None,
        duration: 0.0,
        size,
        mtime,
        added: mtime.min(now()),
    };
    if let Ok(file) = lofty::read_from_path(path) {
        t.duration = file.properties().duration().as_secs_f64();
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            let s = |v: Option<std::borrow::Cow<'_, str>>| v.map(|s| s.trim().to_string()).unwrap_or_default();
            t.title = s(tag.title());
            t.artist = s(tag.artist());
            t.album = s(tag.album());
            t.genre = s(tag.genre());
            t.album_artist = tag.get_string(ItemKey::AlbumArtist).map(|s| s.trim().to_string()).unwrap_or_default();
            t.year = tag.date().map(|d| d.year).filter(|&y| y > 0);
            t.track_no = tag.track();
            t.disc_no = tag.disk();
        }
    }
    let named = from_file_name(path, root);
    if t.title.is_empty() {
        t.title = named.title;
    }
    if t.artist.is_empty() {
        t.artist = named.artist.unwrap_or_else(|| UNKNOWN_ARTIST.to_string());
    }
    if t.album.is_empty() {
        t.album = named.album.unwrap_or_else(|| UNKNOWN_ALBUM.to_string());
    }
    if t.album_artist == t.artist {
        t.album_artist.clear();
    }
    t
}

/// What a file's name and folders say of it.
#[derive(Debug, PartialEq)]
pub struct Named {
    pub artist: Option<String>,
    pub album: Option<String>,
    pub title: String,
}

/// What the name of the file at `path` says, under the library folder
/// `root`: `Artist - Title [id].ext`, as downloads are named; or, in
/// `Artist/Album/01 - Title.ext` or `Artist/Title.ext`, the folders.
pub fn from_file_name(path: &Path, root: Option<&Path>) -> Named {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut stem = stem.trim().to_string();
    // A video's id in brackets at the end: " [Xl79bqBieT4]".
    if stem.ends_with(']')
        && let Some(open) = stem.rfind(" [")
    {
        let id = &stem[open + 2..stem.len() - 1];
        if !id.is_empty() && id.len() <= 16 && !id.contains(' ') {
            stem.truncate(open);
        }
    }
    // The folders between the library's and the file: artist, then album.
    let folders: Vec<String> = match root.and_then(|r| path.parent()?.strip_prefix(r).ok()) {
        Some(rel) => rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect(),
        None => path.parent().and_then(|p| p.file_name()).map(|s| vec![s.to_string_lossy().into_owned()]).unwrap_or_default(),
    };
    let folder_artist = folders.first().cloned();
    let album = if folders.len() >= 2 { folders.last().cloned() } else { None };
    if let Some((artist, title)) = stem.split_once(" - ") {
        let artist = artist.trim();
        // "01 - Title": a number, not an artist.
        if !artist.chars().all(|c| c.is_ascii_digit()) {
            return Named { artist: Some(artist.to_string()), album, title: title.trim().to_string() };
        }
        return Named { artist: folder_artist, album, title: title.trim().to_string() };
    }
    let title = stem.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', ' ', '-', '_']).trim();
    let title = if title.is_empty() { stem.trim() } else { title };
    Named { artist: folder_artist, album, title: title.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(path: &str) -> Named {
        from_file_name(Path::new(path), Some(Path::new("/m")))
    }

    #[test]
    fn names_of_downloads_give_artist_and_title() {
        let n = named("/m/Boom/Boom - How Do You Do (Official Music Video) [Xl79bqBieT4].flac");
        assert_eq!(n.artist.as_deref(), Some("Boom"));
        assert_eq!(n.album, None);
        assert_eq!(n.title, "How Do You Do (Official Music Video)");
    }

    #[test]
    fn folders_give_artist_and_album() {
        let n = named("/m/aespa/My World/05 - I'm Unhappy.mp3");
        assert_eq!((n.artist.as_deref(), n.album.as_deref(), n.title.as_str()), (Some("aespa"), Some("My World"), "I'm Unhappy"));
        let n = named("/m/Alphaville/Big in Japan.mp3");
        assert_eq!((n.artist.as_deref(), n.album.as_deref(), n.title.as_str()), (Some("Alphaville"), None, "Big in Japan"));
    }

    #[test]
    fn brackets_that_are_part_of_the_title_stay() {
        assert_eq!(named("/m/X/Song [Live at the Royal Albert Hall].mp3").title, "Song [Live at the Royal Albert Hall]");
    }

    #[test]
    fn folding_ignores_case_and_a_leading_the() {
        assert_eq!(fold("The Beatles"), "beatles");
        assert_eq!(fold("Them"), "them");
        assert_eq!(fold("The"), "the");
    }
}
