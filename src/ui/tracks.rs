//! The list of songs: a table with a header of columns to sort by (and to
//! widen, by their edges), rows to select, play, rate, drag to playlists,
//! and a menu of what to do with them.

use std::path::PathBuf;

use casement::egui::{self, Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use casement::scene::{self, Item, Role};
use casement::theme::palette;
use casement::Look;

use super::view::{self, Source};
use super::widgets::{self, icons};
use super::Apple;
use crate::engine::State;
use crate::store::Column;

const ROW: f32 = 19.0;
const HEADER: f32 = 22.0;
/// Room on the left of the rows, for the sign of the song playing.
const GUTTER: f32 = 20.0;

/// What is done to the songs selected, from their menu.
enum Act {
    Play,
    PlayNext,
    AddToUpNext,
    AddTo(usize),
    NewPlaylist,
    Remove,
    ShowInFiles,
}

fn date(secs: u64) -> String {
    // Days since the epoch to a civil date (Howard Hinnant's algorithm).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02}")
}

impl Apple {
    /// The columns shown, with their widths: the name, the artist and the
    /// album share what the others leave (as their widths at first go), no
    /// narrower than they can be read.
    fn columns(&self, width: f32) -> Vec<(Column, f32)> {
        let mut cols: Vec<Column> = vec![];
        if matches!(self.source, Source::Playlist(_)) {
            cols.push(Column::Position);
        }
        cols.extend(Column::SHOWN);
        let fixed = |c: Column| self.store.settings.widths.get(&c).copied().unwrap_or(c.default_width());
        let others: f32 = cols.iter().filter(|c| !c.flexible()).map(|c| fixed(*c)).sum();
        let shares: f32 = cols.iter().filter(|c| c.flexible()).map(|c| c.default_width()).sum::<f32>().max(1.0);
        let room = (width - GUTTER - others).max(0.0);
        cols.into_iter()
            .map(|c| (c, if c.flexible() { (room * c.default_width() / shares).floor().max(c.min_width()) } else { fixed(c) }))
            .collect()
    }

    fn cell(&self, track: usize, pos: usize, column: Column) -> String {
        let t = &self.lib.tracks[track];
        match column {
            Column::Position => (pos + 1).to_string(),
            Column::Name => t.title.clone(),
            Column::Time => view::clock(t.duration),
            Column::Artist => t.artist.clone(),
            Column::Album => t.album.clone(),
            Column::Added => date(t.added),
            Column::Genre | Column::Year | Column::Plays | Column::Rating => String::new(),
        }
    }

    pub(super) fn tracks(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        let cols = self.columns(r.width());
        let header = Rect::from_min_size(r.min, vec2(r.width(), HEADER));
        self.header(ui, header, &cols);
        let body = Rect::from_min_max(pos2(r.left(), header.bottom()), r.max);
        if self.view.rows.is_empty() {
            let what = if self.scan_progress.is_some() && self.lib.tracks.is_empty() {
                "Reading the library…".to_string()
            } else if !self.search.text.trim().is_empty() {
                format!("No songs match “{}”", self.search.text.trim())
            } else {
                match self.source {
                    Source::Playlist(_) => "This playlist is empty: drag songs to it".to_string(),
                    _ => "No songs".to_string(),
                }
            };
            self.text.paint_at(ui.painter(), body.center(), Align2::CENTER_CENTER, &[(&what, Look::new(palette::COMMENT))]);
            ui.allocate_rect(r, Sense::hover());
            return;
        }
        let playing = self.status.track.as_ref().and_then(|t| self.lib.id(&t.path));
        let paused = self.status.state == State::Paused;
        let n = self.view.rows.len();
        let mut scroll = ScrollArea::vertical().id_salt(("tracks", format!("{:?}", self.source))).auto_shrink([false, false]);
        if let Some(i) = self.scroll_to.take() {
            scroll = scroll.vertical_scroll_offset((i as f32 * ROW - body.height() / 2.0).max(0.0));
        }
        let mut acts: Vec<Act> = vec![];
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            scroll.show_rows(ui, ROW, n, |ui, range| {
                for i in range {
                    self.track_row(ui, i, &cols, playing, paused, &mut acts);
                }
            });
        });
        ui.allocate_rect(r, Sense::hover());
        for act in acts {
            self.act(act);
        }
    }

    fn header(&mut self, ui: &mut Ui, header: Rect, cols: &[(Column, f32)]) {
        let painter = ui.painter().clone();
        painter.rect_filled(header, 0.0, palette::CHROME);
        painter.line_segment([header.left_bottom(), header.right_bottom()], Stroke::new(1.0, palette::SELECTION));
        let sort = self.sort();
        let mut x = header.left() + GUTTER;
        for &(col, w) in cols {
            let cell = Rect::from_min_size(pos2(x, header.top()), vec2(w, header.height()));
            let response = ui.interact(cell, Id::unique(("column", col)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if response.hovered() {
                painter.rect_filled(cell, 0.0, palette::CURRENT_LINE);
            }
            let sorted = sort.filter(|(c, _)| *c == col).map(|(_, up)| up);
            let look = Look { bold: sorted.is_some(), ..Look::new(palette::FOREGROUND) };
            let inner = cell.shrink2(vec2(6.0, 0.0));
            let clip = painter.with_clip_rect(cell);
            let align = if col.right_aligned() { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let inner_text = if sorted.is_some() && col.right_aligned() { inner.with_max_x(inner.right() - 12.0) } else { inner };
            let at = widgets::paint_text(&mut self.text, &clip, inner_text, align, col.title(), look);
            if let Some(up) = sorted {
                let ax = if col.right_aligned() { inner.right() - 4.0 } else { (at.right() + 8.0).min(inner.right() - 4.0) };
                let m = pos2(ax, header.center().y);
                let (a, b) = if up { (-3.0, 2.0) } else { (2.0, -3.0) };
                clip.add(egui::Shape::convex_polygon(vec![pos2(m.x - 4.0, m.y + b), pos2(m.x + 4.0, m.y + b), pos2(m.x, m.y + a)], palette::AQUA, Stroke::NONE));
            }
            painter.line_segment([pos2(cell.right(), cell.top() + 4.0), pos2(cell.right(), cell.bottom() - 4.0)], Stroke::new(1.0, palette::SELECTION));
            scene::record_item(&painter, Item::new(Role::Button, format!("sort by {}", col.title()), cell).selected(sorted.is_some()));
            if response.clicked() {
                // Down first; again: up; a third time: the list's own order.
                let next = match sorted {
                    None => Some((col, true)),
                    Some(true) => Some((col, false)),
                    Some(false) => None,
                };
                self.set_sort(next);
            }
            // Its right edge widens it (the flexible ones share what is left).
            if !col.flexible() {
                let edge = Rect::from_center_size(pos2(cell.right(), cell.center().y), vec2(6.0, cell.height()));
                let drag = ui.interact(edge, Id::unique(("column-edge", col)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                if drag.dragged() {
                    let nw = (w + drag.drag_delta().x).clamp(30.0, 600.0);
                    self.store.settings.widths.insert(col, nw);
                    self.dirty();
                }
            }
            x += w;
        }
    }

    fn track_row(&mut self, ui: &mut Ui, i: usize, cols: &[(Column, f32)], playing: Option<usize>, paused: bool, acts: &mut Vec<Act>) {
        let row = self.view.rows[i];
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click_and_drag());
        let selected = self.selected.contains(&row.track);
        let painter = ui.painter().clone();
        if selected {
            painter.rect_filled(rect, 0.0, palette::SELECTION);
        } else if i % 2 == 1 {
            painter.rect_filled(rect, 0.0, palette::SURFACE);
        }
        let is_playing = playing == Some(row.track);
        if is_playing {
            let icon = Rect::from_min_size(rect.min, vec2(GUTTER, ROW));
            icons::speaker(&painter, icon.shrink(1.0), palette::AQUA, if paused { 0 } else { 1 });
        }
        let mut x = rect.left() + GUTTER;
        for &(col, w) in cols {
            let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w, ROW));
            x += w;
            let s = self.cell(row.track, row.pos, col);
            if s.is_empty() {
                continue;
            }
            let color = match col {
                Column::Position | Column::Added => palette::COMMENT,
                _ if is_playing => palette::AQUA,
                _ => palette::FOREGROUND,
            };
            let look = Look::new(color);
            let inner = cell.shrink2(vec2(6.0, 0.0));
            let shown = self.elider.fit(&mut self.text, ui, &s, look, inner.width());
            let align = if col.right_aligned() { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            widgets::paint_text(&mut self.text, &painter.with_clip_rect(cell), inner, align, &shown, look);
        }
        let t = &self.lib.tracks[row.track];
        scene::record_item(&painter, Item::new(Role::Row, format!("{} — {} — {}", t.title, t.artist, t.album), rect).selected(selected));

        if response.double_clicked() {
            // The song alone, or the songs selected with it, when its first
            // click narrowed them to it.
            match self.narrowed.take() {
                Some((track, many)) if track == row.track => {
                    self.selected = many;
                    self.play_selection(Some(row.track));
                }
                _ => self.play(&[row.track], 0),
            }
        } else if response.clicked() {
            let m = ui.input(|i| i.modifiers);
            self.narrowed = None;
            if m.shift {
                self.select_range(i, m.command);
            } else if m.command {
                if !self.selected.remove(&row.track) {
                    self.selected.insert(row.track);
                }
                self.anchor = Some(i);
                self.cursor = Some(i);
            } else {
                if selected && self.selected.len() > 1 {
                    self.narrowed = Some((row.track, std::mem::take(&mut self.selected)));
                }
                self.select_row(i);
            }
        }
        if response.secondary_clicked() && !selected {
            self.select_row(i);
        }
        if response.drag_started() {
            if !self.selected.contains(&row.track) {
                self.select_row(i);
            }
            self.drag = Some(self.selected_paths());
        }
        response.context_menu(|ui| {
            let text = &mut self.text;
            if text.menu_item(ui, "Play", Some("Enter")) {
                acts.push(Act::Play);
            }
            if text.menu_item(ui, "Play Next", None) {
                acts.push(Act::PlayNext);
            }
            if text.menu_item(ui, "Add to Up Next", None) {
                acts.push(Act::AddToUpNext);
            }
            ui.separator();
            let names: Vec<String> = self.store.playlists.iter().map(|p| p.name.clone()).collect();
            text.menu(ui, "Add to Playlist", |ui, text| {
                if text.menu_item(ui, "New Playlist", None) {
                    acts.push(Act::NewPlaylist);
                }
                if !names.is_empty() {
                    ui.separator();
                }
                for (j, name) in names.iter().enumerate() {
                    if text.menu_item(ui, name, None) {
                        acts.push(Act::AddTo(j));
                    }
                }
            });
            if matches!(self.source, Source::Playlist(_)) && text.menu_item(ui, "Remove from Playlist", Some("Delete")) {
                acts.push(Act::Remove);
            }
            ui.separator();
            if text.menu_item(ui, "Show in Files", None) {
                acts.push(Act::ShowInFiles);
            }
        });
    }

    fn act(&mut self, act: Act) {
        let paths: Vec<PathBuf> = self.selected_paths();
        match act {
            Act::Play => self.play_selection(None),
            Act::PlayNext => self.up_next(paths, true),
            Act::AddToUpNext => self.up_next(paths, false),
            Act::AddTo(i) => self.add_to_playlist(i, paths),
            Act::NewPlaylist => self.new_playlist(paths),
            Act::Remove => self.remove_selected(),
            Act::ShowInFiles => {
                if let Some(dir) = paths.first().and_then(|p| p.parent()) {
                    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_people_read_them() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_765_584_000), "2025-12-13");
    }
}
