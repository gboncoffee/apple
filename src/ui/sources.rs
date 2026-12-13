//! The sources on the left: the library and the playlists (songs dropped
//! on them added); and the art of the album of the song selected (or
//! playing) under them.

use casement::egui::{Align2, Color32, CursorIcon, Frame, Id, Painter, Panel, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use casement::scene::{self, Item, Role};
use casement::theme::palette;
use casement::Look;

use super::view::Source;
use super::widgets::{self, Field, icons};
use super::{Apple, DropAt};

const ROW: f32 = 22.0;

/// What is done to a source from its menu.
enum Act {
    Play,
    Rename,
    Delete,
}

impl Apple {
    pub(super) fn sources(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        Panel::bottom("art").exact_size(width + 22.0).frame(Frame::new().fill(palette::SURFACE)).show(ui, |ui| self.art_pane(ui));
        ScrollArea::vertical().id_salt("sources").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            self.heading(ui, "LIBRARY");
            let count = self.lib.tracks.len();
            self.source_row(ui, Source::Music, "Music", Some(count), icons::note);
            ui.add_space(8.0);
            self.heading(ui, "PLAYLISTS");
            for i in 0..self.store.playlists.len() {
                let name = self.store.playlists[i].name.clone();
                let count = self.store.playlists[i].tracks.len();
                self.source_row(ui, Source::Playlist(i), &name, Some(count), icons::list);
            }
            ui.add_space(8.0);
        });
    }

    fn heading(&mut self, ui: &mut Ui, s: &str) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let look = Look { bold: true, ..Look::new(palette::COMMENT) }.points(8.0);
        self.text.paint_at(ui.painter(), pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, &[(s, look)]);
    }

    fn source_row(&mut self, ui: &mut Ui, source: Source, label: &str, count: Option<usize>, icon: fn(&Painter, Rect, Color32)) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let selected = self.source == source;
        let painter = ui.painter();
        let dropping = self.drag.is_some() && matches!(source, Source::Playlist(_));
        if let (true, Source::Playlist(i)) = (dropping, source) {
            self.drop_targets.push((rect, DropAt::Playlist(i)));
        }
        if selected {
            painter.rect_filled(rect, 0.0, palette::SELECTION);
        } else if response.hovered() && !dropping {
            painter.rect_filled(rect, 0.0, palette::CURRENT_LINE);
        }
        if dropping && response.contains_pointer() {
            painter.rect_stroke(rect.shrink(1.0), 3.0, Stroke::new(1.5, palette::AQUA), StrokeKind::Inside);
        }
        let color = match source {
            Source::Music => palette::BLUE,
            Source::Playlist(_) => palette::GREEN,
        };
        icon(painter, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(16.0, 16.0)), color);
        let label_rect = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top() + 2.0), pos2(rect.right() - 8.0, rect.bottom() - 2.0));
        let renaming = matches!((&self.rename, source), (Some((i, _)), Source::Playlist(j)) if *i == j);
        if renaming {
            let Source::Playlist(i) = source else { return };
            let mut field = self.rename.take().map(|(_, f)| f).unwrap_or_default();
            let out = widgets::field(ui, &mut self.text, &mut field, label_rect, "name", "playlist name");
            if out.submitted || out.lost_focus {
                let name = field.text.trim();
                if !name.is_empty() && self.store.playlists[i].name != name {
                    self.store.playlists[i].name = name.to_string();
                    self.dirty();
                }
            } else if !out.cancelled {
                self.rename = Some((i, field));
            }
        } else {
            let count_text = count.map(|c| c.to_string()).unwrap_or_default();
            let count_look = Look::new(palette::COMMENT).points(8.5);
            let mut text_right = label_rect.right();
            if !count_text.is_empty() {
                let r = widgets::paint_text(&mut self.text, ui.painter(), label_rect, Align2::RIGHT_CENTER, &count_text, count_look);
                text_right = r.left() - 6.0;
            }
            let look = Look::new(palette::FOREGROUND);
            let shown = self.elider.fit(&mut self.text, ui, label, look, (text_right - label_rect.left()).max(0.0));
            widgets::paint_text(&mut self.text, ui.painter(), label_rect, Align2::LEFT_CENTER, &shown, look);
        }
        scene::record_item(ui.painter(), Item::new(Role::Row, label, rect).selected(selected));
        if response.clicked() {
            self.select_source(source);
        }
        if response.double_clicked()
            && let Source::Playlist(i) = source
        {
            self.rename = Some((i, Field::focused_with(label)));
        }
        let mut act = None;
        response.context_menu(|ui| {
            if self.text.menu_item(ui, "Play", None) {
                act = Some(Act::Play);
            }
            if let Source::Playlist(_) = source {
                if self.text.menu_item(ui, "Rename", None) {
                    act = Some(Act::Rename);
                }
                if self.text.menu_item(ui, "Delete Playlist", None) {
                    act = Some(Act::Delete);
                }
            }
        });
        match act {
            Some(Act::Play) => {
                self.select_source(source);
                self.make_view();
                self.play_row(0);
            }
            Some(Act::Rename) => {
                if let Source::Playlist(i) = source {
                    self.rename = Some((i, Field::focused_with(label)));
                }
            }
            Some(Act::Delete) => {
                if let Source::Playlist(i) = source {
                    self.delete_playlist(i);
                }
            }
            None => {}
        }
    }

    /// The art of the album of the song selected, or of the one playing.
    fn art_pane(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let header = Rect::from_min_size(r.min, vec2(r.width(), 22.0));
        let painter = ui.painter();
        painter.line_segment([header.left_top(), header.right_top()], Stroke::new(1.0, palette::SELECTION));
        let selected_track = self.selected_rows().first().map(|r| r.track);
        let playing = self.status.track.clone();
        let shows_playing = self.store.settings.art_shows_playing || selected_track.is_none();
        let title = if shows_playing { "Now Playing" } else { "Selected Item" };
        let look = Look { bold: true, ..Look::new(palette::COMMENT) }.points(8.0);
        self.text.paint_at(ui.painter(), header.center(), Align2::CENTER_CENTER, &[(title, look)]);
        if ui.interact(header, Id::unique("art-header"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.store.settings.art_shows_playing = !self.store.settings.art_shows_playing;
            self.dirty();
        }
        let square = Rect::from_min_max(pos2(r.left(), header.bottom()), r.max).shrink(8.0);
        let track = if shows_playing { playing } else { selected_track.map(|i| self.lib.tracks[i].clone()) };
        let picture = track.as_ref().and_then(|t| self.art.of(t));
        let shown = picture.as_ref().and_then(|p| self.pictures.show(ui.ctx(), p).map(|t| (p, t)));
        let painter = ui.painter();
        match shown {
            Some((path, (texture, size))) => {
                let scale = (square.width() / size.x).min(square.height() / size.y);
                let rect = Rect::from_center_size(square.center(), size * scale);
                painter.image(texture, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                scene::record(painter, Role::Image, &name, rect);
            }
            None => {
                painter.rect(square, 4.0, palette::BACKGROUND, Stroke::new(1.0, palette::CURRENT_LINE), StrokeKind::Inside);
                icons::note(painter, Rect::from_center_size(square.center(), square.size() * 0.5), palette::SELECTION);
                let what = if track.is_some() { "No Artwork" } else { "Nothing Selected" };
                let shown = Rect::from_min_max(pos2(square.left(), square.bottom() - 24.0), square.max);
                self.text.paint_at(ui.painter(), shown.center(), Align2::CENTER_CENTER, &[(what, Look::new(palette::COMMENT))]);
            }
        }
    }
}
