//! The library's first two columns, as iTunes' column browser: artists,
//! then their albums, each narrowing what comes after it (the songs, in the
//! third). No genres: the library goes by artist.

use casement::egui::{Align2, CursorIcon, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use casement::scene::{self, Item, Role};
use casement::theme::palette;
use casement::Look;

use super::widgets;
use super::Apple;

const ROW: f32 = 18.0;
/// The height of the headers of the columns (the songs' too).
pub(super) const HEADER: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Col {
    Artist,
    Album,
}

impl Apple {
    /// A column of the browser, filling `ui`.
    pub(super) fn browser_column(&mut self, ui: &mut Ui, col: Col) {
        let rect = ui.max_rect();
        self.browser_list(ui, rect, col);
        ui.allocate_rect(rect, Sense::hover());
    }

    fn browser_list(&mut self, ui: &mut Ui, rect: Rect, col: Col) {
        let (title, all_of, entries, chosen) = match col {
            Col::Artist => ("Artists", "Artist", self.view.artists.clone(), self.browse.artist.clone()),
            Col::Album => ("Albums", "Album", self.view.albums.clone(), self.browse.album.clone()),
        };
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER));
        ui.painter().rect_filled(header, 0.0, palette::CHROME);
        ui.painter().line_segment([header.left_bottom(), header.right_bottom()], Stroke::new(1.0, palette::SELECTION));
        widgets::paint_text(&mut self.text, ui.painter(), header.shrink2(vec2(8.0, 0.0)), Align2::LEFT_CENTER, title, Look { bold: true, ..Look::new(palette::FOREGROUND) });
        let list = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let mut clicked: Option<(Option<String>, bool)> = None;
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            ScrollArea::vertical().id_salt(("browser", title)).auto_shrink([false, false]).show_rows(ui, ROW, entries.len() + 1, |ui, range| {
                for i in range {
                    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    let response = response.on_hover_cursor(CursorIcon::PointingHand);
                    let value = if i == 0 { None } else { Some(entries[i - 1].clone()) };
                    let selected = value.as_ref().map(|v| v.to_lowercase()) == chosen.as_ref().map(|c| c.to_lowercase());
                    let painter = ui.painter();
                    if selected {
                        painter.rect_filled(row, 0.0, palette::SELECTION);
                    } else if response.hovered() {
                        painter.rect_filled(row, 0.0, palette::CURRENT_LINE);
                    }
                    let label = match &value {
                        None => format!("All ({} {}{})", entries.len(), all_of, if entries.len() == 1 { "" } else { "s" }),
                        Some(v) => v.clone(),
                    };
                    let look = if i == 0 { Look { bold: true, ..Look::new(palette::FOREGROUND) } } else { Look::new(palette::FOREGROUND) };
                    let cell = row.shrink2(vec2(8.0, 0.0));
                    let shown = self.elider.fit(&mut self.text, ui, &label, look, cell.width());
                    widgets::paint_text(&mut self.text, ui.painter(), cell, Align2::LEFT_CENTER, &shown, look);
                    scene::record_item(ui.painter(), Item::new(Role::Row, &label, row).selected(selected));
                    if response.clicked() {
                        clicked = Some((value.clone(), false));
                    }
                    if response.double_clicked() {
                        clicked = Some((value, true));
                    }
                }
            });
        });
        if let Some((value, play)) = clicked {
            match col {
                Col::Artist => {
                    if self.browse.artist != value {
                        self.browse.artist = value;
                        self.browse.album = None;
                    }
                }
                Col::Album => self.browse.album = value,
            }
            self.selected.clear();
            self.anchor = None;
            self.make_view();
            if play {
                self.play_row(0);
            }
        }
    }
}
