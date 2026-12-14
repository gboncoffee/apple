//! Apple: a music player in the way of iTunes (of the Intel Macs) and
//! Rhythmbox, drawn by casement.

mod engine;
mod import;
mod library;
mod mpris;
mod online;
mod queue;
mod spectrum;
mod store;
mod ui;

use std::sync::{Arc, Mutex};

use crate::engine::{Notify, Shared};
use crate::queue::Queue;
use crate::store::{Config, Store};

fn main() -> Result<(), String> {
    let config = Config::load();
    let store_path = Store::path();
    let mut store = Store::load(&store_path);
    if !store.imported_rhythmbox {
        for file in import::rhythmbox_files() {
            if let Ok(xml) = std::fs::read_to_string(&file) {
                for p in import::rhythmbox(&xml, |p| p.exists()) {
                    if !store.playlists.iter().any(|q| q.name == p.name) {
                        store.playlists.push(p);
                    }
                }
                eprintln!("apple: imported Rhythmbox's playlists from {}", file.display());
                break;
            }
        }
        store.imported_rhythmbox = true;
        store.save(&store_path)?;
    }
    let library_path = library::cache_path();
    let tracks = library::load_cache(&library_path);

    let settings = store.settings.clone();
    let shared = Arc::new(Mutex::new(Shared { queue: Queue::new(settings.shuffle, settings.repeat), ..Shared::default() }));
    let notify = Arc::new(Notify::default());
    let controls = engine::spawn(shared, notify.clone(), settings.volume);
    online::start(notify, config.download_art);
    mpris::spawn(controls.clone());

    let text = casement::Text::system()?;
    let paths = ui::Paths { store: store_path, library: library_path };
    let mut app = ui::Apple::new(text, tracks, store, controls, Some(paths), config.music_dirs);
    app.rescan();
    casement::run(app, casement::Options { app_id: "apple".into(), first_size: [1280.0, 800.0], ..casement::Options::default() })
}
