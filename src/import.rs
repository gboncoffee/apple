//! Playlists of other players, imported on the first run: Rhythmbox's
//! static playlists (`playlists.xml`).

use std::path::{Path, PathBuf};

use crate::store::Playlist;

/// Where Rhythmbox keeps its playlists, and where the user kept a copy.
pub fn rhythmbox_files() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    vec![home.join(".local/share/rhythmbox/playlists.xml"), home.join("src/playlists.xml")]
}

/// The static playlists of a Rhythmbox `playlists.xml`, with the songs of
/// them that exist (automatic playlists and the play queue are not kept).
pub fn rhythmbox(xml: &str, exists: impl Fn(&Path) -> bool) -> Vec<Playlist> {
    let mut out = vec![];
    let mut rest = xml;
    while let Some(start) = rest.find("<playlist ") {
        rest = &rest[start..];
        let Some(gt) = rest.find('>') else { break };
        let open = &rest[..gt];
        let body;
        if open.ends_with('/') {
            // `<playlist … />`: nothing in it.
            body = "";
            rest = &rest[gt + 1..];
        } else {
            let after = &rest[gt + 1..];
            let close = after.find("</playlist>").unwrap_or(after.len());
            body = &after[..close];
            rest = &after[close..];
        }
        if attribute(open, "type").as_deref() != Some("static") {
            continue;
        }
        let Some(name) = attribute(open, "name") else { continue };
        let mut tracks = vec![];
        let mut body = body;
        while let Some(s) = body.find("<location>") {
            body = &body[s + "<location>".len()..];
            let e = body.find("</location>").unwrap_or(body.len());
            if let Some(path) = file_uri(&unescape(&body[..e]))
                && exists(&path)
            {
                tracks.push(path);
            }
            body = &body[e..];
        }
        out.push(Playlist { name, tracks });
    }
    out
}

/// The value of the attribute `name` of the tag `open`.
fn attribute(open: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let s = open.find(&key)? + key.len();
    let e = open[s..].find('"')? + s;
    Some(unescape(&open[s..e]))
}

/// XML's escapes undone.
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The path a `file://` URI names.
fn file_uri(uri: &str) -> Option<PathBuf> {
    let path = uri.strip_prefix("file://")?;
    let bytes = percent_encoding::percent_decode_str(path).collect::<Vec<u8>>();
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0"?>
<rhythmdb-playlists>
  <playlist name="My Top Rated" type="automatic" sort-key="Rating">
    <conjunction><equals prop="type">song</equals></conjunction>
  </playlist>
  <playlist name="Eurodance &amp; more" show-browser="true" type="static">
    <location>file:///m/Alphaville/Big%20in%20Japan.mp3</location>
    <location>file:///m/Boom/Boom%20-%20How%20Do%20You%20Do%20%EF%BD%9C%20x.flac</location>
    <location>file:///m/gone.mp3</location>
  </playlist>
  <playlist name="Empty" type="static"/>
  <playlist name="Play Queue" type="queue">
    <location>file:///m/Alphaville/Big%20in%20Japan.mp3</location>
  </playlist>
</rhythmdb-playlists>"#;

    #[test]
    fn static_playlists_are_read_with_the_songs_that_exist() {
        let lists = rhythmbox(XML, |p| !p.ends_with("gone.mp3"));
        assert_eq!(lists.len(), 2, "{lists:?}");
        assert_eq!(lists[0].name, "Eurodance & more");
        assert_eq!(lists[0].tracks, [PathBuf::from("/m/Alphaville/Big in Japan.mp3"), PathBuf::from("/m/Boom/Boom - How Do You Do ｜ x.flac")]);
        assert_eq!(lists[1].name, "Empty");
        assert!(lists[1].tracks.is_empty());
    }
}
