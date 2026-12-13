//! What the window lists: the songs of the source chosen, as the search and
//! the browser narrow them and the column chosen sorts them; and the artists
//! and albums the browser offers.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use crate::library::{Track, fold, natural_cmp};
use crate::store::{Column, Store};

/// The library's songs, with what searching them needs.
#[derive(Default)]
pub struct Lib {
    pub tracks: Vec<Track>,
    pub by_path: HashMap<PathBuf, usize>,
    /// What a search looks in, folded, by track.
    hay: Vec<String>,
}

impl Lib {
    pub fn new(tracks: Vec<Track>) -> Lib {
        let by_path = tracks.iter().enumerate().map(|(i, t)| (t.path.clone(), i)).collect();
        let hay = tracks.iter().map(|t| format!("{}\n{}\n{}\n{}\n{}", t.title, t.artist, t.album_artist, t.album, t.genre).to_lowercase()).collect();
        Lib { tracks, by_path, hay }
    }

    pub fn id(&self, path: &std::path::Path) -> Option<usize> {
        self.by_path.get(path).copied()
    }
}

/// Where the songs listed come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Music,
    /// A playlist of the store, by its index.
    Playlist(usize),
}

/// A song listed: its track, and its place in its list (a playlist's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub track: usize,
    pub pos: usize,
}

/// What the browser has chosen: an artist, an album (none: all).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Browse {
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// What the window lists.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub artists: Vec<String>,
    pub albums: Vec<String>,
    pub seconds: f64,
    pub bytes: u64,
}

/// What a view is made of.
pub struct Query<'a> {
    pub source: Source,
    pub search: &'a str,
    /// The browser's choices (none: the browser is hidden).
    pub browse: Option<&'a Browse>,
    pub sort: Option<(Column, bool)>,
}

/// Distinct values, sorted as a library sorts them.
fn distinct<'t>(values: impl Iterator<Item = &'t str>) -> Vec<String> {
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    for v in values {
        if !v.is_empty() {
            m.entry(fold(v)).or_insert_with(|| v.to_string());
        }
    }
    m.into_values().collect()
}

pub fn compare(a: &Track, b: &Track, column: Column) -> Ordering {
    let by = match column {
        Column::Position | Column::Genre | Column::Year | Column::Plays | Column::Rating => Ordering::Equal,
        Column::Name => fold(&a.title).cmp(&fold(&b.title)),
        Column::Time => a.duration.total_cmp(&b.duration),
        Column::Artist => fold(&a.artist).cmp(&fold(&b.artist)),
        Column::Album => fold(&a.album).cmp(&fold(&b.album)),
        Column::Added => a.added.cmp(&b.added),
    };
    by.then_with(|| natural_cmp(a, b))
}

/// The songs of `source`, in its own order.
fn base(lib: &Lib, store: &Store, source: Source) -> Vec<Row> {
    match source {
        Source::Music => (0..lib.tracks.len()).map(|track| Row { track, pos: track }).collect(),
        Source::Playlist(i) => match store.playlists.get(i) {
            // Positions are those in the playlist, missing songs skipped.
            Some(p) => p.tracks.iter().enumerate().filter_map(|(pos, path)| Some(Row { track: lib.id(path)?, pos })).collect(),
            None => vec![],
        },
    }
}

pub fn compute(lib: &Lib, store: &Store, q: &Query) -> View {
    let mut rows = base(lib, store, q.source);
    let words: Vec<String> = q.search.split_whitespace().map(str::to_lowercase).collect();
    if !words.is_empty() {
        rows.retain(|r| words.iter().all(|w| lib.hay[r.track].contains(w.as_str())));
    }
    let mut view = View::default();
    if let Some(b) = q.browse {
        let t = |r: &Row| &lib.tracks[r.track];
        let same = |v: &str, chosen: &Option<String>| chosen.as_ref().is_none_or(|c| fold(c) == fold(v));
        view.artists = distinct(rows.iter().map(|r| t(r).browse_artist()));
        rows.retain(|r| same(t(r).browse_artist(), &b.artist));
        view.albums = distinct(rows.iter().map(|r| t(r).album.as_str()));
        rows.retain(|r| same(&t(r).album, &b.album));
    }
    if let Some((column, down)) = q.sort {
        let mut idx: Vec<usize> = (0..rows.len()).collect();
        idx.sort_by(|&a, &b| {
            let o = if column == Column::Position {
                rows[a].pos.cmp(&rows[b].pos)
            } else {
                compare(&lib.tracks[rows[a].track], &lib.tracks[rows[b].track], column)
            };
            if down { o } else { o.reverse() }
        });
        rows = idx.into_iter().map(|i| rows[i]).collect();
    }
    view.seconds = rows.iter().map(|r| lib.tracks[r.track].duration).sum();
    view.bytes = rows.iter().map(|r| lib.tracks[r.track].size).sum();
    view.rows = rows;
    view
}

/// "1,688 songs, 4.6 days, 13.1 GB", as iTunes says what a list holds.
pub fn summary(songs: usize, seconds: f64, bytes: u64) -> String {
    let n = songs.to_string();
    let mut with_commas = String::new();
    for (i, c) in n.chars().enumerate() {
        if i > 0 && (n.len() - i).is_multiple_of(3) {
            with_commas.push(',');
        }
        with_commas.push(c);
    }
    let songs = if songs == 1 { "1 song".to_string() } else { format!("{with_commas} songs") };
    let time = if seconds >= 86_400.0 {
        format!("{:.1} days", seconds / 86_400.0)
    } else if seconds >= 3_600.0 {
        format!("{:.1} hours", seconds / 3_600.0)
    } else {
        format!("{} minutes", (seconds / 60.0).round() as u64)
    };
    let size = if bytes >= 1 << 30 { format!("{:.2} GB", bytes as f64 / (1u64 << 30) as f64) } else { format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64) };
    format!("{songs}, {time}, {size}")
}

/// Seconds as a clock says them: `3:07`, `1:02:03`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Playlist;

    pub fn track(title: &str, artist: &str, album: &str, genre: &str, n: u32) -> Track {
        Track {
            path: PathBuf::from(format!("/m/{artist}/{album}/{n} {title}.mp3")),
            title: title.into(),
            artist: artist.into(),
            album_artist: String::new(),
            album: album.into(),
            genre: genre.into(),
            year: Some(2000 + n as u16),
            track_no: Some(n),
            disc_no: None,
            duration: 60.0 * n as f64,
            size: 1000,
            mtime: n as u64,
            added: n as u64,
        }
    }

    fn lib() -> Lib {
        let mut t = vec![
            track("Big in Japan", "Alphaville", "Forever Young", "Synthpop", 1),
            track("Forever Young", "Alphaville", "Forever Young", "Synthpop", 2),
            track("Back in Black", "AC-DC", "Back in Black", "Rock", 3),
            track("Hells Bells", "AC-DC", "Back in Black", "Rock", 1),
            track("Thunderstruck", "AC-DC", "The Razors Edge", "Rock", 1),
        ];
        crate::library::sort_natural(&mut t);
        Lib::new(t)
    }

    fn titles(lib: &Lib, v: &View) -> Vec<String> {
        v.rows.iter().map(|r| lib.tracks[r.track].title.clone()).collect()
    }

    fn query(source: Source) -> Query<'static> {
        Query { source, search: "", browse: None, sort: None }
    }

    #[test]
    fn the_library_lists_by_artist_album_and_number() {
        let lib = lib();
        let v = compute(&lib, &Store::default(), &query(Source::Music));
        assert_eq!(titles(&lib, &v), ["Hells Bells", "Back in Black", "Thunderstruck", "Big in Japan", "Forever Young"]);
    }

    #[test]
    fn search_needs_every_word_anywhere() {
        let lib = lib();
        let v = compute(&lib, &Store::default(), &Query { search: "alpha YOUNG", ..query(Source::Music) });
        assert_eq!(titles(&lib, &v), ["Big in Japan", "Forever Young"]);
    }

    #[test]
    fn the_browser_narrows_artist_then_album() {
        let lib = lib();
        let browse = Browse { artist: Some("ac-dc".into()), album: Some("Back in Black".into()) };
        let v = compute(&lib, &Store::default(), &Query { browse: Some(&browse), ..query(Source::Music) });
        assert_eq!(v.artists, ["AC-DC", "Alphaville"]);
        assert_eq!(v.albums, ["Back in Black", "The Razors Edge"]);
        assert_eq!(titles(&lib, &v), ["Hells Bells", "Back in Black"]);
    }

    #[test]
    fn columns_sort_both_ways() {
        let lib = lib();
        let v = compute(&lib, &Store::default(), &Query { sort: Some((Column::Time, false)), ..query(Source::Music) });
        assert_eq!(titles(&lib, &v)[0], "Back in Black");
        let v = compute(&lib, &Store::default(), &Query { sort: Some((Column::Name, true)), ..query(Source::Music) });
        assert_eq!(titles(&lib, &v), ["Back in Black", "Big in Japan", "Forever Young", "Hells Bells", "Thunderstruck"]);
    }

    #[test]
    fn playlists_keep_their_order() {
        let lib = lib();
        let mut store = Store::default();
        let path = |title: &str| lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();
        store.playlists.push(Playlist { name: "p".into(), tracks: vec![path("Thunderstruck"), PathBuf::from("/gone.mp3"), path("Big in Japan")] });
        let v = compute(&lib, &store, &query(Source::Playlist(0)));
        assert_eq!(titles(&lib, &v), ["Thunderstruck", "Big in Japan"]);
        assert_eq!(v.rows[1].pos, 2);
    }

    #[test]
    fn summaries_read_as_itunes_says_them() {
        assert_eq!(summary(1688, 4.6 * 86_400.0, 13 * (1 << 30)), "1,688 songs, 4.6 days, 13.00 GB");
        assert_eq!(summary(1, 200.0, 5 << 20), "1 song, 3 minutes, 5.0 MB");
        assert_eq!(clock(187.0), "3:07");
        assert_eq!(clock(3723.0), "1:02:03");
    }
}
