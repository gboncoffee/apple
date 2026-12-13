//! What casement does not have and the player needs: a line to type in,
//! sliders, buttons drawn as icons, text cut to a width. Each draws its text
//! with `casement::Text` and is recorded in the scene, for agents to see.

use std::collections::HashMap;

use casement::egui::{Align2, Color32, CornerRadius, CursorIcon, Event, Id, Key, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use casement::scene::{self, Item, Role};
use casement::theme::palette;
use casement::{Look, Text};

/// A line of text to type in.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub text: String,
    pub focused: bool,
    /// Whether what is typed first replaces the text (it was "selected").
    pub replace: bool,
}

impl Field {
    pub fn focused_with(text: &str) -> Field {
        Field { text: text.to_string(), focused: true, replace: true }
    }
}

/// What happened to a field in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldOut {
    pub changed: bool,
    /// Enter was pressed.
    pub submitted: bool,
    /// Escape was pressed, or it lost its focus.
    pub cancelled: bool,
    pub lost_focus: bool,
}

/// Draws `field` in `rect` (with `placeholder` when empty), and takes what
/// is typed while it has the focus. `name` is what the scene calls it.
pub fn field(ui: &mut Ui, text: &mut Text, field: &mut Field, rect: Rect, placeholder: &str, name: &str) -> FieldOut {
    let mut out = FieldOut::default();
    let id = Id::unique(("field", name));
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::Text);
    if response.clicked() {
        field.focused = true;
    } else if field.focused && ui.input(|i| i.pointer.any_pressed()) && !response.hovered() {
        field.focused = false;
        out.lost_focus = true;
    }
    if field.focused {
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Text(t) | Event::Paste(t) => {
                    if field.replace {
                        field.text.clear();
                        field.replace = false;
                    }
                    field.text.push_str(&t.replace(['\n', '\r'], " "));
                    out.changed = true;
                }
                Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } => {
                    if field.replace || modifiers.command {
                        // A word back (or all of a "selected" text).
                        if field.replace {
                            field.text.clear();
                        } else {
                            let trimmed = field.text.trim_end().len();
                            let cut = field.text[..trimmed].rfind(' ').map_or(0, |i| i + 1);
                            field.text.truncate(cut);
                        }
                    } else {
                        field.text.pop();
                    }
                    field.replace = false;
                    out.changed = true;
                }
                Event::Key { key: Key::Enter, pressed: true, .. } => {
                    out.submitted = true;
                    field.focused = false;
                }
                Event::Key { key: Key::Escape, pressed: true, .. } => {
                    out.cancelled = true;
                    field.focused = false;
                }
                Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command => field.replace = true,
                _ => {}
            }
        }
    }
    let painter = ui.painter();
    let border = if field.focused { palette::BLUE } else { palette::SELECTION };
    painter.rect(rect, CornerRadius::same((rect.height() / 2.0) as u8), palette::BACKGROUND, Stroke::new(1.0, border), StrokeKind::Inside);
    let inner = rect.shrink2(vec2(rect.height() / 2.0, 0.0));
    let painter = painter.with_clip_rect(inner);
    let (shown, look) = if field.text.is_empty() { (placeholder, Look::new(palette::COMMENT)) } else { (field.text.as_str(), Look::new(palette::FOREGROUND)) };
    let look = if field.replace && !field.text.is_empty() { Look { background: Some(palette::SELECTION), ..look } } else { look };
    let ppp = ui.ctx().pixels_per_point();
    let layout = text.layout(&[(shown, look)], f32::INFINITY, ppp);
    let w = layout.width / ppp;
    let h = layout.height / ppp;
    // Long text shows its end, where the caret is.
    let x = if field.text.is_empty() { inner.left() } else { inner.left().min(inner.right() - w - 2.0) };
    let origin = pos2(x, rect.center().y - h / 2.0);
    painter.extend(text.shapes(ui.ctx(), &layout, origin));
    if field.focused {
        let cx = if field.text.is_empty() { inner.left() } else { origin.x + w + 1.0 };
        painter.line_segment([pos2(cx, rect.center().y - h / 2.0), pos2(cx, rect.center().y + h / 2.0)], Stroke::new(1.0, palette::FOREGROUND));
    }
    let caret = if field.focused { "\u{258F}" } else { "" };
    scene::record(ui.painter(), Role::Input, &format!("{name}: {}{caret}", field.text), rect);
    out
}

/// A horizontal slider in `rect` at `value` (0 to 1): the value it is
/// dragged or clicked to, if any, and whether the drag ended.
pub fn slider(ui: &mut Ui, rect: Rect, value: f32, id: Id, name: &str, color: Color32) -> (Option<f32>, bool, Response) {
    let response = ui.interact(rect.expand2(vec2(4.0, 4.0)), id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let at = |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    let new = if response.dragged() || response.clicked() || response.drag_started() { response.interact_pointer_pos().map(at) } else { None };
    let shown = new.unwrap_or(value).clamp(0.0, 1.0);
    let painter = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    painter.rect_filled(track, 2.0, palette::SELECTION);
    let filled = Rect::from_min_max(track.min, pos2(track.left() + track.width() * shown, track.bottom()));
    painter.rect_filled(filled, 2.0, color);
    let knob = pos2(rect.left() + rect.width() * shown, rect.center().y);
    let r = if response.hovered() || response.dragged() { 5.5 } else { 4.5 };
    painter.circle(knob, r, palette::FOREGROUND, Stroke::NONE);
    scene::record(painter, Role::Button, name, rect);
    (new, response.drag_stopped() || response.clicked(), response)
}

/// A button in `rect` showing an icon drawn by `icon` (in the color given),
/// named `name` in the scene. `on` draws it lit (a mode that is on).
pub fn icon_button(ui: &mut Ui, rect: Rect, name: &str, on: bool, icon: impl FnOnce(&Painter, Rect, Color32)) -> Response {
    let response = ui.interact(rect, Id::unique(("icon-button", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, 4.0, palette::SELECTION);
    } else if response.hovered() {
        painter.rect_filled(rect, 4.0, palette::CURRENT_LINE);
    }
    let color = if on { palette::AQUA } else if response.hovered() { palette::FOREGROUND } else { Color32::from_gray(0xc8) };
    icon(painter, rect, color);
    scene::record_item(painter, Item::new(Role::Button, name, rect).selected(on));
    response
}

/// A round button in `rect` (the transport's), its icon drawn by `icon`.
pub fn round_button(ui: &mut Ui, rect: Rect, name: &str, icon: impl FnOnce(&Painter, Rect, Color32)) -> Response {
    let size = rect.width().min(rect.height());
    let response = ui.interact(rect, Id::unique(("round-button", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    let fill = if response.is_pointer_button_down_on() {
        palette::SELECTION
    } else if response.hovered() {
        palette::CURRENT_LINE
    } else {
        palette::SURFACE
    };
    painter.circle(rect.center(), size / 2.0 - 1.0, fill, Stroke::new(1.0, palette::SELECTION));
    icon(painter, rect, palette::FOREGROUND);
    scene::record(painter, Role::Button, name, rect);
    response
}

/// Icons, each drawn in a square `r` in `c`.
pub mod icons {
    use super::*;

    fn tri(p: &Painter, pts: [Pos2; 3], c: Color32) {
        p.add(Shape::convex_polygon(pts.to_vec(), c, Stroke::NONE));
    }

    /// A triangle pointing right, centred on `m`, `h` tall.
    fn right(p: &Painter, m: Pos2, h: f32, c: Color32) {
        let w = h * 0.86;
        tri(p, [pos2(m.x - w / 2.0, m.y - h / 2.0), pos2(m.x + w / 2.0, m.y), pos2(m.x - w / 2.0, m.y + h / 2.0)], c);
    }

    fn left(p: &Painter, m: Pos2, h: f32, c: Color32) {
        let w = h * 0.86;
        tri(p, [pos2(m.x + w / 2.0, m.y - h / 2.0), pos2(m.x - w / 2.0, m.y), pos2(m.x + w / 2.0, m.y + h / 2.0)], c);
    }

    pub fn play(p: &Painter, r: Rect, c: Color32) {
        right(p, r.center() + vec2(r.width() * 0.04, 0.0), r.height() * 0.42, c);
    }

    pub fn pause(p: &Painter, r: Rect, c: Color32) {
        let h = r.height() * 0.38;
        let w = r.width() * 0.11;
        for dx in [-1.0, 1.0] {
            let x = r.center().x + dx * w * 1.0;
            p.rect_filled(Rect::from_center_size(pos2(x, r.center().y), vec2(w, h)), 1.0, c);
        }
    }

    pub fn next(p: &Painter, r: Rect, c: Color32) {
        let h = r.height() * 0.3;
        let m = r.center();
        right(p, m - vec2(h * 0.42, 0.0), h, c);
        right(p, m + vec2(h * 0.42, 0.0), h, c);
        p.rect_filled(Rect::from_center_size(m + vec2(h * 0.9, 0.0), vec2(2.0, h)), 0.0, c);
    }

    pub fn previous(p: &Painter, r: Rect, c: Color32) {
        let h = r.height() * 0.3;
        let m = r.center();
        left(p, m - vec2(h * 0.42, 0.0), h, c);
        left(p, m + vec2(h * 0.42, 0.0), h, c);
        p.rect_filled(Rect::from_center_size(m - vec2(h * 0.9, 0.0), vec2(2.0, h)), 0.0, c);
    }

    pub fn plus(p: &Painter, r: Rect, c: Color32) {
        let m = r.center();
        let s = r.width() * 0.26;
        let st = Stroke::new(1.6, c);
        p.line_segment([m - vec2(s, 0.0), m + vec2(s, 0.0)], st);
        p.line_segment([m - vec2(0.0, s), m + vec2(0.0, s)], st);
    }

    pub fn shuffle(p: &Painter, r: Rect, c: Color32) {
        let r = r.shrink(r.width() * 0.24);
        let st = Stroke::new(1.4, c);
        let (l, rt, t, b) = (r.left(), r.right() - 2.0, r.top() + 1.5, r.bottom() - 1.5);
        let mx = r.center().x;
        p.line(vec![pos2(l, t), pos2(mx - 2.0, t), pos2(mx + 2.0, b), pos2(rt, b)], st);
        p.line(vec![pos2(l, b), pos2(mx - 2.0, b), pos2(mx + 2.0, t), pos2(rt, t)], st);
        for y in [t, b] {
            tri(p, [pos2(rt - 1.0, y - 3.0), pos2(rt + 3.0, y), pos2(rt - 1.0, y + 3.0)], c);
        }
    }

    pub fn repeat(p: &Painter, r: Rect, c: Color32, one: bool) {
        let rr = r.shrink2(vec2(r.width() * 0.24, r.height() * 0.3));
        let st = Stroke::new(1.4, c);
        p.rect_stroke(rr, 3.0, st, StrokeKind::Middle);
        // A gap on its top, an arrowhead at it.
        let gx = rr.center().x + 2.0;
        p.line_segment([pos2(gx - 1.0, rr.top()), pos2(gx + 3.0, rr.top())], Stroke::new(2.4, palette::CHROME));
        tri(p, [pos2(gx - 2.0, rr.top() - 3.0), pos2(gx + 2.0, rr.top()), pos2(gx - 2.0, rr.top() + 3.0)], c);
        if one {
            let b = Rect::from_center_size(pos2(rr.right(), rr.bottom()), vec2(7.0, 7.0));
            p.circle_filled(b.center(), 4.0, c);
            p.line_segment([b.center() - vec2(0.0, 2.5), b.center() + vec2(0.0, 2.5)], Stroke::new(1.2, palette::CHROME));
        }
    }

    /// Three columns: the browser.
    pub fn browser(p: &Painter, r: Rect, c: Color32) {
        let rr = r.shrink2(vec2(r.width() * 0.24, r.height() * 0.28));
        let st = Stroke::new(1.2, c);
        p.rect_stroke(rr, 1.5, st, StrokeKind::Middle);
        let w = rr.width() / 3.0;
        for i in 1..3 {
            let x = rr.left() + w * i as f32;
            p.line_segment([pos2(x, rr.top()), pos2(x, rr.top() + rr.height() * 0.5)], st);
        }
        p.line_segment([pos2(rr.left(), rr.top() + rr.height() * 0.5), pos2(rr.right(), rr.top() + rr.height() * 0.5)], st);
    }

    pub fn speaker(p: &Painter, r: Rect, c: Color32, waves: usize) {
        let m = r.center() - vec2(r.width() * 0.12, 0.0);
        let s = r.height() * 0.16;
        p.rect_filled(Rect::from_center_size(m - vec2(s * 0.9, 0.0), vec2(s * 1.0, s * 1.4)), 0.0, c);
        p.add(Shape::convex_polygon(
            vec![pos2(m.x - s * 0.5, m.y - s * 0.7), pos2(m.x + s * 0.6, m.y - s * 1.6), pos2(m.x + s * 0.6, m.y + s * 1.6), pos2(m.x - s * 0.5, m.y + s * 0.7)],
            c,
            Stroke::NONE,
        ));
        for i in 0..waves {
            let rad = s * (1.6 + i as f32 * 1.0);
            let pts: Vec<Pos2> = (0..=8).map(|k| {
                let a = -0.8 + 1.6 * k as f32 / 8.0;
                pos2(m.x + s * 0.6 + rad * a.cos() - s, m.y + rad * a.sin())
            }).collect();
            p.line(pts, Stroke::new(1.1, c));
        }
    }

    /// A note: the library's music.
    pub fn note(p: &Painter, r: Rect, c: Color32) {
        let m = r.center();
        let s = r.height() * 0.13;
        p.circle_filled(pos2(m.x - s * 0.8, m.y + s * 1.8), s * 1.15, c);
        p.line_segment([pos2(m.x + s * 0.3, m.y + s * 1.8), pos2(m.x + s * 0.3, m.y - s * 2.4)], Stroke::new(1.4, c));
        p.line_segment([pos2(m.x + s * 0.3, m.y - s * 2.4), pos2(m.x + s * 2.2, m.y - s * 1.2)], Stroke::new(1.4, c));
    }

    /// Lines of a list: a playlist.
    pub fn list(p: &Painter, r: Rect, c: Color32) {
        let rr = r.shrink2(vec2(r.width() * 0.22, r.height() * 0.28));
        for i in 0..3 {
            let y = rr.top() + rr.height() * i as f32 / 2.0;
            p.circle_filled(pos2(rr.left() + 1.0, y), 1.2, c);
            p.line_segment([pos2(rr.left() + 4.0, y), pos2(rr.right(), y)], Stroke::new(1.3, c));
        }
    }

}

/// Text cut to fit widths, with an ellipsis, remembered.
#[derive(Default)]
pub struct Elider {
    cut: HashMap<(String, u32, bool), String>,
}

impl Elider {
    /// `s` as it fits in `width` points in `look`: whole, or cut with "…".
    pub fn fit(&mut self, text: &mut Text, ui: &Ui, s: &str, look: Look, width: f32) -> String {
        let key = (s.to_string(), width.to_bits(), look.bold);
        if let Some(c) = self.cut.get(&key) {
            return c.clone();
        }
        if self.cut.len() > 20_000 {
            self.cut.clear();
        }
        let ppp = ui.ctx().pixels_per_point();
        let fits = |text: &mut Text, t: &str| text.layout(&[(t, look)], f32::INFINITY, ppp).width / ppp <= width;
        let out = if fits(text, s) {
            s.to_string()
        } else {
            let chars: Vec<(usize, char)> = s.char_indices().collect();
            let (mut lo, mut hi) = (0usize, chars.len());
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                let cut = format!("{}…", s[..chars.get(mid).map_or(s.len(), |c| c.0)].trim_end());
                if fits(text, &cut) {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            if lo == 0 { String::new() } else { format!("{}…", s[..chars.get(lo).map_or(s.len(), |c| c.0)].trim_end()) }
        };
        self.cut.insert(key, out.clone());
        out
    }
}

/// Paints `s` on one line in `look`, placed by `align` in `rect` (left or
/// right, centred vertically), without recording it in the scene.
pub fn paint_text(text: &mut Text, painter: &Painter, rect: Rect, align: Align2, s: &str, look: Look) -> Rect {
    let ctx = painter.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let layout = text.layout(&[(s, look)], f32::INFINITY, ppp);
    let size = vec2(layout.width / ppp, layout.height / ppp);
    let at = align.align_size_within_rect(size, rect);
    painter.extend(text.shapes(&ctx, &layout, at.min));
    at
}
