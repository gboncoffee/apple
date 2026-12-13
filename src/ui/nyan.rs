//! Nyan Cat, drawn in big pixels: a pop-tart cat on a rainbow (in the
//! colors of Tomorrow Night Bright), among twinkling stars. While a song
//! plays it runs its loop: body bobbing, head nodding, legs paddling, tail
//! wagging, rainbow waving, stars flying by; otherwise it stands still.

use casement::egui::{Color32, Painter, Pos2, Rect, pos2, vec2};
use casement::theme::palette;

/// The cat, in its pixels (the rainbow behind it is extra).
const CAT_W: usize = 34;
const CAT_H: usize = 22;
/// Pixels of a segment of the rainbow, and how many segments trail the cat.
const SEGMENT: usize = 8;
const SEGMENTS: usize = 5;
/// Seconds a frame of the loop shows.
const FRAME: f32 = 0.07;

const BLACK: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
const CRUST: Color32 = Color32::from_rgb(0xff, 0xcc, 0x99);
const FROSTING: Color32 = Color32::from_rgb(0xff, 0x99, 0xff);
const SPRINKLE: Color32 = Color32::from_rgb(0xff, 0x33, 0x99);
const FUR: Color32 = Color32::from_rgb(0x99, 0x99, 0x99);
const CHEEK: Color32 = Color32::from_rgb(0xff, 0x99, 0x99);
const WHITE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

/// The rainbow's stripes, top to bottom.
const RAINBOW: [Color32; 6] = [palette::RED, palette::ORANGE, palette::YELLOW, palette::GREEN, palette::BLUE, palette::PURPLE];

/// The head: `#` outline, `g` fur, `k` eye, `w` the glint of an eye, `p` cheek.
const HEAD: [&str; 12] = [
    "..##........##..",
    ".#gg#......#gg#.",
    ".#ggg#....#ggg#.",
    ".#gggg####gggg#.",
    "#gggggggggggggg#",
    "#ggkwggggggkwgg#",
    "#ggkkggggggkkgg#",
    "#ppggggggggggpp#",
    "#ppgg#gg#gg#gpp#",
    "#ggggg##g##gggg#",
    ".#gggggggggggg#.",
    "..############..",
];

/// Sprinkles on the frosting, in the pop-tart's pixels.
const SPRINKLES: [(usize, usize); 9] = [(6, 5), (11, 4), (15, 6), (8, 8), (13, 9), (5, 11), (10, 12), (16, 12), (7, 14)];

/// Where things are in each of the six frames of the loop.
const BODY_DY: [usize; 6] = [0, 0, 1, 1, 1, 0];
const HEAD_DX: [usize; 6] = [0, 1, 1, 1, 0, 0];
const LEGS_DX: [i32; 6] = [0, 1, 1, 0, -1, -1];
const TAIL: [usize; 6] = [0, 1, 2, 2, 1, 0];

/// The size of a pixel of the cat that fits `height` points.
pub fn pixel(height: f32) -> f32 {
    (height / (CAT_H as f32 + 4.0)).floor().clamp(1.0, 8.0)
}

/// The width the cat and its rainbow take, at pixels of `px` points.
pub fn width(px: f32) -> f32 {
    (SEGMENTS * SEGMENT + CAT_W - 4) as f32 * px
}

/// Draws the cat at `t` seconds of its loop, its rainbow from the left of
/// `zone`, the cat on its right.
pub fn paint(painter: &Painter, zone: Rect, t: f32) {
    let px = pixel(zone.height());
    let frame = (t / FRAME) as usize % 6;
    let painter = painter.with_clip_rect(zone);
    let left = zone.left().round();
    let cat_x = left + ((SEGMENTS * SEGMENT) as f32 - 4.0) * px;
    let cat_y = (zone.center().y - CAT_H as f32 * px / 2.0).round();
    let dot = |x: f32, y: f32, w: f32, h: f32, c: Color32| {
        painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w * px, h * px)), 0.0, c);
    };
    let at = |x: usize, y: usize| pos2(cat_x + x as f32 * px, cat_y + y as f32 * px);

    stars(&painter, zone, px, t);

    // The rainbow, waving a pixel up and down, segment by segment.
    let phase = (t / (FRAME * 2.0)) as usize % 2;
    for k in 0..=SEGMENTS {
        let x = cat_x + 6.0 * px - (k + 1) as f32 * SEGMENT as f32 * px;
        let dy = if (k + phase).is_multiple_of(2) { 0.0 } else { px };
        for (i, c) in RAINBOW.iter().enumerate() {
            dot(x, cat_y + dy + (i * 3) as f32 * px, SEGMENT as f32, 3.0, *c);
        }
    }

    let bob = BODY_DY[frame];
    // Fur outlined: each pixel's black square a pixel larger, then the fur.
    let furry = |pixels: &[(i32, i32)]| {
        for &(x, y) in pixels {
            let p = pos2(cat_x + (x - 1) as f32 * px, cat_y + (y - 1) as f32 * px);
            dot(p.x, p.y, 3.0, 3.0, BLACK);
        }
        for &(x, y) in pixels {
            dot(cat_x + x as f32 * px, cat_y + y as f32 * px, 1.0, 1.0, FUR);
        }
    };
    // The tail: up, level, down.
    let tail: Vec<(i32, i32)> = match TAIL[frame] {
        0 => vec![(4, 10), (3, 10), (3, 9), (2, 9), (2, 8), (1, 8), (1, 7)],
        1 => vec![(4, 11), (3, 11), (2, 11), (1, 11), (4, 12), (3, 12), (2, 12), (1, 12)],
        _ => vec![(4, 12), (3, 12), (3, 13), (2, 13), (2, 14), (1, 14), (1, 15)],
    };
    furry(&tail.iter().map(|&(x, y)| (x, y + bob as i32)).collect::<Vec<_>>());
    // The feet, paddling.
    let dx = LEGS_DX[frame];
    let mut feet = vec![];
    for fx in [6, 9, 18, 21] {
        for y in 16..20 {
            for x in 0..2 {
                feet.push((fx + dx + x, y));
            }
        }
    }
    furry(&feet);

    // The pop-tart: crust, frosting, sprinkles, outlined with round corners.
    for y in 0..18usize {
        for x in 0..21usize {
            let (cx, cy) = (x.min(20 - x), y.min(17 - y));
            let color = if cx + cy < 2 && !(cx == 1 && cy == 1) {
                continue;
            } else if cx == 0 || cy == 0 || (cx == 1 && cy == 1) {
                BLACK
            } else if cx >= 3 && cy >= 3 && !(cx == 3 && cy == 3) {
                if SPRINKLES.contains(&(x, y)) { SPRINKLE } else { FROSTING }
            } else {
                CRUST
            };
            let p = at(x + 5, y + bob);
            dot(p.x, p.y, 1.0, 1.0, color);
        }
    }

    // The head, nodding.
    for (y, row) in HEAD.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            let color = match ch {
                '#' | 'k' => BLACK,
                'g' => FUR,
                'w' => WHITE,
                'p' => CHEEK,
                _ => continue,
            };
            let p = at(x + 17 + HEAD_DX[frame], y + 6 + bob);
            dot(p.x, p.y, 1.0, 1.0, color);
        }
    }
}

/// Stars flying by from the right, twinkling: a dot, a cross growing, its
/// tips alone, gone.
fn stars(painter: &Painter, zone: Rect, px: f32, t: f32) {
    const STARS: [(f32, f32); 6] = [(0.15, 0.12), (0.55, 0.05), (0.85, 0.2), (0.3, 0.88), (0.7, 0.95), (0.05, 0.6)];
    let speed = 22.0 * px;
    for (i, &(sx, sy)) in STARS.iter().enumerate() {
        let span = zone.width() + 8.0 * px;
        let x = zone.left() + (sx * span - t * speed).rem_euclid(span) - 4.0 * px;
        let y = zone.top() + sy * (zone.height() - 7.0 * px) + 3.5 * px;
        let c = Pos2::new((x / px).round() * px, (y / px).round() * px);
        let twinkle = ((t / FRAME) as usize + i * 2) % 6;
        let dot = |dx: f32, dy: f32| {
            painter.rect_filled(Rect::from_min_size(c + vec2(dx * px, dy * px), vec2(px, px)), 0.0, WHITE);
        };
        match twinkle {
            0 => dot(0.0, 0.0),
            1 => {
                for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    dot(dx, dy);
                }
            }
            2 => {
                for d in [1.0, 2.0] {
                    for (dx, dy) in [(d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d)] {
                        dot(dx, dy);
                    }
                }
            }
            3 => {
                for d in [2.0, 3.0] {
                    for (dx, dy) in [(d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d)] {
                        dot(dx, dy);
                    }
                }
            }
            4 => {
                for (dx, dy) in [(3.0, 0.0), (-3.0, 0.0), (0.0, 3.0), (0.0, -3.0)] {
                    dot(dx, dy);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_is_drawn_on_a_grid() {
        assert!(HEAD.iter().all(|r| r.chars().count() == 16));
        assert!(SPRINKLES.iter().all(|&(x, y)| (3..=17).contains(&x) && (3..=14).contains(&y)));
    }

    #[test]
    fn the_cat_fits_the_room_it_is_given() {
        let px = pixel(124.0);
        assert_eq!(px, 4.0);
        assert!(CAT_H as f32 * px <= 124.0);
        assert_eq!(width(px), 280.0);
    }
}
