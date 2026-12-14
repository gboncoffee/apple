//! Album art: the picture of a song's album, from its folder or its tags,
//! or else from the network.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::library::{Track, UNKNOWN_ALBUM};

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];

/// Art found, by song.
#[derive(Default)]
pub struct Art {
    found: HashMap<PathBuf, Option<PathBuf>>,
    /// The `online::generation` the art not found was looked for at.
    generation: u64,
}

/// Letters and digits only, lowercase: names compared loosely.
pub(crate) fn loose(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl Art {
    /// The file of the picture of `track`'s album, if it has one: a picture
    /// named as the song, or as its album, or `cover`/`folder`/`front`, or
    /// the only one, in its folder; else the one in its tags (written to
    /// the cache once); else the one found on the network (looked up in the
    /// background: songs with none are looked at again when one comes).
    pub fn of(&mut self, track: &Track) -> Option<PathBuf> {
        let generation = crate::online::generation();
        if generation != self.generation {
            self.found.retain(|_, f| f.is_some());
            self.generation = generation;
        }
        if let Some(f) = self.found.get(&track.path) {
            return f.clone();
        }
        let found = in_folder(track).or_else(|| embedded(&track.path)).or_else(|| crate::online::find(track));
        self.found.insert(track.path.clone(), found.clone());
        found
    }
}

fn in_folder(track: &Track) -> Option<PathBuf> {
    let dir = track.path.parent()?;
    let mut images: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())))
        .collect();
    images.sort();
    let stem = |p: &Path| loose(&p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let song = stem(&track.path);
    let artist = loose(&track.artist);
    let artist_title = format!("{artist}{}", loose(&track.title));
    if let Some(p) = images.iter().find(|p| stem(p) == song || stem(p) == artist_title) {
        return Some(p.clone());
    }
    let album = loose(&track.album);
    if track.album != UNKNOWN_ALBUM && album.len() >= 3
        && let Some(p) = images.iter().find(|p| stem(p).contains(&album))
    {
        return Some(p.clone());
    }
    for name in ["cover", "folder", "front", "album"] {
        if let Some(p) = images.iter().find(|p| stem(p) == name) {
            return Some(p.clone());
        }
    }
    // The only picture of the folder, unless it is named as another song
    // of the artist ("Artist-Song.jpg", beside singles).
    if images.len() == 1 && (artist.is_empty() || !stem(&images[0]).starts_with(&artist)) {
        return Some(images[0].clone());
    }
    None
}

/// The picture in the tags of the song at `path`, written to the cache.
fn embedded(path: &Path) -> Option<PathBuf> {
    use lofty::prelude::*;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    let cached = crate::store::cache_dir().join("covers").join(format!("{:016x}", h.finish()));
    if cached.exists() {
        return Some(cached);
    }
    let file = lofty::read_from_path(path).ok()?;
    let pic = file.tags().iter().flat_map(|t| t.pictures()).next()?;
    crate::store::write_atomic(&cached, pic.data()).ok()?;
    Some(cached)
}
