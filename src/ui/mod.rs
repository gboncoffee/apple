//! The window: as iTunes and Rhythmbox have it, the transport, what plays
//! and a search on top; the sources (library, playlists) on the left; the
//! library in three columns (artists, their albums, the songs, with the
//! songs up next under them); a visualizer as cava (and Nyan Cat) along the
//! bottom; and what the list holds under it.

pub mod art;
mod browser;
mod nyan;
mod party;
mod queue;
mod sources;
mod toolbar;
mod tracks;
pub mod view;
mod visualizer;
pub mod widgets;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use casement::egui::{self, Align2, CentralPanel, Frame, Id, Key, LayerId, Margin, Modifiers, Order, Panel, Rect, Stroke, Ui, vec2};
use casement::theme::palette;
use casement::{Look, Pictures, Text};

use crate::engine::{Command, Controls, State, Status};
use crate::library::{self, ScanMsg, Track};
use crate::store::{Column, Playlist, Store};

use art::Art;
use view::{Browse, Lib, Query, Row, Source, View};
use widgets::{Elider, Field};

/// Where dragged songs can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropAt {
    Playlist(usize),
    /// The end of the songs up next.
    Queue,
}

/// Where what the window changes is written (none: nothing is, in tests).
#[derive(Clone, Debug)]
pub struct Paths {
    pub store: PathBuf,
    pub library: PathBuf,
}

/// The player's window.
pub struct Apple {
    pub text: Text,
    pictures: Pictures,
    pub lib: Lib,
    pub store: Store,
    paths: Option<Paths>,
    /// Since when the store has changes not written.
    dirty_since: Option<Instant>,
    pub controls: Controls,
    /// What the engine says, as of this frame.
    status: Status,
    scan: Option<Receiver<ScanMsg>>,
    scan_progress: Option<(usize, usize)>,
    music_dirs: Vec<PathBuf>,

    pub source: Source,
    pub search: Field,
    pub browse: Browse,
    /// How lists other than the library are sorted (none: their own order).
    list_sort: Option<(Column, bool)>,
    pub view: View,
    /// Whether the view must be made again.
    stale: bool,
    /// The songs selected, by track.
    pub selected: HashSet<usize>,
    /// The row a selection with Shift extends from.
    anchor: Option<usize>,
    /// The row the arrows move from (the other end of a selection with
    /// Shift).
    cursor: Option<usize>,
    /// A selection of many songs a click narrowed to one of them (that
    /// song, and the selection as it was): a double click on it plays them.
    narrowed: Option<(usize, HashSet<usize>)>,
    /// The playlist being renamed, and its name as typed.
    rename: Option<(usize, Field)>,
    /// The songs being dragged.
    drag: Option<Vec<PathBuf>>,
    /// Where songs can be dropped, as last drawn.
    drop_targets: Vec<(Rect, DropAt)>,
    /// The bars of the visualizer, and when they last moved.
    cava: crate::spectrum::Cava,
    cava_at: Option<Instant>,
    /// How far Nyan Cat is in its loop (it runs only while a song plays).
    nyan_t: f32,
    /// Whether the art of what plays shows in place of the library.
    pub party: bool,
    /// The colors album art leans to, by its file (for party mode).
    tints: std::collections::HashMap<PathBuf, Option<casement::egui::Color32>>,
    art: Art,
    elider: Elider,
    /// Whether the time on the right of the display is what remains.
    show_remaining: bool,
    /// Where the position slider is being dragged to (0 to 1).
    scrub: Option<f32>,
    /// A row to scroll to.
    scroll_to: Option<usize>,
    /// The song playing when the view was made (the up-next list follows it).
    last_track: Option<PathBuf>,
    /// The volume the engine had at the last frame (MPRIS may change it).
    engine_volume: f32,
    registered: bool,
    quit: bool,
}

impl Apple {
    pub fn new(text: Text, tracks: Vec<Track>, store: Store, controls: Controls, paths: Option<Paths>, music_dirs: Vec<PathBuf>) -> Apple {
        Apple {
            text,
            pictures: Pictures::new(),
            lib: Lib::new(tracks),
            store,
            paths,
            dirty_since: None,
            controls,
            status: Status::default(),
            scan: None,
            scan_progress: None,
            music_dirs,
            source: Source::Music,
            search: Field::default(),
            browse: Browse::default(),
            list_sort: None,
            view: View::default(),
            stale: true,
            selected: HashSet::new(),
            anchor: None,
            cursor: None,
            narrowed: None,
            rename: None,
            drag: None,
            drop_targets: vec![],
            cava: crate::spectrum::Cava::default(),
            cava_at: None,
            nyan_t: 0.0,
            party: false,
            tints: std::collections::HashMap::new(),
            art: Art::default(),
            elider: Elider::default(),
            show_remaining: true,
            scrub: None,
            scroll_to: None,
            last_track: None,
            engine_volume: -1.0,
            registered: false,
            quit: false,
        }
    }

    /// Reads the library's folders again, in the background.
    pub fn rescan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let dirs = self.music_dirs.clone();
        let old = self.lib.tracks.clone();
        let notify = self.controls.notify.clone();
        std::thread::Builder::new()
            .name("apple-scan".into())
            .spawn(move || library::scan(dirs, old, tx, move || notify.notify()))
            .expect("cannot start the scan");
        self.scan = Some(rx);
        self.scan_progress = Some((0, 0));
    }

    /// The store changed: it is written a little later.
    fn dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    pub fn save(&mut self) {
        if let Some(p) = &self.paths
            && let Err(e) = self.store.save(&p.store)
        {
            eprintln!("apple: {e}");
        }
        self.dirty_since = None;
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }

    /// The sort of the list shown.
    fn sort(&self) -> Option<(Column, bool)> {
        if self.source == Source::Music { self.store.settings.sort } else { self.list_sort }
    }

    fn set_sort(&mut self, sort: Option<(Column, bool)>) {
        if self.source == Source::Music {
            self.store.settings.sort = sort;
            self.dirty();
        } else {
            self.list_sort = sort;
        }
        self.invalidate();
    }

    fn browser_shown(&self) -> bool {
        self.store.settings.show_browser
    }

    fn select_source(&mut self, source: Source) {
        if source != self.source {
            self.source = source;
            self.browse = Browse::default();
            self.list_sort = None;
            self.deselect();
            self.invalidate();
        }
    }

    fn make_view(&mut self) {
        let browse = self.browser_shown().then_some(&self.browse);
        let q = Query { source: self.source, search: &self.search.text, browse, sort: self.sort() };
        self.view = view::compute(&self.lib, &self.store, &q);
        self.stale = false;
    }

    /// What happened since the last frame: the scan, the engine.
    fn poll(&mut self, ctx: &egui::Context) {
        if !self.registered {
            let ctx = ctx.clone();
            self.controls.notify.add(move || ctx.request_repaint());
            self.registered = true;
        }
        let mut done = None;
        if let Some(rx) = &self.scan {
            while let Ok(m) = rx.try_recv() {
                match m {
                    ScanMsg::Progress(n, total) => self.scan_progress = Some((n, total)),
                    ScanMsg::Done(tracks) => done = Some(tracks),
                }
            }
        }
        if let Some(tracks) = done {
            self.scan = None;
            self.scan_progress = None;
            if let Some(p) = &self.paths
                && let Err(e) = library::save_cache(&p.library, &tracks)
            {
                eprintln!("apple: {e}");
            }
            self.lib = Lib::new(tracks);
            self.deselect();
            self.invalidate();
        }
        let status = self.controls.lock().status.clone();
        if self.engine_volume >= 0.0 && (status.volume - self.engine_volume).abs() > 1e-4 {
            self.store.settings.volume = status.volume;
            self.dirty();
        }
        self.engine_volume = status.volume;
        let track = status.track.as_ref().map(|t| t.path.clone());
        if track != self.last_track {
            self.last_track = track;
            let title = match &status.track {
                Some(t) => format!("{} — {}", t.title, t.artist),
                None => "Apple".to_string(),
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        if status.state == State::Playing {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.status = status;
        if let Some(since) = self.dirty_since {
            if since.elapsed() > Duration::from_secs(2) {
                self.save();
            } else {
                ctx.request_repaint_after(Duration::from_secs(2));
            }
        }
    }

    // What the user can do.

    /// The tracks of the rows of the view selected, in its order.
    fn selected_rows(&self) -> Vec<Row> {
        self.view.rows.iter().filter(|r| self.selected.contains(&r.track)).copied().collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_rows().iter().map(|r| self.lib.tracks[r.track].path.clone()).collect()
    }

    /// Plays `tracks` (of the library) from the `from`th, in place of all
    /// the queue had (the songs up next too).
    fn play(&mut self, tracks: &[usize], from: usize) {
        if from >= tracks.len() {
            return;
        }
        {
            let list: Vec<Track> = tracks.iter().map(|&t| self.lib.tracks[t].clone()).collect();
            let mut s = self.controls.lock();
            s.queue.up_next.clear();
            s.queue.start(list, from);
        }
        self.controls.send(Command::PlayCurrent);
        self.invalidate();
    }

    /// Plays all of the list shown (an artist, an album, a playlist).
    fn play_list(&mut self) {
        let tracks: Vec<usize> = self.view.rows.iter().map(|r| r.track).collect();
        self.play(&tracks, 0);
    }

    /// Plays the songs selected, from `from` (one of them) or their first;
    /// all of the list shown, when none is.
    fn play_selection(&mut self, from: Option<usize>) {
        let tracks: Vec<usize> = self.selected_rows().iter().map(|r| r.track).collect();
        if tracks.is_empty() {
            self.play_list();
        } else {
            let at = from.and_then(|f| tracks.iter().position(|&t| t == f)).unwrap_or(0);
            self.play(&tracks, at);
        }
    }

    fn toggle(&mut self) {
        let idle = self.status.state == State::Stopped && self.controls.lock().queue.current().is_none();
        if idle { self.play_selection(None) } else { self.controls.send(Command::Toggle) }
    }

    fn set_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.store.settings.volume = v;
        self.controls.send(Command::Volume(v));
        self.dirty();
    }

    fn set_shuffle(&mut self, on: bool) {
        self.store.settings.shuffle = on;
        self.controls.lock().queue.set_shuffle(on);
        self.controls.send(Command::QueueChanged);
        self.dirty();
    }

    fn cycle_repeat(&mut self) {
        let r = self.store.settings.repeat.next();
        self.store.settings.repeat = r;
        self.controls.lock().queue.repeat = r;
        self.controls.send(Command::QueueChanged);
        self.dirty();
    }

    fn up_next(&mut self, paths: Vec<PathBuf>, first: bool) {
        let tracks: Vec<Track> = paths.iter().filter_map(|p| self.lib.id(p)).map(|i| self.lib.tracks[i].clone()).collect();
        {
            let mut s = self.controls.lock();
            if first {
                for t in tracks.into_iter().rev() {
                    s.queue.up_next.push_front(t);
                }
            } else {
                s.queue.up_next.extend(tracks);
            }
        }
        self.controls.send(Command::QueueChanged);
    }

    /// Plays the `n`th song up next (dropping those before it).
    fn jump_queue(&mut self, n: usize) {
        if self.controls.lock().queue.jump(n).is_some() {
            self.controls.send(Command::PlayCurrent);
        }
    }

    fn remove_from_queue(&mut self, n: usize) {
        self.controls.lock().queue.remove_upcoming(n);
        self.controls.send(Command::QueueChanged);
    }

    fn clear_queue(&mut self) {
        self.controls.lock().queue.clear_upcoming();
        self.controls.send(Command::QueueChanged);
    }

    fn add_to_playlist(&mut self, i: usize, paths: Vec<PathBuf>) {
        if let Some(p) = self.store.playlists.get_mut(i) {
            p.tracks.extend(paths);
            self.dirty();
            if self.source == Source::Playlist(i) {
                self.invalidate();
            }
        }
    }

    /// A new playlist with `paths`, shown, its name being typed.
    fn new_playlist(&mut self, paths: Vec<PathBuf>) {
        let name = self.store.free_name("untitled playlist");
        self.store.playlists.push(Playlist { name: name.clone(), tracks: paths });
        let i = self.store.playlists.len() - 1;
        self.select_source(Source::Playlist(i));
        self.rename = Some((i, Field::focused_with(&name)));
        self.dirty();
    }

    fn delete_playlist(&mut self, i: usize) {
        if i >= self.store.playlists.len() {
            return;
        }
        self.store.playlists.remove(i);
        match self.source {
            Source::Playlist(j) if j == i => self.select_source(Source::Music),
            Source::Playlist(j) if j > i => self.source = Source::Playlist(j - 1),
            _ => {}
        }
        self.rename = None;
        self.dirty();
        self.invalidate();
    }

    /// Takes the songs selected out of the playlist shown.
    fn remove_selected(&mut self) {
        let Source::Playlist(i) = self.source else { return };
        let mut positions: Vec<usize> = self.selected_rows().iter().map(|r| r.pos).collect();
        positions.sort_unstable_by(|a, b| b.cmp(a));
        if let Some(p) = self.store.playlists.get_mut(i) {
            for pos in positions {
                if pos < p.tracks.len() {
                    p.tracks.remove(pos);
                }
            }
            self.dirty();
        }
        self.selected.clear();
        self.invalidate();
    }

    /// Shows the song playing: the library, its row selected.
    fn go_to_current(&mut self) {
        let Some(track) = self.status.track.as_ref().and_then(|t| self.lib.id(&t.path)) else { return };
        if !self.view.rows.iter().any(|r| r.track == track) {
            self.select_source(Source::Music);
            self.search.text.clear();
            self.browse = Browse::default();
            self.make_view();
        }
        if let Some(i) = self.view.rows.iter().position(|r| r.track == track) {
            self.select_row(i);
            self.scroll_to = Some(i);
        }
    }

    fn select_all(&mut self) {
        self.selected = self.view.rows.iter().map(|r| r.track).collect();
    }

    fn deselect(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
        self.narrowed = None;
    }

    /// Selects the row `i` alone (Shift and the arrows go from it).
    pub(super) fn select_row(&mut self, i: usize) {
        self.selected = HashSet::from([self.view.rows[i].track]);
        self.anchor = Some(i);
        self.cursor = Some(i);
    }

    /// Selects the rows from the anchor to `i` (with those selected, when
    /// `add`); the arrows go from `i`.
    pub(super) fn select_range(&mut self, i: usize, add: bool) {
        let last = self.view.rows.len().saturating_sub(1);
        let anchor = self.anchor.unwrap_or(i).min(last);
        let (a, b) = (anchor.min(i), anchor.max(i));
        if !add {
            self.selected.clear();
        }
        self.selected.extend(self.view.rows[a..=b].iter().map(|r| r.track));
        self.anchor = Some(anchor);
        self.cursor = Some(i);
    }

    /// Moves a row up or down: selects it alone, or (with Shift) the rows
    /// from the anchor to it.
    fn move_selection(&mut self, delta: i32, extend: bool) {
        if self.view.rows.is_empty() {
            return;
        }
        let last = self.view.rows.len() as i32 - 1;
        let from = self.cursor.map_or(if delta > 0 { -1 } else { last + 1 }, |c| (c as i32).min(last));
        let to = (from + delta).clamp(0, last) as usize;
        if extend { self.select_range(to, false) } else { self.select_row(to) }
        self.scroll_to = Some(to);
    }

    fn typing(&self) -> bool {
        self.search.focused || self.rename.as_ref().is_some_and(|(_, f)| f.focused)
    }

    /// The keys of the window (those of fields go to them).
    fn keys(&mut self, ui: &mut Ui) {
        let cmd = Modifiers::COMMAND;
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(cmd, Key::F) {
            self.search.focused = true;
            self.search.replace = true;
        }
        if k(cmd, Key::Q) {
            self.quit = true;
        }
        if k(shift_cmd, Key::N) {
            let paths = self.selected_paths();
            self.new_playlist(paths);
        }
        if k(cmd, Key::N) {
            self.new_playlist(vec![]);
        }
        if k(cmd, Key::B) {
            self.store.settings.show_browser = !self.store.settings.show_browser;
            self.dirty();
            self.invalidate();
        }
        if k(cmd, Key::L) {
            self.go_to_current();
        }
        if k(cmd, Key::U) {
            self.store.settings.show_queue = !self.store.settings.show_queue;
            self.dirty();
        }
        if k(cmd, Key::ArrowRight) {
            self.controls.send(Command::Next);
        }
        if k(cmd, Key::ArrowLeft) {
            self.controls.send(Command::Previous);
        }
        if k(cmd, Key::ArrowUp) {
            self.set_volume(self.store.settings.volume + 0.1);
        }
        if k(cmd, Key::ArrowDown) {
            self.set_volume(self.store.settings.volume - 0.1);
        }
        if self.typing() {
            return;
        }
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::NONE, Key::Space) {
            self.toggle();
        }
        if k(Modifiers::NONE, Key::Enter) {
            self.play_selection(None);
        }
        if k(cmd, Key::A) {
            self.select_all();
        }
        // With Shift first: a key without it takes one with it too.
        if k(Modifiers::SHIFT, Key::ArrowDown) {
            self.move_selection(1, true);
        }
        if k(Modifiers::SHIFT, Key::ArrowUp) {
            self.move_selection(-1, true);
        }
        if k(Modifiers::NONE, Key::ArrowDown) {
            self.move_selection(1, false);
        }
        if k(Modifiers::NONE, Key::ArrowUp) {
            self.move_selection(-1, false);
        }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            self.remove_selected();
        }
        // Escape closes a menu open, if one is (egui sees to that).
        if !egui::Popup::is_any_open(ui.ctx()) && k(Modifiers::NONE, Key::Escape) {
            self.party = !self.party;
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            let text = &mut self.text;
            let mut actions: Vec<&'static str> = vec![];
            let shuffle = self.store.settings.shuffle;
            let repeat = self.store.settings.repeat;
            let browser = self.store.settings.show_browser;
            let queue = self.store.settings.show_queue;
            let party = self.party;
            let playing = self.status.state == State::Playing;
            text.menu(ui, "File", |ui, text| {
                for (label, key, action) in [
                    ("New Playlist", Some("Ctrl+N"), "new"),
                    ("New Playlist from Selection", Some("Ctrl+Shift+N"), "new-selection"),
                    ("Rescan Library", None, "rescan"),
                    ("Quit", Some("Ctrl+Q"), "quit"),
                ] {
                    if text.menu_item(ui, label, key) {
                        actions.push(action);
                    }
                }
            });
            text.menu(ui, "Edit", |ui, text| {
                if text.menu_item(ui, "Select All", Some("Ctrl+A")) {
                    actions.push("select-all");
                }
                if text.menu_item(ui, "Find", Some("Ctrl+F")) {
                    actions.push("find");
                }
            });
            text.menu(ui, "Controls", |ui, text| {
                let play = if playing { "Pause" } else { "Play" };
                let shuffle = if shuffle { "Shuffle: On" } else { "Shuffle: Off" };
                let repeat = match repeat {
                    crate::queue::Repeat::Off => "Repeat: Off",
                    crate::queue::Repeat::All => "Repeat: All",
                    crate::queue::Repeat::One => "Repeat: One",
                };
                for (label, key, action) in [
                    (play, Some("Space"), "toggle"),
                    ("Next", Some("Ctrl+Right"), "next"),
                    ("Previous", Some("Ctrl+Left"), "previous"),
                    ("Go to Current Song", Some("Ctrl+L"), "current"),
                    ("Increase Volume", Some("Ctrl+Up"), "louder"),
                    ("Decrease Volume", Some("Ctrl+Down"), "softer"),
                    (shuffle, None, "shuffle"),
                    (repeat, None, "repeat"),
                ] {
                    if text.menu_item(ui, label, key) {
                        actions.push(action);
                    }
                }
            });
            text.menu(ui, "View", |ui, text| {
                if text.menu_item(ui, if browser { "Hide Browser" } else { "Show Browser" }, Some("Ctrl+B")) {
                    actions.push("browser");
                }
                if text.menu_item(ui, if queue { "Hide Up Next" } else { "Show Up Next" }, Some("Ctrl+U")) {
                    actions.push("queue");
                }
                ui.separator();
                let label = if party { "Leave Party Mode" } else { "Party Mode" };
                if text.menu_item(ui, label, Some("Esc")) {
                    actions.push("party");
                }
            });
            for a in actions {
                match a {
                    "new" => self.new_playlist(vec![]),
                    "new-selection" => {
                        let paths = self.selected_paths();
                        self.new_playlist(paths);
                    }
                    "rescan" => self.rescan(),
                    "quit" => self.quit = true,
                    "select-all" => self.select_all(),
                    "find" => self.search.focused = true,
                    "toggle" => self.toggle(),
                    "next" => self.controls.send(Command::Next),
                    "previous" => self.controls.send(Command::Previous),
                    "current" => self.go_to_current(),
                    "louder" => self.set_volume(self.store.settings.volume + 0.1),
                    "softer" => self.set_volume(self.store.settings.volume - 0.1),
                    "shuffle" => self.set_shuffle(!self.store.settings.shuffle),
                    "repeat" => self.cycle_repeat(),
                    "party" => self.party = !self.party,
                    "queue" => {
                        self.store.settings.show_queue = !self.store.settings.show_queue;
                        self.dirty();
                    }
                    "browser" => {
                        self.store.settings.show_browser = !self.store.settings.show_browser;
                        self.dirty();
                        self.invalidate();
                    }
                    _ => {}
                }
            }
        });
    }

    /// The bar at the bottom: buttons for playlists and modes, and what the
    /// list holds.
    fn status_bar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let size = 24.0;
        let mut x = r.left();
        let mut next = |w: f32| {
            let b = Rect::from_min_size(egui::pos2(x, r.center().y - size / 2.0), vec2(w, size));
            x += w + 4.0;
            b
        };
        if widgets::icon_button(ui, next(size), "new playlist", false, widgets::icons::plus).clicked() {
            self.new_playlist(vec![]);
        }
        let shuffle = self.store.settings.shuffle;
        if widgets::icon_button(ui, next(size), "shuffle", shuffle, widgets::icons::shuffle).clicked() {
            self.set_shuffle(!shuffle);
        }
        let repeat = self.store.settings.repeat;
        let name = match repeat {
            crate::queue::Repeat::Off => "repeat",
            crate::queue::Repeat::All => "repeat all",
            crate::queue::Repeat::One => "repeat one",
        };
        if widgets::icon_button(ui, next(size), name, repeat != crate::queue::Repeat::Off, |p, r, c| {
            widgets::icons::repeat(p, r, c, repeat == crate::queue::Repeat::One)
        })
        .clicked()
        {
            self.cycle_repeat();
        }
        let browser = self.store.settings.show_browser;
        if widgets::icon_button(ui, next(size), "show browser", browser, widgets::icons::browser).clicked() {
            self.store.settings.show_browser = !browser;
            self.dirty();
            self.invalidate();
        }
        let summary = match self.scan_progress {
            Some((n, total)) if total > 0 => format!("Reading the library… {n} of {total}"),
            Some(_) => "Looking for songs…".to_string(),
            None => view::summary(self.view.rows.len(), self.view.seconds, self.view.bytes),
        };
        self.text.paint_at(ui.painter(), r.center(), Align2::CENTER_CENTER, &[(&summary, Look::new(palette::COMMENT))]);
        if let Some(e) = self.status.error.clone() {
            let right = egui::Rect::from_min_max(egui::pos2(r.center().x + 180.0, r.top()), r.max);
            let painter = ui.painter().with_clip_rect(right);
            let shown = self.elider.fit(&mut self.text, ui, &e, Look::new(palette::RED), right.width() - 8.0);
            self.text.paint_at(&painter, egui::pos2(r.right() - 4.0, r.center().y), Align2::RIGHT_CENTER, &[(&shown, Look::new(palette::RED))]);
        }
        ui.allocate_rect(r, egui::Sense::hover());
    }

    /// Songs being dragged: their count by the pointer, and where they go
    /// when let go.
    fn drag_and_drop(&mut self, ctx: &egui::Context) {
        let Some(paths) = &self.drag else { return };
        let (pos, released) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.any_released() || !i.pointer.any_down()));
        if released {
            let paths = self.drag.take().unwrap_or_default();
            let target = pos.and_then(|p| self.drop_targets.iter().find(|(r, _)| r.contains(p)).map(|(_, s)| *s));
            match target {
                Some(DropAt::Playlist(i)) => self.add_to_playlist(i, paths),
                Some(DropAt::Queue) => self.up_next(paths, false),
                None => {}
            }
            return;
        }
        if let Some(pos) = pos {
            let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("drag")));
            let label = if paths.len() == 1 {
                self.lib.id(&paths[0]).map_or_else(|| "1 song".to_string(), |i| self.lib.tracks[i].title.clone())
            } else {
                format!("{} songs", paths.len())
            };
            let look = Look::new(palette::FOREGROUND);
            let at = pos + vec2(14.0, 10.0);
            let ppp = ctx.pixels_per_point();
            let layout = self.text.layout(&[(&label, look)], f32::INFINITY, ppp);
            let rect = Rect::from_min_size(at, vec2(layout.width / ppp, layout.height / ppp)).expand2(vec2(8.0, 4.0));
            painter.rect(rect, 4.0, palette::SELECTION, Stroke::new(1.0, palette::AQUA), egui::StrokeKind::Inside);
            self.text.paint_at(&painter, rect.center(), Align2::CENTER_CENTER, &[(&label, look)]);
            ctx.request_repaint();
        }
    }
}

impl casement::App for Apple {
    fn title(&self) -> String {
        "Apple".into()
    }

    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.keys(ui);
        if self.stale {
            self.make_view();
        }
        let chrome = Frame::new().fill(palette::CHROME);
        Panel::top("menu").frame(chrome.inner_margin(Margin::symmetric(6, 2))).show(ui, |ui| self.menu_bar(ui));
        Panel::top("toolbar").exact_size(64.0).frame(chrome.inner_margin(Margin::symmetric(10, 4))).show(ui, |ui| self.toolbar(ui));
        Panel::bottom("status").exact_size(30.0).frame(chrome.inner_margin(Margin::symmetric(6, 2))).show(ui, |ui| self.status_bar(ui));
        Panel::bottom("visualizer")
            .resizable(true)
            .default_size(130.0)
            .size_range(60.0..=400.0)
            .frame(Frame::new().fill(palette::BACKGROUND))
            .show(ui, |ui| self.visualizer(ui));
        self.drop_targets.clear();
        if self.party {
            CentralPanel::default().frame(Frame::new().fill(palette::BACKGROUND)).show(ui, |ui| self.party(ui));
            if self.stale {
                ctx.request_repaint();
            }
            self.drag = None;
            self.text.end_frame(&ctx);
            return;
        }
        Panel::left("sources")
            .default_size(210.0)
            .size_range(150.0..=420.0)
            .resizable(true)
            .frame(Frame::new().fill(palette::SURFACE))
            .show(ui, |ui| self.sources(ui));
        CentralPanel::default().frame(Frame::new().fill(palette::BACKGROUND)).show(ui, |ui| {
            if self.browser_shown() {
                for (id, col, size) in [("artists", browser::Col::Artist, 210.0), ("albums", browser::Col::Album, 230.0)] {
                    Panel::left(id)
                        .default_size(size)
                        .size_range(120.0..=480.0)
                        .resizable(true)
                        .frame(Frame::new().fill(palette::BACKGROUND))
                        .show(ui, |ui| self.browser_column(ui, col));
                }
            }
            if self.store.settings.show_queue {
                Panel::bottom("queue")
                    .default_size(250.0)
                    .size_range(90.0..=640.0)
                    .resizable(true)
                    .frame(Frame::new().fill(palette::SURFACE))
                    .show(ui, |ui| self.queue_panel(ui));
            }
            self.tracks(ui);
        });
        if self.stale {
            ctx.request_repaint();
        }
        self.drag_and_drop(&ctx);
        self.text.end_frame(&ctx);
    }

    fn closed(&self) -> bool {
        self.quit
    }
}

impl Drop for Apple {
    fn drop(&mut self) {
        if self.dirty_since.is_some() {
            self.save();
        }
        self.controls.send(Command::Quit);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::Receiver;
    use std::sync::{Arc, Mutex};

    use casement::App;
    use casement::drive::{Action, Target};
    use casement::egui::{Modifiers, PointerButton};
    use casement::testing::Driver;

    use super::*;
    use crate::engine::{Notify, Shared};

    fn track(title: &str, artist: &str, album: &str, n: u32) -> Track {
        Track {
            path: PathBuf::from(format!("/m/{artist}/{album}/{n:02} {title}.mp3")),
            title: title.into(),
            artist: artist.into(),
            album_artist: String::new(),
            album: album.into(),
            genre: "Rock".into(),
            year: None,
            track_no: Some(n),
            disc_no: None,
            duration: 200.0,
            size: 1 << 20,
            mtime: 0,
            added: 0,
        }
    }

    /// The window on a small library, its engine a channel to read.
    fn apple() -> (Apple, Receiver<Command>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let controls = Controls::new(tx, Arc::new(Mutex::new(Shared::default())), Arc::new(Notify::default()), Arc::new(crate::spectrum::Scope::default()));
        let mut tracks = vec![
            track("Hells Bells", "AC-DC", "Back in Black", 1),
            track("Shoot to Thrill", "AC-DC", "Back in Black", 2),
            track("Big in Japan", "Alphaville", "Forever Young", 1),
        ];
        library::sort_natural(&mut tracks);
        let mut store = Store::default();
        store.playlists.push(Playlist { name: "Mix".into(), tracks: vec![] });
        let app = Apple::new(Text::system().expect("Liberation fonts"), tracks, store, controls, None, vec![]);
        (app, rx)
    }

    fn double(target: &str) -> Action {
        Action::Click { target: Target::Text(target.into()), button: PointerButton::Primary, count: 2, modifiers: Modifiers::NONE }
    }

    fn ctrl_click(target: &str) -> Action {
        Action::Click { target: Target::Text(target.into()), button: PointerButton::Primary, count: 1, modifiers: Modifiers::COMMAND }
    }

    /// The titles of the song playing and of those after it.
    fn queued(app: &Apple) -> Vec<String> {
        let s = app.controls.lock();
        s.queue.current().into_iter().chain(s.queue.upcoming(100).iter()).map(|t| t.title.clone()).collect()
    }

    fn songs(d: &Driver) -> Vec<String> {
        let in_queue = |t: &str| t.starts_with("playing: ") || t.starts_with("next: ");
        d.scene().items.iter().filter(|i| i.role == casement::Role::Row && i.text.contains(" — ") && !in_queue(&i.text)).map(|i| i.text.clone()).collect()
    }

    #[test]
    fn browsing_and_searching_narrow_the_songs_and_a_double_click_plays() {
        let (mut app, rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        assert_eq!(songs(&d).len(), 3, "{}", d.snapshot());

        d.click_text("row:Alphaville", &mut frame).unwrap();
        assert_eq!(songs(&d), ["Big in Japan — Alphaville — Forever Young"], "{}", d.snapshot());
        d.click_text("row:All (2 Artists)", &mut frame).unwrap();

        d.click_text("search:", &mut frame).unwrap();
        d.type_text("thrill", &mut frame);
        d.frame(vec![], &mut frame);
        assert_eq!(songs(&d), ["Shoot to Thrill — AC-DC — Back in Black"], "{}", d.snapshot());

        d.act(&double("Shoot to Thrill"), &mut frame).unwrap();
        drop(frame);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Command::PlayCurrent]);
        assert_eq!(app.controls.lock().queue.current().map(|t| t.title.clone()).as_deref(), Some("Shoot to Thrill"));
    }

    #[test]
    fn the_queue_beside_the_list_shows_what_plays_and_what_comes_next() {
        let (mut app, rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("Up Next: 0 songs"), "{}", d.snapshot());
        assert!(d.snapshot().contains("visualizer: "), "{}", d.snapshot());
        assert!(!d.snapshot().contains("Genres"), "{}", d.snapshot());
        d.act(&double("row:All (2 Artists)"), &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        let snap = d.snapshot();
        assert!(snap.contains("row \"playing: Hells Bells — AC-DC\" [selected]"), "{snap}");
        assert!(snap.contains("row \"next: Shoot to Thrill — AC-DC\""), "{snap}");
        assert!(snap.contains("Up Next: 2 songs"), "{snap}");
        // A double click on a song up next plays it, dropping those before.
        d.act(&double("next: Shoot to Thrill"), &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("Up Next: 1 song"), "{}", d.snapshot());
        d.click_text("clear up next", &mut frame).unwrap();
        drop(frame);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Command::PlayCurrent, Command::PlayCurrent, Command::QueueChanged]);
        let s = app.controls.lock();
        assert_eq!(s.queue.current().map(|t| t.title.as_str()), Some("Shoot to Thrill"));
        assert_eq!(s.queue.upcoming_len(), 0);
    }

    #[test]
    fn nyan_cat_runs_only_while_a_song_plays() {
        let (mut app, _rx) = apple();
        let shared = app.controls.shared.clone();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("image \"nyan cat: still\""), "{}", d.snapshot());
        shared.lock().unwrap().status.state = State::Playing;
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(20));
            d.frame(vec![], &mut frame);
        }
        assert!(d.snapshot().contains("image \"nyan cat: running\""), "{}", d.snapshot());
        shared.lock().unwrap().status.state = State::Paused;
        d.frame(vec![], &mut frame);
        drop(frame);
        let t = app.nyan_t;
        assert!(t > 0.0);
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        drop(frame);
        assert_eq!(app.nyan_t, t, "paused, it stays still");
    }

    #[test]
    fn party_mode_shows_the_art_in_place_of_the_library_until_escape() {
        let (mut app, _rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.click_text("menu:View", &mut frame).unwrap();
        d.click_text("Party Mode", &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        let snap = d.snapshot();
        assert!(snap.contains("image \"party: no artwork\""), "{snap}");
        assert!(snap.contains("party: Nothing is playing"), "{snap}");
        assert!(!snap.contains("Artists") && !snap.contains("row \"Music\"") && !snap.contains("Up Next"), "{snap}");
        assert!(snap.contains("visualizer: "), "the visualizer stays: {snap}");
        d.keys(&["Escape"], &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        let snap = d.snapshot();
        assert!(!snap.contains("party:") && snap.contains("Artists"), "{snap}");
    }

    #[test]
    fn a_double_click_on_a_song_plays_it_alone_in_place_of_the_queue() {
        let (mut app, _rx) = apple();
        app.controls.lock().queue.up_next.push_back(app.lib.tracks[2].clone());
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        d.act(&double("Hells Bells"), &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("Up Next: 0 songs"), "{}", d.snapshot());
        drop(frame);
        assert_eq!(queued(&app), ["Hells Bells"]);
    }

    #[test]
    fn the_songs_selected_play_together() {
        let (mut app, _rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        d.click_text("Hells Bells", &mut frame).unwrap();
        d.act(&ctrl_click("Big in Japan"), &mut frame).unwrap();
        d.keys(&["Enter"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(queued(&app), ["Hells Bells", "Big in Japan"]);

        // A double click on one of them plays them all, from it.
        let japan = "row:Big in Japan — Alphaville — Forever Young";
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.click_text("Shoot to Thrill", &mut frame).unwrap();
        d.act(&ctrl_click(japan), &mut frame).unwrap();
        d.act(&double(japan), &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        drop(frame);
        assert_eq!(queued(&app), ["Big in Japan"]);
        assert_eq!(app.selected.len(), 2, "the selection stays");
        let back = app.controls.lock().queue.back().map(|t| t.title);
        assert_eq!(back.as_deref(), Some("Shoot to Thrill"), "the songs selected before it come before it");
    }

    #[test]
    fn shift_and_the_arrows_select_the_rows_from_where_they_began() {
        let (mut app, _rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        d.click_text("Hells Bells", &mut frame).unwrap();
        d.keys(&["Shift+Down", "Shift+Down"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(app.selected.len(), 3);
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.keys(&["Shift+Up"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(app.selected.len(), 2, "going back, the selection shrinks");
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.keys(&["Enter"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(queued(&app), ["Hells Bells", "Shoot to Thrill"]);

        // Up from the start: the rows above it.
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.click_text("Shoot to Thrill — AC-DC — Back in Black", &mut frame).unwrap();
        d.keys(&["Shift+Up"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(app.selected, HashSet::from([0, 1]));
        // Without Shift, a row alone.
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.keys(&["Down"], &mut frame).unwrap();
        drop(frame);
        assert_eq!(app.selected, HashSet::from([1]));
    }

    #[test]
    fn a_double_click_on_a_playlist_plays_it() {
        let (mut app, rx) = apple();
        app.store.playlists[0].tracks = vec![app.lib.tracks[2].path.clone(), app.lib.tracks[0].path.clone()];
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.act(&double("row:Mix"), &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(!d.snapshot().contains("playlist name"), "it is not renamed: {}", d.snapshot());
        drop(frame);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Command::PlayCurrent]);
        assert_eq!(queued(&app), ["Big in Japan", "Hells Bells"]);
    }

    #[test]
    fn escape_shows_party_mode_and_leaves_it_but_first_closes_a_menu() {
        let (mut app, _rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        d.keys(&["Escape"], &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("party: Nothing is playing"), "{}", d.snapshot());
        d.keys(&["Escape"], &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(!d.snapshot().contains("party:"), "{}", d.snapshot());

        d.right_click_text("Hells Bells", &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        assert!(d.snapshot().contains("Add to Up Next"), "{}", d.snapshot());
        d.keys(&["Escape"], &mut frame).unwrap();
        d.frame(vec![], &mut frame);
        let snap = d.snapshot();
        assert!(!snap.contains("Add to Up Next") && !snap.contains("party:"), "{snap}");
    }

    #[test]
    fn songs_dragged_to_a_playlist_are_added_to_it() {
        let (mut app, _rx) = apple();
        let mut d = Driver::with_size(vec2(1280.0, 800.0));
        let mut frame = |ui: &mut Ui| app.frame(ui);
        d.frame(vec![], &mut frame);
        d.frame(vec![], &mut frame);
        let from = d.place("Big in Japan").unwrap();
        let to = d.place("row:Mix").unwrap();
        use casement::egui::Event;
        let press = |p, pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        d.frame(vec![Event::PointerMoved(from)], &mut frame);
        d.frame(vec![press(from, true)], &mut frame);
        for k in 1..=6 {
            d.frame(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))], &mut frame);
        }
        d.frame(vec![press(to, false)], &mut frame);
        d.frame(vec![], &mut frame);
        drop(frame);
        assert_eq!(app.store.playlists[0].tracks, [PathBuf::from("/m/Alphaville/Forever Young/01 Big in Japan.mp3")]);
    }
}
