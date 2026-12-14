//! MPRIS: the player on the session bus (`org.mpris.MediaPlayer2.apple`),
//! so media keys, `playerctl` and the desktop's media controls drive it and
//! show what plays, whether its window draws or not.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::interface;

use crate::engine::{Command, Controls, State};
use crate::queue::Repeat;
use crate::ui::art::Art;

const PATH: &str = "/org/mpris/MediaPlayer2";

/// Starts serving MPRIS in a thread of its own (nothing, if the bus is not there).
pub fn spawn(controls: Controls) {
    let _ = std::thread::Builder::new().name("apple-mpris".into()).spawn(move || {
        if let Err(e) = serve(controls) {
            eprintln!("apple: no media keys (MPRIS): {e}");
        }
    });
}

fn serve(controls: Controls) -> zbus::Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    controls.notify.add(move || {
        let _ = tx.send(());
    });
    let conn = zbus::blocking::connection::Builder::session()?
        .name("org.mpris.MediaPlayer2.apple")?
        .serve_at(PATH, Root)?
        .serve_at(PATH, Player { controls: controls.clone(), art: std::sync::Mutex::new(Art::default()) })?
        .build()?;
    let iface = conn.object_server().interface::<_, Player>(PATH)?;
    let mut last = Seen::of(&controls);
    let mut at = Instant::now();
    while rx.recv().is_ok() {
        while rx.try_recv().is_ok() {}
        let now = Seen::of(&controls);
        let player = iface.get();
        let e = iface.signal_emitter();
        zbus::block_on(async {
            if now.state != last.state {
                player.playback_status_changed(e).await?;
            }
            // A new song, or a picture found on the network for it.
            if now.track != last.track || now.art != last.art {
                player.metadata_changed(e).await?;
            }
            if (now.volume - last.volume).abs() > 1e-3 {
                player.volume_changed(e).await?;
            }
            if now.shuffle != last.shuffle {
                player.shuffle_changed(e).await?;
            }
            if now.repeat != last.repeat {
                player.loop_status_changed(e).await?;
            }
            // A jump in the position, not time going by: a seek.
            let expected = if last.state == State::Playing { last.position + at.elapsed().as_secs_f64() } else { last.position };
            if now.track == last.track && (now.position - expected).abs() > 1.0 {
                Player::seeked(e, (now.position * 1e6) as i64).await?;
            }
            zbus::Result::Ok(())
        })?;
        last = now;
        at = Instant::now();
    }
    Ok(())
}

/// What MPRIS says, as last said.
struct Seen {
    state: State,
    track: Option<std::path::PathBuf>,
    position: f64,
    volume: f32,
    shuffle: bool,
    repeat: Repeat,
    /// How many pictures were found on the network.
    art: u64,
}

impl Seen {
    fn of(c: &Controls) -> Seen {
        let s = c.lock();
        Seen {
            state: s.status.state,
            track: s.status.track.as_ref().map(|t| t.path.clone()),
            position: s.status.position,
            volume: s.status.volume,
            shuffle: s.queue.shuffle(),
            repeat: s.queue.repeat,
            art: crate::online::generation(),
        }
    }
}

struct Root;

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Apple".into()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "apple".into()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec![]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct Player {
    controls: Controls,
    art: std::sync::Mutex<Art>,
}

fn value<'a>(v: impl Into<Value<'a>>) -> OwnedValue {
    OwnedValue::try_from(v.into()).expect("a value with no file descriptors")
}

fn file_url(path: &std::path::Path) -> String {
    let encoded = percent_encoding::utf8_percent_encode(&path.to_string_lossy(), percent_encoding::NON_ALPHANUMERIC)
        .to_string()
        .replace("%2F", "/")
        .replace("%2E", ".")
        .replace("%2D", "-")
        .replace("%5F", "_");
    format!("file://{encoded}")
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.controls.send(Command::Next);
    }
    fn previous(&self) {
        self.controls.send(Command::Previous);
    }
    fn pause(&self) {
        self.controls.send(Command::Pause);
    }
    fn play_pause(&self) {
        self.controls.send(Command::Toggle);
    }
    fn stop(&self) {
        self.controls.send(Command::Stop);
    }
    fn play(&self) {
        let state = self.controls.lock().status.state;
        self.controls.send(if state == State::Paused { Command::Resume } else { Command::Toggle });
    }
    fn seek(&self, offset: i64) {
        let position = self.controls.lock().status.position;
        self.controls.send(Command::Seek(position + offset as f64 / 1e6));
    }
    fn set_position(&self, _track: ObjectPath<'_>, position: i64) {
        self.controls.send(Command::Seek(position as f64 / 1e6));
    }
    fn open_uri(&self, _uri: &str) {}

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        match self.controls.lock().status.state {
            State::Playing => "Playing",
            State::Paused => "Paused",
            State::Stopped => "Stopped",
        }
        .into()
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        match self.controls.lock().queue.repeat {
            Repeat::Off => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
        .into()
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.controls.lock().queue.shuffle()
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let track = self.controls.lock().status.track.clone();
        let mut m = HashMap::new();
        let Some(t) = track else {
            m.insert("mpris:trackid".into(), value(ObjectPath::from_static_str_unchecked("/org/mpris/MediaPlayer2/TrackList/NoTrack")));
            return m;
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        t.path.hash(&mut h);
        let id = OwnedObjectPath::try_from(format!("/org/mpris/MediaPlayer2/track/t{:016x}", h.finish())).expect("a valid object path");
        m.insert("mpris:trackid".into(), value(id));
        m.insert("mpris:length".into(), value((t.duration * 1e6) as i64));
        m.insert("xesam:title".into(), value(t.title.clone()));
        m.insert("xesam:artist".into(), value(vec![t.artist.clone()]));
        m.insert("xesam:album".into(), value(t.album.clone()));
        if !t.album_artist.is_empty() {
            m.insert("xesam:albumArtist".into(), value(vec![t.album_artist.clone()]));
        }
        if !t.genre.is_empty() {
            m.insert("xesam:genre".into(), value(vec![t.genre.clone()]));
        }
        if let Some(n) = t.track_no {
            m.insert("xesam:trackNumber".into(), value(n as i32));
        }
        m.insert("xesam:url".into(), value(file_url(&t.path)));
        if let Some(art) = self.art.lock().unwrap().of(&t) {
            m.insert("mpris:artUrl".into(), value(file_url(&art)));
        }
        m
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.controls.lock().status.volume as f64
    }
    #[zbus(property)]
    fn set_volume(&self, v: f64) {
        self.controls.send(Command::Volume(v.clamp(0.0, 1.0) as f32));
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.controls.lock().status.position * 1e6) as i64
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}
