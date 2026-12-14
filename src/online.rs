//! Album art looked up on the network, for songs with none in their folder
//! or their tags, as Rhythmbox and Strawberry do: the cover of their album
//! on Deezer (or, failing it, the iTunes Store); for songs of no album, or
//! of one not found, the cover of the album the song is on there, or else a
//! picture of its artist.
//!
//! What is found is kept in the cache, and what is not is remembered for a
//! month, so each album, song and artist is asked for once. Lookups run in
//! a thread of their own, the one asked last first; the window and MPRIS
//! are told when a picture comes.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::engine::Notify;
use crate::library::{Track, UNKNOWN_ALBUM, UNKNOWN_ARTIST};
use crate::ui::art::loose;

/// How long a lookup that found nothing holds before it is made again.
const RETRY_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most songs waiting to be looked up (the ones asked for first go).
const MAX_WAITING: usize = 16;
/// The least time between two requests.
const SPACING: Duration = Duration::from_millis(300);
/// How long a request may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// What a picture is of.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    /// The cover of an album, by its artist.
    Album { artist: String, album: String },
    /// The cover of the album a song is on, by its artist.
    Song { artist: String, title: String },
    /// A picture of an artist.
    Artist(String),
}

/// Whether `name` names something: not empty (but for punctuation), nor
/// the name of what is not known.
fn known(name: &str, unknown: &str) -> bool {
    name != unknown && !loose(name).is_empty()
}

impl Key {
    /// What `track`'s art is looked for as, in order: its album's cover,
    /// that of the album its song is on, a picture of its artist.
    fn of(track: &Track) -> Vec<Key> {
        let mut keys = vec![];
        if known(&track.album, UNKNOWN_ALBUM) && known(track.browse_artist(), UNKNOWN_ARTIST) {
            keys.push(Key::Album { artist: track.browse_artist().to_string(), album: track.album.clone() });
        }
        if known(&track.artist, UNKNOWN_ARTIST) {
            if known(&track.title, "") {
                keys.push(Key::Song { artist: track.artist.clone(), title: track.title.clone() });
            }
            keys.push(Key::Artist(track.artist.clone()));
        }
        keys
    }

    /// The name of its file in the cache.
    fn name(&self) -> String {
        let mut h = DefaultHasher::new();
        let kind = match self {
            Key::Album { artist, album } => {
                (loose(artist), loose(album)).hash(&mut h);
                "album"
            }
            Key::Song { artist, title } => {
                (loose(artist), loose(title)).hash(&mut h);
                "song"
            }
            Key::Artist(artist) => {
                loose(artist).hash(&mut h);
                "artist"
            }
        };
        format!("{kind}-{:016x}", h.finish())
    }
}

/// What the cache knows of a key.
#[derive(Debug, PartialEq)]
enum Known {
    /// Its picture, in this file.
    Picture(PathBuf),
    /// That there is none (as of lately).
    Nothing,
    /// Nothing yet.
    Unknown,
}

/// What the cache says of a song's art.
#[derive(Debug, PartialEq)]
enum Answer {
    Picture(PathBuf),
    /// There is none, by any key.
    Nothing,
    /// Not known yet: it must be looked up.
    Ask,
}

/// The pictures found, and the keys none was found for, as files of a
/// folder: `<key>` holds the picture, an empty `<key>.none` says there is
/// none (until it is a month old).
struct Cache {
    root: PathBuf,
}

impl Cache {
    fn new() -> Cache {
        Cache { root: crate::store::cache_dir().join("covers").join("online") }
    }

    fn picture(&self, key: &Key) -> PathBuf {
        self.root.join(key.name())
    }

    fn none(&self, key: &Key) -> PathBuf {
        self.root.join(format!("{}.none", key.name()))
    }

    fn known(&self, key: &Key, now: SystemTime) -> Known {
        let picture = self.picture(key);
        if picture.is_file() {
            return Known::Picture(picture);
        }
        let since = std::fs::metadata(self.none(key)).and_then(|m| m.modified()).map(|t| now.duration_since(t).unwrap_or_default());
        if since.is_ok_and(|s| s < RETRY_AFTER) { Known::Nothing } else { Known::Unknown }
    }

    /// The picture of the first of `keys` that has one, if none before it
    /// is still unknown.
    fn answer(&self, keys: &[Key], now: SystemTime) -> Answer {
        for key in keys {
            match self.known(key, now) {
                Known::Picture(p) => return Answer::Picture(p),
                Known::Nothing => {}
                Known::Unknown => return Answer::Ask,
            }
        }
        Answer::Nothing
    }

    /// Keeps the picture of `key`, or that it has none.
    fn keep(&self, key: &Key, picture: Option<&[u8]>) -> Result<(), String> {
        match picture {
            Some(bytes) => {
                crate::store::write_atomic(&self.picture(key), bytes)?;
                let _ = std::fs::remove_file(self.none(key));
                Ok(())
            }
            None => crate::store::write_atomic(&self.none(key), &[]),
        }
    }
}

/// Bumped whenever a picture is found: art not found before may be there
/// now.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// How many pictures were found so far (art not found is looked for again
/// when it changes).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The songs waiting to be looked up, and those to tell when a picture
/// comes.
struct Online {
    /// The one asked for last at the back.
    waiting: Mutex<VecDeque<Track>>,
    wake: Condvar,
    notify: Arc<Notify>,
}

static ONLINE: OnceLock<Online> = OnceLock::new();

/// Starts looking art up, if `enabled`, telling `notify` when a picture
/// comes. Until then, only what the cache holds is found.
pub fn start(notify: Arc<Notify>, enabled: bool) {
    if !enabled || ONLINE.set(Online { waiting: Mutex::default(), wake: Condvar::new(), notify }).is_err() {
        return;
    }
    let online = ONLINE.get().expect("just set");
    if let Err(e) = std::thread::Builder::new().name("apple-art".into()).spawn(move || online.run()) {
        eprintln!("apple: no album art from the network: {e}");
    }
}

/// The picture found on the network for `track`'s art, if the cache has
/// it. What is not known yet is looked up, and [`generation`] changes when
/// a picture comes.
pub fn find(track: &Track) -> Option<PathBuf> {
    match Cache::new().answer(&Key::of(track), SystemTime::now()) {
        Answer::Picture(p) => Some(p),
        Answer::Nothing => None,
        Answer::Ask => {
            if let Some(online) = ONLINE.get() {
                online.ask(track);
            }
            None
        }
    }
}

impl Online {
    fn ask(&self, track: &Track) {
        let mut waiting = self.waiting.lock().unwrap();
        waiting.retain(|t| t.path != track.path);
        waiting.push_back(track.clone());
        while waiting.len() > MAX_WAITING {
            waiting.pop_front();
        }
        self.wake.notify_one();
    }

    fn next(&self) -> Track {
        let mut waiting = self.waiting.lock().unwrap();
        loop {
            if let Some(t) = waiting.pop_back() {
                return t;
            }
            waiting = self.wake.wait(waiting).unwrap();
        }
    }

    fn run(&self) {
        let mut net = Net::new();
        // Whether the last lookup failed (failures in a row are told once).
        let mut failing = false;
        loop {
            let track = self.next();
            let cache = Cache::new();
            for key in Key::of(&track) {
                // Another song (of its album, of its artist) may have found it.
                match cache.known(&key, SystemTime::now()) {
                    Known::Picture(_) => break,
                    Known::Nothing => continue,
                    Known::Unknown => {}
                }
                let found = match net.look_up(&key) {
                    Ok(found) => found,
                    Err(e) => {
                        if !failing {
                            eprintln!("apple: no album art from the network: {e}");
                        }
                        failing = true;
                        break;
                    }
                };
                failing = false;
                if let Err(e) = cache.keep(&key, found.as_deref()) {
                    eprintln!("apple: {e}");
                    break;
                }
                if found.is_some() {
                    GENERATION.fetch_add(1, Ordering::Relaxed);
                    self.notify.notify();
                    break;
                }
            }
        }
    }
}

/// Requests to Deezer and the iTunes Store, one at a time.
struct Net {
    agent: ureq::Agent,
    last: Option<Instant>,
}

impl Net {
    fn new() -> Net {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("apple/", env!("CARGO_PKG_VERSION")))
            .build();
        Net { agent: config.into(), last: None }
    }

    /// What is at `url` (at most 10 MB).
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        if let Some(wait) = self.last.and_then(|l| SPACING.checked_sub(l.elapsed())) {
            std::thread::sleep(wait);
        }
        self.last = Some(Instant::now());
        let mut response = self.agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
        response.body_mut().read_to_vec().map_err(|e| format!("{url}: {e}"))
    }

    /// The picture of `key`, if Deezer or the iTunes Store has one.
    fn look_up(&mut self, key: &Key) -> Result<Option<Vec<u8>>, String> {
        let deezer = self.get(&deezer_url(key)).and_then(|body| from_deezer(key, &body));
        if let Ok(Some(url)) = &deezer {
            return self.picture(url).map(Some);
        }
        let itunes = match itunes_url(key) {
            Some(url) => self.get(&url).and_then(|body| from_itunes(key, &body)),
            None => Ok(None),
        };
        match (deezer, itunes) {
            (_, Ok(Some(url))) => self.picture(&url).map(Some),
            (Err(e), _) | (_, Err(e)) => Err(e),
            _ => Ok(None),
        }
    }

    fn picture(&mut self, url: &str) -> Result<Vec<u8>, String> {
        let bytes = self.get(url)?;
        if is_picture(&bytes) { Ok(bytes) } else { Err(format!("{url}: not a picture")) }
    }
}

/// Whether `bytes` are those of a JPEG, PNG, WebP or GIF picture.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || (bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(b"GIF8")
}

/// Whether two names are the same, loosely: but for case, spaces and
/// punctuation, or for what one adds at its end ("Discovery
/// (Remastered)").
fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (loose(a), loose(b));
    let short = a.chars().count().min(b.chars().count());
    short > 0 && (a == b || (short >= 3 && (a.starts_with(&b) || b.starts_with(&a))))
}

fn encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// A name as a quoted term of a Deezer search.
fn term(s: &str) -> String {
    format!("\"{}\"", s.replace('"', " ").trim())
}

fn deezer_url(key: &Key) -> String {
    let (kind, q) = match key {
        Key::Album { artist, album } => ("album", format!("artist:{} album:{}", term(artist), term(album))),
        Key::Song { artist, title } => ("track", format!("artist:{} track:{}", term(artist), term(title))),
        Key::Artist(artist) => ("artist", artist.clone()),
    };
    format!("https://api.deezer.com/search/{kind}?limit=10&q={}", encode(&q))
}

/// The iTunes Store has pictures of albums only (those of songs are their
/// albums').
fn itunes_url(key: &Key) -> Option<String> {
    let (entity, term) = match key {
        Key::Album { artist, album } => ("album", format!("{artist} {album}")),
        Key::Song { artist, title } => ("song", format!("{artist} {title}")),
        Key::Artist(_) => return None,
    };
    Some(format!("https://itunes.apple.com/search?media=music&entity={entity}&limit=10&term={}", encode(&term)))
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| format!("an answer that does not read ({e})"))
}

/// Deezer's answer to a search (with no `data`, its error).
#[derive(Deserialize)]
struct Deezer<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct DeezerArtist {
    name: String,
    picture_xl: Option<String>,
}

#[derive(Deserialize)]
struct DeezerAlbum {
    title: String,
    cover_xl: Option<String>,
    /// Not given for the album of a song.
    artist: Option<DeezerArtist>,
}

#[derive(Deserialize)]
struct DeezerTrack {
    title: String,
    artist: DeezerArtist,
    album: DeezerAlbum,
}

/// Whether a picture of Deezer is one, not the blank of what has none
/// (`…/cover//1000x1000…`).
fn drawn(url: &str) -> bool {
    !url.contains("//1000x1000") && !url.is_empty()
}

/// The picture Deezer answered a search for `key` with, if any.
fn from_deezer(key: &Key, body: &[u8]) -> Result<Option<String>, String> {
    let url = match key {
        Key::Album { artist, album } => parse::<Deezer<DeezerAlbum>>(body)?
            .data
            .into_iter()
            .filter(|a| similar(&a.title, album) && a.artist.as_ref().is_some_and(|x| similar(&x.name, artist)))
            .find_map(|a| a.cover_xl.filter(|u| drawn(u))),
        Key::Song { artist, title } => parse::<Deezer<DeezerTrack>>(body)?
            .data
            .into_iter()
            .filter(|t| similar(&t.title, title) && similar(&t.artist.name, artist))
            .find_map(|t| t.album.cover_xl.filter(|u| drawn(u))),
        Key::Artist(artist) => parse::<Deezer<DeezerArtist>>(body)?
            .data
            .into_iter()
            .filter(|a| loose(&a.name) == loose(artist))
            .find_map(|a| a.picture_xl.filter(|u| drawn(u))),
    };
    Ok(url)
}

/// The iTunes Store's answer to a search (with no `results`, its error).
#[derive(Deserialize)]
struct ITunes {
    results: Vec<ITunesItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ITunesItem {
    artist_name: String,
    collection_name: Option<String>,
    track_name: Option<String>,
    artwork_url100: Option<String>,
}

/// The picture the iTunes Store answered a search for `key` with, if any,
/// at 600 pixels a side.
fn from_itunes(key: &Key, body: &[u8]) -> Result<Option<String>, String> {
    let results = parse::<ITunes>(body)?.results;
    let matches = |item: &ITunesItem| match key {
        Key::Album { artist, album } => similar(&item.artist_name, artist) && item.collection_name.as_deref().is_some_and(|n| similar(n, album)),
        Key::Song { artist, title } => similar(&item.artist_name, artist) && item.track_name.as_deref().is_some_and(|n| similar(n, title)),
        Key::Artist(_) => false,
    };
    Ok(results.into_iter().filter(matches).find_map(|i| i.artwork_url100).map(|u| u.replace("100x100bb", "600x600bb")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(artist: &str, album: &str, title: &str) -> Track {
        Track {
            path: PathBuf::from(format!("/m/{artist} - {title}.mp3")),
            title: title.into(),
            artist: artist.into(),
            album_artist: String::new(),
            album: album.into(),
            genre: String::new(),
            year: None,
            track_no: None,
            disc_no: None,
            duration: 0.0,
            size: 0,
            mtime: 0,
            added: 0,
        }
    }

    fn album(artist: &str, album: &str) -> Key {
        Key::Album { artist: artist.into(), album: album.into() }
    }

    fn song(artist: &str, title: &str) -> Key {
        Key::Song { artist: artist.into(), title: title.into() }
    }

    #[test]
    fn songs_of_no_album_are_looked_for_by_their_name_and_artist() {
        let daft = track("Daft Punk", "Discovery", "One More Time");
        assert_eq!(Key::of(&daft), vec![album("Daft Punk", "Discovery"), song("Daft Punk", "One More Time"), Key::Artist("Daft Punk".into())]);
        let single = track("Alphaville", UNKNOWN_ALBUM, "Big in Japan");
        assert_eq!(Key::of(&single), vec![song("Alphaville", "Big in Japan"), Key::Artist("Alphaville".into())]);
        assert_eq!(Key::of(&track(UNKNOWN_ARTIST, UNKNOWN_ALBUM, "Untitled")), vec![]);
        let mut various = track("Haddaway", "Now 80s", "What Is Love");
        various.album_artist = "Various Artists".into();
        assert_eq!(Key::of(&various)[0], album("Various Artists", "Now 80s"));
    }

    #[test]
    fn keys_are_named_loosely_and_apart() {
        assert_eq!(album("Daft Punk", "Discovery").name(), album("daft punk", "Discovery!").name());
        assert_ne!(album("Daft Punk", "Discovery").name(), song("Daft Punk", "Discovery").name());
        assert!(Key::Artist("aespa".into()).name().starts_with("artist-"));
    }

    #[test]
    fn names_are_similar_but_for_what_editions_add() {
        assert!(similar("Discovery", "discovery"));
        assert!(similar("Discovery (Remastered)", "Discovery"));
        assert!(similar("Alphaville", "Alphaville feat. Someone"));
        assert!(!similar("Discovery", "Homework"));
        assert!(!similar("", ""));
        assert!(!similar("A", "ABBA"));
    }

    #[test]
    fn the_first_key_known_with_a_picture_answers_once_those_before_have_none() {
        let root = std::env::temp_dir().join(format!("apple-online-{}", std::process::id()));
        let cache = Cache { root: root.clone() };
        let keys = Key::of(&track("Alphaville", "Forever Young", "Big in Japan"));
        let now = SystemTime::now();
        assert_eq!(cache.answer(&keys, now), Answer::Ask);
        cache.keep(&keys[1], Some(b"\xFF\xD8\xFFsong")).unwrap();
        assert_eq!(cache.answer(&keys, now), Answer::Ask, "the album's cover is not known yet");
        cache.keep(&keys[0], None).unwrap();
        assert_eq!(cache.answer(&keys, now), Answer::Picture(cache.picture(&keys[1])));
        let later = now + RETRY_AFTER + Duration::from_secs(1);
        assert_eq!(cache.answer(&keys, later), Answer::Ask, "a month on, the album is looked for again");
        cache.keep(&keys[1], None).unwrap();
        cache.keep(&keys[2], None).unwrap();
        std::fs::remove_file(cache.picture(&keys[1])).unwrap();
        assert_eq!(cache.answer(&keys, now), Answer::Nothing);
        cache.keep(&keys[0], Some(b"\xFF\xD8\xFFalbum")).unwrap();
        assert!(!cache.none(&keys[0]).exists(), "a picture found clears that there was none");
        assert_eq!(cache.answer(&keys, now), Answer::Picture(cache.picture(&keys[0])));
        let _ = std::fs::remove_dir_all(root);
    }

    const COVER: &str = "https://cdn-images.dzcdn.net/images/cover/5718f7c81c27e0b2417e2a4c45224f8a/1000x1000-000000-80-0-0.jpg";

    #[test]
    fn deezer_answers_with_the_picture_of_what_matches() {
        let albums = format!(
            r#"{{"data": [
                {{"title": "Homework", "cover_xl": "https://x/other.jpg", "artist": {{"name": "Daft Punk"}}}},
                {{"title": "Discovery", "cover_xl": "https://cdn-images.dzcdn.net/images/cover//1000x1000-000000-80-0-0.jpg", "artist": {{"name": "Daft Punk"}}}},
                {{"title": "Discovery (Remastered)", "cover_xl": "{COVER}", "artist": {{"name": "Daft Punk"}}}}
            ], "total": 3}}"#
        );
        assert_eq!(from_deezer(&album("Daft Punk", "Discovery"), albums.as_bytes()), Ok(Some(COVER.to_string())));
        assert_eq!(from_deezer(&album("Justice", "Discovery"), albums.as_bytes()), Ok(None));

        let tracks = format!(
            r#"{{"data": [{{"title": "Big in Japan", "artist": {{"name": "Alphaville"}}, "album": {{"title": "Forever Young", "cover_xl": "{COVER}"}}}}]}}"#
        );
        assert_eq!(from_deezer(&song("Alphaville", "Big in Japan"), tracks.as_bytes()), Ok(Some(COVER.to_string())));

        let artists = r#"{"data": [
            {"name": "Nobody Known", "picture_xl": "https://cdn-images.dzcdn.net/images/artist//1000x1000-000000-80-0-0.jpg"},
            {"name": "aespa", "picture_xl": "https://x/aespa.jpg"}
        ]}"#;
        assert_eq!(from_deezer(&Key::Artist("Aespa".into()), artists.as_bytes()), Ok(Some("https://x/aespa.jpg".into())));
        assert_eq!(from_deezer(&Key::Artist("Nobody Known".into()), artists.as_bytes()), Ok(None));
        assert_eq!(from_deezer(&Key::Artist("aes".into()), artists.as_bytes()), Ok(None), "artists match whole");

        assert_eq!(from_deezer(&Key::Artist("x".into()), br#"{"data": [], "total": 0}"#), Ok(None));
        let quota = br#"{"error": {"type": "Exception", "message": "Quota limit exceeded", "code": 4}}"#;
        assert!(from_deezer(&Key::Artist("x".into()), quota).is_err(), "an error is not an answer");
    }

    #[test]
    fn the_itunes_store_answers_with_its_picture_larger() {
        let body = br#"{"resultCount": 2, "results": [
            {"artistName": "Daft Punk", "collectionName": "Random Access Memories", "artworkUrl100": "https://a/x/100x100bb.jpg"},
            {"artistName": "Daft Punk", "collectionName": "Discovery", "artworkUrl100": "https://a/y/100x100bb.jpg"}
        ]}"#;
        assert_eq!(from_itunes(&album("Daft Punk", "Discovery"), body), Ok(Some("https://a/y/600x600bb.jpg".into())));
        let songs = br#"{"results": [{"artistName": "Alphaville", "trackName": "Big In Japan", "collectionName": "Forever Young", "artworkUrl100": "https://a/z/100x100bb.jpg"}]}"#;
        assert_eq!(from_itunes(&song("Alphaville", "Big in Japan"), songs), Ok(Some("https://a/z/600x600bb.jpg".into())));
        assert_eq!(from_itunes(&song("Alphaville", "Sounds Like a Melody"), songs), Ok(None));
        assert!(from_itunes(&song("a", "b"), br#"{"errorMessage": "Invalid value(s) for key(s): [mediaType]"}"#).is_err());
        assert_eq!(itunes_url(&Key::Artist("aespa".into())), None);
    }

    #[test]
    fn searches_are_quoted_and_encoded() {
        let url = deezer_url(&album("Daft \"Punk\"", "Discovery"));
        assert_eq!(url, "https://api.deezer.com/search/album?limit=10&q=artist%3A%22Daft%20%20Punk%22%20album%3A%22Discovery%22");
    }

    #[test]
    fn pictures_are_told_from_what_is_not() {
        assert!(is_picture(b"\xFF\xD8\xFF\xE0rest"));
        assert!(is_picture(b"\x89PNG\r\n\x1a\nrest"));
        assert!(is_picture(b"RIFF\0\0\0\0WEBPrest"));
        assert!(!is_picture(b"<html>"));
    }
}
