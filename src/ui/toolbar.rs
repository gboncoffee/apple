//! The bar on top: the transport and the volume on the left, the display of
//! what plays in the middle (as iTunes' LCD), the search on the right.

use casement::egui::{self, Align2, Id, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use casement::scene::{self, Role};
use casement::theme::palette;
use casement::Look;

use super::widgets::{self, icons};
use super::{Apple, view};
use crate::engine::{Command, State};

impl Apple {
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let cy = r.center().y;
        let mut x = r.left();
        let mut place = |w: f32, h: f32, gap: f32| {
            let b = Rect::from_min_size(pos2(x, cy - h / 2.0), vec2(w, h));
            x += w + gap;
            b
        };
        if widgets::round_button(ui, place(34.0, 34.0, 6.0), "previous", icons::previous).clicked() {
            self.controls.send(Command::Previous);
        }
        let playing = self.status.state == State::Playing;
        let (name, icon): (&str, fn(&egui::Painter, Rect, egui::Color32)) = if playing { ("pause", icons::pause) } else { ("play", icons::play) };
        if widgets::round_button(ui, place(42.0, 42.0, 6.0), name, icon).clicked() {
            self.toggle();
        }
        if widgets::round_button(ui, place(34.0, 34.0, 18.0), "next", icons::next).clicked() {
            self.controls.send(Command::Next);
        }
        let quiet = place(16.0, 16.0, 4.0);
        icons::speaker(ui.painter(), quiet, palette::COMMENT, 0);
        let volume = self.store.settings.volume;
        let (v, _, _) = widgets::slider(ui, place(90.0, 14.0, 4.0), volume, Id::unique("volume"), &format!("volume {}%", (volume * 100.0).round()), palette::FOREGROUND);
        if let Some(v) = v
            && (v - volume).abs() > 0.001
        {
            self.set_volume(v);
        }
        let loud = place(16.0, 16.0, 0.0);
        icons::speaker(ui.painter(), loud, palette::COMMENT, 2);
        let left_end = x + 24.0;

        let search_w = 210.0;
        let search = Rect::from_min_size(pos2(r.right() - search_w, cy - 12.0), vec2(search_w, 24.0));
        let out = widgets::field(ui, &mut self.text, &mut self.search, search, "Search", "search");
        if out.changed || out.cancelled && !self.search.text.is_empty() {
            if out.cancelled {
                self.search.text.clear();
            }
            self.invalidate();
        }

        let room = Rect::from_min_max(pos2(left_end, r.top() + 2.0), pos2(search.left() - 24.0, r.bottom() - 2.0));
        let w = room.width().clamp(160.0, 560.0);
        let lcd = Rect::from_center_size(room.center(), vec2(w, room.height()));
        self.display(ui, lcd);
        ui.allocate_rect(r, egui::Sense::hover());
    }

    /// The display: the song playing, its artist and album, and where in it
    /// playback is (a slider to go elsewhere).
    fn display(&mut self, ui: &mut Ui, lcd: Rect) {
        let painter = ui.painter().clone();
        painter.rect(lcd, 6.0, palette::BACKGROUND, Stroke::new(1.0, palette::SELECTION), StrokeKind::Inside);
        let inner = lcd.shrink2(vec2(14.0, 4.0));
        let clip = painter.with_clip_rect(inner);
        let Some(track) = self.status.track.clone() else {
            let (title, sub) = match self.scan_progress {
                Some((n, total)) if total > 0 => ("Apple", format!("Reading the library… {n} of {total}")),
                Some(_) => ("Apple", "Looking for songs…".to_string()),
                None => ("Apple", view::summary(self.lib.tracks.len(), self.lib.tracks.iter().map(|t| t.duration).sum(), self.lib.tracks.iter().map(|t| t.size).sum())),
            };
            let top = Rect::from_min_max(inner.min, pos2(inner.right(), inner.center().y));
            let bottom = Rect::from_min_max(pos2(inner.left(), inner.center().y), inner.max);
            widgets::paint_text(&mut self.text, &clip, top, Align2::CENTER_BOTTOM, title, Look { bold: true, ..Look::new(palette::FOREGROUND) }.points(11.0));
            widgets::paint_text(&mut self.text, &clip, bottom.translate(vec2(0.0, 2.0)), Align2::CENTER_TOP, &sub, Look::new(palette::COMMENT));
            scene::record(&painter, Role::Text, &format!("{title}: {sub}"), lcd);
            return;
        };
        let line = (inner.height() / 3.0).floor();
        let row = |i: f32| Rect::from_min_size(pos2(inner.left(), inner.top() + line * i), vec2(inner.width(), line));
        let title_look = Look { bold: true, ..Look::new(palette::FOREGROUND) };
        let title = self.elider.fit(&mut self.text, ui, &track.title, title_look, inner.width());
        widgets::paint_text(&mut self.text, &clip, row(0.0), Align2::CENTER_CENTER, &title, title_look);
        let sub = format!("{} — {}", track.artist, track.album);
        let sub_look = Look::new(palette::COMMENT);
        let sub_shown = self.elider.fit(&mut self.text, ui, &sub, sub_look, inner.width());
        widgets::paint_text(&mut self.text, &clip, row(1.0), Align2::CENTER_CENTER, &sub_shown, sub_look);
        let paused = if self.status.state == State::Paused { " (paused)" } else { "" };
        scene::record(&painter, Role::Text, &format!("now playing: {} — {}{paused}", track.title, sub), Rect::from_min_max(row(0.0).min, row(1.0).max));

        // Where playback is.
        let bar = row(2.0);
        let duration = self.status.duration.max(0.0);
        let position = match self.scrub {
            Some(f) => f as f64 * duration,
            None => self.status.position.min(duration),
        };
        let mono = Look::new(palette::COMMENT).mono().points(8.5);
        let elapsed = view::clock(position);
        let right = if self.show_remaining { format!("-{}", view::clock(duration - position)) } else { view::clock(duration) };
        let left_r = Rect::from_min_size(bar.min, vec2(48.0, bar.height()));
        let right_r = Rect::from_min_max(pos2(bar.right() - 48.0, bar.top()), bar.max);
        widgets::paint_text(&mut self.text, &clip, left_r, Align2::LEFT_CENTER, &elapsed, mono);
        widgets::paint_text(&mut self.text, &clip, right_r, Align2::RIGHT_CENTER, &right, mono);
        if ui.interact(right_r, Id::unique("remaining"), egui::Sense::click()).clicked() {
            self.show_remaining = !self.show_remaining;
        }
        let slider = Rect::from_min_max(pos2(left_r.right() + 4.0, bar.top()), pos2(right_r.left() - 4.0, bar.bottom()));
        let fraction = if duration > 0.0 { (position / duration) as f32 } else { 0.0 };
        let name = format!("position {} of {}", view::clock(position), view::clock(duration));
        let (to, ended, _) = widgets::slider(ui, slider, fraction, Id::unique("position"), &name, palette::AQUA);
        if let Some(f) = to {
            self.scrub = Some(f);
        }
        if ended
            && let Some(f) = self.scrub.take() {
                self.controls.send(Command::Seek(f as f64 * duration));
                self.status.position = f as f64 * duration;
            }
    }
}
