//! Party mode: in place of the sources and the library, the art of the song
//! playing, large, with its title, artist and album beside it, on a wash
//! of the art's color, as Spotify shows what plays. Escape leaves it.

use std::path::{Path, PathBuf};

use casement::egui::{Align2, Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use casement::scene::{self, Role};
use casement::theme::palette;
use casement::Look;

use super::widgets::icons;
use super::Apple;
use crate::engine::State;

/// The color a picture leans to: its pixels averaged, the colorful ones
/// counting more than the gray ones.
pub fn tint(path: &Path) -> Option<Color32> {
    let (img, _) = casement::read_picture(path).ok()?;
    let step = (img.pixels().len() / 20_000).max(1);
    let (mut r, mut g, mut b, mut w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in img.pixels().iter().step_by(step) {
        let [pr, pg, pb, _] = p.to_array();
        let (hi, lo) = (pr.max(pg).max(pb) as f32, pr.min(pg).min(pb) as f32);
        let weight = (hi - lo) / 255.0 + 0.05;
        r += pr as f32 * weight;
        g += pg as f32 * weight;
        b += pb as f32 * weight;
        w += weight;
    }
    (w > 0.0).then(|| Color32::from_rgb((r / w) as u8, (g / w) as u8, (b / w) as u8))
}

/// `c` at `f` of its brightness.
fn dim(c: Color32, f: f32) -> Color32 {
    let m = |v: u8| (v as f32 * f) as u8;
    Color32::from_rgb(m(c.r()), m(c.g()), m(c.b()))
}

impl Apple {
    /// The color of the wash behind the art of `path`, found once.
    fn wash(&mut self, path: &PathBuf) -> Option<Color32> {
        if !self.tints.contains_key(path) {
            let t = tint(path);
            self.tints.insert(path.clone(), t);
        }
        self.tints[path]
    }

    pub(super) fn party(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let painter = ui.painter().clone();
        let track = self.status.track.clone();
        let art = track.as_ref().and_then(|t| self.art.of(t));
        let tint = art.as_ref().and_then(|p| self.wash(p)).map_or(palette::SURFACE, |c| dim(c, 0.55));

        // The wash: the art's color on top, fading to the background.
        let mut mesh = Mesh::default();
        for (p, c) in [(r.left_top(), tint), (r.right_top(), tint), (r.left_bottom(), palette::BACKGROUND), (r.right_bottom(), palette::BACKGROUND)] {
            mesh.colored_vertex(p, c);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(2, 1, 3);
        painter.add(Shape::mesh(mesh));

        let hint = Look::new(palette::COMMENT).points(8.5);
        self.text.paint_at(&painter, pos2(r.right() - 14.0, r.top() + 12.0), Align2::RIGHT_CENTER, &[("Esc leaves party mode", hint)]);

        let margin = (r.height() * 0.09).clamp(24.0, 72.0);
        let inner = r.shrink(margin);
        let side = inner.height().min(inner.width() * 0.5).max(0.0);
        let gap = (side * 0.08).clamp(20.0, 48.0);
        let text_w = (inner.width() - side - gap).clamp(0.0, 640.0);
        let left = inner.center().x - (side + gap + text_w) / 2.0;
        let cover = Rect::from_min_size(pos2(left, inner.center().y - side / 2.0), vec2(side, side));

        // The art, on a shadow.
        painter.rect_filled(cover.translate(vec2(0.0, 6.0)).expand(4.0), 8.0, Color32::from_black_alpha(110));
        let shown = art.as_ref().and_then(|p| self.pictures.show(ui.ctx(), p).map(|t| (p.clone(), t)));
        match shown {
            Some((path, (texture, size))) => {
                let scale = (side / size.x).min(side / size.y);
                let rect = Rect::from_center_size(cover.center(), size * scale);
                painter.image(texture, rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                scene::record(&painter, Role::Image, &format!("party: {name}"), rect);
            }
            None => {
                painter.rect(cover, 6.0, palette::SURFACE, Stroke::new(1.0, palette::SELECTION), StrokeKind::Inside);
                icons::note(&painter, cover.shrink(side * 0.25), palette::SELECTION);
                scene::record(&painter, Role::Image, "party: no artwork", cover);
            }
        }

        // What plays, beside it, its lines ending with the art's bottom.
        if text_w > 40.0 {
            let ppp = ui.ctx().pixels_per_point();
            let title_pt = (side * 0.075).clamp(16.0, 36.0);
            let (title, artist, album) = match &track {
                Some(t) => (t.title.clone(), t.artist.clone(), t.album.clone()),
                None => ("Nothing is playing".to_string(), "Double-click a song, then come back".to_string(), String::new()),
            };
            let paused = if self.status.state == State::Paused { "Paused".to_string() } else { String::new() };
            let next = self.controls.lock().queue.peek(true).map(|t| format!("Up next: {} — {}", t.title, t.artist)).unwrap_or_default();
            let lines: Vec<(String, Look, f32)> = [
                (paused, Look { bold: true, ..Look::new(palette::AQUA) }.points(title_pt * 0.4), title_pt * 0.3),
                (title, Look { bold: true, ..Look::new(palette::FOREGROUND) }.points(title_pt), title_pt * 0.25),
                (artist, Look::new(palette::FOREGROUND).points(title_pt * 0.55), title_pt * 0.15),
                (album, Look::new(palette::COMMENT).points(title_pt * 0.45), title_pt * 0.6),
                (next, Look::new(palette::COMMENT).points(title_pt * 0.36), 0.0),
            ]
            .into_iter()
            .filter(|(s, _, _)| !s.is_empty())
            .collect();
            let layouts: Vec<_> = lines.iter().map(|(s, look, _)| self.text.layout(&[(s.as_str(), *look)], text_w, ppp)).collect();
            let height: f32 = layouts.iter().zip(&lines).map(|(l, (_, _, after))| l.height / ppp + after).sum();
            let mut y = cover.bottom() - height;
            let x = cover.right() + gap;
            for (layout, (_, _, after)) in layouts.iter().zip(&lines) {
                painter.extend(self.text.shapes(ui.ctx(), layout, pos2(x, y)));
                y += layout.height / ppp + after;
            }
            let said: Vec<&str> = lines.iter().map(|(s, _, _)| s.as_str()).collect();
            scene::record(&painter, Role::Text, &format!("party: {}", said.join(" — ")), Rect::from_min_max(pos2(x, cover.bottom() - height), pos2(x + text_w, cover.bottom())));
        }
        ui.allocate_rect(r, Sense::hover());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wash_leans_to_the_colorful_pixels() {
        let dir = std::env::temp_dir().join(format!("apple-tint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cover.png");
        // Mostly gray, a quarter red: the red shows through.
        let img = casement::image::RgbaImage::from_fn(40, 40, |x, _| if x < 10 { casement::image::Rgba([220, 30, 30, 255]) } else { casement::image::Rgba([128, 128, 128, 255]) });
        img.save(&path).unwrap();
        let c = tint(&path).unwrap();
        assert!(c.r() > 170 && c.g() < 90, "{c:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
