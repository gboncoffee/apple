//! The visualizer along the bottom of the window: the spectrum of what
//! plays in bars, as cava draws them, in the colors of Tomorrow Night
//! Bright; and Nyan Cat on its right, running while a song plays.

use std::time::{Duration, Instant};

use casement::egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use casement::scene::{self, Role};
use casement::theme::palette;

use super::{Apple, nyan};
use crate::engine::State;

/// The colors of the bars, from their bottom to their top.
const GRADIENT: [Color32; 7] = [palette::PURPLE, palette::BLUE, palette::AQUA, palette::GREEN, palette::YELLOW, palette::ORANGE, palette::RED];

/// The color `t` of the way up the gradient (0: bottom, 1: top).
fn gradient(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0) * (GRADIENT.len() - 1) as f32;
    let i = (t.floor() as usize).min(GRADIENT.len() - 2);
    let f = t - i as f32;
    let (a, b) = (GRADIENT[i], GRADIENT[i + 1]);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// The width of a bar and of the gap after it, in points, at most.
const BAR: f32 = 12.0;
const GAP: f32 = 4.0;
/// The height of a row of bars (a terminal's line, for cava).
const ROW: f32 = 14.0;

impl Apple {
    pub(super) fn visualizer(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let painter = ui.painter().clone();
        let r = full.shrink2(vec2(12.0, 8.0));
        let now = Instant::now();
        let dt = self.cava_at.map_or(1.0 / 60.0, |t| (now - t).as_secs_f32().min(0.1));
        self.cava_at = Some(now);
        let playing = self.status.state == State::Playing;

        // Nyan Cat on the right, when there is room for it beside the bars.
        let px = nyan::pixel(r.height());
        let cat = Rect::from_min_max(pos2(r.right() - nyan::width(px), r.top()), r.max);
        let bars = if cat.left() - r.left() > 240.0 { Rect::from_min_max(r.min, pos2(cat.left() - 16.0, r.bottom())) } else { r };
        if bars != r {
            if playing {
                self.nyan_t += dt;
            }
            nyan::paint(&painter, cat, self.nyan_t);
            let what = if playing { "nyan cat: running" } else { "nyan cat: still" };
            scene::record(&painter, Role::Image, what, cat);
        }

        let count = (((bars.width() + GAP) / (BAR + GAP)).ceil() as usize).clamp(1, 256);
        let bw = (bars.width() - GAP * (count - 1) as f32) / count as f32;
        let latest = if playing { self.controls.scope.latest() } else { None };
        self.cava.update(latest, count, dt);
        let rows = (bars.height() / ROW).round().max(1.0) as usize;
        let row_h = bars.height() / rows as f32;
        for (i, &level) in self.cava.bars.iter().enumerate() {
            let x = bars.left() + i as f32 * (bw + GAP);
            // In eighths of a row, as cava's block characters go.
            let eighths = (level * rows as f32 * 8.0).round() as usize;
            for row in 0..rows {
                let filled = eighths.saturating_sub(row * 8).min(8);
                if filled == 0 {
                    break;
                }
                let bottom = bars.bottom() - row as f32 * row_h;
                let h = row_h * filled as f32 / 8.0;
                let cell = Rect::from_min_max(pos2(x, bottom - h), pos2(x + bw, bottom));
                painter.rect_filled(cell, 0.0, gradient(row as f32 / (rows - 1).max(1) as f32));
            }
        }
        scene::record(&painter, Role::Block, &format!("visualizer: {count} bars"), bars);
        if playing || self.cava.moving() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        ui.allocate_rect(full, Sense::hover());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gradient_goes_through_the_palette_bottom_to_top() {
        assert_eq!(gradient(0.0), palette::PURPLE);
        assert_eq!(gradient(1.0), palette::RED);
        assert_eq!(gradient(0.5), palette::GREEN);
    }
}
