//! The songs up next, under the songs of the library in their column: the
//! one playing on top, those after it below (songs dropped here go at
//! their end).


use casement::egui::{Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use casement::scene::{self, Item, Role};
use casement::theme::palette;
use casement::Look;

use super::widgets::{self, icons};
use super::{Apple, DropAt, view};
use crate::engine::State;
use crate::library::Track;

const ROW: f32 = 36.0;
const HEADER: f32 = 26.0;
/// Room on the left of the rows, for their numbers.
const GUTTER: f32 = 30.0;

enum Act {
    Jump(usize),
    Remove(usize),
    Clear,
}

impl Apple {
    pub(super) fn queue_panel(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let (current, len) = {
            let s = self.controls.lock();
            (s.queue.current().cloned(), s.queue.upcoming_len())
        };
        let mut acts = vec![];

        let header = Rect::from_min_size(r.min, vec2(r.width(), HEADER));
        let painter = ui.painter().clone();
        painter.rect_filled(header, 0.0, palette::CHROME);
        painter.line_segment([header.left_bottom(), header.right_bottom()], Stroke::new(1.0, palette::SELECTION));
        let inner = header.shrink2(vec2(10.0, 0.0));
        let title = widgets::paint_text(&mut self.text, &painter, inner, Align2::LEFT_CENTER, "Up Next", Look { bold: true, ..Look::new(palette::FOREGROUND) });
        let count = if len == 1 { "1 song".to_string() } else { format!("{len} songs") };
        widgets::paint_text(&mut self.text, &painter, inner.with_min_x(title.right() + 8.0), Align2::LEFT_CENTER, &count, Look::new(palette::COMMENT));
        scene::record(&painter, Role::Label, &format!("Up Next: {count}"), header);
        if len > 0 {
            let look = Look::new(palette::BLUE);
            let at = widgets::paint_text(&mut self.text, &painter, inner, Align2::RIGHT_CENTER, "Clear", look);
            let response = ui.interact(at.expand(3.0), Id::unique("clear up next"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            scene::record(&painter, Role::Button, "clear up next", at);
            if response.clicked() {
                acts.push(Act::Clear);
            }
        }

        let list = Rect::from_min_max(pos2(r.left(), header.bottom()), r.max);
        if self.drag.is_some() {
            self.drop_targets.push((list, DropAt::Queue));
            if ui.rect_contains_pointer(list) {
                painter.rect_stroke(list.shrink(1.0), 3.0, Stroke::new(1.5, palette::AQUA), StrokeKind::Inside);
            }
        }
        let n = len + usize::from(current.is_some());
        if n == 0 {
            let lines = ["Nothing is playing.", "Double-click a song, or drag songs here."];
            for (i, line) in lines.iter().enumerate() {
                let at = pos2(list.center().x, list.top() + 40.0 + 18.0 * i as f32);
                self.text.paint_at(&painter, at, Align2::CENTER_CENTER, &[(line, Look::new(palette::COMMENT))]);
            }
        } else {
            let playing = self.status.state == State::Playing;
            ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
                ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).show_rows(ui, ROW, n, |ui, range| {
                    // The songs shown, got at once (the engine waits meanwhile).
                    let items: Vec<(usize, Option<usize>, Track)> = {
                        let s = self.controls.lock();
                        range
                            .filter_map(|i| match (&current, i) {
                                (Some(t), 0) => Some((i, None, t.clone())),
                                (Some(_), _) => s.queue.upcoming_get(i - 1).map(|t| (i, Some(i - 1), t.clone())),
                                (None, _) => s.queue.upcoming_get(i).map(|t| (i, Some(i), t.clone())),
                            })
                            .collect()
                    };
                    for (i, next, track) in items {
                        self.queue_row(ui, i, next, &track, playing, &mut acts);
                    }
                });
            });
        }
        ui.allocate_rect(r, Sense::hover());
        for act in acts {
            match act {
                Act::Jump(k) => self.jump_queue(k),
                Act::Remove(k) => self.remove_from_queue(k),
                Act::Clear => self.clear_queue(),
            }
        }
    }

    /// A song of the queue: the one playing (`next` none), or the `next`th after it.
    fn queue_row(&mut self, ui: &mut Ui, i: usize, next: Option<usize>, track: &Track, playing: bool, acts: &mut Vec<Act>) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let painter = ui.painter().clone();
        let now = next.is_none();
        if now {
            painter.rect_filled(rect, 0.0, palette::CURRENT_LINE);
        } else if response.hovered() {
            painter.rect_filled(rect, 0.0, palette::SELECTION);
        } else if i % 2 == 1 {
            painter.rect_filled(rect, 0.0, palette::BACKGROUND);
        }
        let gutter = Rect::from_min_size(rect.min, vec2(GUTTER, ROW));
        if now {
            icons::speaker(&painter, Rect::from_center_size(gutter.center(), vec2(18.0, 18.0)), palette::AQUA, if playing { 1 } else { 0 });
        } else if let Some(k) = next {
            let num = (k + 1).to_string();
            widgets::paint_text(&mut self.text, &painter, gutter.shrink2(vec2(6.0, 0.0)), Align2::RIGHT_CENTER, &num, Look::new(palette::COMMENT).points(8.5));
        }
        let body = Rect::from_min_max(pos2(gutter.right() + 4.0, rect.top() + 3.0), pos2(rect.right() - 8.0, rect.bottom() - 3.0));
        let top = Rect::from_min_max(body.min, pos2(body.right(), body.center().y));
        let bottom = Rect::from_min_max(pos2(body.left(), body.center().y), body.max);
        let time = view::clock(track.duration);
        let time_look = Look::new(palette::COMMENT).points(8.5);
        let t = widgets::paint_text(&mut self.text, &painter, top, Align2::RIGHT_CENTER, &time, time_look);
        let title_look = if now { Look { bold: true, ..Look::new(palette::AQUA) } } else { Look::new(palette::FOREGROUND) };
        let title = self.elider.fit(&mut self.text, ui, &track.title, title_look, (t.left() - 6.0 - top.left()).max(0.0));
        widgets::paint_text(&mut self.text, &painter, top, Align2::LEFT_CENTER, &title, title_look);
        let sub_look = Look::new(palette::COMMENT);
        let sub = self.elider.fit(&mut self.text, ui, &format!("{} — {}", track.artist, track.album), sub_look, bottom.width());
        widgets::paint_text(&mut self.text, &painter, bottom, Align2::LEFT_CENTER, &sub, sub_look);
        let what = if now { "playing" } else { "next" };
        scene::record_item(&painter, Item::new(Role::Row, format!("{what}: {} — {}", track.title, track.artist), rect).selected(now));
        let Some(k) = next else { return };
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.double_clicked() {
            acts.push(Act::Jump(k));
        }
        response.context_menu(|ui| {
            if self.text.menu_item(ui, "Play Now", None) {
                acts.push(Act::Jump(k));
            }
            if self.text.menu_item(ui, "Remove from Up Next", None) {
                acts.push(Act::Remove(k));
            }
            if self.text.menu_item(ui, "Clear Up Next", None) {
                acts.push(Act::Clear);
            }
        });
    }
}
