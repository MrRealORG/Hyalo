//! Clock lettering that does not depend on the installed fonts, so Windows and the previews
//! draw exactly the same shapes:
//!   * a 5x7 dot-matrix font (Pixel clock), snapped to whole device pixels at any DPI;
//!   * "rounded" numerals for the iOS Lock Screen style, stroked with round caps (an SF
//!     Rounded-like heavy figure set);
//!   * flip-clock tiles.

use super::*;

// ---------------------------------------------------------------------------------------------
// 5x7 dot matrix
// ---------------------------------------------------------------------------------------------

/// Rows top to bottom, 5 columns each ('#' = lit). ':' and ' ' have their own widths.
fn glyph(ch: char) -> Option<[&'static str; 7]> {
    Some(match ch {
        '0' => [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        '1' => ["..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."],
        '2' => [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"],
        '3' => ["#####", "...#.", "..#..", "...#.", "....#", "#...#", ".###."],
        '4' => ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."],
        '5' => ["#####", "#....", "####.", "....#", "....#", "#...#", ".###."],
        '6' => ["..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###."],
        '7' => ["#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."],
        '8' => [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."],
        '9' => [".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##.."],
        'A' => [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
        'B' => ["####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."],
        'C' => [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."],
        'D' => ["####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####."],
        'E' => ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
        'F' => ["#####", "#....", "#....", "####.", "#....", "#....", "#...."],
        'G' => [".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####"],
        'H' => ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
        'I' => [".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."],
        'J' => ["..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."],
        'K' => ["#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#"],
        'L' => ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
        'M' => ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
        'N' => ["#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#"],
        'O' => [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        'P' => ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
        'Q' => [".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#"],
        'R' => ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
        'S' => [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
        'T' => ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
        'U' => ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        'V' => ["#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."],
        'W' => ["#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#."],
        'X' => ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"],
        'Y' => ["#...#", "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#.."],
        'Z' => ["#####", "....#", "...#.", "..#..", ".#...", "#....", "#####"],
        '%' => ["##...", "##..#", "...#.", "..#..", ".#...", "#..##", "...##"],
        '-' => [".....", ".....", ".....", ".###.", ".....", ".....", "....."],
        _ => return None,
    })
}

/// Width in columns of one character (without the 1-column gap after it).
fn cols(ch: char) -> usize {
    match ch {
        ':' | '.' => 1,
        ' ' => 2,
        _ => 5,
    }
}

/// Lit pattern of column `x`, row `y` for `ch` (colon/dot handled here too).
fn lit(ch: char, x: usize, y: usize, colon_on: bool) -> bool {
    match ch {
        ':' => colon_on && (y == 2 || y == 4),
        '.' => y == 6,
        ' ' => false,
        _ => glyph(ch).map(|g| g[y].as_bytes()[x] == b'#').unwrap_or(false),
    }
}

/// Total columns for a string (1-column gaps between characters).
pub fn text_cols(s: &str) -> usize {
    let n = s.chars().count();
    s.chars().map(cols).sum::<usize>() + n.saturating_sub(1)
}

#[derive(Debug, Clone, Copy)]
pub struct Dots {
    pub round: bool,
    pub glow: bool,
    pub on: Color,
    /// Unlit LEDs (None = not drawn).
    pub off: Option<Color>,
    /// Dot size as a fraction of the pitch.
    pub fill: f32,
}

/// The device-pixel grid for a dot matrix whose pitch is about `pitch` DIP: returns
/// (pitch in device px, dot size in device px).
pub fn grid_px(c: &dyn Canvas, pitch: f32, fill: f32) -> (f32, f32) {
    let (_, _, k) = c.device();
    let p = (pitch * k).floor().max(2.0);
    let dot = (p * fill).round().clamp(1.0, p - 1.0);
    (p, dot)
}

/// Width in DIP of `s` at a pitch of about `pitch` DIP (after snapping).
pub fn text_width(c: &dyn Canvas, s: &str, pitch: f32) -> f32 {
    let (_, _, k) = c.device();
    let (p, _) = grid_px(c, pitch, 0.8);
    (text_cols(s) as f32 * p - (p - (p * 0.8).round())) / k
}

/// Draws `s` as a dot matrix with its top-left near (x, y) DIP. Every dot lands on whole
/// device pixels: square dots are pixel-exact at any scale, round dots are symmetric.
/// Returns the drawn width in DIP.
pub fn draw_text(c: &mut dyn Canvas, s: &str, x: f32, y: f32, pitch: f32, st: &Dots, colon_on: bool) -> f32 {
    let (ox, oy, k) = c.device();
    let (p, dot) = grid_px(c, pitch, st.fill);
    let x0 = (ox + x * k).round();
    let y0 = (oy + y * k).round();
    let to_dip = |dx: f32, dy: f32| ((dx - ox) / k, (dy - oy) / k);
    let dk = dot / k;
    let mut col0 = 0usize;
    for ch in s.chars() {
        let ch = ch.to_ascii_uppercase();
        let n = cols(ch);
        for gx in 0..n {
            for gy in 0..7 {
                let on = lit(ch, gx, gy, colon_on);
                let col = if on { st.on } else {
                    match st.off {
                        Some(o) if ch != ' ' && ch != ':' => o,
                        _ => continue,
                    }
                };
                let (dx, dy) = to_dip(x0 + (col0 + gx) as f32 * p, y0 + gy as f32 * p);
                if on && st.glow {
                    c.fill_circle(dx + dk / 2.0, dy + dk / 2.0, dk * 1.05, with_alpha(st.on, st.on[3] * 0.16));
                }
                if st.round {
                    c.fill_circle(dx + dk / 2.0, dy + dk / 2.0, dk / 2.0, col);
                } else {
                    c.fill_rrect(R::new(dx, dy, dk, dk), 0.0, col);
                }
            }
        }
        col0 += n + 1;
    }
    (text_cols(s) as f32 * p - (p - dot)) / k
}

/// A row of `n` dots (progress strips), the first `lit` of them on.
pub fn draw_row(c: &mut dyn Canvas, n: usize, lit_n: usize, x: f32, y: f32, pitch: f32, st: &Dots) {
    let (ox, oy, k) = c.device();
    let (p, dot) = grid_px(c, pitch, st.fill);
    let x0 = (ox + x * k).round();
    let y0 = (oy + y * k).round();
    let dk = dot / k;
    for i in 0..n {
        let on = i < lit_n;
        let col = if on { st.on } else {
            match st.off {
                Some(o) => o,
                None => continue,
            }
        };
        let dx = (x0 + i as f32 * p - ox) / k;
        let dy = (y0 - oy) / k;
        if st.round {
            c.fill_circle(dx + dk / 2.0, dy + dk / 2.0, dk / 2.0, col);
        } else {
            c.fill_rrect(R::new(dx, dy, dk, dk), 0.0, col);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Rounded heavy numerals (iOS Lock Screen style)
// ---------------------------------------------------------------------------------------------

/// Advance of a digit in em (height = 1 em), colon advance, stroke weight.
pub const DIGIT_W: f32 = 0.60;
pub const DIGIT_GAP: f32 = 0.10;
pub const COLON_W: f32 = 0.30;
pub const STROKE: f32 = 0.165;

fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    // degrees, 0 = +x, clockwise on screen (y down)
    let n = (((a1 - a0).abs() / 7.0).ceil() as usize).max(4);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Stroke centre-lines of a digit in a unit box (x 0..DIGIT_W, y 0..1).
fn digit_paths(d: char) -> Vec<(Vec<(f32, f32)>, bool)> {
    let h = STROKE / 2.0;
    let (l, r, t, b) = (h, DIGIT_W - h, h, 1.0 - h);
    let w = r - l;
    let cx = DIGIT_W / 2.0;
    let rr = w / 2.0;
    match d {
        '0' => {
            let mut p = arc(cx, t + rr, rr, 180.0, 360.0);
            p.extend(arc(cx, b - rr, rr, 0.0, 180.0));
            vec![(p, true)]
        }
        '1' => vec![(vec![(cx - 0.13, t + 0.15), (cx + 0.04, t), (cx + 0.04, b)], false)],
        '2' => {
            let mut p = arc(cx, t + rr * 0.98, rr * 0.98, 172.0, 378.0);
            p.push((l, b));
            p.push((r, b));
            vec![(p, false)]
        }
        '3' => {
            let r1 = 0.195;
            let mid = t + 2.0 * r1;
            let r2 = (b - mid) / 2.0;
            let mut p = arc(cx, t + r1, r1, 200.0, 450.0);
            p.extend(arc(cx - 0.005, mid + r2, r2 + 0.005, 270.0, 518.0));
            vec![(p, false)]
        }
        '4' => vec![(vec![(r - 0.07, b), (r - 0.07, t), (l, t + 0.6), (r + 0.02, t + 0.6)], false)],
        '5' => {
            let rb = 0.25;
            let cyb = b - rb;
            let mut p = vec![(r, t), (l + 0.03, t), (l, t + 0.40)];
            p.extend(arc(cx, cyb, rb, 222.0, 503.0));
            vec![(p, false)]
        }
        '6' => {
            let rb = 0.235;
            let cyb = b - rb;
            vec![(arc(cx, cyb, rb, 0.0, 360.0), true), (vec![(cx - rb * 0.96, cyb - 0.05), (cx + 0.10, t)], false)]
        }
        '9' => {
            let rb = 0.235;
            let cyt = t + rb;
            vec![(arc(cx, cyt, rb, 0.0, 360.0), true), (vec![(cx + rb * 0.96, cyt + 0.05), (cx - 0.10, b)], false)]
        }
        '7' => vec![(vec![(l, t), (r, t), (cx - 0.05, b)], false)],
        '8' => {
            let r1 = 0.19;
            let r2 = 0.225;
            vec![(arc(cx, t + r1, r1, 0.0, 360.0), true), (arc(cx, b - r2, r2, 0.0, 360.0), true)]
        }
        _ => Vec::new(),
    }
}

/// Width in DIP of `s` in rounded numerals of height `h` DIP.
pub fn rounded_width(s: &str, h: f32) -> f32 {
    let mut w = 0.0;
    let n = s.chars().count();
    for (i, ch) in s.chars().enumerate() {
        w += if ch == ':' { COLON_W } else { DIGIT_W };
        if i + 1 < n {
            w += DIGIT_GAP;
        }
    }
    w * h
}

/// Draws `s` (digits and ':') as rounded heavy numerals, top-left at (x, y), height `h`.
pub fn draw_rounded(c: &mut dyn Canvas, s: &str, x: f32, y: f32, h: f32, col: Color, weight: f32) {
    let sw = STROKE * h * weight;
    let mut pen = x;
    for ch in s.chars() {
        if ch == ':' {
            let cx = pen + COLON_W * h / 2.0;
            c.fill_circle(cx, y + 0.34 * h, sw * 0.62, col);
            c.fill_circle(cx, y + 0.76 * h, sw * 0.62, col);
            pen += (COLON_W + DIGIT_GAP) * h;
            continue;
        }
        for (pts, closed) in digit_paths(ch) {
            let p: Vec<(f32, f32)> = pts.iter().map(|(px, py)| (pen + px * h, y + py * h)).collect();
            c.stroke_poly(&p, sw, col, closed);
        }
        pen += (DIGIT_W + DIGIT_GAP) * h;
    }
}

// ---------------------------------------------------------------------------------------------
// Flip clock tiles
// ---------------------------------------------------------------------------------------------

/// One flip tile with two digits: dark card, split line with hinge notches, light digits.
pub fn flip_tile(c: &mut dyn Canvas, r: R, text: &str, th: &Theme, font: f32) {
    let rad = (r.w.min(r.h) * 0.14).min(14.0);
    let (top, bot) = if th.dark { (rgb(0x2C2C2E, 1.0), rgb(0x1C1C1E, 1.0)) } else { (rgb(0xFFFFFF, 1.0), rgb(0xF2F2F7, 1.0)) };
    // drop shadow under the tile
    c.fill_rrect(R::new(r.x, r.y + 1.5, r.w, r.h), rad, rgb(0x000000, if th.dark { 0.35 } else { 0.10 }));
    // upper and lower halves (the lower one a shade darker, like light from above)
    c.fill_rrect_vgrad(r, rad, top, bot);
    let ink = if th.dark { rgb(0xF5F5F7, 1.0) } else { rgb(0x1C1C1E, 1.0) };
    c.text(text, R::new(r.x, r.y - r.h * 0.02, r.w, r.h), &Text::new(font, 600, ink).center());
    let mid = r.cy();
    // the split: a hairline gap across the tile
    c.fill_rrect(R::new(r.x, mid - 0.75, r.w, 1.5), 0.0, if th.dark { rgb(0x000000, 0.85) } else { rgb(0x000000, 0.18) });
    // a faint highlight under the split
    c.fill_rrect(R::new(r.x + 1.0, mid + 0.75, r.w - 2.0, 1.0), 0.0, rgb(0xFFFFFF, if th.dark { 0.06 } else { 0.5 }));
    // hinge notches at the sides
    let nw = (r.h * 0.035).max(2.0);
    c.fill_rrect(R::new(r.x - nw * 0.5, mid - nw * 1.6, nw, nw * 3.2), nw / 2.0, if th.dark { rgb(0x0A0A0C, 1.0) } else { rgb(0xC7C7CC, 1.0) });
    c.fill_rrect(R::new(r.right() - nw * 0.5, mid - nw * 1.6, nw, nw * 3.2), nw / 2.0, if th.dark { rgb(0x0A0A0C, 1.0) } else { rgb(0xC7C7CC, 1.0) });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_complete() {
        for ch in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ".chars() {
            let g = glyph(ch).unwrap();
            assert!(g.iter().all(|r| r.len() == 5), "{ch}");
        }
        assert_eq!(text_cols("19:22"), 5 + 1 + 5 + 1 + 1 + 1 + 5 + 1 + 5);
        for d in "0123456789".chars() {
            assert!(!digit_paths(d).is_empty());
        }
    }
}
