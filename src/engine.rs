//! The audio engine: a thread of its own that plays the queue through the
//! desktop's sound server (rodio, on ALSA, on PipeWire).
//!
//! It goes from song to song by itself, so playback goes on while the
//! window draws nothing (hidden, minimized): shortly before a song ends it
//! appends the next one to the player, which then plays it without a gap.
//! The window and the media keys (MPRIS) send it [`Command`]s and read
//! what it does in [`Shared`]; it calls [`Notify`] when that changes.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rodio::{Decoder, MixerDeviceSink, Player, Source};

use crate::library::Track;
use crate::queue::Queue;
use crate::spectrum::{Scope, Tap};

/// What the engine is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Plays the queue's current song from its start.
    PlayCurrent,
    /// Pauses what plays, plays what is paused.
    Toggle,
    Pause,
    Resume,
    Stop,
    Next,
    /// The song before (or this one again from its start, if it played
    /// more than a few seconds).
    Previous,
    /// Goes to a place of the song, in seconds.
    Seek(f64),
    /// 0 to 1.
    Volume(f32),
    /// The queue changed: the song appended to play next may be another.
    QueueChanged,
    Quit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// What plays, and where in it.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub state: State,
    pub track: Option<Track>,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    /// What went wrong last, if anything.
    pub error: Option<String>,
}

/// What the engine and the window share.
#[derive(Debug, Default)]
pub struct Shared {
    pub queue: Queue,
    pub status: Status,
}

/// Those to tell when what the engine does changes: the window (to draw
/// again) and MPRIS (to say so on the bus).
#[derive(Default)]
pub struct Notify(Mutex<Vec<Box<dyn Fn() + Send>>>);

impl Notify {
    pub fn add(&self, f: impl Fn() + Send + 'static) {
        self.0.lock().unwrap().push(Box::new(f));
    }

    pub fn notify(&self) {
        for f in self.0.lock().unwrap().iter() {
            f();
        }
    }
}

/// How the window and MPRIS talk to the engine.
#[derive(Clone)]
pub struct Controls {
    tx: Sender<Command>,
    pub shared: Arc<Mutex<Shared>>,
    pub notify: Arc<Notify>,
    /// The sound just played, for the visualizer.
    pub scope: Arc<Scope>,
}

impl Controls {
    pub fn new(tx: Sender<Command>, shared: Arc<Mutex<Shared>>, notify: Arc<Notify>, scope: Arc<Scope>) -> Controls {
        Controls { tx, shared, notify, scope }
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Starts the engine in a thread of its own.
pub fn spawn(shared: Arc<Mutex<Shared>>, notify: Arc<Notify>, volume: f32) -> Controls {
    let (tx, rx) = std::sync::mpsc::channel();
    shared.lock().unwrap().status.volume = volume;
    let scope = Arc::new(Scope::default());
    let engine = Engine {
        sink: None,
        player: None,
        loaded: VecDeque::new(),
        shared: shared.clone(),
        notify: notify.clone(),
        scope: scope.clone(),
        volume,
        preloaded: false,
    };
    std::thread::Builder::new().name("apple-audio".into()).spawn(move || engine.run(rx)).expect("cannot start the audio thread");
    Controls::new(tx, shared, notify, scope)
}

/// Seconds a song must have played for "previous" to start it over.
const RESTART_AFTER: f64 = 3.0;
/// Seconds before the end of a song at which the next one is appended.
const PRELOAD_BEFORE: f64 = 2.5;

struct Engine {
    sink: Option<MixerDeviceSink>,
    player: Option<Player>,
    /// The songs appended to the player, the one playing first.
    loaded: VecDeque<Track>,
    shared: Arc<Mutex<Shared>>,
    notify: Arc<Notify>,
    scope: Arc<Scope>,
    volume: f32,
    /// Whether appending the next song was tried (it may not open).
    preloaded: bool,
}

/// A song's file being decoded, what it plays tapped for the visualizer.
type Song = Tap<Decoder<std::io::BufReader<std::fs::File>>>;

/// A song's file, ready to play (what it plays tapped for `scope`), and
/// its length in seconds (if it says).
fn open(track: &Track, scope: &Arc<Scope>) -> Result<(Song, Option<f64>), String> {
    let file = std::fs::File::open(&track.path).map_err(|e| format!("cannot open {}: {e}", track.path.display()))?;
    let decoder = Decoder::try_from(file).map_err(|e| format!("cannot decode {}: {e}", track.path.display()))?;
    let duration = decoder.total_duration().map(|d| d.as_secs_f64()).filter(|d| *d > 0.0);
    Ok((Tap::new(decoder, scope.clone()), duration))
}

/// The gain of a volume, as ears hear it: loudness goes about as its square.
fn gain(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(2)
}

impl Engine {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            let playing = self.lock().status.state == State::Playing;
            let wait = if playing { Duration::from_millis(40) } else { Duration::from_millis(500) };
            match rx.recv_timeout(wait) {
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(c) => self.handle(c),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
    }

    fn handle(&mut self, c: Command) {
        match c {
            Command::PlayCurrent => {
                let current = self.lock().queue.current().cloned();
                match current {
                    Some(t) => self.play(t, 0),
                    None => self.stop(),
                }
            }
            Command::Toggle => {
                let state = self.lock().status.state;
                match state {
                    State::Playing => self.pause(),
                    State::Paused => self.resume(),
                    State::Stopped => self.handle(Command::PlayCurrent),
                }
            }
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Stop => self.stop(),
            Command::Next => {
                let next = self.lock().queue.advance(true);
                match next {
                    Some(t) => self.play(t, 0),
                    None => self.stop(),
                }
            }
            Command::Previous => {
                let (position, state) = {
                    let s = self.lock();
                    (s.status.position, s.status.state)
                };
                if position > RESTART_AFTER || state == State::Stopped {
                    if state == State::Stopped {
                        self.handle(Command::PlayCurrent);
                    } else {
                        self.seek(0.0);
                    }
                } else {
                    let prev = self.lock().queue.back();
                    if let Some(t) = prev {
                        self.play(t, 0);
                    }
                }
            }
            Command::Seek(s) => self.seek(s),
            Command::Volume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                if let Some(p) = &self.player {
                    p.set_volume(gain(self.volume));
                }
                self.lock().status.volume = self.volume;
                self.notify.notify();
            }
            Command::QueueChanged => {
                // The song appended to play next is no longer the next one:
                // play this one again from where it is, without it.
                if self.loaded.len() > 1 {
                    let next = self.lock().queue.peek(false).map(|t| t.path);
                    if next.as_ref() != Some(&self.loaded[1].path) {
                        let position = self.player.as_ref().map_or(0.0, |p| p.get_pos().as_secs_f64());
                        let current = self.loaded[0].clone();
                        let paused = self.lock().status.state == State::Paused;
                        self.play(current, 0);
                        self.seek(position);
                        if paused {
                            self.pause();
                        }
                    }
                }
            }
            Command::Quit => {}
        }
    }

    /// Plays `track` from its start, in a player of its own (the one before
    /// stops). Songs that cannot be played are skipped, `failures` of them so far.
    fn play(&mut self, track: Track, failures: usize) {
        if self.sink.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut sink) => {
                    sink.log_on_drop(false);
                    self.sink = Some(sink);
                }
                Err(e) => {
                    self.player = None;
                    self.loaded.clear();
                    let mut s = self.lock();
                    s.status = Status { error: Some(format!("cannot open the sound device: {e}")), volume: self.volume, ..Status::default() };
                    drop(s);
                    self.notify.notify();
                    return;
                }
            }
        }
        let Some(sink) = &self.sink else { return };
        match open(&track, &self.scope) {
            Ok((decoder, duration)) => {
                let player = Player::connect_new(sink.mixer());
                player.set_volume(gain(self.volume));
                player.append(decoder);
                self.player = Some(player);
                self.loaded = VecDeque::from([track.clone()]);
                self.preloaded = false;
                let mut s = self.lock();
                s.status.state = State::Playing;
                s.status.duration = duration.unwrap_or(track.duration);
                s.status.track = Some(track);
                s.status.position = 0.0;
                s.status.error = None;
                drop(s);
                self.notify.notify();
            }
            Err(e) => {
                let (next, len) = {
                    let mut s = self.lock();
                    s.status.error = Some(e);
                    (s.queue.advance(true), s.queue.upcoming(usize::MAX).len() + 1)
                };
                match next {
                    Some(t) if failures < len.min(50) => self.play(t, failures + 1),
                    _ => self.stop(),
                }
            }
        }
    }

    fn pause(&mut self) {
        if let Some(p) = &self.player {
            p.pause();
            self.lock().status.state = State::Paused;
            self.notify.notify();
        }
    }

    fn resume(&mut self) {
        if let Some(p) = &self.player {
            p.play();
            self.lock().status.state = State::Playing;
            self.notify.notify();
        }
    }

    fn stop(&mut self) {
        self.player = None;
        self.loaded.clear();
        let mut s = self.lock();
        s.queue.stop();
        s.status.state = State::Stopped;
        s.status.track = None;
        s.status.position = 0.0;
        s.status.duration = 0.0;
        drop(s);
        self.notify.notify();
    }

    fn seek(&mut self, seconds: f64) {
        if let Some(p) = &self.player {
            let seconds = seconds.max(0.0);
            if let Err(e) = p.try_seek(Duration::from_secs_f64(seconds)) {
                self.lock().status.error = Some(format!("cannot seek: {e}"));
            }
            self.lock().status.position = seconds;
            self.notify.notify();
        }
    }

    /// What happened since the last tick: a song ended (and the next began,
    /// or not), time went by; the next song appended when this one nears
    /// its end.
    fn tick(&mut self) {
        let Some(player) = &self.player else { return };
        let len = player.len();
        let position = player.get_pos().as_secs_f64();
        let mut ended_alone = false;
        while self.loaded.len() > len {
            self.loaded.pop_front();
            match self.loaded.front().cloned() {
                Some(next) => {
                    // The song appended began: the queue moves to it.
                    let mut s = self.lock();
                    s.queue.advance(false);
                    s.status.duration = next.duration;
                    s.status.track = Some(next);
                    s.status.position = 0.0;
                    drop(s);
                    self.preloaded = false;
                    self.notify.notify();
                }
                None => ended_alone = true,
            }
        }
        if ended_alone {
            let next = self.lock().queue.advance(false);
            match next {
                Some(t) => self.play(t, 0),
                None => self.stop(),
            }
            return;
        }
        let (duration, state) = {
            let mut s = self.lock();
            s.status.position = position;
            (s.status.duration, s.status.state)
        };
        if state == State::Playing && !self.preloaded && self.loaded.len() == 1 && duration > 0.0 && duration - position < PRELOAD_BEFORE {
            self.preloaded = true;
            let next = self.lock().queue.peek(false);
            if let Some(next) = next
                && let Ok((decoder, d)) = open(&next, &self.scope)
                && let Some(player) = &self.player
            {
                player.append(decoder);
                self.loaded.push_back(Track { duration: d.unwrap_or(next.duration), ..next });
            }
        }
    }
}
