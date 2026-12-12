//! SF-Symbols-style icons drawn as vector geometry (no emoji, no icon font), so they look the
//! same on every Windows build and in the previews. Each glyph fits a `s` x `s` box centred on
//! (cx, cy) and is drawn with strokes ~ s/12 wide.

use super::{with_alpha, Canvas, Color, R};
use std::f32::consts::PI;

fn sw(s: f32) -> f32 {
    (s / 11.0).max(1.2)
}

pub fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, n: usize) -> Vec<(f32, f32)> {
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32 - 90.0).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

pub fn plus(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.36;
    c.line(cx - h, cy, cx + h, cy, sw(s) * 1.15, col);
    c.line(cx, cy - h, cx, cy + h, sw(s) * 1.15, col);
}

pub fn minus(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.32;
    c.line(cx - h, cy, cx + h, cy, sw(s) * 1.2, col);
}

pub fn xmark(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.28;
    c.line(cx - h, cy - h, cx + h, cy + h, sw(s) * 1.1, col);
    c.line(cx - h, cy + h, cx + h, cy - h, sw(s) * 1.1, col);
}

pub fn check(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    c.stroke_poly(&[(cx - s * 0.30, cy + s * 0.02), (cx - s * 0.08, cy + s * 0.24), (cx + s * 0.32, cy - s * 0.24)], sw(s) * 1.25, col, false);
}

pub fn play(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.36;
    c.fill_poly(&[(cx - h * 0.72, cy - h), (cx + h * 0.98, cy), (cx - h * 0.72, cy + h)], col);
}

pub fn pause(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.34;
    let bw = s * 0.17;
    c.fill_rrect(R::new(cx - bw - s * 0.07, cy - h, bw, 2.0 * h), bw * 0.3, col);
    c.fill_rrect(R::new(cx + s * 0.07, cy - h, bw, 2.0 * h), bw * 0.3, col);
}

/// dir = 1 next, -1 previous
pub fn skip(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color, dir: f32) {
    let h = s * 0.26;
    let w = s * 0.30;
    let x0 = cx - dir * w;
    c.fill_poly(&[(x0, cy - h), (x0 + dir * w, cy), (x0, cy + h)], col);
    c.fill_poly(&[(x0 + dir * w, cy - h), (x0 + dir * 2.0 * w, cy), (x0 + dir * w, cy + h)], col);
}

pub fn stop(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.28;
    c.fill_rrect(R::new(cx - h, cy - h, 2.0 * h, 2.0 * h), s * 0.06, col);
}

pub fn reset(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.32;
    c.stroke_poly(&arc_pts(cx, cy, r, -40.0, 250.0, 24), sw(s), col, false);
    // arrow head at the start (top-left, pointing clockwise-reverse)
    let a = (-40.0f32 - 90.0).to_radians();
    let (ax, ay) = (cx + r * a.cos(), cy + r * a.sin());
    c.fill_poly(&[(ax - s * 0.02, ay - s * 0.17), (ax + s * 0.16, ay + s * 0.02), (ax - s * 0.10, ay + s * 0.10)], col);
}

pub fn location(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.38;
    c.fill_poly(&[(cx + h, cy - h), (cx - h * 0.1, cy + h), (cx - h * 0.2, cy + h * 0.2), (cx - h, cy + h * 0.05)], col);
}

pub fn chip(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.26;
    let w = sw(s);
    c.stroke_rrect(R::new(cx - h, cy - h, 2.0 * h, 2.0 * h), s * 0.07, w, col);
    c.fill_rrect(R::new(cx - h * 0.45, cy - h * 0.45, h * 0.9, h * 0.9), s * 0.03, col);
    for i in 0..3 {
        let o = (i as f32 - 1.0) * h * 0.62;
        c.line(cx + o, cy - h - s * 0.13, cx + o, cy - h, w * 0.8, col);
        c.line(cx + o, cy + h, cx + o, cy + h + s * 0.13, w * 0.8, col);
        c.line(cx - h - s * 0.13, cy + o, cx - h, cy + o, w * 0.8, col);
        c.line(cx + h, cy + o, cx + h + s * 0.13, cy + o, w * 0.8, col);
    }
}

pub fn drive(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.78;
    let h = s * 0.46;
    c.stroke_rrect(R::new(cx - w / 2.0, cy - h / 2.0, w, h), s * 0.1, sw(s), col);
    c.fill_circle(cx + w * 0.28, cy + h * 0.12, s * 0.05, col);
    c.line(cx - w * 0.30, cy + h * 0.12, cx + w * 0.05, cy + h * 0.12, sw(s) * 0.9, col);
}

pub fn arrow_down(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.34;
    c.line(cx, cy - h, cx, cy + h, sw(s) * 1.2, col);
    c.stroke_poly(&[(cx - h * 0.75, cy + h * 0.2), (cx, cy + h), (cx + h * 0.75, cy + h * 0.2)], sw(s) * 1.2, col, false);
}

pub fn arrow_up(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let h = s * 0.34;
    c.line(cx, cy - h, cx, cy + h, sw(s) * 1.2, col);
    c.stroke_poly(&[(cx - h * 0.75, cy - h * 0.2), (cx, cy - h), (cx + h * 0.75, cy - h * 0.2)], sw(s) * 1.2, col, false);
}

pub fn network(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    // wifi fan
    for (i, r) in [0.42f32, 0.28].iter().enumerate() {
        let _ = i;
        c.stroke_poly(&arc_pts(cx, cy + s * 0.22, s * r, -45.0, 45.0, 12), sw(s), col, false);
    }
    c.fill_circle(cx, cy + s * 0.22, s * 0.065, col);
}

pub fn bolt(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let k = s / 24.0;
    c.fill_poly(
        &[(cx + 2.0 * k, cy - 11.0 * k), (cx - 7.0 * k, cy + 2.0 * k), (cx - 0.5 * k, cy + 2.0 * k), (cx - 2.0 * k, cy + 11.0 * k), (cx + 7.0 * k, cy - 2.0 * k), (cx + 0.5 * k, cy - 2.0 * k)],
        col,
    );
}

pub fn plug(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = sw(s) * 1.2;
    c.fill_rrect(R::new(cx - s * 0.22, cy - s * 0.12, s * 0.44, s * 0.26), s * 0.08, col);
    c.line(cx - s * 0.1, cy - s * 0.32, cx - s * 0.1, cy - s * 0.12, w, col);
    c.line(cx + s * 0.1, cy - s * 0.32, cx + s * 0.1, cy - s * 0.12, w, col);
    c.line(cx, cy + s * 0.14, cx, cy + s * 0.38, w, col);
}

pub fn battery(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color, pct: f32) {
    let w = s * 0.74;
    let h = s * 0.40;
    let r = R::new(cx - w / 2.0 - s * 0.04, cy - h / 2.0, w, h);
    c.stroke_rrect(r, h * 0.28, sw(s) * 0.9, with_alpha(col, col[3] * 0.55));
    c.fill_rrect(R::new(r.right() + s * 0.03, cy - h * 0.18, s * 0.06, h * 0.36), s * 0.02, with_alpha(col, col[3] * 0.55));
    let inner = r.inset(s * 0.07);
    c.fill_rrect(R::new(inner.x, inner.y, (inner.w * pct.clamp(0.0, 1.0)).max(inner.h * 0.3), inner.h), inner.h * 0.25, col);
}

/// Points along a circle from angle u to v (radians, screen coords), going the way that
/// contains (or avoids) direction m.
fn arc_way(cx: f32, cy: f32, r: f32, u: f32, v: f32, m: f32, contain: bool, n: usize) -> Vec<(f32, f32)> {
    let tau = 2.0 * PI;
    let sw = (v - u).rem_euclid(tau);
    let has = (m - u).rem_euclid(tau) < sw;
    let sweep = if has == contain { sw } else { sw - tau };
    (0..=n).map(|i| {
        let t = u + sweep * i as f32 / n as f32;
        (cx + r * t.cos(), cy + r * t.sin())
    }).collect()
}

pub fn moon(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.36;
    let (bx, by, br) = (cx + r * 0.62, cy - r * 0.40, r * 0.86);
    let (dx, dy) = (bx - cx, by - cy);
    let d = (dx * dx + dy * dy).sqrt();
    let a = (r * r - br * br + d * d) / (2.0 * d);
    let h = (r * r - a * a).max(0.0).sqrt();
    let (px, py) = (cx + a * dx / d, cy + a * dy / d);
    let p1 = (px + h * dy / d, py - h * dx / d);
    let p2 = (px - h * dy / d, py + h * dx / d);
    let t1 = (p1.1 - cy).atan2(p1.0 - cx);
    let t2 = (p2.1 - cy).atan2(p2.0 - cx);
    let tb = dy.atan2(dx);
    let mut pts = arc_way(cx, cy, r, t1, t2, tb, false, 28);
    let s1 = (p1.1 - by).atan2(p1.0 - bx);
    let s2 = (p2.1 - by).atan2(p2.0 - bx);
    let to_o = (cy - by).atan2(cx - bx);
    pts.extend(arc_way(bx, by, br, s2, s1, to_o, true, 20));
    c.fill_poly(&pts, col);
}

pub fn sun(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    c.fill_circle(cx, cy, s * 0.17, col);
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let (sn, cs) = a.sin_cos();
        c.line(cx + cs * s * 0.28, cy + sn * s * 0.28, cx + cs * s * 0.40, cy + sn * s * 0.40, sw(s), col);
    }
}

pub fn night_light(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    // half-lit sun
    c.stroke_arc(cx, cy, s * 0.18, 0.0, 360.0, sw(s), col);
    c.fill_poly(&arc_pts(cx, cy, s * 0.18, 180.0, 360.0, 14), col);
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let (sn, cs) = a.sin_cos();
        c.line(cx + cs * s * 0.30, cy + sn * s * 0.30, cx + cs * s * 0.40, cy + sn * s * 0.40, sw(s), col);
    }
}

pub fn speaker(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color, waves: u32, muted: bool) {
    let x0 = cx - s * 0.30;
    c.fill_poly(
        &[(x0, cy - s * 0.10), (x0 + s * 0.12, cy - s * 0.10), (x0 + s * 0.30, cy - s * 0.27), (x0 + s * 0.30, cy + s * 0.27), (x0 + s * 0.12, cy + s * 0.10), (x0, cy + s * 0.10)],
        col,
    );
    if muted {
        let mx = cx + s * 0.20;
        c.line(mx - s * 0.11, cy - s * 0.11, mx + s * 0.11, cy + s * 0.11, sw(s), col);
        c.line(mx - s * 0.11, cy + s * 0.11, mx + s * 0.11, cy - s * 0.11, sw(s), col);
        return;
    }
    for i in 0..waves.min(3) {
        let r = s * (0.14 + 0.12 * i as f32);
        c.stroke_poly(&arc_pts(x0 + s * 0.30, cy, r, 45.0, 135.0, 10), sw(s) * 0.9, col, false);
    }
}

pub fn gear(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    c.stroke_arc(cx, cy, s * 0.22, 0.0, 360.0, sw(s) * 1.6, col);
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let (sn, cs) = a.sin_cos();
        c.line(cx + cs * s * 0.29, cy + sn * s * 0.29, cx + cs * s * 0.38, cy + sn * s * 0.38, sw(s) * 1.7, col);
    }
}

pub fn calendar(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.70;
    let h = s * 0.62;
    let r = R::new(cx - w / 2.0, cy - h / 2.0 + s * 0.04, w, h);
    c.stroke_rrect(r, s * 0.1, sw(s), col);
    c.line(r.x, r.y + h * 0.3, r.right(), r.y + h * 0.3, sw(s), col);
    c.line(cx - w * 0.22, r.y - s * 0.08, cx - w * 0.22, r.y + s * 0.06, sw(s), col);
    c.line(cx + w * 0.22, r.y - s * 0.08, cx + w * 0.22, r.y + s * 0.06, sw(s), col);
}

pub fn list(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    for i in 0..3 {
        let y = cy + (i as f32 - 1.0) * s * 0.24;
        c.fill_circle(cx - s * 0.28, y, s * 0.055, col);
        c.line(cx - s * 0.14, y, cx + s * 0.34, y, sw(s), col);
    }
}

pub fn stopwatch(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.32;
    let y = cy + s * 0.06;
    c.stroke_arc(cx, y, r, 0.0, 360.0, sw(s), col);
    c.line(cx, y, cx + r * 0.45, y - r * 0.45, sw(s), col);
    c.line(cx - s * 0.08, cy - s * 0.38, cx + s * 0.08, cy - s * 0.38, sw(s), col);
}

pub fn globe(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.36;
    let w = sw(s) * 0.9;
    c.stroke_arc(cx, cy, r, 0.0, 360.0, w, col);
    c.line(cx - r, cy, cx + r, cy, w, col);
    let ell: Vec<(f32, f32)> = (0..=24).map(|i| {
        let a = i as f32 / 24.0 * 2.0 * PI;
        (cx + r * 0.42 * a.cos(), cy + r * a.sin())
    }).collect();
    c.stroke_poly(&ell, w, col, true);
}

pub fn photo(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.78;
    let h = s * 0.60;
    let r = R::new(cx - w / 2.0, cy - h / 2.0, w, h);
    c.stroke_rrect(r, s * 0.1, sw(s), col);
    c.fill_poly(&[(r.x + w * 0.12, r.bottom() - h * 0.15), (r.x + w * 0.40, r.y + h * 0.42), (r.x + w * 0.62, r.bottom() - h * 0.15)], col);
    c.fill_poly(&[(r.x + w * 0.48, r.bottom() - h * 0.15), (r.x + w * 0.66, r.y + h * 0.55), (r.x + w * 0.88, r.bottom() - h * 0.15)], col);
    c.fill_circle(r.x + w * 0.72, r.y + h * 0.28, s * 0.06, col);
}

pub fn quote(c: &mut dyn Canvas, x: f32, y: f32, s: f32, col: Color) {
    // two filled "6"-shaped commas, top-left at (x, y), height s
    for i in 0..2 {
        let ox = x + i as f32 * s * 0.62;
        let r = s * 0.24;
        let cy = y + s * 0.62;
        c.fill_circle(ox + r, cy, r, col);
        c.fill_poly(&[(ox, cy), (ox + s * 0.08, y + s * 0.18), (ox + s * 0.42, y), (ox + s * 0.20, y + s * 0.30), (ox + r * 2.0, cy)], col);
    }
}

pub fn music(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let k = s / 24.0;
    let w = 1.9 * k;
    c.fill_circle(cx - 5.0 * k, cy + 6.5 * k, 3.6 * k, col);
    c.fill_circle(cx + 6.0 * k, cy + 4.0 * k, 3.6 * k, col);
    c.fill_poly(&[(cx - 1.6 * k - w, cy + 6.5 * k), (cx - 1.6 * k, cy + 6.5 * k), (cx - 1.6 * k, cy - 6.0 * k), (cx - 1.6 * k - w, cy - 6.0 * k)], col);
    c.fill_poly(&[(cx + 9.4 * k - w, cy + 4.0 * k), (cx + 9.4 * k, cy + 4.0 * k), (cx + 9.4 * k, cy - 9.5 * k), (cx + 9.4 * k - w, cy - 9.5 * k)], col);
    c.fill_poly(&[(cx - 1.6 * k - w, cy - 6.0 * k), (cx + 9.4 * k, cy - 9.5 * k), (cx + 9.4 * k, cy - 5.5 * k), (cx - 1.6 * k - w, cy - 2.0 * k)], col);
}

pub fn apps(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let q = s * 0.17;
    for j in 0..2 {
        for i in 0..2 {
            let x = cx + (i as f32 - 0.5) * s * 0.40 - q;
            let y = cy + (j as f32 - 0.5) * s * 0.40 - q;
            c.fill_rrect(R::new(x, y, 2.0 * q, 2.0 * q), q * 0.45, col);
        }
    }
}

pub fn lock(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.54;
    c.fill_rrect(R::new(cx - w / 2.0, cy - s * 0.04, w, s * 0.40), s * 0.08, col);
    c.stroke_poly(&arc_pts(cx, cy - s * 0.10, s * 0.17, -90.0, 90.0, 12), sw(s) * 1.1, col, false);
    c.line(cx - s * 0.17, cy - s * 0.10, cx - s * 0.17, cy - s * 0.02, sw(s) * 1.1, col);
    c.line(cx + s * 0.17, cy - s * 0.10, cx + s * 0.17, cy - s * 0.02, sw(s) * 1.1, col);
}

pub fn note(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.62;
    let h = s * 0.72;
    let r = R::new(cx - w / 2.0, cy - h / 2.0, w, h);
    c.stroke_rrect(r, s * 0.08, sw(s), col);
    for i in 0..3 {
        let y = r.y + h * (0.32 + 0.2 * i as f32);
        c.line(r.x + w * 0.22, y, r.right() - w * 0.22, y, sw(s) * 0.85, col);
    }
}

pub fn clock(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.36;
    c.stroke_arc(cx, cy, r, 0.0, 360.0, sw(s), col);
    c.stroke_poly(&[(cx, cy - r * 0.6), (cx, cy), (cx + r * 0.45, cy + r * 0.2)], sw(s), col, false);
}

pub fn hourglass(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.26;
    let h = s * 0.36;
    c.stroke_poly(&[(cx - w, cy - h), (cx + w, cy - h), (cx - w, cy + h), (cx + w, cy + h)], sw(s), col, true);
}

/// The glyph used for a widget kind (gallery, headers).
pub fn for_kind(c: &mut dyn Canvas, kind: crate::model::Kind, cx: f32, cy: f32, s: f32, col: Color) {
    use crate::model::Kind::*;
    match kind {
        Clock => clock(c, cx, cy, s, col),
        Date | Calendar | Countdown => calendar(c, cx, cy, s, col),
        Weather => sun(c, cx, cy, s, col),
        SysStats => chip(c, cx, cy, s, col),
        Media => music(c, cx, cy, s, col),
        Battery => battery(c, cx, cy, s, col, 0.7),
        Network => network(c, cx, cy, s, col),
        Todo => list(c, cx, cy, s, col),
        Timer => stopwatch(c, cx, cy, s, col),
        WorldClock => globe(c, cx, cy, s, col),
        Photo => photo(c, cx, cy, s, col),
        Quote => quote(c, cx - s * 0.36, cy - s * 0.30, s * 0.62, col),
        Launcher => apps(c, cx, cy, s, col),
        Disks => drive(c, cx, cy, s, col),
        Toggles => moon(c, cx, cy, s, col),
        Notes => note(c, cx, cy, s, col),
        SysGraph => {
            let w = sw(s);
            c.stroke_poly(&[(cx - s * 0.38, cy + s * 0.22), (cx - s * 0.14, cy - s * 0.02), (cx + s * 0.04, cy + s * 0.12), (cx + s * 0.36, cy - s * 0.26)], w * 1.1, col, false);
            c.line(cx - s * 0.38, cy + s * 0.36, cx + s * 0.38, cy + s * 0.36, w * 0.8, col);
        }
        ScreenTime => hourglass(c, cx, cy, s, col),
        Calculator => {
            let w = sw(s);
            c.stroke_rrect(R::new(cx - s * 0.28, cy - s * 0.38, s * 0.56, s * 0.76), s * 0.1, w, col);
            c.fill_rrect(R::new(cx - s * 0.16, cy - s * 0.26, s * 0.32, s * 0.14), s * 0.03, col);
            for j in 0..2 {
                for i in 0..3 {
                    c.fill_circle(cx - s * 0.13 + i as f32 * s * 0.13, cy + s * 0.04 + j as f32 * s * 0.15, s * 0.04, col);
                }
            }
        }
        Clipboard => {
            let w = sw(s);
            c.stroke_rrect(R::new(cx - s * 0.28, cy - s * 0.30, s * 0.56, s * 0.70), s * 0.08, w, col);
            c.fill_rrect(R::new(cx - s * 0.13, cy - s * 0.40, s * 0.26, s * 0.15), s * 0.05, col);
        }
        Moon => moon(c, cx, cy, s, col),
        Sun => {
            c.line(cx - s * 0.42, cy + s * 0.20, cx + s * 0.42, cy + s * 0.20, sw(s), col);
            c.stroke_poly(&arc_pts(cx, cy + s * 0.20, s * 0.22, -90.0, 90.0, 16), sw(s), col, false);
            for a in [-60.0f32, 0.0, 60.0] {
                let r = (a - 90.0).to_radians();
                c.line(cx + r.cos() * s * 0.32, cy + s * 0.20 + r.sin() * s * 0.32, cx + r.cos() * s * 0.42, cy + s * 0.20 + r.sin() * s * 0.42, sw(s), col);
            }
        }
        Uptime => {
            let w = sw(s);
            c.stroke_poly(&arc_pts(cx, cy + s * 0.02, s * 0.30, 35.0, 325.0, 24), w, col, false);
            c.line(cx, cy - s * 0.36, cx, cy - s * 0.04, w, col);
        }
        Search => {
            let w = sw(s);
            c.stroke_arc(cx - s * 0.06, cy - s * 0.06, s * 0.26, 0.0, 360.0, w, col);
            c.line(cx + s * 0.13, cy + s * 0.13, cx + s * 0.34, cy + s * 0.34, w * 1.15, col);
        }
        RecycleBin => {
            let w = sw(s);
            c.line(cx - s * 0.34, cy - s * 0.24, cx + s * 0.34, cy - s * 0.24, w, col);
            c.stroke_poly(&[(cx - s * 0.26, cy - s * 0.16), (cx - s * 0.21, cy + s * 0.36), (cx + s * 0.21, cy + s * 0.36), (cx + s * 0.26, cy - s * 0.16)], w, col, false);
            c.line(cx - s * 0.08, cy - s * 0.34, cx + s * 0.08, cy - s * 0.34, w, col);
        }
        Sliders => {
            let w = sw(s);
            for (i, v) in [0.3f32, 0.65].iter().enumerate() {
                let x = cx - s * 0.16 + i as f32 * s * 0.32;
                c.line(x, cy - s * 0.36, x, cy + s * 0.36, w, col);
                c.fill_circle(x, cy + s * 0.36 - v * s * 0.72, s * 0.09, col);
            }
        }
        Palette => {
            for (i, a) in [0.0f32, 120.0, 240.0].iter().enumerate() {
                let r = (a - 90.0).to_radians();
                let _ = i;
                c.fill_circle(cx + r.cos() * s * 0.17, cy + r.sin() * s * 0.17, s * 0.15, col);
            }
        }
    }
}
