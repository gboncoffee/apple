//! What the player keeps between runs: the user's playlists and the
//! settings of the window; and where the library's folders are.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::queue::Repeat;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(fallback))
}

/// Where the library cache and the store live (`~/.local/share/apple`).
pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("apple")
}

/// Where the configuration lives (`~/.config/apple`).
pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("apple")
}

/// Where extracted album art is kept (`~/.cache/apple`).
pub fn cache_dir() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").join("apple")
}

/// Writes `bytes` to `path` whole or not at all: to a file beside it, then
/// renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

/// The folders the library is read from, and whether album art missing
/// is looked up on the network.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub music_dirs: Vec<PathBuf>,
    #[serde(default = "yes")]
    pub download_art: bool,
}

fn yes() -> bool {
    true
}

impl Config {
    pub fn path() -> PathBuf {
        config_dir().join("config.json")
    }

    /// The configuration, written with its defaults if there was none: the
    /// desktop's music folder (`XDG_MUSIC_DIR` of `user-dirs.dirs`).
    pub fn load() -> Config {
        let path = Config::path();
        if let Some(c) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            return c;
        }
        let c = Config { music_dirs: vec![music_dir()], download_art: true };
        let _ = write_atomic(&path, &serde_json::to_vec_pretty(&c).unwrap_or_default());
        c
    }
}

/// The desktop's music folder.
fn music_dir() -> PathBuf {
    let dirs = std::fs::read_to_string(config_dir().with_file_name("user-dirs.dirs")).unwrap_or_default();
    for line in dirs.lines() {
        if let Some(v) = line.trim().strip_prefix("XDG_MUSIC_DIR=") {
            let v = v.trim_matches('"').replace("$HOME", &home().to_string_lossy());
            return PathBuf::from(v);
        }
    }
    home().join("Music")
}

/// A list of songs the user made, in their order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<PathBuf>,
}

/// A column of the list of songs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Column {
    /// The place of a song in its playlist.
    Position,
    Name,
    Time,
    Artist,
    Album,
    Added,
    // Columns no longer shown, kept so settings written with them still read.
    Genre,
    Year,
    Plays,
    Rating,
}

impl Column {
    /// The columns of the list.
    pub const SHOWN: [Column; 5] = [Column::Name, Column::Time, Column::Artist, Column::Album, Column::Added];

    pub fn title(self) -> &'static str {
        match self {
            Column::Position => "#",
            Column::Name => "Name",
            Column::Time => "Time",
            Column::Artist => "Artist",
            Column::Album => "Album",
            Column::Genre => "Genre",
            Column::Year => "Year",
            Column::Plays => "Plays",
            Column::Rating => "Rating",
            Column::Added => "Date Added",
        }
    }

    /// Its width at first, in points.
    pub fn default_width(self) -> f32 {
        match self {
            Column::Position => 34.0,
            Column::Name => 260.0,
            Column::Time => 50.0,
            Column::Artist => 170.0,
            Column::Album => 190.0,
            Column::Genre => 100.0,
            Column::Year => 44.0,
            Column::Plays => 44.0,
            Column::Rating => 70.0,
            Column::Added => 110.0,
        }
    }

    /// Whether it shares the room the others leave (and is not widened by hand).
    pub fn flexible(self) -> bool {
        matches!(self, Column::Name | Column::Artist | Column::Album)
    }

    /// The narrowest it gets, in points.
    pub fn min_width(self) -> f32 {
        match self {
            Column::Name => 120.0,
            _ => 70.0,
        }
    }

    /// Whether its text goes on its right edge (numbers).
    pub fn right_aligned(self) -> bool {
        matches!(self, Column::Position | Column::Time)
    }
}

/// How the window was left.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 0 to 1.
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub show_browser: bool,
    /// Whether the songs up next show beside the list.
    pub show_queue: bool,
    /// The column songs are sorted by, and whether downwards; none: in the
    /// order of their list.
    pub sort: Option<(Column, bool)>,
    pub widths: HashMap<Column, f32>,
    /// Whether the art pane shows the song playing (or the one selected).
    pub art_shows_playing: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            volume: 0.8,
            shuffle: false,
            repeat: Repeat::Off,
            show_browser: true,
            show_queue: true,
            sort: None,
            widths: HashMap::new(),
            art_shows_playing: false,
        }
    }
}

/// All the player keeps between runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub playlists: Vec<Playlist>,
    pub settings: Settings,
    /// Whether Rhythmbox's playlists were imported (they are, once).
    pub imported_rhythmbox: bool,
}

impl Store {
    pub fn path() -> PathBuf {
        data_dir().join("store.json")
    }

    /// The store written at `path` (none yet: an empty one). One that does
    /// not read is put aside, not overwritten: the user's playlists are in it.
    pub fn load(path: &Path) -> Store {
        let Ok(bytes) = std::fs::read(path) else { return Store::default() };
        match serde_json::from_slice::<Store>(&bytes) {
            Ok(mut s) => {
                // Sorts and widths of columns no longer shown go.
                let shown = |c: &Column| *c == Column::Position || Column::SHOWN.contains(c);
                if s.settings.sort.is_some_and(|(c, _)| !shown(&c)) {
                    s.settings.sort = None;
                }
                s.settings.widths.retain(|c, _| shown(c));
                s
            }
            Err(e) => {
                let aside = path.with_extension(format!("json.unreadable-{}", crate::library::now()));
                let _ = std::fs::rename(path, &aside);
                eprintln!("apple: {} does not read ({e}): kept as {}", path.display(), aside.display());
                Store::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_atomic(path, &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    /// A name for a new playlist not taken by another: `base`, `base 2`…
    pub fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.playlists.iter().any(|p| p.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_of_earlier_versions_read_without_what_is_gone() {
        let dir = std::env::temp_dir().join(format!("apple-store-{}", std::process::id()));
        let path = dir.join("store.json");
        let old = r#"{"playlists": [{"name": "Eurodance", "tracks": ["/m/a.mp3"]}],
            "stats": {"/m/a.mp3": {"plays": 3, "rating": 4}},
            "settings": {"volume": 0.5, "sort": ["Plays", false], "widths": {"Rating": 90.0, "Time": 60.0}}}"#;
        write_atomic(&path, old.as_bytes()).unwrap();
        let s = Store::load(&path);
        assert_eq!(s.playlists[0].name, "Eurodance");
        assert_eq!(s.settings.volume, 0.5);
        assert_eq!(s.settings.sort, None);
        assert_eq!(s.settings.widths, HashMap::from([(Column::Time, 60.0)]));
        assert!(path.exists(), "a store that reads is not put aside");
        let _ = std::fs::remove_dir_all(dir);
    }
}
