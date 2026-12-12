//! Apple iOS 17/18 widget designs: Clock (iOS / Pixel / Flip / Analog / Minimal), Calendar,
//! Weather, Batteries, Music, Reminders, Photos, Activity rings, System Graph (Stocks),
//! Notes, Screen Time, Countdown, World Clock, and the v0.6 utilities (Calculator,
//! Clipboard, Moon, Sunrise/Sunset, Uptime, Search, Recycle Bin, Volume & Brightness,
//! Wallpaper Palette).
//!
//! Layout follows Apple's widget grid: 16 pt margins, SF-like hierarchy (13 pt semibold
//! labels, 15-17 pt titles, light/regular big numerals), system colours from `Sys`.

use super::glyphs as g;
use super::pixel;
use super::widgets::{bar, fit_size, fmt_temp, month_grid, month_name, ring, short_wd, weather_icon};
use super::*;
use crate::model::{Data, Event, Kind, Size, WidgetCfg, ZoneTime};
use crate::{astro, cal};

const WHITE: u32 = 0xFFFFFF;
const BLACK: u32 = 0x000000;

pub(crate) struct X<'a> {
    pub cfg: &'a WidgetCfg,
    pub d: &'a Data,
    pub th: Theme,
    pub w: f32,
    pub h: f32,
    pub size: Size,
}

fn t(size: f32, weight: u16, col: Color) -> Text {
    Text::new(size, weight, col)
}

fn hovered(d: &Data, tg: &[(R, Action)], a: Action) -> bool {
    d.hover.and_then(|i| tg.get(i)).map(|x| x.1 == a).unwrap_or(false)
}

fn press_tint(th: &Theme) -> Color {
    if th.dark {
        rgb(WHITE, 0.10)
    } else {
        rgb(BLACK, 0.06)
    }
}

// ---------------------------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------------------------

pub fn draw(c: &mut dyn Canvas, cfg: &WidgetCfg, d: &Data, th: &Theme, w: f32, h: f32) {
    let x = X { cfg, d, th: *th, w, h, size: cfg.size };
    match kind_of(cfg) {
        Kind::Clock => match cfg.style.as_str() {
            "pixel" => clock_pixel(c, &x),
            "flip" => clock_flip(c, &x),
            "analog" => clock_analog(c, &x),
            "minimal" => clock_minimal(c, &x),
            "kinetic" => clock_kinetic(c, &x),
            "stacked" => clock_stacked(c, &x),
            "horizon" => clock_horizon(c, &x),
            _ => clock_ios(c, &x),
        },
        Kind::Calendar => calendar(c, &x),
        Kind::Weather => weather(c, &x),
        Kind::Battery => batteries(c, &x),
        Kind::Media => music(c, &x),
        Kind::Todo => reminders(c, &x),
        Kind::Photo => photos(c, &x),
        Kind::SysStats => activity(c, &x),
        Kind::SysGraph => sysgraph(c, &x),
        Kind::Notes => notes(c, &x),
        Kind::ScreenTime => screentime(c, &x),
        Kind::Countdown => countdown(c, &x),
        Kind::WorldClock => world(c, &x),
        Kind::Calculator => calculator(c, &x),
        Kind::Clipboard => clipboard(c, &x),
        Kind::Moon => moon(c, &x),
        Kind::Sun => sun(c, &x),
        Kind::Uptime => uptime(c, &x),
        Kind::Search => search(c, &x),
        Kind::RecycleBin => recycle(c, &x),
        Kind::Sliders => sliders(c, &x),
        Kind::Palette => palette(c, &x),
        _ => {}
    }
}

/// Clickable rects (card DIP) for the iOS designs.
pub fn targets(cfg: &WidgetCfg, d: &Data) -> Vec<(R, Action)> {
    let (w, h) = dims(cfg.size);
    match kind_of(cfg) {
        Kind::Media if d.media.has_session => media_btns(cfg.size, w),
        Kind::Todo => todo_targets(cfg, w),
        Kind::Photo => vec![(R::new(0.0, 0.0, w, h), Action::PhotoNext)],
        Kind::Calculator => calc_keys(cfg.size).into_iter().map(|(r, k, _)| (r, Action::Calc(k))).collect(),
        Kind::Clipboard => clip_targets(cfg, d, w),
        Kind::Search => search_targets(cfg.size, w, h),
        Kind::RecycleBin => vec![(recycle_btn(), Action::EmptyBin), (R::new(0.0, 0.0, w, h), Action::Open("shell:RecycleBinFolder"))],
        Kind::Sliders => slider_tracks(cfg.size).into_iter().map(|(r, l, v)| (r, Action::Slider(l, r, v))).collect(),
        Kind::Palette => (0..d.palette.len().min(5)).map(|i| (palette_cell(cfg.size, i, d.palette.len().min(5)), Action::CopyColor(i))).collect(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Shared bits
// ---------------------------------------------------------------------------------------------

fn wd_name(wd: u32) -> &'static str {
    cal::WEEKDAYS[wd as usize % 7]
}

fn date_long(d: &Data) -> String {
    format!("{}, {} {}", wd_name(d.now.weekday), d.now.day, month_name(d.now.month))
}

fn date_short(d: &Data) -> String {
    format!("{} {} {}", short_wd(d.now.weekday), d.now.day, &month_name(d.now.month)[..3])
}

fn hm(cfg: &WidgetCfg, h: u32, m: u32) -> (String, &'static str) {
    format_time(h, m, cfg.format24)
}

/// Minutes -> "3h 42m" / "42m".
fn dur_hm(mins: u32) -> String {
    if mins >= 60 {
        format!("{}h {:02}m", mins / 60, mins % 60)
    } else {
        format!("{}m", mins)
    }
}

/// Clips a polygon to y in [y0, y1] and x in [x0, x1] (Sutherland-Hodgman, axis-aligned).
pub(crate) fn clip_poly(pts: &[(f32, f32)], x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = pts.to_vec();
    let edges: [(u8, f32, bool); 4] = [(0, x0, true), (0, x1, false), (1, y0, true), (1, y1, false)];
    for (axis, v, keep_ge) in edges {
        if out.is_empty() {
            break;
        }
        let inside = |p: &(f32, f32)| {
            let c = if axis == 0 { p.0 } else { p.1 };
            if keep_ge {
                c >= v
            } else {
                c <= v
            }
        };
        let mut next = Vec::with_capacity(out.len() + 4);
        for i in 0..out.len() {
            let a = out[i];
            let b = out[(i + 1) % out.len()];
            let (ia, ib) = (inside(&a), inside(&b));
            if ia {
                next.push(a);
            }
            if ia != ib {
                let (ca, cb) = if axis == 0 { (a.0, b.0) } else { (a.1, b.1) };
                let tt = (v - ca) / (cb - ca);
                next.push((a.0 + (b.0 - a.0) * tt, a.1 + (b.1 - a.1) * tt));
            }
        }
        out = next;
    }
    out
}

fn laptop(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.62;
    let h = s * 0.40;
    let lw = (s / 14.0).max(1.4);
    c.stroke_rrect(R::new(cx - w / 2.0, cy - h * 0.62, w, h), s * 0.05, lw, col);
    c.fill_rrect(R::new(cx - s * 0.44, cy + h * 0.46, s * 0.88, lw * 1.3), lw * 0.6, col);
}

fn plug_glyph(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    g::plug(c, cx, cy, s, col);
}

fn magnifier(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let r = s * 0.28;
    let lw = (s / 9.0).max(1.4);
    c.stroke_arc(cx - s * 0.06, cy - s * 0.06, r, 0.0, 360.0, lw, col);
    c.line(cx + s * 0.14, cy + s * 0.14, cx + s * 0.34, cy + s * 0.34, lw * 1.15, col);
}

fn trash(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let lw = (s / 12.0).max(1.4);
    c.line(cx - s * 0.36, cy - s * 0.26, cx + s * 0.36, cy - s * 0.26, lw, col);
    c.stroke_poly(&[(cx - s * 0.10, cy - s * 0.27), (cx - s * 0.10, cy - s * 0.38), (cx + s * 0.10, cy - s * 0.38), (cx + s * 0.10, cy - s * 0.27)], lw, col, false);
    c.stroke_poly(&[(cx - s * 0.28, cy - s * 0.18), (cx - s * 0.23, cy + s * 0.38), (cx + s * 0.23, cy + s * 0.38), (cx + s * 0.28, cy - s * 0.18)], lw, col, false);
    for i in [-1.0f32, 0.0, 1.0] {
        c.line(cx + i * s * 0.11, cy - s * 0.08, cx + i * s * 0.10, cy + s * 0.27, lw * 0.85, col);
    }
}

fn clipboard_glyph(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let lw = (s / 12.0).max(1.3);
    c.stroke_rrect(R::new(cx - s * 0.30, cy - s * 0.32, s * 0.60, s * 0.72), s * 0.08, lw, col);
    c.fill_rrect(R::new(cx - s * 0.14, cy - s * 0.42, s * 0.28, s * 0.16), s * 0.05, col);
    c.line(cx - s * 0.16, cy, cx + s * 0.16, cy, lw, col);
    c.line(cx - s * 0.16, cy + s * 0.16, cx + s * 0.08, cy + s * 0.16, lw, col);
}

fn hourglass_glyph(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    g::hourglass(c, cx, cy, s, col);
}

fn power_glyph(c: &mut dyn Canvas, cx: f32, cy: f32, s: f32, col: Color) {
    let lw = (s / 10.0).max(1.4);
    c.stroke_arc(cx, cy + s * 0.04, s * 0.30, 35.0, 290.0, lw, col);
    c.line(cx, cy - s * 0.36, cx, cy - s * 0.02, lw, col);
}

/// Capsule button with a centred label.
fn pill(c: &mut dyn Canvas, r: R, fill: Color, label: &str, size: f32, col: Color) {
    c.fill_rrect(r, r.h / 2.0, fill);
    c.text(label, r, &t(size, 600, col).center());
}

// ---------------------------------------------------------------------------------------------
// Clock: iOS Lock Screen
// ---------------------------------------------------------------------------------------------

/// Draws the time in rounded numerals centred in `[x, x+w]` (or left-aligned), height `hgt`,
/// plus AM/PM for 12-hour clocks. Returns the left edge used.
fn rounded_time(c: &mut dyn Canvas, x: &X, left: f32, top: f32, width: f32, max_h: f32, center: bool, col: Color) -> f32 {
    let (s, ampm) = hm(x.cfg, x.d.now.hour, x.d.now.minute);
    let s = if x.cfg.seconds { format!("{}:{:02}", s, x.d.now.second) } else { s };
    let ampm_w = if ampm.is_empty() { 0.0 } else { c.measure(ampm, (max_h * 0.26).max(11.0), 600) + max_h * 0.08 };
    let mut hgt = max_h;
    while pixel::rounded_width(&s, hgt) + ampm_w > width && hgt > 16.0 {
        hgt -= 1.0;
    }
    let tw = pixel::rounded_width(&s, hgt) + ampm_w;
    let x0 = if center { left + (width - tw) / 2.0 } else { left };
    pixel::draw_rounded(c, &s, x0, top + (max_h - hgt) / 2.0, hgt, col, 1.0);
    if !ampm.is_empty() {
        let z = (max_h * 0.26).max(11.0);
        let ax = x0 + pixel::rounded_width(&s, hgt) + max_h * 0.08;
        c.text(ampm, R::new(ax, top + (max_h + hgt) / 2.0 - z * 1.25, 60.0, z * 1.3), &t(z, 600, mul_alpha(col, 0.7)));
    }
    x0
}

fn clock_ios(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    match x.size {
        Size::Small => {
            c.text(wd_name(d.now.weekday), R::new(PAD, 16.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, th.sys(Sys::Red)));
            c.text(&format!("{} {}", d.now.day, month_name(d.now.month)), R::new(PAD, 36.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, th.fg2));
            rounded_time(c, x, PAD, 76.0, w - 2.0 * PAD, 44.0, false, th.fg);
            c.text(greeting(d.now.hour), R::new(PAD, 134.0, w - 2.0 * PAD, 18.0), &t(13.0, 500, th.fg2));
        }
        Size::Medium => {
            c.text(&date_long(d), R::new(PAD, 18.0, w - 2.0 * PAD, 22.0), &t(17.0, 600, th.fg2).center());
            rounded_time(c, x, PAD, 52.0, w - 2.0 * PAD, 88.0, true, th.fg);
        }
        Size::Large => {
            c.text(&date_long(d), R::new(PAD, 22.0, w - 2.0 * PAD, 24.0), &t(19.0, 600, th.fg2).center());
            rounded_time(c, x, PAD, 62.0, w - 2.0 * PAD, 104.0, true, th.fg);
            // Lock Screen-style complications
            let cy = 248.0;
            let r = 30.0;
            let xs = [w / 2.0 - 100.0, w / 2.0, w / 2.0 + 100.0];
            // 1. battery
            let b = &d.battery;
            let (bv, bcol) = if b.present { (b.pct, if b.pct <= 0.2 { th.sys(Sys::Red) } else { th.sys(Sys::Green) }) } else { (1.0, th.sys(Sys::Green)) };
            c.fill_circle(xs[0], cy, r + 6.0, th.fill);
            ring(c, xs[0], cy, r - 2.0, 5.0, bv, bcol, th.track);
            if b.present {
                c.text(&format!("{}", (b.pct * 100.0).round() as i32), R::new(xs[0] - r, cy - 11.0, 2.0 * r, 22.0), &t(17.0, 600, th.fg).center());
            } else {
                plug_glyph(c, xs[0], cy, 22.0, th.fg);
            }
            // 2. date
            c.fill_circle(xs[1], cy, r + 6.0, th.fill);
            c.text(&short_wd(d.now.weekday).to_uppercase(), R::new(xs[1] - r, cy - 20.0, 2.0 * r, 14.0), &t(11.0, 600, th.sys(Sys::Red)).center());
            c.text(&d.now.day.to_string(), R::new(xs[1] - r, cy - 6.0, 2.0 * r, 26.0), &t(22.0, 500, th.fg).center());
            // 3. day progress
            let frac = (d.now.hour * 60 + d.now.minute) as f32 / 1440.0;
            c.fill_circle(xs[2], cy, r + 6.0, th.fill);
            ring(c, xs[2], cy, r - 2.0, 5.0, frac, th.accent, th.track);
            c.text(&format!("{}%", (frac * 100.0).round() as i32), R::new(xs[2] - r, cy - 11.0, 2.0 * r, 22.0), &t(15.0, 600, th.fg).center());
            let labels = [if b.present { "Battery" } else { "Power" }, "Today", "Day"];
            for i in 0..3 {
                c.text(labels[i], R::new(xs[i] - 50.0, cy + r + 12.0, 100.0, 18.0), &t(12.0, 600, th.fg2).center());
            }
            let wk = cal::iso_week(d.now.year, d.now.month.max(1), d.now.day.max(1));
            c.text(&format!("{} · Week {}", greeting(d.now.hour), wk), R::new(PAD, 336.0, w - 2.0 * PAD, 20.0), &t(14.0, 500, th.fg3).center());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Pixel (dot matrix)
// ---------------------------------------------------------------------------------------------

fn clock_pixel(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let (s, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    let blink_on = !x.cfg.blink || d.now.second % 2 == 0;
    let round = x.cfg.dot != "square";
    let on = th.fg;
    let off = Some(with_alpha(th.fg, if th.dark { 0.06 } else { 0.05 }));
    let glow = x.cfg.glow && th.dark;
    let big = pixel::Dots { round, glow, on, off, fill: 0.78 };
    let small = pixel::Dots { round, glow: false, on: with_alpha(th.fg, 0.72), off: None, fill: 0.7 };
    let red = pixel::Dots { round, glow, on: th.sys(Sys::Red), off, fill: 0.78 };
    let date = format!("{} {:02}", &wd_name(d.now.weekday)[..3], d.now.day).to_uppercase();
    let date_l = format!("{} {:02} {}", &wd_name(d.now.weekday)[..3], d.now.day, &month_name(d.now.month)[..3]).to_uppercase();
    // centre a dot-matrix string horizontally
    let centred = |c: &mut dyn Canvas, txt: &str, pitch: f32, y: f32, st: &pixel::Dots, colon: bool| {
        let tw = pixel::text_width(c, txt, pitch);
        pixel::draw_text(c, txt, (w - tw) / 2.0, y, pitch, st, colon);
    };
    let time = |c: &mut dyn Canvas, pitch: f32, y: f32| {
        // digits in white, the colon in red (it blinks when `blink` is on)
        let tw = pixel::text_width(c, &s, pitch);
        let x0 = (w - tw) / 2.0;
        let (_, _, k) = c.device();
        let (p, _) = pixel::grid_px(c, pitch, 0.78);
        let mut col = 0usize;
        for ch in s.chars() {
            let cw = if ch == ':' { 1 } else if ch == ' ' { 2 } else { 5 };
            let st = if ch == ':' { &red } else { &big };
            pixel::draw_text(c, &ch.to_string(), x0 + col as f32 * p / k, y, pitch, st, blink_on);
            col += cw + 1;
        }
    };
    let hour_row = |c: &mut dyn Canvas, pitch: f32, y: f32| {
        let n = 24usize;
        let (_, _, k) = c.device();
        let (p, dot) = pixel::grid_px(c, pitch, 0.7);
        let rw = (n as f32 * p - (p - dot)) / k;
        let st = pixel::Dots { round, glow: false, on: th.sys(Sys::Red), off: Some(with_alpha(th.fg, 0.12)), fill: 0.7 };
        pixel::draw_row(c, n, d.now.hour as usize + 1, (w - rw) / 2.0, y, pitch, &st);
    };
    match x.size {
        Size::Small => {
            centred(c, &date, 3.0, 22.0, &small, true);
            time(c, 6.0, 58.0);
            if !ampm.is_empty() {
                centred(c, ampm, 3.0, 110.0, &small, true);
            }
            hour_row(c, 5.5, 140.0);
        }
        Size::Medium => {
            centred(c, &date_l, 3.0, 18.0, &small, true);
            time(c, 12.0, 52.0);
            if !ampm.is_empty() {
                pixel::draw_text(c, ampm, w - PAD - 34.0, h - 30.0, 3.0, &small, true);
            }
        }
        Size::Large => {
            centred(c, &date_l, 4.0, 26.0, &small, true);
            time(c, 12.8, 80.0);
            if !ampm.is_empty() {
                centred(c, ampm, 3.0, 186.0, &small, true);
            }
            // minute of the hour: 60 dots in 4 rows of 15
            let (_, _, k) = c.device();
            let pitch = 11.0;
            let (p, dot) = pixel::grid_px(c, pitch, 0.7);
            let rw = (15.0 * p - (p - dot)) / k;
            let st = pixel::Dots { round, glow: false, on: th.fg, off: Some(with_alpha(th.fg, 0.10)), fill: 0.7 };
            let m = d.now.minute as usize;
            for row in 0..4 {
                let lit_n = m.saturating_sub(row * 15).min(15);
                pixel::draw_row(c, 15, lit_n, (w - rw) / 2.0, 220.0 + row as f32 * p / k, pitch, &st);
            }
            hour_row(c, 11.0, 290.0);
            let wk = format!("WEEK {}", cal::iso_week(d.now.year, d.now.month.max(1), d.now.day.max(1)));
            centred(c, &wk, 3.0, 330.0, &small, true);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Flip
// ---------------------------------------------------------------------------------------------

fn clock_flip(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let (s, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    let (hh, mm) = s.split_once(':').unwrap_or(("00", "00"));
    let hh = format!("{:0>2}", hh);
    let gap = 8.0;
    match x.size {
        Size::Small => {
            c.text(&date_short(d), R::new(PAD, 14.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, th.fg2).center());
            let tw = (w - 2.0 * PAD - gap) / 2.0;
            let r1 = R::new(PAD, 40.0, tw, 92.0);
            let r2 = R::new(PAD + tw + gap, 40.0, tw, 92.0);
            pixel::flip_tile(c, r1, &hh, th, 46.0);
            pixel::flip_tile(c, r2, mm, th, 46.0);
            let sub = if ampm.is_empty() { greeting(d.now.hour).to_string() } else { ampm.to_string() };
            c.text(&sub, R::new(PAD, 140.0, w - 2.0 * PAD, 18.0), &t(12.5, 500, th.fg3).center());
        }
        Size::Medium => {
            let tw = 150.0;
            let x0 = (w - 2.0 * tw - 12.0) / 2.0;
            pixel::flip_tile(c, R::new(x0, 16.0, tw, 112.0), &hh, th, 76.0);
            pixel::flip_tile(c, R::new(x0 + tw + 12.0, 16.0, tw, 112.0), mm, th, 76.0);
            let line = if ampm.is_empty() { date_long(d) } else { format!("{} · {}", date_long(d), ampm) };
            c.text(&line, R::new(PAD, 136.0, w - 2.0 * PAD, 20.0), &t(14.0, 600, th.fg2).center());
        }
        Size::Large => {
            let tw = 158.0;
            let x0 = (w - 2.0 * tw - 16.0) / 2.0;
            pixel::flip_tile(c, R::new(x0, 22.0, tw, 170.0), &hh, th, 112.0);
            pixel::flip_tile(c, R::new(x0 + tw + 16.0, 22.0, tw, 170.0), mm, th, 112.0);
            c.text(&date_long(d), R::new(PAD, 210.0, w - 2.0 * PAD, 26.0), &t(19.0, 600, th.fg).center());
            let sub = if ampm.is_empty() { greeting(d.now.hour).to_string() } else { format!("{} · {}", ampm, greeting(d.now.hour)) };
            c.text(&sub, R::new(PAD, 236.0, w - 2.0 * PAD, 20.0), &t(14.0, 500, th.fg2).center());
            // week strip
            week_strip(c, th, x.cfg, d, R::new(PAD + 6.0, 276.0, w - 2.0 * PAD - 12.0, 72.0));
        }
    }
}

/// Seven days around today: initials over dates, today in an accent circle.
fn week_strip(c: &mut dyn Canvas, th: &Theme, cfg: &WidgetCfg, d: &Data, a: R) {
    let monday = !cfg.week_start.eq_ignore_ascii_case("sunday");
    let cw = a.w / 7.0;
    let wd_now = d.now.weekday as i32;
    let start_off = if monday { (wd_now + 6) % 7 } else { wd_now };
    let base = d.now.abs_minutes().div_euclid(1440) - start_off as i64;
    for i in 0..7 {
        let (_, _, dd) = cal::civil_from_days(base + i as i64);
        let wdi = (if monday { i + 1 } else { i }) % 7;
        let cx = a.x + cw * (i as f32 + 0.5);
        c.text(&wd_name(wdi as u32)[..1], R::new(cx - cw / 2.0, a.y, cw, 16.0), &t(12.0, 600, th.fg3).center());
        let today = i == start_off;
        if today {
            c.fill_circle(cx, a.y + 40.0, 17.0, th.sys(Sys::Red));
        }
        c.text(&dd.to_string(), R::new(cx - cw / 2.0, a.y + 28.0, cw, 24.0), &t(16.0, 600, if today { rgb(WHITE, 1.0) } else { th.fg }).center());
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Analog (iOS Clock widget)
// ---------------------------------------------------------------------------------------------

/// iOS Clock face: minute ticks, numerals 1-12, Apple hands (thin neck, thick bar), orange
/// seconds hand. `face` = (fill, ink, ink2).
fn ios_face(c: &mut dyn Canvas, th: &Theme, cx: f32, cy: f32, r: f32, h: u32, m: u32, s: Option<u32>, day: Option<bool>, label: Option<&str>) {
    let (fill, ink, ink2) = match day {
        Some(true) => (rgb(0xF2F2F7, 1.0), rgb(0x1C1C1E, 1.0), rgb(0x1C1C1E, 0.42)),
        Some(false) => (rgb(0x000000, 0.86), rgb(WHITE, 1.0), rgb(WHITE, 0.40)),
        None => {
            if th.dark {
                (rgb(0x000000, 0.42), th.fg, rgb(WHITE, 0.36))
            } else {
                (rgb(WHITE, 0.72), th.fg, rgb(BLACK, 0.34))
            }
        }
    };
    c.fill_circle(cx, cy, r, fill);
    let orange = rgb(sys_hex(Sys::Orange, true), 1.0);
    if r >= 44.0 {
        for i in 0..60 {
            if i % 5 == 0 {
                continue;
            }
            let a = (i as f32 * 6.0 - 90.0).to_radians();
            let (sn, cs) = a.sin_cos();
            let (r0, r1) = (r * 0.90, r * 0.955);
            c.line(cx + cs * r0, cy + sn * r0, cx + cs * r1, cy + sn * r1, (r * 0.012).max(0.8), ink2);
        }
        let z = (r * 0.165).clamp(9.0, 26.0);
        for n in 1..=12u32 {
            let a = (n as f32 * 30.0 - 90.0).to_radians();
            let rr = r * 0.74;
            let (px, py) = (cx + a.cos() * rr, cy + a.sin() * rr);
            c.text(&n.to_string(), R::new(px - z, py - z * 0.66, 2.0 * z, z * 1.32), &t(z, 500, ink).center());
        }
    } else {
        for i in 0..12 {
            let a = (i as f32 * 30.0 - 90.0).to_radians();
            let (sn, cs) = a.sin_cos();
            let (r0, r1) = (r * 0.80, r * 0.92);
            c.line(cx + cs * r0, cy + sn * r0, cx + cs * r1, cy + sn * r1, (r * 0.04).max(1.2), if i % 3 == 0 { ink } else { ink2 });
        }
    }
    if let Some(l) = label {
        let z = (r * 0.13).clamp(9.0, 15.0);
        c.text(l, R::new(cx - r, cy - r * 0.42 - z * 0.7, 2.0 * r, z * 1.4), &t(z, 600, ink2).center());
    }
    // Apple hand: a thin neck from the centre, then a thick rounded bar
    let hand = |c: &mut dyn Canvas, deg: f32, len: f32, wide: f32, col: Color| {
        let a = (deg - 90.0).to_radians();
        let (sn, cs) = a.sin_cos();
        let neck = r * 0.13;
        c.line(cx, cy, cx + cs * neck, cy + sn * neck, (wide * 0.38).max(1.2), col);
        c.line(cx + cs * neck, cy + sn * neck, cx + cs * len, cy + sn * len, wide, col);
    };
    let hd = (h % 12) as f32 * 30.0 + m as f32 * 0.5;
    let md = m as f32 * 6.0 + s.unwrap_or(0) as f32 * 0.1;
    hand(c, hd, r * 0.50, (r * 0.075).max(2.6), ink);
    hand(c, md, r * 0.80, (r * 0.075).max(2.6), ink);
    c.fill_circle(cx, cy, (r * 0.06).max(2.6), ink);
    if let Some(sv) = s {
        let a = (sv as f32 * 6.0 - 90.0).to_radians();
        let (sn, cs) = a.sin_cos();
        c.line(cx - cs * r * 0.18, cy - sn * r * 0.18, cx + cs * r * 0.88, cy + sn * r * 0.88, (r * 0.018).max(1.0), orange);
        c.fill_circle(cx, cy, (r * 0.045).max(2.2), orange);
        c.fill_circle(cx, cy, (r * 0.018).max(0.9), fill);
    } else {
        c.fill_circle(cx, cy, (r * 0.032).max(1.4), orange);
    }
}

fn clock_analog(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let sec = if x.cfg.seconds { Some(d.now.second) } else { None };
    match x.size {
        Size::Small => ios_face(c, th, w / 2.0, 85.0, 75.0, d.now.hour, d.now.minute, sec, None, None),
        Size::Medium => {
            ios_face(c, th, PAD + 69.0, 85.0, 69.0, d.now.hour, d.now.minute, sec, None, None);
            let rx = 178.0;
            let rw = w - rx - PAD;
            c.text(wd_name(d.now.weekday), R::new(rx, 22.0, rw, 22.0), &t(17.0, 600, th.sys(Sys::Red)));
            c.text(&format!("{} {}", d.now.day, month_name(d.now.month)), R::new(rx, 44.0, rw, 30.0), &t(24.0, 600, th.fg));
            let (s, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
            let tm = if ampm.is_empty() { s } else { format!("{s} {ampm}") };
            c.text(&tm, R::new(rx, 82.0, rw, 22.0), &t(17.0, 500, th.fg2));
            c.text(greeting(d.now.hour), R::new(rx, 128.0, rw, 18.0), &t(13.0, 500, th.fg3));
        }
        Size::Large => {
            ios_face(c, th, w / 2.0, 168.0, 148.0, d.now.hour, d.now.minute, sec, None, None);
            c.text(&date_long(d), R::new(PAD, 336.0, w - 2.0 * PAD, 24.0), &t(17.0, 600, th.fg2).center());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Minimal
// ---------------------------------------------------------------------------------------------

fn clock_minimal(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let (s, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    match x.size {
        Size::Small => {
            c.text(&wd_name(d.now.weekday).to_uppercase(), R::new(PAD, 16.0, w - 2.0 * PAD, 16.0), &t(11.0, 600, th.fg3));
            let z = fit_size(c, &s, 50.0, 30.0, 300, w - 2.0 * PAD);
            c.text(&s, R::new(PAD - 2.0, 128.0 - z * 1.2, w - 2.0 * PAD, z * 1.2), &t(z, 300, th.fg));
            let sub = if ampm.is_empty() { format!("{} {}", d.now.day, month_name(d.now.month)) } else { format!("{} · {} {}", ampm, d.now.day, &month_name(d.now.month)[..3]) };
            c.text(&sub, R::new(PAD, h - 34.0, w - 2.0 * PAD, 18.0), &t(13.0, 500, th.fg2));
        }
        Size::Medium => {
            let z = fit_size(c, &s, 92.0, 40.0, 300, 250.0);
            c.text(&s, R::new(PAD - 3.0, h - PAD - z * 1.18, 260.0, z * 1.2), &t(z, 300, th.fg));
            c.text(&wd_name(d.now.weekday).to_uppercase(), R::new(w - PAD - 150.0, 18.0, 150.0, 16.0), &t(11.0, 600, th.fg3).end());
            c.text(&format!("{} {}", d.now.day, month_name(d.now.month)), R::new(w - PAD - 150.0, 36.0, 150.0, 20.0), &t(15.0, 500, th.fg2).end());
            if !ampm.is_empty() {
                c.text(ampm, R::new(w - PAD - 60.0, h - PAD - 22.0, 60.0, 20.0), &t(15.0, 500, th.fg2).end());
            }
        }
        Size::Large => {
            c.text(&wd_name(d.now.weekday).to_uppercase(), R::new(PAD + 4.0, 24.0, w, 16.0), &t(12.0, 600, th.fg3));
            c.text(&format!("{} {}", d.now.day, month_name(d.now.month)), R::new(PAD + 4.0, 42.0, w, 24.0), &t(19.0, 500, th.fg2));
            let z = fit_size(c, &s, 132.0, 60.0, 300, w - 2.0 * PAD);
            c.text(&s, R::new(PAD - 2.0, 128.0, w - 2.0 * PAD, z * 1.2), &t(z, 300, th.fg));
            c.line(PAD + 4.0, 300.0, w - PAD - 4.0, 300.0, 1.0, th.sep);
            let sub = if ampm.is_empty() { greeting(d.now.hour).to_string() } else { format!("{} · {}", ampm, greeting(d.now.hour)) };
            c.text(&sub, R::new(PAD + 4.0, 314.0, w - 2.0 * PAD, 20.0), &t(15.0, 500, th.fg2));
            let frac = (d.now.hour * 60 + d.now.minute) as f32 / 1440.0;
            bar(c, R::new(PAD + 4.0, 346.0, w - 2.0 * PAD - 8.0, 4.0), frac, th.fg2, th.track);
        }
    }
}


// ---------------------------------------------------------------------------------------------
// Clock: Kinetic (v0.7) — Big bold hours + thin minutes, animated breathing colon, no-bg ready
// ---------------------------------------------------------------------------------------------

fn shadow_text(c: &mut dyn Canvas, s: &str, r: R, style: &Text, frameless: bool) {
    if frameless {
        let mut sh = style.clone();
        sh.color = rgb(BLACK, 0.42);
        c.text(s, R::new(r.x, r.y + 3.0, r.w, r.h), &sh);
    }
    c.text(s, r, style);
}

fn clock_kinetic(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let fl = x.cfg.frameless;
    let fg = if fl { rgb(WHITE, 0.98) } else { th.fg };
    let fg2 = if fl { rgb(WHITE, 0.78) } else { th.fg2 };
    let (hm_str, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    let mut parts = hm_str.split(':');
    let hh = parts.next().unwrap_or("00");
    let mm = parts.next().unwrap_or("00");
    let phase = (d.now.second as f32 * std::f32::consts::PI).cos() * 0.5 + 0.5;
    let dot_a = 0.45 + 0.55 * phase;
    let accent = with_alpha(th.accent, dot_a);

    match x.size {
        Size::Small => {
            let z = 54.0;
            let mid = w * 0.5;
            shadow_text(c, hh, R::new(4.0, 34.0, mid - 12.0, z * 1.15), &t(z, 700, fg).end(), fl);
            c.fill_circle(mid, 56.0, 3.2 + phase * 0.7, accent);
            c.fill_circle(mid, 76.0, 3.2 + (1.0 - phase) * 0.7, accent);
            shadow_text(c, mm, R::new(mid + 8.0, 34.0, mid - 12.0, z * 1.15), &t(z, 300, fg2), fl);
            let sub = format!("{} · {} {}", short_wd(d.now.weekday).to_uppercase(), d.now.day, &month_name(d.now.month)[..3].to_uppercase());
            shadow_text(c, &sub, R::new(8.0, h - 38.0, w - 16.0, 18.0), &t(11.5, 600, fg2).center(), fl);
        }
        Size::Medium => {
            let z = 96.0;
            let mid = w * 0.5;
            shadow_text(c, hh, R::new(10.0, 16.0, mid - 22.0, z * 1.15), &t(z, 700, fg).end(), fl);
            c.fill_rrect(R::new(mid - 3.5, 48.0, 7.0, 11.0 + phase * 4.0), 3.5, accent);
            c.fill_rrect(R::new(mid - 3.5, 82.0 - phase * 2.0, 7.0, 11.0 + (1.0 - phase) * 4.0), 3.5, accent);
            shadow_text(c, mm, R::new(mid + 12.0, 16.0, mid - 22.0, z * 1.15), &t(z, 300, fg2), fl);
            let mut sub = format!("{}  ·  {} {}", wd_name(d.now.weekday).to_uppercase(), d.now.day, month_name(d.now.month).to_uppercase());
            if !ampm.is_empty() {
                sub = format!("{ampm}  ·  {sub}");
            }
            shadow_text(c, &sub, R::new(14.0, h - 36.0, w - 28.0, 20.0), &t(12.5, 600, fg2).center(), fl);
        }
        Size::Large => {
            let z = 136.0;
            let mid = w * 0.5;
            let day_top = format!("{}  ·  {} {}", wd_name(d.now.weekday).to_uppercase(), d.now.day, month_name(d.now.month).to_uppercase());
            shadow_text(c, &day_top, R::new(16.0, 38.0, w - 32.0, 22.0), &t(14.0, 600, fg2).center(), fl);
            shadow_text(c, hh, R::new(10.0, 96.0, mid - 24.0, z * 1.15), &t(z, 700, fg).end(), fl);
            c.fill_rrect(R::new(mid - 4.5, 142.0, 9.0, 15.0 + phase * 5.0), 4.5, accent);
            c.fill_rrect(R::new(mid - 4.5, 190.0 - phase * 2.0, 9.0, 15.0 + (1.0 - phase) * 5.0), 4.5, accent);
            shadow_text(c, mm, R::new(mid + 14.0, 96.0, mid - 24.0, z * 1.15), &t(z, 300, fg2), fl);
            let frac = (d.now.second as f32) / 59.0;
            let bw = w * 0.56;
            let bx = (w - bw) * 0.5;
            bar(c, R::new(bx, h - 78.0, bw, 3.0), frac, th.accent, if fl { rgb(WHITE, 0.22) } else { th.track });
            let sub = format!("{:02}s  ·  {}", d.now.second, greeting(d.now.hour));
            shadow_text(c, &sub, R::new(16.0, h - 56.0, w - 32.0, 20.0), &t(13.5, 500, fg2).center(), fl);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Stacked (v0.7) — Editorial giant HH over MM poster typography, animated pulse divider
// ---------------------------------------------------------------------------------------------

fn clock_stacked(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let fl = x.cfg.frameless;
    let fg = if fl { rgb(WHITE, 0.98) } else { th.fg };
    let fg2 = if fl { rgb(WHITE, 0.72) } else { th.fg2 };
    let (hm_str, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    let mut parts = hm_str.split(':');
    let hh = parts.next().unwrap_or("00");
    let mm = parts.next().unwrap_or("00");
    let sec_frac = (d.now.second as f32) / 59.0;
    let pulse = (d.now.second % 2 == 0) as u8 as f32;

    match x.size {
        Size::Small => {
            shadow_text(c, hh, R::new(0.0, 10.0, w, 74.0), &t(66.0, 700, fg).center(), fl);
            let bw = 28.0 + pulse * 14.0;
            c.fill_rrect(R::new((w - bw) * 0.5, 81.0, bw, 3.0), 1.5, with_alpha(th.accent, 0.92));
            shadow_text(c, mm, R::new(0.0, 82.0, w, 74.0), &t(66.0, 300, fg2).center(), fl);
        }
        Size::Medium => {
            shadow_text(c, hh, R::new(14.0, 6.0, 150.0, 82.0), &t(74.0, 700, fg).center(), fl);
            shadow_text(c, mm, R::new(14.0, 76.0, 150.0, 82.0), &t(74.0, 300, fg2).center(), fl);
            let vh = h - 44.0;
            c.fill_rrect(R::new(172.0, 22.0, 3.0, vh), 1.5, if fl { rgb(WHITE, 0.18) } else { th.track });
            c.fill_rrect(R::new(172.0, 22.0 + vh * (1.0 - sec_frac), 3.0, (vh * sec_frac).max(10.0)), 1.5, th.accent);
            let rx = 192.0;
            let rw = w - rx - 14.0;
            shadow_text(c, &wd_name(d.now.weekday).to_uppercase(), R::new(rx, 28.0, rw, 20.0), &t(13.0, 700, th.accent), fl);
            shadow_text(c, &format!("{} {}", d.now.day, month_name(d.now.month)), R::new(rx, 52.0, rw, 28.0), &t(22.0, 600, fg), fl);
            let extra = if ampm.is_empty() { format!(":{:02}  ·  {}", d.now.second, greeting(d.now.hour)) } else { format!("{ampm}  ·  :{:02}", d.now.second) };
            shadow_text(c, &extra, R::new(rx, h - 42.0, rw, 20.0), &t(13.0, 500, fg2), fl);
        }
        Size::Large => {
            shadow_text(c, hh, R::new(0.0, 18.0, w, 152.0), &t(142.0, 700, fg).center(), fl);
            let bw = 64.0 + pulse * 36.0;
            c.fill_rrect(R::new((w - bw) * 0.5, 174.0, bw, 4.0), 2.0, th.accent);
            shadow_text(c, mm, R::new(0.0, 180.0, w, 152.0), &t(142.0, 300, fg2).center(), fl);
            let sub = format!("{} · {} {}", wd_name(d.now.weekday).to_uppercase(), d.now.day, month_name(d.now.month).to_uppercase());
            shadow_text(c, &sub, R::new(16.0, h - 38.0, w - 32.0, 20.0), &t(13.0, 600, fg2).center(), fl);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clock: Horizon (v0.7) — Giant ultra-clean display text + animated razor-thin second sweep
// ---------------------------------------------------------------------------------------------

fn clock_horizon(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let fl = x.cfg.frameless;
    let fg = if fl { rgb(WHITE, 0.98) } else { th.fg };
    let fg2 = if fl { rgb(WHITE, 0.74) } else { th.fg2 };
    let (s, ampm) = hm(x.cfg, d.now.hour, d.now.minute);
    let frac = (d.now.second as f32) / 59.0;

    match x.size {
        Size::Small => {
            let z = fit_size(c, &s, 54.0, 32.0, 300, w - 20.0);
            shadow_text(c, &s, R::new(10.0, 40.0, w - 20.0, z * 1.15), &t(z, 300, fg).center(), fl);
            let ly = 112.0;
            let lw = w - 36.0;
            c.fill_rrect(R::new(18.0, ly, lw, 2.0), 1.0, if fl { rgb(WHITE, 0.22) } else { th.track });
            c.fill_rrect(R::new(18.0, ly, (lw * frac).max(4.0), 2.0), 1.0, th.accent);
            c.fill_circle(18.0 + lw * frac, ly + 1.0, 3.2, fg);
            shadow_text(c, &date_short(d).to_uppercase(), R::new(10.0, h - 34.0, w - 20.0, 18.0), &t(11.0, 600, fg2).center(), fl);
        }
        Size::Medium => {
            let z = fit_size(c, &s, 102.0, 52.0, 300, w - 28.0);
            shadow_text(c, &s, R::new(14.0, 14.0, w - 28.0, z * 1.12), &t(z, 300, fg).center(), fl);
            let ly = h - 42.0;
            let lw = w - 48.0;
            c.fill_rrect(R::new(24.0, ly, lw, 2.5), 1.25, if fl { rgb(WHITE, 0.22) } else { th.track });
            c.fill_rrect(R::new(24.0, ly, (lw * frac).max(6.0), 2.5), 1.25, th.accent);
            c.fill_circle(24.0 + lw * frac, ly + 1.25, 4.0, fg);
            let left = format!("{}  ·  {} {}", wd_name(d.now.weekday).to_uppercase(), d.now.day, month_name(d.now.month).to_uppercase());
            let right = if ampm.is_empty() { format!(":{:02}", d.now.second) } else { format!("{ampm}  :{:02}", d.now.second) };
            shadow_text(c, &left, R::new(24.0, h - 28.0, w - 110.0, 18.0), &t(11.5, 600, fg2), fl);
            shadow_text(c, &right, R::new(w - 104.0, h - 28.0, 80.0, 18.0), &t(11.5, 600, fg2).end(), fl);
        }
        Size::Large => {
            let z = fit_size(c, &s, 138.0, 68.0, 300, w - 32.0);
            shadow_text(c, &wd_name(d.now.weekday).to_uppercase(), R::new(24.0, 44.0, w - 48.0, 20.0), &t(14.0, 600, th.accent).center(), fl);
            shadow_text(c, &s, R::new(16.0, 96.0, w - 32.0, z * 1.12), &t(z, 300, fg).center(), fl);
            let ly = 266.0;
            let lw = w - 64.0;
            c.fill_rrect(R::new(32.0, ly, lw, 3.0), 1.5, if fl { rgb(WHITE, 0.22) } else { th.track });
            c.fill_rrect(R::new(32.0, ly, (lw * frac).max(8.0), 3.0), 1.5, th.accent);
            c.fill_circle(32.0 + lw * frac, ly + 1.5, 4.8, fg);
            let sub = format!("{} {}  ·  :{:02}  ·  {}", d.now.day, month_name(d.now.month), d.now.second, greeting(d.now.hour));
            shadow_text(c, &sub, R::new(24.0, 294.0, w - 48.0, 22.0), &t(15.0, 500, fg2).center(), fl);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------------------------

/// An "Up Next" entry: minutes from now (all-day = start of day), label, title.
pub(crate) struct Upcoming {
    pub day_delta: i64,
    pub time: Option<(u32, u32)>,
    pub title: String,
}

fn parse_when(s: &str) -> Option<(i32, u32, u32, Option<(u32, u32)>)> {
    let s = s.trim();
    let (date, time) = match s.split_once(|c| c == ' ' || c == 'T') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let mut it = date.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || d == 0 || d > 31 {
        return None;
    }
    let tm = time.and_then(|t| {
        let (h, mi) = t.split_once(':')?;
        Some((h.trim().parse().ok()?, mi.trim().get(..2).unwrap_or(mi.trim()).parse().ok()?))
    });
    Some((y, m, d, tm))
}

/// Events from now on (timed events that already ended are dropped), soonest first.
pub(crate) fn upcoming(events: &[Event], d: &Data, max: usize) -> Vec<Upcoming> {
    let today = d.now.abs_minutes().div_euclid(1440);
    let now_min = (d.now.hour * 60 + d.now.minute) as i64;
    let mut v: Vec<(i64, Upcoming)> = events
        .iter()
        .filter_map(|e| {
            let (y, m, dd, tm) = parse_when(&e.when)?;
            let day = cal::days_from_civil(y, m, dd);
            let delta = day - today;
            let at = delta * 1440 + tm.map(|(h, mi)| (h * 60 + mi) as i64).unwrap_or(0);
            if delta < 0 || (delta == 0 && tm.is_some() && at < now_min - 30) {
                return None;
            }
            Some((at, Upcoming { day_delta: delta, time: tm, title: if e.title.trim().is_empty() { "Event".into() } else { e.title.clone() } }))
        })
        .collect();
    v.sort_by_key(|(at, _)| *at);
    v.into_iter().take(max).map(|(_, u)| u).collect()
}

fn when_label(u: &Upcoming, d: &Data, cfg: &WidgetCfg) -> String {
    let day = match u.day_delta {
        0 => String::new(),
        1 => "Tomorrow".into(),
        n => {
            let (_, m, dd) = cal::civil_from_days(d.now.abs_minutes().div_euclid(1440) + n);
            let wd = ((d.now.weekday as i64 + n).rem_euclid(7)) as u32;
            format!("{} {} {}", short_wd(wd), dd, &month_name(m)[..3])
        }
    };
    let tm = match u.time {
        Some((h, m)) => {
            let (s, ap) = hm(cfg, h, m);
            if ap.is_empty() {
                s
            } else {
                format!("{s} {ap}")
            }
        }
        None => "All day".into(),
    };
    if day.is_empty() {
        tm
    } else {
        format!("{day}, {tm}")
    }
}

/// Event rows: a coloured bar, the title and the time underneath.
fn event_rows(c: &mut dyn Canvas, th: &Theme, x: &X, evs: &[Upcoming], a: R, row_h: f32) {
    let cols = [Sys::Red, Sys::Blue, Sys::Orange, Sys::Green, Sys::Purple];
    for (i, e) in evs.iter().enumerate() {
        let y = a.y + i as f32 * row_h;
        if y + row_h > a.bottom() + 1.0 {
            break;
        }
        let col = th.sys(cols[i % cols.len()]);
        c.fill_rrect(R::new(a.x, y + 3.0, 3.5, row_h - 9.0), 1.75, col);
        c.text(&e.title, R::new(a.x + 10.0, y, a.w - 10.0, 18.0), &t(13.5, 600, th.fg));
        c.text(&when_label(e, x.d, x.cfg), R::new(a.x + 10.0, y + 17.0, a.w - 10.0, 16.0), &t(12.0, 500, th.fg2));
    }
}

fn calendar(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let monday = !x.cfg.week_start.eq_ignore_ascii_case("sunday");
    let (y, m) = (d.now.year, d.now.month.clamp(1, 12));
    let red = th.sys(Sys::Red);
    let mut th_red = *th;
    th_red.accent = red;
    let evs = upcoming(&x.cfg.events, d, 4);
    let none = "No more events today";
    match x.size {
        Size::Small => {
            c.text(&wd_name(d.now.weekday).to_uppercase(), R::new(PAD, 14.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, red));
            c.text(&d.now.day.to_string(), R::new(PAD - 2.0, 30.0, w - 2.0 * PAD, 54.0), &t(46.0, 400, th.fg));
            if evs.is_empty() {
                c.text(none, R::new(PAD, 96.0, w - 2.0 * PAD, 44.0), &t(13.0, 500, th.fg2).wrap());
            } else {
                event_rows(c, th, x, &evs[..evs.len().min(2)], R::new(PAD, 86.0, w - 2.0 * PAD, 74.0), 37.0);
            }
        }
        Size::Medium => {
            c.text(&wd_name(d.now.weekday).to_uppercase(), R::new(PAD, 14.0, 130.0, 18.0), &t(13.0, 600, red));
            c.text(&d.now.day.to_string(), R::new(PAD - 2.0, 30.0, 130.0, 54.0), &t(46.0, 400, th.fg));
            if evs.is_empty() {
                c.text(none, R::new(PAD, 96.0, 120.0, 44.0), &t(13.0, 500, th.fg2).wrap());
                month_grid(c, &th_red, R::new(156.0, 12.0, w - 156.0 - 12.0, 146.0), y, m, d.now.day, monday, 11.5, false);
            } else {
                c.text(&month_name(m), R::new(PAD, 96.0, 120.0, 20.0), &t(15.0, 600, th.fg2));
                c.line(150.0, 18.0, 150.0, x.h - 18.0, 1.0, th.sep);
                event_rows(c, th, x, &evs[..evs.len().min(3)], R::new(166.0, 16.0, w - 166.0 - PAD, 140.0), 46.0);
            }
        }
        Size::Large => {
            c.text(month_name(m), R::new(PAD + 2.0, 16.0, 220.0, 26.0), &t(19.0, 600, red));
            c.text(&y.to_string(), R::new(w - PAD - 100.0, 16.0, 98.0, 26.0), &t(17.0, 500, th.fg2).end());
            month_grid(c, &th_red, R::new(10.0, 48.0, w - 20.0, 218.0), y, m, d.now.day, monday, 14.0, true);
            c.line(PAD, 276.0, w - PAD, 276.0, 1.0, th.sep);
            if evs.is_empty() {
                c.text("Up Next", R::new(PAD + 2.0, 288.0, 200.0, 18.0), &t(13.0, 600, th.fg2));
                c.text(none, R::new(PAD + 2.0, 310.0, w - 2.0 * PAD, 20.0), &t(14.0, 500, th.fg3));
            } else {
                event_rows(c, th, x, &evs[..evs.len().min(2)], R::new(PAD + 2.0, 288.0, w - 2.0 * PAD, 84.0), 42.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Weather (Apple Weather layout over a sky gradient)
// ---------------------------------------------------------------------------------------------

fn city(c: &mut dyn Canvas, x: &X, r: R, size: f32) {
    let wi = &x.d.weather;
    let name = if wi.city.is_empty() { "Weather".to_string() } else { wi.city.clone() };
    let tw = c.measure(&name, size, 600).min(r.w - 18.0);
    c.text(&name, R::new(r.x, r.y, r.w - 16.0, r.h), &t(size, 600, x.th.fg));
    if wi.auto {
        g::location(c, r.x + tw + 10.0, r.cy(), size * 0.75, x.th.fg);
    }
}

/// Temperature range bar for the daily rows: track, coloured span from cool to warm, and
/// today's current-temperature dot.
fn temp_bar(c: &mut dyn Canvas, r: R, lo: f32, hi: f32, min: f32, max: f32, now: Option<f32>) {
    let span = (max - min).max(1.0);
    c.fill_rrect(r, r.h / 2.0, rgb(BLACK, 0.18));
    let a = ((lo - min) / span).clamp(0.0, 1.0);
    let b = ((hi - min) / span).clamp(0.0, 1.0);
    let col = |v: f32| -> Color {
        // Apple's ramp: blue (cold) -> teal -> green -> yellow -> orange (warm)
        let stops: [(f32, u32); 5] = [(-5.0, 0x5AC8FA), (5.0, 0x63E6E2), (12.0, 0xA6E35A), (20.0, 0xFFD60A), (28.0, 0xFF9F0A)];
        let mut cc = rgb(stops[0].1, 1.0);
        for i in 0..4 {
            let (t0, c0) = stops[i];
            let (t1, c1) = stops[i + 1];
            if v >= t0 {
                cc = mix(rgb(c0, 1.0), rgb(c1, 1.0), ((v - t0) / (t1 - t0)).clamp(0.0, 1.0));
            }
        }
        cc
    };
    let seg = R::new(r.x + r.w * a, r.y, (r.w * (b - a)).max(r.h), r.h);
    c.fill_rrect_grad(seg, r.h / 2.0, (seg.x, seg.y), (seg.right(), seg.y), col(lo), col(hi));
    if let Some(n) = now {
        let p = ((n - min) / span).clamp(0.0, 1.0);
        let cx = r.x + r.w * p;
        c.fill_circle(cx, r.cy(), r.h * 0.95, rgb(BLACK, 0.25));
        c.fill_circle(cx, r.cy(), r.h * 0.72, rgb(WHITE, 1.0));
    }
}

fn weather(c: &mut dyn Canvas, x: &X) {
    let (wi, th, w) = (&x.d.weather, &x.th, x.w);
    if !wi.ok {
        city(c, x, R::new(PAD, 14.0, w - 2.0 * PAD, 20.0), 15.0);
        let msg = if wi.error.is_empty() { "Loading…" } else { "Weather unavailable" };
        c.text(msg, R::new(PAD, 40.0, w - 2.0 * PAD, 24.0), &t(17.0, 500, th.fg2));
        if !wi.error.is_empty() {
            c.text("Retrying in a few minutes.", R::new(PAD, 66.0, w - 2.0 * PAD, 40.0), &t(12.5, 400, th.fg3).wrap());
        }
        return;
    }
    let sky = crate::weather::sky(wi.code);
    let cond = crate::weather::describe(wi.code);
    let hl = format!("H:{}  L:{}", fmt_temp(wi.high), fmt_temp(wi.low));
    let fg2 = rgb(WHITE, 0.82);
    match x.size {
        Size::Small => {
            city(c, x, R::new(PAD, 14.0, w - 2.0 * PAD, 20.0), 15.0);
            c.text(&fmt_temp(wi.temp), R::new(PAD - 2.0, 32.0, w - 2.0 * PAD, 52.0), &t(44.0, 300, th.fg));
            weather_icon(c, sky, wi.is_day, PAD - 3.0, 96.0, 28.0, th);
            c.text(cond, R::new(PAD, 124.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, th.fg));
            c.text(&hl, R::new(PAD, 141.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, th.fg));
        }
        Size::Medium | Size::Large => {
            city(c, x, R::new(PAD, 14.0, 200.0, 20.0), 15.0);
            c.text(&fmt_temp(wi.temp), R::new(PAD - 2.0, 32.0, 200.0, 52.0), &t(44.0, 300, th.fg));
            weather_icon(c, sky, wi.is_day, w - PAD - 30.0, 12.0, 30.0, th);
            c.text(cond, R::new(w - PAD - 170.0, 44.0, 170.0, 18.0), &t(13.0, 600, th.fg).end());
            c.text(&hl, R::new(w - PAD - 170.0, 61.0, 170.0, 18.0), &t(13.0, 600, th.fg).end());
            // hourly
            let n = wi.hourly.len().min(6);
            let cw = (w - 2.0 * PAD) / 6.0;
            for (i, hr) in wi.hourly.iter().take(n).enumerate() {
                let cx = PAD + cw * (i as f32 + 0.5);
                let lbl = if i == 0 { "Now".to_string() } else { format!("{:02}", hr.hour) };
                c.text(&lbl, R::new(cx - cw / 2.0, 92.0, cw, 16.0), &t(12.0, 600, fg2).center());
                weather_icon(c, crate::weather::sky(hr.code), hr.is_day, cx - 12.0, 110.0, 24.0, th);
                c.text(&fmt_temp(hr.temp), R::new(cx - cw / 2.0, 136.0, cw, 18.0), &t(15.0, 600, th.fg).center());
            }
            if x.size == Size::Large {
                c.line(PAD, 172.0, w - PAD, 172.0, 1.0, rgb(WHITE, 0.25));
                let days: Vec<_> = wi.daily.iter().take(5).collect();
                let min = days.iter().map(|d| d.lo).fold(f32::INFINITY, f32::min);
                let max = days.iter().map(|d| d.hi).fold(f32::NEG_INFINITY, f32::max);
                for (i, dy) in days.iter().enumerate() {
                    let y = 182.0 + i as f32 * 38.0;
                    let name = if i == 0 { "Today".to_string() } else { short_wd(dy.weekday).to_string() };
                    c.text(&name, R::new(PAD, y, 70.0, 34.0), &t(15.0, 600, th.fg));
                    weather_icon(c, crate::weather::sky(dy.code), true, 92.0, y + 4.0, 26.0, th);
                    c.text(&fmt_temp(dy.lo), R::new(126.0, y, 46.0, 34.0), &t(15.0, 600, fg2).end());
                    temp_bar(c, R::new(184.0, y + 15.0, 112.0, 4.5), dy.lo, dy.hi, min, max, if i == 0 { Some(wi.temp) } else { None });
                    c.text(&fmt_temp(dy.hi), R::new(w - PAD - 46.0, y, 46.0, 34.0), &t(15.0, 600, th.fg).end());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Batteries
// ---------------------------------------------------------------------------------------------

fn batt_col(th: &Theme, b: &crate::model::Battery) -> Color {
    if !b.present || b.charging || b.plugged {
        th.sys(Sys::Green)
    } else if b.saver {
        th.sys(Sys::Yellow)
    } else if b.pct <= 0.2 {
        th.sys(Sys::Red)
    } else {
        th.sys(Sys::Green)
    }
}

fn batt_ring(c: &mut dyn Canvas, th: &Theme, b: &crate::model::Battery, cx: f32, cy: f32, r: f32, wdt: f32) {
    let col = batt_col(th, b);
    let v = if b.present { b.pct } else { 1.0 };
    ring(c, cx, cy, r, wdt, v, col, with_alpha(col, 0.22));
    laptop(c, cx, cy, r * 0.95, th.fg);
    if b.charging {
        // bolt badge on the ring, like iOS
        let (bx, by) = (cx, cy - r);
        c.fill_circle(bx, by, wdt * 1.05, with_alpha(th.fill, 1.0));
        g::bolt(c, bx, by, wdt * 2.0, th.fg);
    }
}

fn batteries(c: &mut dyn Canvas, x: &X) {
    let (b, th, w) = (&x.d.battery, &x.th, x.w);
    let pct = if b.present { format!("{}%", (b.pct * 100.0).round() as i32) } else { "AC".to_string() };
    match x.size {
        Size::Small => {
            batt_ring(c, th, b, w / 2.0, 70.0, 46.0, 8.5);
            c.text(&pct, R::new(PAD, 124.0, w - 2.0 * PAD, 32.0), &t(26.0, 600, th.fg).center());
        }
        Size::Medium => {
            let cw = (w - 2.0 * PAD) / 4.0;
            for i in 0..4 {
                let cx = PAD + cw * (i as f32 + 0.5);
                if i == 0 {
                    batt_ring(c, th, b, cx, 70.0, 32.0, 6.5);
                    c.text(&pct, R::new(cx - cw / 2.0, 114.0, cw, 26.0), &t(19.0, 600, th.fg).center());
                } else {
                    // empty slots, as iOS shows them when no other device is connected
                    c.stroke_arc(cx, 70.0, 32.0, 0.0, 360.0, 6.5, th.track);
                }
            }
        }
        Size::Large => {
            let rows: [(String, String); 3] = [
                ("Time remaining".into(), if b.charging { "Charging".into() } else { b.mins_left.map(|m| format!("{} h {} min", m / 60, m % 60)).unwrap_or_else(|| if b.present { "Calculating…".into() } else { "—".into() }) }),
                ("Power source".into(), if b.plugged || !b.present { "Power adapter".into() } else { "Battery".into() }),
                ("Battery saver".into(), if b.saver { "On".into() } else { "Off".into() }),
            ];
            // device row
            batt_ring(c, th, b, PAD + 34.0, 52.0, 28.0, 6.0);
            c.text("This PC", R::new(PAD + 76.0, 30.0, 180.0, 22.0), &t(17.0, 600, th.fg));
            c.text(if b.present { if b.charging { "Charging" } else { "On battery" } } else { "No battery" }, R::new(PAD + 76.0, 52.0, 180.0, 18.0), &t(13.0, 500, th.fg2));
            c.text(&pct, R::new(w - PAD - 90.0, 34.0, 90.0, 34.0), &t(26.0, 600, th.fg).end());
            bar(c, R::new(PAD, 98.0, w - 2.0 * PAD, 8.0), if b.present { b.pct } else { 1.0 }, batt_col(th, b), th.track);
            for (i, (k, v)) in rows.iter().enumerate() {
                let y = 130.0 + i as f32 * 48.0;
                c.line(PAD, y, w - PAD, y, 1.0, th.sep);
                c.text(k, R::new(PAD, y + 12.0, 180.0, 22.0), &t(15.0, 500, th.fg));
                c.text(v, R::new(w - PAD - 160.0, y + 12.0, 160.0, 22.0), &t(15.0, 500, th.fg2).end());
            }
            c.line(PAD, 274.0, w - PAD, 274.0, 1.0, th.sep);
            // empty device slots
            let cw = (w - 2.0 * PAD) / 4.0;
            for i in 0..4 {
                let cx = PAD + cw * (i as f32 + 0.5);
                c.stroke_arc(cx, 320.0, 24.0, 0.0, 360.0, 5.0, th.track);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Music
// ---------------------------------------------------------------------------------------------

/// Where the album art sits for each size (the engine pre-rounds the image to this radius).
pub fn art_geom(size: Size) -> (R, f32) {
    match size {
        Size::Small => (R::new(PAD, PAD, 64.0, 64.0), 10.0),
        Size::Medium => (R::new(PAD, PAD, 138.0, 138.0), 12.0),
        Size::Large => (R::new(76.0, 18.0, 212.0, 212.0), 14.0),
    }
}

fn media_btns(size: Size, w: f32) -> Vec<(R, Action)> {
    match size {
        Size::Small => vec![(R::new(w - PAD - 34.0, PAD + 2.0, 34.0, 34.0), Action::MediaPlayPause)],
        Size::Medium => {
            let cy = 136.0;
            vec![
                (R::new(196.0 - 18.0, cy - 18.0, 36.0, 36.0), Action::MediaPrev),
                (R::new(260.0 - 22.0, cy - 22.0, 44.0, 44.0), Action::MediaPlayPause),
                (R::new(324.0 - 18.0, cy - 18.0, 36.0, 36.0), Action::MediaNext),
            ]
        }
        Size::Large => {
            let cx = w / 2.0;
            let cy = 344.0;
            vec![
                (R::new(cx - 88.0 - 22.0, cy - 22.0, 44.0, 44.0), Action::MediaPrev),
                (R::new(cx - 27.0, cy - 27.0, 54.0, 54.0), Action::MediaPlayPause),
                (R::new(cx + 88.0 - 22.0, cy - 22.0, 44.0, 44.0), Action::MediaNext),
            ]
        }
    }
}

fn art(c: &mut dyn Canvas, x: &X, r: R, radius: f32) {
    if !(x.d.media.has_art && c.image(IMG_ART, r, 1.0)) {
        let a = rgb(0xFA2D48, 1.0);
        c.fill_squircle_vgrad(r, radius, mix(a, rgb(0xFF9AA8, 1.0), 0.25), mix(a, rgb(0x8E1030, 1.0), 0.4));
        g::music(c, r.cx(), r.cy(), r.w * 0.40, rgb(WHITE, 0.95));
    }
}

fn fmt_secs(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn app_badge(c: &mut dyn Canvas, app: &str, cx: f32, cy: f32, r: f32) {
    let spotify = app.to_ascii_lowercase().contains("spotify");
    c.fill_circle(cx, cy, r, if spotify { rgb(0x1DB954, 1.0) } else { rgb(0xFA2D48, 1.0) });
    if spotify {
        for (i, k) in [0.52f32, 0.38, 0.24].iter().enumerate() {
            let rr = r * (0.95 - i as f32 * 0.02);
            let _ = rr;
            c.stroke_arc(cx, cy + r * 0.62, r * k * 1.6, -38.0, 76.0, r * 0.13, rgb(BLACK, 0.85));
        }
    } else {
        g::music(c, cx, cy, r * 1.15, rgb(WHITE, 1.0));
    }
}

fn media_btn(c: &mut dyn Canvas, x: &X, r: R, a: Action, hover: bool) {
    let th = &x.th;
    if hover {
        c.fill_circle(r.cx(), r.cy(), r.w / 2.0, press_tint(th));
    }
    let s = r.w * 0.62;
    match a {
        Action::MediaPrev => g::skip(c, r.cx(), r.cy(), s, th.fg, -1.0),
        Action::MediaNext => g::skip(c, r.cx(), r.cy(), s, th.fg, 1.0),
        _ => {
            if x.d.media.playing {
                g::pause(c, r.cx(), r.cy(), s, th.fg)
            } else {
                g::play(c, r.cx() + s * 0.04, r.cy(), s, th.fg)
            }
        }
    }
}

fn progress(c: &mut dyn Canvas, x: &X, r: R, times: bool) {
    let m = &x.d.media;
    let th = &x.th;
    let v = if m.dur_s > 0.0 { m.pos_s / m.dur_s } else { 0.0 };
    c.fill_rrect(r, r.h / 2.0, rgb(WHITE, 0.22));
    if v > 0.0 {
        c.fill_rrect(R::new(r.x, r.y, (r.w * v.clamp(0.0, 1.0)).max(r.h), r.h), r.h / 2.0, rgb(WHITE, 0.9));
    }
    if times && m.dur_s > 0.0 {
        c.text(&fmt_secs(m.pos_s), R::new(r.x, r.bottom() + 4.0, 80.0, 14.0), &t(11.0, 600, th.fg2));
        c.text(&format!("-{}", fmt_secs(m.dur_s - m.pos_s)), R::new(r.right() - 80.0, r.bottom() + 4.0, 80.0, 14.0), &t(11.0, 600, th.fg2).end());
    }
}

fn music(c: &mut dyn Canvas, x: &X) {
    let (m, th, w) = (&x.d.media, &x.th, x.w);
    let (ar, rad) = art_geom(x.size);
    let tg = if m.has_session { media_btns(x.size, w) } else { Vec::new() };
    let title = if m.has_session && !m.title.is_empty() { m.title.as_str() } else { "Not Playing" };
    let artist = if m.has_session { m.artist.as_str() } else if m.available { "Play something in any app" } else { "Media controls unavailable" };
    let app = if m.app.is_empty() { "Music".to_string() } else { m.app.clone() };
    art(c, x, ar, rad);
    match x.size {
        Size::Small => {
            if m.has_session {
                for (r, a) in &tg {
                    c.fill_circle(r.cx(), r.cy(), r.w / 2.0, if hovered(x.d, &tg, *a) { rgb(WHITE, 0.32) } else { rgb(WHITE, 0.2) });
                    media_btn(c, x, *r, *a, false);
                }
            } else {
                app_badge(c, &app, w - PAD - 12.0, PAD + 12.0, 12.0);
            }
            c.text(title, R::new(PAD, 96.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, th.fg));
            c.text(artist, R::new(PAD, 115.0, w - 2.0 * PAD, 18.0), &t(13.0, 500, th.fg2));
            if m.has_session {
                progress(c, x, R::new(PAD, 144.0, w - 2.0 * PAD, 4.0), false);
            }
        }
        Size::Medium => {
            let rx = 170.0;
            let rw = w - rx - PAD;
            c.text(&app.to_uppercase(), R::new(rx, 18.0, rw - 30.0, 14.0), &t(11.0, 600, th.fg2));
            app_badge(c, &app, w - PAD - 10.0, 25.0, 10.0);
            c.text(title, R::new(rx, 36.0, rw, 22.0), &t(17.0, 600, th.fg));
            c.text(artist, R::new(rx, 58.0, rw, 18.0), &t(14.0, 500, th.fg2));
            if m.has_session {
                progress(c, x, R::new(rx, 92.0, rw, 4.0), true);
                for (r, a) in &tg {
                    media_btn(c, x, *r, *a, hovered(x.d, &tg, *a));
                }
            }
        }
        Size::Large => {
            c.text(title, R::new(PAD, 242.0, w - 2.0 * PAD, 24.0), &t(19.0, 600, th.fg).center());
            c.text(artist, R::new(PAD, 266.0, w - 2.0 * PAD, 20.0), &t(15.0, 500, th.fg2).center());
            if m.has_session {
                progress(c, x, R::new(PAD + 18.0, 298.0, w - 2.0 * PAD - 36.0, 4.5), true);
                for (r, a) in &tg {
                    media_btn(c, x, *r, *a, hovered(x.d, &tg, *a));
                }
            } else {
                app_badge(c, &app, w / 2.0, 330.0, 16.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reminders (to-do)
// ---------------------------------------------------------------------------------------------

/// (first row y, row height, max rows, text x, row width) per size.
fn todo_layout(size: Size, w: f32) -> (f32, f32, usize, f32, f32) {
    match size {
        Size::Small => (78.0, 25.0, 3, PAD, w - 2.0 * PAD),
        Size::Medium => (14.0, 28.5, 5, 150.0, w - 150.0 - PAD + 4.0),
        Size::Large => (70.0, 30.0, 10, PAD, w - 2.0 * PAD + 4.0),
    }
}

fn todo_add_btn(size: Size, w: f32) -> R {
    match size {
        Size::Small => R::new(w - PAD - 28.0, 52.0, 28.0, 24.0),
        Size::Medium => R::new(100.0, 126.0, 28.0, 28.0),
        Size::Large => R::new(w - PAD - 30.0, 18.0, 30.0, 30.0),
    }
}

fn todo_targets(cfg: &WidgetCfg, w: f32) -> Vec<(R, Action)> {
    let (y0, rh, max, tx, tw) = todo_layout(cfg.size, w);
    let mut v = vec![(todo_add_btn(cfg.size, w), Action::TodoAdd)];
    for i in 0..cfg.todos.len().min(max) {
        let y = y0 + i as f32 * rh;
        v.push((R::new(tx - 4.0, y, tw - 22.0, rh), Action::TodoToggle(i)));
        v.push((R::new(tx + tw - 24.0, y, 24.0, rh), Action::TodoDelete(i)));
    }
    v
}

fn reminders(c: &mut dyn Canvas, x: &X) {
    let (cfg, d, th, w) = (x.cfg, x.d, &x.th, x.w);
    let blue = th.sys(Sys::Blue);
    let open = cfg.todos.iter().filter(|t| !t.done).count();
    let tg = todo_targets(cfg, w);
    let (y0, rh, max, tx, tw) = todo_layout(x.size, w);
    let icon = |c: &mut dyn Canvas, cx: f32, cy: f32, r: f32| {
        c.fill_circle(cx, cy, r, blue);
        g::list(c, cx, cy, r * 1.2, rgb(WHITE, 1.0));
    };
    let add = todo_add_btn(x.size, w);
    let add_hover = hovered(d, &tg, Action::TodoAdd);
    match x.size {
        Size::Small => {
            icon(c, PAD + 14.0, PAD + 14.0, 14.0);
            c.text(&open.to_string(), R::new(w - PAD - 70.0, 12.0, 70.0, 36.0), &t(28.0, 600, blue).end());
            c.text("Reminders", R::new(PAD, 50.0, 110.0, 22.0), &t(15.0, 600, blue));
        }
        Size::Medium => {
            icon(c, PAD + 14.0, PAD + 14.0, 14.0);
            c.text("Reminders", R::new(PAD, 52.0, 120.0, 22.0), &t(15.0, 600, blue));
            c.text(&open.to_string(), R::new(PAD - 1.0, 106.0, 80.0, 48.0), &t(40.0, 600, th.fg));
        }
        Size::Large => {
            icon(c, PAD + 16.0, 33.0, 16.0);
            c.text("Reminders", R::new(PAD + 42.0, 21.0, 200.0, 24.0), &t(19.0, 600, blue));
            c.text(&open.to_string(), R::new(w - PAD - 120.0, 18.0, 80.0, 30.0), &t(24.0, 600, th.fg).end());
        }
    }
    if add_hover {
        c.fill_circle(add.cx(), add.cy(), add.h / 2.0, press_tint(th));
    }
    g::plus(c, add.cx(), add.cy(), 18.0, if x.size == Size::Small && !add_hover { with_alpha(blue, 0.7) } else { blue });
    if cfg.todos.is_empty() {
        let (yy, ww) = if x.size == Size::Medium { (60.0, tw - 8.0) } else { (y0 + 4.0, tw) };
        c.text("No reminders", R::new(tx, yy, ww, 20.0), &t(14.0, 600, th.fg2));
        c.text("Click + to add one.", R::new(tx, yy + 20.0, ww, 18.0), &t(12.5, 500, th.fg3));
        return;
    }
    for (i, it) in cfg.todos.iter().take(max).enumerate() {
        let y = y0 + i as f32 * rh;
        let cy = y + rh / 2.0;
        let hov_row = hovered(d, &tg, Action::TodoToggle(i));
        let hov_del = hovered(d, &tg, Action::TodoDelete(i));
        let rr = 8.5;
        if it.done {
            c.fill_circle(tx + rr, cy, rr, blue);
            g::check(c, tx + rr, cy, 11.0, rgb(WHITE, 1.0));
        } else {
            c.stroke_arc(tx + rr, cy, rr - 0.75, 0.0, 360.0, 1.5, if hov_row { blue } else { th.fg3 });
        }
        let tcol = if it.done { th.fg3 } else { th.fg };
        let room = if hov_row || hov_del { 34.0 } else { 12.0 };
        c.text(&it.text, R::new(tx + 2.0 * rr + 8.0, y, tw - 2.0 * rr - 8.0 - room, rh), &t(14.0, 500, tcol));
        if !(hov_row || hov_del) {
            if x.size != Size::Small && i + 1 < cfg.todos.len().min(max) {
                c.line(tx + 2.0 * rr + 8.0, y + rh, tx + tw - 8.0, y + rh, 0.8, th.sep);
            }
        } else {
            g::xmark(c, tx + tw - 13.0, cy, 14.0, if hov_del { th.sys(Sys::Red) } else { th.fg3 });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Photos (Memories)
// ---------------------------------------------------------------------------------------------

fn photos(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let full = R::new(0.0, 0.0, w, h);
    if !d.photo {
        let pts = squircle_pts(full, th.radius);
        c.fill_poly_grad(&pts, (0.0, 0.0), (w, h), rgb(0x5E5CE6, 0.85), rgb(0xFF375F, 0.85));
        g::photo(c, w / 2.0, h / 2.0 - 20.0, 40.0, rgb(WHITE, 0.95));
        let msg = if x.cfg.folder.trim().is_empty() { "Choose a photo folder" } else { "No photos in this folder" };
        c.text("Photos", R::new(PAD, h / 2.0 + 8.0, w - 2.0 * PAD, 22.0), &t(17.0, 600, rgb(WHITE, 1.0)).center());
        c.text(msg, R::new(PAD, h / 2.0 + 30.0, w - 2.0 * PAD, 18.0), &t(13.0, 500, rgb(WHITE, 0.85)).center());
        return;
    }
    // bottom scrim so the caption reads on any photo
    let pts = squircle_pts(full, th.radius);
    c.fill_poly_grad(&pts, (0.0, h * 0.5), (0.0, h), rgb(BLACK, 0.0), rgb(BLACK, 0.55));
    let cap = if d.photo_caption.is_empty() { "Featured Photo".to_string() } else { d.photo_caption.clone() };
    match x.size {
        Size::Small => {
            c.text(&cap, R::new(PAD, h - 40.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, rgb(WHITE, 1.0)));
            c.text("Photos", R::new(PAD, h - 22.0, w - 2.0 * PAD, 14.0), &t(11.0, 600, rgb(WHITE, 0.75)));
        }
        _ => {
            c.text("FEATURED PHOTO", R::new(PAD + 2.0, h - 58.0, w - 2.0 * PAD, 14.0), &t(11.0, 600, rgb(WHITE, 0.8)));
            c.text(&cap, R::new(PAD + 2.0, h - 42.0, w - 2.0 * PAD, 26.0), &t(20.0, 600, rgb(WHITE, 1.0)));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Activity rings (CPU / Memory / Disk as Move / Exercise / Stand)
// ---------------------------------------------------------------------------------------------

const MOVE: u32 = 0xFA114F;
const EXERCISE: u32 = 0x92E82A;
const STAND: u32 = 0x1EEAEF;

fn rings3(c: &mut dyn Canvas, cx: f32, cy: f32, r: f32, wdt: f32, vals: [f32; 3]) {
    let cols = [MOVE, EXERCISE, STAND];
    for i in 0..3 {
        let rr = r - i as f32 * (wdt + 2.0);
        let col = rgb(cols[i], 1.0);
        c.stroke_arc(cx, cy, rr, 0.0, 360.0, wdt, with_alpha(col, 0.24));
        let v = vals[i].clamp(0.0, 1.0);
        if v > 0.004 {
            c.stroke_arc(cx, cy, rr, 0.0, (v * 360.0).max(4.0), wdt, col);
        }
    }
}

fn uptime_str(h: f32) -> String {
    if h <= 0.0 {
        return String::new();
    }
    let m = (h * 60.0) as u32;
    if m >= 1440 {
        format!("{}d {}h", m / 1440, m / 60 % 24)
    } else {
        format!("{}h {}m", m / 60, m % 60)
    }
}

/// Fitness-style history bars: no tracks, scaled to the larger of the peak and 25 %, with a
/// faint baseline.
fn hist_bars(c: &mut dyn Canvas, a: R, vals: &[f32], col: Color, track: Color) {
    let n = vals.len().max(1);
    let bw = a.w / n as f32;
    let max = vals.iter().copied().fold(0.25f32, f32::max);
    c.line(a.x, a.bottom() + 1.5, a.right(), a.bottom() + 1.5, 1.0, track);
    for (i, v) in vals.iter().enumerate() {
        let hh = (a.h * (v / max).clamp(0.0, 1.0)).max(3.0);
        let r = R::new(a.x + i as f32 * bw + bw * 0.2, a.bottom() - hh, bw * 0.6, hh);
        c.fill_rrect(r, (r.w / 2.0).min(2.5), col);
    }
}

fn activity(c: &mut dyn Canvas, x: &X) {
    let (st, th, w) = (&x.d.stats, &x.th, x.w);
    let vals = [st.cpu, st.ram, st.disk];
    let pct = |v: f32| format!("{}%", (v * 100.0).round() as i32);
    let cols = [rgb(MOVE, 1.0), rgb(EXERCISE, 1.0), rgb(STAND, 1.0)];
    let ram = if st.ram_total_gb > 0.0 { format!("{:.1}/{:.0} GB", st.ram_used_gb, st.ram_total_gb) } else { String::new() };
    let disk = if st.disk_free_gb > 0.0 { format!("{:.0} GB free", st.disk_free_gb) } else { String::new() };
    let up = uptime_str(st.uptime_h);
    let rows = [("CPU", pct(vals[0]), if up.is_empty() { String::new() } else { format!("Up {up}") }), ("Memory", pct(vals[1]), ram), ("Disk", pct(vals[2]), disk)];
    match x.size {
        Size::Small => {
            rings3(c, w / 2.0, 68.0, 50.0, 11.0, vals);
            let cw = (w - 2.0 * PAD) / 3.0;
            for i in 0..3 {
                let cx = PAD + cw * (i as f32 + 0.5);
                c.text(&rows[i].1, R::new(cx - cw / 2.0, 128.0, cw, 18.0), &t(14.0, 600, cols[i]).center());
                c.text(["CPU", "MEM", "DISK"][i], R::new(cx - cw / 2.0, 146.0, cw, 14.0), &t(10.5, 600, th.fg2).center());
            }
        }
        Size::Medium | Size::Large => {
            let (cx, cy, r, wd) = if x.size == Size::Medium { (PAD + 66.0, 85.0, 66.0, 14.0) } else { (PAD + 70.0, 90.0, 70.0, 15.0) };
            rings3(c, cx, cy, r, wd, vals);
            let rx = cx + r + 26.0;
            let rw = w - rx - PAD;
            let y0 = if x.size == Size::Medium { 16.0 } else { 20.0 };
            for i in 0..3 {
                let y = y0 + i as f32 * 47.0;
                c.text(rows[i].0, R::new(rx, y, rw, 16.0), &t(13.0, 600, th.fg));
                let vw = c.measure(&rows[i].1, 21.0, 600);
                c.text(&rows[i].1, R::new(rx, y + 15.0, rw, 26.0), &t(21.0, 600, cols[i]));
                c.text(&rows[i].2, R::new(rx + vw + 8.0, y + 21.0, rw - vw - 8.0, 16.0), &t(12.0, 600, with_alpha(cols[i], 0.75)));
            }
            if x.size == Size::Large {
                c.line(PAD, 186.0, w - PAD, 186.0, 1.0, th.sep);
                let secs = st.cpu_hist.len().max(2) * 2;
                c.text("CPU", R::new(PAD, 198.0, 100.0, 18.0), &t(13.0, 600, th.fg));
                c.text(&format!("Last {} s", secs), R::new(w - PAD - 120.0, 198.0, 120.0, 18.0), &t(12.0, 500, th.fg3).end());
                let hc: Vec<f32> = st.cpu_hist.iter().rev().take(30).rev().copied().collect();
                hist_bars(c, R::new(PAD, 222.0, w - 2.0 * PAD, 48.0), &hc, cols[0], with_alpha(cols[0], 0.3));
                c.text("Memory", R::new(PAD, 284.0, 100.0, 18.0), &t(13.0, 600, th.fg));
                let hr: Vec<f32> = st.ram_hist.iter().rev().take(30).rev().copied().collect();
                hist_bars(c, R::new(PAD, 308.0, w - 2.0 * PAD, 48.0), &hr, cols[1], with_alpha(cols[1], 0.3));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// System Graph (Apple Stocks style)
// ---------------------------------------------------------------------------------------------

struct Series {
    name: &'static str,
    sub: String,
    value: String,
    hist: Vec<f32>,
    max: f32,
    /// change in display units (percentage points or the rate), and its label
    change: String,
    up: bool,
}

fn series(d: &Data) -> Vec<Series> {
    let st = &d.stats;
    let ch = |h: &[f32]| -> (f32, bool) {
        if h.len() < 2 {
            return (0.0, false);
        }
        let back = h[h.len().saturating_sub(11)];
        let now = *h.last().unwrap();
        (now - back, now >= back)
    };
    let (dc, uc) = ch(&st.cpu_hist);
    let (dr, ur) = ch(&st.ram_hist);
    let net = &d.net;
    let (dn, un) = ch(&net.down_hist);
    let rate = |b: f64| {
        let (v, u) = super::widgets::fmt_rate(b);
        format!("{v} {u}")
    };
    let net_max = net.down_hist.iter().copied().fold(1e5f32, f32::max);
    let pp = |v: f32| format!("{}{:.1}", if v >= 0.0 { "+" } else { "−" }, (v * 100.0).abs());
    vec![
        Series { name: "CPU", sub: "Processor".into(), value: format!("{}%", (st.cpu * 100.0).round() as i32), hist: st.cpu_hist.clone(), max: 1.0, change: pp(dc), up: uc },
        Series { name: "MEM", sub: if st.ram_total_gb > 0.0 { format!("{:.1} of {:.0} GB", st.ram_used_gb, st.ram_total_gb) } else { "Memory".into() }, value: format!("{}%", (st.ram * 100.0).round() as i32), hist: st.ram_hist.clone(), max: 1.0, change: pp(dr), up: ur },
        Series {
            name: "NET",
            sub: if net.name.is_empty() { "Download".into() } else { format!("{} ↓", net.name) },
            value: rate(net.down_bps),
            hist: net.down_hist.clone(),
            max: net_max,
            change: {
                let (v, u) = super::widgets::fmt_rate(dn.abs() as f64);
                format!("{}{v} {u}", if dn >= 0.0 { "+" } else { "−" })
            },
            up: un,
        },
        Series { name: "DISK", sub: if st.disk_free_gb > 0.0 { format!("{:.0} GB free", st.disk_free_gb) } else { "Drive C:".into() }, value: format!("{}%", (st.disk * 100.0).round() as i32), hist: vec![st.disk; 2], max: 1.0, change: "+0.0".into(), up: true },
    ]
}

/// Stocks-style sparkline with a dotted baseline at the series' starting value.
fn stock_line(c: &mut dyn Canvas, a: R, vals: &[f32], max: f32, col: Color, base_col: Color, fill: bool) {
    if vals.len() < 2 {
        c.line(a.x, a.cy(), a.right(), a.cy(), 1.5, col);
        return;
    }
    let lo = vals.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let (lo, hi) = if hi - lo < max * 0.04 { (lo - max * 0.02, hi + max * 0.02) } else { (lo, hi) };
    let n = vals.len();
    let y = |v: f32| a.bottom() - a.h * ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    let by = y(vals[0]);
    let mut xx = a.x;
    while xx < a.right() {
        c.line(xx, by, (xx + 2.0).min(a.right()), by, 1.0, base_col);
        xx += 5.0;
    }
    let pts: Vec<(f32, f32)> = vals.iter().enumerate().map(|(i, v)| (a.x + a.w * i as f32 / (n - 1) as f32, y(*v))).collect();
    if fill {
        let mut poly = pts.clone();
        poly.push((a.right(), a.bottom()));
        poly.push((a.x, a.bottom()));
        c.fill_poly_grad(&poly, (a.x, a.y), (a.x, a.bottom()), with_alpha(col, 0.32), with_alpha(col, 0.0));
    }
    c.stroke_poly(&pts, 1.8, col, false);
}

fn change_pill(c: &mut dyn Canvas, r: R, s: &str, up: bool, th: &Theme) {
    let col = if up { th.sys(Sys::Green) } else { th.sys(Sys::Red) };
    c.fill_rrect(r, 5.0, col);
    c.text(s, r, &t(12.5, 600, rgb(WHITE, 1.0)).center());
}

fn sysgraph(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let ss = series(d);
    let green = th.sys(Sys::Green);
    let red = th.sys(Sys::Red);
    match x.size {
        Size::Small => {
            let s = &ss[0];
            c.text(s.name, R::new(PAD, 14.0, 90.0, 22.0), &t(17.0, 600, th.fg));
            c.text(&s.sub, R::new(PAD, 35.0, w - 2.0 * PAD, 16.0), &t(12.0, 500, th.fg2));
            let col = if s.up { green } else { red };
            stock_line(c, R::new(PAD, 60.0, w - 2.0 * PAD, 50.0), &s.hist, s.max, col, th.fg3, true);
            c.text(&s.value, R::new(PAD, 118.0, 80.0, 26.0), &t(20.0, 600, th.fg));
            let pw = c.measure(&s.change, 12.5, 600) + 14.0;
            change_pill(c, R::new(w - PAD - pw, 122.0, pw, 22.0), &s.change, s.up, th);
        }
        Size::Medium | Size::Large => {
            let n = if x.size == Size::Medium { 3 } else { 4 };
            let (y0, rh) = if x.size == Size::Medium { (10.0, 50.0) } else { (54.0, 78.0) };
            if x.size == Size::Large {
                c.text("System", R::new(PAD, 16.0, 200.0, 24.0), &t(19.0, 600, th.fg));
                c.text("live", R::new(w - PAD - 60.0, 20.0, 60.0, 18.0), &t(12.0, 600, th.fg3).end());
            }
            for (i, s) in ss.iter().take(n).enumerate() {
                let y = y0 + i as f32 * rh;
                if i > 0 {
                    c.line(PAD, y, w - PAD, y, 0.8, th.sep);
                }
                let cy = y + rh / 2.0;
                c.text(s.name, R::new(PAD, cy - 18.0, 110.0, 20.0), &t(15.0, 600, th.fg));
                c.text(&s.sub, R::new(PAD, cy + 1.0, 112.0, 16.0), &t(12.0, 500, th.fg2));
                // rising CPU / memory use is "bad" (red); for the network it is just activity
                let col = if s.up { green } else { red };
                let gh = if x.size == Size::Medium { 30.0 } else { 46.0 };
                stock_line(c, R::new(134.0, cy - gh / 2.0, 108.0, gh), &s.hist, s.max, col, th.fg3, false);
                c.text(&s.value, R::new(w - PAD - 96.0, cy - 19.0, 96.0, 20.0), &t(15.0, 600, th.fg).end());
                let pw = (c.measure(&s.change, 12.5, 600) + 12.0).max(54.0);
                change_pill(c, R::new(w - PAD - pw, cy + 2.0, pw, 19.0), &s.change, s.up, th);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------------------------------

fn notes(c: &mut dyn Canvas, x: &X) {
    let (cfg, th, w, h) = (x.cfg, &x.th, x.w, x.h);
    let empty = cfg.text.trim().is_empty();
    let mut lines = cfg.text.trim().splitn(2, '\n');
    let title = lines.next().unwrap_or("").trim().to_string();
    let body = lines.next().unwrap_or("").trim().to_string();
    let (ts, bs) = match x.size {
        Size::Small => (15.0, 13.0),
        Size::Medium => (16.0, 13.5),
        Size::Large => (19.0, 15.0),
    };
    if cfg.color.is_empty() || sticky_color(&cfg.color).is_none() {
        // Apple Notes: yellow header band (part of the glass base), paper body
        let bh = notes_band(x.size);
        let ink = rgb(WHITE, 1.0);
        g::note(c, PAD + 8.0, bh / 2.0, 16.0, ink);
        c.text("Notes", R::new(PAD + 22.0, 0.0, w - 2.0 * PAD - 22.0, bh), &t(15.0, 600, ink));
        let top = bh + 10.0;
        if empty {
            c.text("Double-click to write a note.", R::new(PAD, top, w - 2.0 * PAD, 40.0), &t(bs, 500, th.fg3).wrap());
            return;
        }
        c.text(&title, R::new(PAD, top, w - 2.0 * PAD, ts * 1.35), &t(ts, 600, th.fg));
        let by = top + ts * 1.35 + 2.0;
        c.text(&body, R::new(PAD, by, w - 2.0 * PAD, h - by - PAD + 2.0), &t(bs, 400, th.fg2).wrap());
    } else {
        // sticky note: coloured paper, dark ink, a folded corner
        let ink = rgb(0x1C1C1E, 0.92);
        let ink2 = rgb(0x1C1C1E, 0.62);
        let (top, bot) = sticky_color(&cfg.color).unwrap();
        let fold = 22.0;
        c.fill_poly(&[(w - fold, h), (w, h - fold), (w - fold, h - fold)], mix(rgb(bot, 1.0), rgb(BLACK, 1.0), 0.12));
        let _ = top;
        if empty {
            c.text("Double-click to write a note.", R::new(PAD, PAD, w - 2.0 * PAD, 40.0), &t(bs, 500, ink2).wrap());
            return;
        }
        c.text(&title, R::new(PAD, PAD - 2.0, w - 2.0 * PAD, ts * 1.35), &t(ts, 600, ink));
        let by = PAD + ts * 1.35;
        c.text(&body, R::new(PAD, by, w - 2.0 * PAD - 6.0, h - by - PAD - 6.0), &t(bs, 500, ink2).wrap());
    }
}

// ---------------------------------------------------------------------------------------------
// Screen Time
// ---------------------------------------------------------------------------------------------

fn app_colors(th: &Theme) -> [Color; 4] {
    [th.sys(Sys::Blue), th.sys(Sys::Cyan), th.sys(Sys::Orange), th.sys(Sys::Gray)]
}

fn pretty_app(n: &str) -> String {
    let base = n.trim_end_matches(".exe").trim_end_matches(".EXE");
    let known = [("msedge", "Edge"), ("chrome", "Chrome"), ("firefox", "Firefox"), ("explorer", "File Explorer"), ("code", "VS Code"), ("winword", "Word"), ("excel", "Excel"), ("powerpnt", "PowerPoint"), ("outlook", "Outlook"), ("olk", "Outlook"), ("teams", "Teams"), ("ms-teams", "Teams"), ("spotify", "Spotify"), ("discord", "Discord"), ("slack", "Slack"), ("windowsterminal", "Terminal"), ("notepad", "Notepad"), ("steam", "Steam")];
    for (k, v) in known {
        if base.eq_ignore_ascii_case(k) {
            return v.into();
        }
    }
    let mut s: Vec<char> = base.chars().collect();
    if let Some(f) = s.first_mut() {
        *f = f.to_ascii_uppercase();
    }
    s.into_iter().collect()
}

fn usage_bar(c: &mut dyn Canvas, th: &Theme, r: R, st: &crate::model::ScreenTime) {
    c.fill_rrect(r, r.h / 2.0, th.track);
    if st.total_s == 0 {
        return;
    }
    let cols = app_colors(th);
    let mut x0 = r.x;
    let mut rest = st.total_s as f32;
    let mut segs: Vec<(f32, Color)> = Vec::new();
    for (i, a) in st.apps.iter().take(3).enumerate() {
        segs.push((a.secs as f32, cols[i]));
        rest -= a.secs as f32;
    }
    if rest > 0.0 {
        segs.push((rest, cols[3]));
    }
    for (i, (v, col)) in segs.iter().enumerate() {
        let ww = r.w * v / st.total_s as f32;
        if ww < 0.5 {
            continue;
        }
        // butt joints between segments: round only the outer ends
        let seg = R::new(x0, r.y, ww, r.h);
        if i == 0 || i == segs.len() - 1 {
            c.fill_rrect(seg, r.h / 2.0, *col);
            let inner = if i == 0 { R::new(x0 + ww / 2.0, r.y, ww / 2.0, r.h) } else { R::new(x0, r.y, ww / 2.0, r.h) };
            if segs.len() > 1 {
                c.fill_rrect(inner, 0.0, *col);
            }
        } else {
            c.fill_rrect(seg, 0.0, *col);
        }
        x0 += ww;
    }
}

fn app_legend(c: &mut dyn Canvas, th: &Theme, st: &crate::model::ScreenTime, a: R, rows: usize, row_h: f32) {
    let cols = app_colors(th);
    for (i, ap) in st.apps.iter().take(rows).enumerate() {
        let y = a.y + i as f32 * row_h;
        c.fill_circle(a.x + 4.0, y + row_h / 2.0, 4.0, cols[i.min(3)]);
        c.text(&pretty_app(&ap.name), R::new(a.x + 14.0, y, a.w - 70.0, row_h), &t(12.5, 500, th.fg2));
        c.text(&dur_hm(ap.secs / 60), R::new(a.right() - 60.0, y, 60.0, row_h), &t(12.5, 600, th.fg2).end());
    }
}

fn hour_chart(c: &mut dyn Canvas, th: &Theme, a: R, hours: &[u32], now_h: u32) {
    let max = hours.iter().copied().max().unwrap_or(0).max(1800) as f32;
    let n = 24;
    let bw = a.w / n as f32;
    let ch = a.h - 16.0;
    // grid lines
    for k in 0..3 {
        let y = a.y + ch * k as f32 / 2.0;
        c.line(a.x, y, a.right(), y, 0.6, th.sep);
    }
    for i in 0..n {
        let v = hours.get(i).copied().unwrap_or(0) as f32;
        let hh = ch * (v / max).clamp(0.0, 1.0);
        let col = if i as u32 == now_h { th.sys(Sys::Cyan) } else { th.sys(Sys::Blue) };
        if hh > 0.5 {
            c.fill_rrect(R::new(a.x + i as f32 * bw + bw * 0.18, a.y + ch - hh, bw * 0.64, hh), (bw * 0.32).min(2.0), col);
        }
    }
    for (i, l) in ["00", "06", "12", "18"].iter().enumerate() {
        c.text(l, R::new(a.x + i as f32 * 6.0 * bw, a.bottom() - 14.0, 30.0, 14.0), &t(10.5, 600, th.fg3));
    }
}

fn screentime(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let st = &d.screentime;
    let total = dur_hm(st.total_s / 60);
    let header = |c: &mut dyn Canvas, y: f32| {
        hourglass_glyph(c, PAD + 7.0, y + 9.0, 15.0, th.sys(Sys::Indigo));
        c.text("Screen Time", R::new(PAD + 20.0, y, 160.0, 18.0), &t(13.0, 600, th.fg2));
    };
    match x.size {
        Size::Small => {
            header(c, 14.0);
            c.text(&total, R::new(PAD, 34.0, w - 2.0 * PAD, 34.0), &t(28.0, 600, th.fg));
            usage_bar(c, th, R::new(PAD, 76.0, w - 2.0 * PAD, 8.0), st);
            if st.apps.is_empty() {
                c.text("Tracking starts now", R::new(PAD, 96.0, w - 2.0 * PAD, 18.0), &t(12.5, 500, th.fg3));
            }
            app_legend(c, th, st, R::new(PAD, 92.0, w - 2.0 * PAD, 60.0), 3, 20.0);
        }
        Size::Medium => {
            header(c, 14.0);
            c.text(&total, R::new(PAD, 34.0, 160.0, 34.0), &t(28.0, 600, th.fg));
            usage_bar(c, th, R::new(PAD, 76.0, 150.0, 8.0), st);
            app_legend(c, th, st, R::new(PAD, 92.0, 150.0, 60.0), 3, 20.0);
            hour_chart(c, th, R::new(188.0, 22.0, w - 188.0 - PAD, 130.0), &st.hours, d.now.hour);
        }
        Size::Large => {
            header(c, 16.0);
            c.text("Today", R::new(w - PAD - 80.0, 16.0, 80.0, 18.0), &t(13.0, 600, th.fg3).end());
            c.text(&total, R::new(PAD, 36.0, w - 2.0 * PAD, 40.0), &t(32.0, 600, th.fg));
            hour_chart(c, th, R::new(PAD, 86.0, w - 2.0 * PAD, 104.0), &st.hours, d.now.hour);
            c.line(PAD, 202.0, w - PAD, 202.0, 1.0, th.sep);
            if st.apps.is_empty() {
                c.text("Apps you use show up here.", R::new(PAD, 214.0, w - 2.0 * PAD, 20.0), &t(14.0, 500, th.fg3));
            }
            let max = st.apps.first().map(|a| a.secs).unwrap_or(1).max(1) as f32;
            let cols = app_colors(th);
            for (i, ap) in st.apps.iter().take(5).enumerate() {
                let y = 212.0 + i as f32 * 31.0;
                c.text(&pretty_app(&ap.name), R::new(PAD, y, 140.0, 20.0), &t(14.0, 600, th.fg));
                c.text(&dur_hm(ap.secs / 60), R::new(w - PAD - 70.0, y, 70.0, 20.0), &t(13.0, 600, th.fg2).end());
                bar(c, R::new(PAD, y + 21.0, w - 2.0 * PAD, 4.0), ap.secs as f32 / max, cols[i.min(3)], with_alpha(th.track, 0.0));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Countdown
// ---------------------------------------------------------------------------------------------

/// (days, hours, minutes) until the target, negative when past; and the target date.
pub(crate) fn countdown_left(cfg: &WidgetCfg, d: &Data) -> Option<(i64, (i32, u32, u32))> {
    let (y, m, dd, tm) = parse_when(&cfg.target)?;
    let target = cal::days_from_civil(y, m, dd) * 1440 + tm.map(|(h, mi)| (h * 60 + mi) as i64).unwrap_or(0);
    Some((target - d.now.abs_minutes(), (y, m, dd)))
}

fn countdown(c: &mut dyn Canvas, x: &X) {
    let (cfg, d, th, w) = (x.cfg, x.d, &x.th, x.w);
    let title = if cfg.text.trim().is_empty() { "Countdown" } else { cfg.text.as_str() };
    let accent = th.sys(Sys::Orange);
    let Some((mins, (ty, tmn, tdd))) = countdown_left(cfg, d) else {
        c.text(title, R::new(PAD, 14.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, accent));
        c.text("Set a date in the widget's settings.", R::new(PAD, 40.0, w - 2.0 * PAD, 40.0), &t(13.0, 500, th.fg2).wrap());
        return;
    };
    let wd = cal::weekday(ty, tmn, tdd);
    let date = format!("{} {} {}", short_wd(wd), tdd, &month_name(tmn)[..3]);
    // whole days left (matches the medium size's DAYS / HOURS / MIN boxes)
    let days = mins / 1440;
    let (num, unit) = if mins <= 0 {
        ("0".to_string(), if mins > -1440 { "today!" } else { "days ago" })
    } else if mins < 1440 {
        ((mins / 60).to_string(), if mins / 60 == 1 { "hour" } else { "hours" })
    } else {
        (days.to_string(), if days == 1 { "day" } else { "days" })
    };
    let num = if mins <= -1440 { (-mins / 1440).to_string() } else { num };
    match x.size {
        Size::Small => {
            c.text(title, R::new(PAD, 14.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, accent));
            let hgt = 50.0;
            pixel::draw_rounded(c, &num, PAD + 1.0, 50.0, hgt, th.fg, 1.0);
            let nw = pixel::rounded_width(&num, hgt);
            c.text(unit, R::new(PAD + nw + 8.0, 50.0 + hgt - 22.0, 90.0, 22.0), &t(15.0, 600, th.fg2));
            c.text(&date, R::new(PAD, 136.0, w - 2.0 * PAD, 18.0), &t(13.0, 500, th.fg2));
        }
        Size::Medium => {
            c.text(title, R::new(PAD, 16.0, 150.0, 22.0), &t(17.0, 600, accent));
            c.text(&format!("{}, {} {} {}", wd_name(wd), tdd, month_name(tmn), ty), R::new(PAD, 40.0, 150.0, 36.0), &t(13.0, 500, th.fg2).wrap());
            let left = mins.max(0);
            let parts = [(left / 1440, "DAYS"), (left / 60 % 24, "HOURS"), (left % 60, "MIN")];
            let tw = 60.0;
            let x0 = w - PAD - 3.0 * tw - 2.0 * 8.0;
            for (i, (v, l)) in parts.iter().enumerate() {
                let r = R::new(x0 + i as f32 * (tw + 8.0), 28.0, tw, 92.0);
                c.fill_rrect(r, 14.0, th.fill);
                let s = v.to_string();
                let hgt = if s.len() > 2 { 22.0 } else { 30.0 };
                let nw = pixel::rounded_width(&s, hgt);
                pixel::draw_rounded(c, &s, r.cx() - nw / 2.0, r.y + 20.0 + (30.0 - hgt) / 2.0, hgt, th.fg, 1.0);
                c.text(l, R::new(r.x, r.y + 62.0, r.w, 16.0), &t(10.5, 600, th.fg2).center());
            }
            let (s_, ap) = match parse_when(&cfg.target).and_then(|p| p.3) {
                Some((hh, mm)) => hm(cfg, hh, mm),
                None => ("00:00".to_string(), ""),
            };
            c.text(&format!("at {s_}{}{ap}", if ap.is_empty() { "" } else { " " }), R::new(PAD, 130.0, 150.0, 22.0), &t(15.0, 600, th.fg2));
        }
        Size::Large => {
            c.text(title, R::new(PAD, 18.0, w - 2.0 * PAD, 26.0), &t(21.0, 600, accent));
            c.text(&format!("{}, {} {} {}", wd_name(wd), tdd, month_name(tmn), ty), R::new(PAD, 44.0, w - 2.0 * PAD, 20.0), &t(14.0, 500, th.fg2));
            let hgt = 72.0;
            let nw = pixel::rounded_width(&num, hgt);
            pixel::draw_rounded(c, &num, PAD + 1.0, 78.0, hgt, th.fg, 1.0);
            c.text(unit, R::new(PAD + nw + 12.0, 78.0 + hgt - 28.0, 120.0, 26.0), &t(20.0, 600, th.fg2));
            // the target month, target day ringed, today filled
            let mut th2 = *th;
            th2.accent = th.sys(Sys::Red);
            let monday = !cfg.week_start.eq_ignore_ascii_case("sunday");
            let a = R::new(10.0, 174.0, w - 20.0, 196.0);
            let today = if d.now.year == ty && d.now.month == tmn { d.now.day } else { 0 };
            month_grid(c, &th2, a, ty, tmn, today, monday, 13.0, false);
            // ring the target day (same geometry as month_grid)
            let first = cal::weekday(ty, tmn, 1);
            let offset = if monday { (first + 6) % 7 } else { first } as i32;
            let dim = cal::days_in_month(ty, tmn) as i32;
            let rows = ((offset + dim + 6) / 7).max(5);
            let cw = a.w / 7.0;
            let hh = (13.0f32 * 1.45).round();
            let rh = (a.h - hh) / rows as f32;
            let cell = offset + tdd as i32 - 1;
            let (cx, cy) = (a.x + (cell % 7) as f32 * cw + cw / 2.0, a.y + hh + (cell / 7) as f32 * rh + rh / 2.0);
            c.stroke_arc(cx, cy, (cw.min(rh) * 0.44).max(11.0), 0.0, 360.0, 2.0, accent);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// World Clock (iOS row style, day/night faces)
// ---------------------------------------------------------------------------------------------

fn zone_day(z: &ZoneTime) -> bool {
    (6..18).contains(&z.hour)
}

fn zone_rel(z: &ZoneTime) -> String {
    let day = match z.day_delta {
        -1 => "Yesterday",
        1 => "Tomorrow",
        _ => "Today",
    };
    let h = z.diff_min as f32 / 60.0;
    let off = if z.diff_min == 0 {
        "+0HRS".to_string()
    } else if z.diff_min % 60 == 0 {
        format!("{}{}HRS", if h > 0.0 { "+" } else { "−" }, h.abs() as i32)
    } else {
        format!("{}{:.1}HRS", if h > 0.0 { "+" } else { "−" }, h.abs())
    };
    format!("{day}, {off}")
}

fn world(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let zs = &d.zones;
    if zs.is_empty() {
        c.text("World Clock", R::new(PAD, 14.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, th.fg));
        c.text("Loading time zones…", R::new(PAD, 40.0, w - 2.0 * PAD, 20.0), &t(13.0, 500, th.fg2));
        return;
    }
    let abbr = |n: &str| n.chars().filter(|c| c.is_alphabetic()).take(3).collect::<String>().to_uppercase();
    match x.size {
        Size::Small => {
            let z = &zs[0];
            ios_face(c, th, w / 2.0, 72.0, 56.0, z.hour, z.minute, None, Some(zone_day(z)), Some(&abbr(&z.name)));
            c.text(&z.name, R::new(PAD, 134.0, w - 2.0 * PAD, 18.0), &t(13.5, 600, th.fg).center());
            c.text(&zone_rel(z), R::new(PAD, 150.0, w - 2.0 * PAD, 14.0), &t(11.0, 500, th.fg2).center());
        }
        Size::Medium => {
            let n = zs.len().min(4);
            let cw = (w - 2.0 * PAD) / n as f32;
            for (i, z) in zs.iter().take(n).enumerate() {
                let cx = PAD + cw * (i as f32 + 0.5);
                ios_face(c, th, cx, 62.0, 37.0, z.hour, z.minute, None, Some(zone_day(z)), None);
                c.text(&z.name, R::new(cx - cw / 2.0, 108.0, cw, 18.0), &t(13.0, 600, th.fg).center());
                let rel = zone_rel(z);
                let off = rel.split(", ").nth(1).unwrap_or("").to_string();
                c.text(&off, R::new(cx - cw / 2.0, 126.0, cw, 14.0), &t(10.5, 600, th.fg2).center());
            }
        }
        Size::Large => {
            let n = zs.len().min(5);
            let rh = 70.0;
            let y0 = (x.h - rh * n as f32) / 2.0;
            for (i, z) in zs.iter().take(n).enumerate() {
                let y = y0 + i as f32 * rh;
                if i > 0 {
                    c.line(PAD, y, w - PAD, y, 0.8, th.sep);
                }
                let cy = y + rh / 2.0;
                ios_face(c, th, PAD + 26.0, cy, 26.0, z.hour, z.minute, None, Some(zone_day(z)), None);
                c.text(&zone_rel(z), R::new(PAD + 66.0, cy - 19.0, 160.0, 16.0), &t(12.0, 600, th.fg2));
                c.text(&z.name, R::new(PAD + 66.0, cy - 3.0, 160.0, 24.0), &t(19.0, 500, th.fg));
                let (s, ap) = hm(x.cfg, z.hour, z.minute);
                let tw = c.measure(&ap, 13.0, 600);
                c.text(&s, R::new(w - PAD - 150.0 - tw, cy - 20.0, 150.0, 40.0), &t(32.0, 300, th.fg).end());
                if !ap.is_empty() {
                    c.text(ap, R::new(w - PAD - tw, cy - 2.0, tw + 2.0, 18.0), &t(13.0, 600, th.fg2));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Calculator
// ---------------------------------------------------------------------------------------------

/// Key rects, key char and label for each size (iOS Calculator layout).
pub(crate) fn calc_keys(size: Size) -> Vec<(R, char, &'static str)> {
    let (w, h) = dims(size);
    let rows: Vec<Vec<(char, &'static str)>> = match size {
        Size::Large => vec![
            vec![('C', "AC"), ('n', "±"), ('%', "%"), ('/', "÷")],
            vec![('7', "7"), ('8', "8"), ('9', "9"), ('*', "×")],
            vec![('4', "4"), ('5', "5"), ('6', "6"), ('-', "−")],
            vec![('1', "1"), ('2', "2"), ('3', "3"), ('+', "+")],
            vec![('0', "0"), ('.', "."), ('b', "⌫"), ('=', "=")],
        ],
        // medium: display on the left, a compact 4 x 4 pad on the right
        _ => vec![
            vec![('7', "7"), ('8', "8"), ('9', "9"), ('/', "÷")],
            vec![('4', "4"), ('5', "5"), ('6', "6"), ('*', "×")],
            vec![('1', "1"), ('2', "2"), ('3', "3"), ('-', "−")],
            vec![('0', "0"), ('.', "."), ('=', "="), ('+', "+")],
        ],
    };
    let (area, gap) = match size {
        Size::Large => (R::new(14.0, 120.0, w - 28.0, h - 120.0 - 14.0), 8.0),
        _ => (R::new(166.0, 10.0, w - 166.0 - 10.0, h - 20.0), 5.0),
    };
    let nr = rows.len() as f32;
    let kh = (area.h - gap * (nr - 1.0)) / nr;
    let kw = (area.w - gap * 3.0) / 4.0;
    let mut v = Vec::new();
    for (j, row) in rows.iter().enumerate() {
        for (i, (k, l)) in row.iter().enumerate() {
            v.push((R::new(area.x + i as f32 * (kw + gap), area.y + j as f32 * (kh + gap), kw, kh), *k, *l));
        }
    }
    if size != Size::Large {
        // the small-size "AC" and "±" live under the display
        v.push((R::new(PAD, h - 44.0, 66.0, 30.0), 'C', "AC"));
        v.push((R::new(PAD + 74.0, h - 44.0, 66.0, 30.0), 'b', "⌫"));
    }
    v
}

fn calculator(c: &mut dyn Canvas, x: &X) {
    let (d, w) = (x.d, x.w);
    let keys = calc_keys(x.size);
    let tg = targets(x.cfg, d);
    let orange = rgb(0xFF9F0A, 1.0);
    let disp = &d.calc.display;
    for (r, k, l) in &keys {
        let hov = hovered(d, &tg, Action::Calc(*k));
        let (fill, ink) = match k {
            '+' | '-' | '*' | '/' | '=' => (orange, rgb(WHITE, 1.0)),
            'C' | 'n' | '%' => (rgb(0xA5A5A5, 1.0), rgb(BLACK, 1.0)),
            'b' => (rgb(0x333333, 1.0), rgb(WHITE, 1.0)),
            _ => (rgb(0x333333, 1.0), rgb(WHITE, 1.0)),
        };
        let fill = if hov { mix(fill, rgb(WHITE, 1.0), 0.25) } else { fill };
        c.fill_rrect(*r, r.h.min(r.w) / 2.0, fill);
        let label = if *k == 'C' { d.calc.clear_label() } else { *l };
        let z = if x.size == Size::Large { 26.0 } else { 18.0 };
        let z = if label.len() > 1 && *k == 'C' { z * 0.7 } else { z };
        if *k == 'b' {
            // backspace glyph
            let (cx, cy, s) = (r.cx(), r.cy(), r.h * 0.42);
            c.stroke_poly(&[(cx - s * 0.55, cy), (cx - s * 0.2, cy - s * 0.4), (cx + s * 0.6, cy - s * 0.4), (cx + s * 0.6, cy + s * 0.4), (cx - s * 0.2, cy + s * 0.4)], 1.6, ink, true);
            g::xmark(c, cx + s * 0.18, cy, s * 0.9, ink);
        } else {
            c.text(label, R::new(r.x, r.y - 1.0, r.w, r.h), &t(z, 500, ink).center());
        }
    }
    let fg2 = rgb(WHITE, 0.55);
    match x.size {
        Size::Large => {
            c.text(&d.calc.expr, R::new(PAD, 18.0, w - 2.0 * PAD - 4.0, 22.0), &t(17.0, 500, fg2).end());
            let z = fit_size(c, disp, 64.0, 28.0, 300, w - 2.0 * PAD - 4.0);
            c.text(disp, R::new(PAD, 110.0 - z * 1.25, w - 2.0 * PAD - 4.0, z * 1.25), &t(z, 300, rgb(WHITE, 1.0)).end());
        }
        _ => {
            c.text(&d.calc.expr, R::new(PAD, 16.0, 136.0, 18.0), &t(13.0, 500, fg2).end());
            let z = fit_size(c, disp, 44.0, 18.0, 300, 136.0);
            c.text(disp, R::new(PAD, 96.0 - z * 1.25, 136.0, z * 1.25), &t(z, 300, rgb(WHITE, 1.0)).end());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clipboard history
// ---------------------------------------------------------------------------------------------

fn clip_rows(size: Size) -> (f32, f32, usize) {
    match size {
        Size::Large => (56.0, 62.0, 5),
        _ => (44.0, 38.0, 3),
    }
}

fn clip_btn(w: f32) -> R {
    R::new(w - PAD - 64.0, 12.0, 64.0, 26.0)
}

fn clip_targets(cfg: &WidgetCfg, d: &Data, w: f32) -> Vec<(R, Action)> {
    let mut v = vec![(clip_btn(w), if cfg.capture { Action::ClipClear } else { Action::ClipCapture(true) })];
    if cfg.capture {
        let (y0, rh, n) = clip_rows(cfg.size);
        for i in 0..d.clipboard.len().min(n) {
            v.push((R::new(PAD - 6.0, y0 + i as f32 * rh, w - 2.0 * PAD + 12.0, rh - 4.0), Action::ClipCopy(i)));
        }
    }
    v
}

fn clipboard(c: &mut dyn Canvas, x: &X) {
    let (cfg, d, th, w, h) = (x.cfg, x.d, &x.th, x.w, x.h);
    let tg = targets(cfg, d);
    clipboard_glyph(c, PAD + 8.0, 25.0, 18.0, th.accent);
    c.text("Clipboard", R::new(PAD + 22.0, 14.0, 160.0, 22.0), &t(15.0, 600, th.fg));
    let br = clip_btn(w);
    let bh = hovered(d, &tg, if cfg.capture { Action::ClipClear } else { Action::ClipCapture(true) });
    if !cfg.capture {
        pill(c, br, if bh { mix(th.accent, rgb(WHITE, 1.0), 0.15) } else { th.accent }, "Turn on", 12.5, rgb(WHITE, 1.0));
        let msg = "Keeps the last 5 text items you copy, in memory only. Nothing is saved to disk. Off until you turn it on.";
        c.text(msg, R::new(PAD, 48.0, w - 2.0 * PAD, h - 60.0), &t(13.0, 500, th.fg2).wrap());
        return;
    }
    pill(c, br, if bh { mul_alpha(th.fill, 1.8) } else { th.fill }, "Clear", 12.5, th.fg);
    let (y0, rh, n) = clip_rows(x.size);
    if d.clipboard.is_empty() {
        c.text("Copy some text and it shows up here.", R::new(PAD, y0 + 4.0, w - 2.0 * PAD, 20.0), &t(13.5, 500, th.fg3));
        return;
    }
    for (i, item) in d.clipboard.iter().take(n).enumerate() {
        let r = R::new(PAD - 6.0, y0 + i as f32 * rh, w - 2.0 * PAD + 12.0, rh - 4.0);
        let hov = hovered(d, &tg, Action::ClipCopy(i));
        c.fill_rrect(r, 10.0, if hov { mul_alpha(th.fill, 1.9) } else { th.fill });
        let one: String = item.split_whitespace().collect::<Vec<_>>().join(" ");
        if x.size == Size::Large {
            c.text(&one, R::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 12.0), &t(13.5, 500, th.fg).wrap());
        } else {
            c.text(&one, R::new(r.x + 10.0, r.y, r.w - 70.0, r.h), &t(13.5, 500, th.fg));
            c.text(if hov { "Copy" } else { "" }, R::new(r.right() - 60.0, r.y, 50.0, r.h), &t(12.0, 600, th.accent).end());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Moon phase
// ---------------------------------------------------------------------------------------------

/// Draws the moon disc lit to `illum` (0..1), waxing = lit on the right (northern hemisphere).
fn moon_disc(c: &mut dyn Canvas, cx: f32, cy: f32, r: f32, age: f64) {
    let dark = rgb(0x2C2C30, 1.0);
    let lit = rgb(0xF2EEDF, 1.0);
    c.fill_circle(cx, cy, r + 3.0, rgb(0xF2EEDF, 0.06));
    c.fill_circle(cx, cy, r, dark);
    let p = (age / astro::SYNODIC) as f32; // 0..1
    let waxing = p < 0.5;
    // terminator ellipse half-width: cos of the phase angle
    let k = (2.0 * std::f32::consts::PI * p).cos(); // 1 new, -1 full
    let n = 48;
    let mut pts = Vec::with_capacity(2 * n + 2);
    // limb half on the lit side
    for i in 0..=n {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        let (s, cs) = a.sin_cos();
        let xx = if waxing { cs } else { -cs };
        pts.push((cx + xx * r, cy + s * r));
    }
    // terminator back up
    for i in (0..=n).rev() {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        let (s, cs) = a.sin_cos();
        let xx = cs * k;
        let xx = if waxing { xx } else { -xx };
        pts.push((cx + xx * r, cy + s * r));
    }
    c.fill_poly(&pts, lit);
    // a few soft maria
    for (dx, dy, rr) in [(-0.25f32, -0.2f32, 0.22f32), (0.18, 0.12, 0.16), (-0.05, 0.35, 0.12), (0.32, -0.32, 0.09)] {
        c.fill_circle(cx + dx * r, cy + dy * r, rr * r, rgb(0x000000, 0.07));
    }
}

fn moon(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let n = d.now;
    let age = astro::moon_age(n.year, n.month, n.day, n.hour, n.minute, d.utc_offset_min);
    let name = astro::phase_name(age);
    let illum = (astro::illumination(age) * 100.0).round() as i32;
    let full = astro::days_until(age, 0.5).round() as i32;
    let new = astro::days_until(age, 0.0).round() as i32;
    let nxt = |v: i32| if v <= 0 { "Today".to_string() } else if v == 1 { "1 day".into() } else { format!("{v} days") };
    match x.size {
        Size::Small => {
            c.text("Moon", R::new(PAD, 14.0, 100.0, 18.0), &t(13.0, 600, th.fg2));
            c.text(&format!("{illum}%"), R::new(w - PAD - 60.0, 14.0, 60.0, 18.0), &t(13.0, 600, th.fg2).end());
            moon_disc(c, w / 2.0, 80.0, 40.0, age);
            c.text(name, R::new(PAD, 132.0, w - 2.0 * PAD, 20.0), &t(15.0, 600, th.fg).center());
        }
        _ => {
            moon_disc(c, PAD + 62.0, x.h / 2.0, 58.0, age);
            let rx = 160.0;
            let rw = w - rx - PAD;
            c.text("MOON", R::new(rx, 16.0, rw, 16.0), &t(12.0, 600, th.fg3));
            c.text(name, R::new(rx, 32.0, rw, 26.0), &t(20.0, 600, th.fg));
            c.text(&format!("{illum}% illuminated"), R::new(rx, 58.0, rw, 18.0), &t(13.0, 500, th.fg2));
            c.line(rx, 88.0, w - PAD, 88.0, 0.8, th.sep);
            c.text("Full Moon", R::new(rx, 96.0, rw, 18.0), &t(13.0, 500, th.fg2));
            c.text(&nxt(full), R::new(rx, 96.0, rw, 18.0), &t(13.0, 600, th.fg).end());
            c.text("New Moon", R::new(rx, 122.0, rw, 18.0), &t(13.0, 500, th.fg2));
            c.text(&nxt(new), R::new(rx, 122.0, rw, 18.0), &t(13.0, 600, th.fg).end());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sunrise & sunset
// ---------------------------------------------------------------------------------------------

fn fmt_min(cfg: &WidgetCfg, m: f64) -> String {
    let m = m.rem_euclid(1440.0).round() as u32;
    let (s, ap) = hm(cfg, m / 60 % 24, m % 60);
    if ap.is_empty() {
        s
    } else {
        format!("{s} {ap}")
    }
}

fn sun(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let n = d.now;
    let orange = th.sys(Sys::Orange);
    let yellow = th.sys(Sys::Yellow);
    let Some((lat, lon, place)) = d.place.clone() else {
        g::sun(c, PAD + 10.0, 24.0, 22.0, yellow);
        c.text("Sunrise & Sunset", R::new(PAD + 26.0, 14.0, w, 20.0), &t(13.0, 600, th.fg2));
        c.text("Finding your location…", R::new(PAD, 44.0, w - 2.0 * PAD, 40.0), &t(13.5, 500, th.fg2).wrap());
        return;
    };
    let times = astro::sun_times(n.year, n.month, n.day, lat, lon, d.utc_offset_min);
    let now_m = (n.hour * 60 + n.minute) as f64;
    let Some((rise, set, _noon)) = times else {
        c.text(&place, R::new(PAD, 14.0, w - 2.0 * PAD, 18.0), &t(13.0, 600, th.fg2));
        c.text(if lat.abs() > 60.0 && (n.month <= 3 || n.month >= 10) == (lat > 0.0) { "Polar night" } else { "Midnight sun" }, R::new(PAD, 40.0, w - 2.0 * PAD, 24.0), &t(19.0, 600, th.fg));
        return;
    };
    let day_len = (set - rise).max(0.0);
    let is_day = now_m >= rise && now_m < set;
    // the arc: a sine curve from sunrise to sunset over a horizon line
    let draw_arc = |c: &mut dyn Canvas, a: R| {
        let hy = a.y + a.h * 0.78;
        c.line(a.x, hy, a.right(), hy, 1.0, th.sep);
        let span = 1440.0;
        let xf = |m: f64| a.x + a.w * (m / span) as f32;
        let yf = |m: f64| {
            let p = ((m - rise) / day_len.max(1.0)) as f32;
            hy - (a.h * 0.72) * (std::f32::consts::PI * p).sin()
        };
        let yat = |m: f64| -> f32 {
            if m >= rise && m <= set {
                yf(m)
            } else {
                // below the horizon: a shallow dip through the night
                let night = (1440.0 - day_len).max(1.0);
                let p = if m < rise { m + 1440.0 - set } else { m - set };
                let q = (p / night) as f32;
                hy + a.h * 0.16 * (std::f32::consts::PI * q.clamp(0.0, 1.0)).sin()
            }
        };
        let mut pts = Vec::new();
        let mut m = 0.0;
        while m <= span {
            pts.push((xf(m), yat(m)));
            m += 10.0;
        }
        c.stroke_poly(&pts, 2.0, with_alpha(orange, 0.85), false);
        let (sx, sy) = (xf(now_m), yat(now_m));
        c.fill_circle(sx, sy, 7.5, with_alpha(yellow, 0.35));
        c.fill_circle(sx, sy, 5.0, if is_day { yellow } else { th.fg3 });
    };
    match x.size {
        Size::Small => {
            g::sun(c, PAD + 9.0, 24.0, 20.0, yellow);
            c.text(if is_day { "Sunset" } else { "Sunrise" }, R::new(PAD + 24.0, 14.0, 110.0, 20.0), &t(13.0, 600, th.fg2));
            let next = if is_day { set } else { rise };
            c.text(&fmt_min(x.cfg, next), R::new(PAD, 34.0, w - 2.0 * PAD, 34.0), &t(28.0, 600, th.fg));
            draw_arc(c, R::new(PAD, 76.0, w - 2.0 * PAD, 52.0));
            c.text(&format!("{} {}", if is_day { "Sunrise" } else { "Sunset" }, fmt_min(x.cfg, if is_day { rise } else { set })), R::new(PAD, h - 30.0, w - 2.0 * PAD, 16.0), &t(12.0, 500, th.fg2));
        }
        _ => {
            c.text(&place, R::new(PAD, 14.0, 200.0, 18.0), &t(13.0, 600, th.fg2));
            g::sun(c, PAD + 10.0, 52.0, 20.0, yellow);
            c.text(&fmt_min(x.cfg, rise), R::new(PAD + 26.0, 40.0, 120.0, 26.0), &t(21.0, 600, th.fg));
            c.text("Sunrise", R::new(PAD + 26.0, 64.0, 120.0, 16.0), &t(12.0, 500, th.fg2));
            g::moon(c, PAD + 10.0, 104.0, 20.0, orange);
            c.text(&fmt_min(x.cfg, set), R::new(PAD + 26.0, 92.0, 120.0, 26.0), &t(21.0, 600, th.fg));
            c.text("Sunset", R::new(PAD + 26.0, 116.0, 120.0, 16.0), &t(12.0, 500, th.fg2));
            let dl = day_len.round() as u32;
            c.text(&format!("{}h {}m of daylight", dl / 60, dl % 60), R::new(PAD, h - 28.0, 170.0, 16.0), &t(12.0, 500, th.fg3));
            draw_arc(c, R::new(176.0, 26.0, w - 176.0 - PAD, 110.0));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Uptime
// ---------------------------------------------------------------------------------------------

fn uptime(c: &mut dyn Canvas, x: &X) {
    let (st, th, w) = (&x.d.stats, &x.th, x.w);
    let mins = (st.uptime_h * 60.0).max(0.0) as u32;
    let green = th.sys(Sys::Green);
    power_glyph(c, PAD + 8.0, 24.0, 18.0, green);
    c.text("Uptime", R::new(PAD + 22.0, 14.0, 110.0, 20.0), &t(13.0, 600, th.fg2));
    let (a, au, b, bu) = if mins >= 1440 { ((mins / 1440).to_string(), "d", (mins / 60 % 24).to_string(), "h") } else { ((mins / 60).to_string(), "h", format!("{:02}", mins % 60), "m") };
    let hgt = 42.0;
    let mut xx = PAD + 1.0;
    for (num, unit) in [(a.as_str(), au), (b.as_str(), bu)] {
        pixel::draw_rounded(c, num, xx, 52.0, hgt, th.fg, 1.0);
        xx += pixel::rounded_width(num, hgt) + 4.0;
        c.text(unit, R::new(xx, 52.0 + hgt - 22.0, 30.0, 22.0), &t(17.0, 600, th.fg2));
        xx += c.measure(unit, 17.0, 600) + 10.0;
    }
    // a week of uptime as dots (one per day, lit for days the PC has been on)
    let days = (mins / 1440 + 1).min(7) as usize;
    let st2 = pixel::Dots { round: true, glow: false, on: green, off: Some(th.track), fill: 0.62 };
    pixel::draw_row(c, 7, days, PAD, 118.0, 12.0, &st2);
    c.text("since last restart", R::new(PAD, 136.0, w - 2.0 * PAD, 18.0), &t(12.5, 500, th.fg3));
}

// ---------------------------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------------------------

fn search_targets(size: Size, w: f32, h: f32) -> Vec<(R, Action)> {
    match size {
        Size::Small => vec![(R::new(0.0, 0.0, w, h), Action::Search)],
        _ => {
            let mut v = vec![(R::new(PAD, PAD, w - 2.0 * PAD, 48.0), Action::Search)];
            let ac = [Action::Open("shell:Downloads"), Action::Open("shell:Personal"), Action::Open("ms-settings:"), Action::Open("shell:AppsFolder")];
            let cw = (w - 2.0 * PAD) / 4.0;
            for (i, a) in ac.iter().enumerate() {
                v.push((R::new(PAD + i as f32 * cw, 80.0, cw, 76.0), *a));
            }
            v
        }
    }
}

fn search(c: &mut dyn Canvas, x: &X) {
    let (d, th, w, h) = (x.d, &x.th, x.w, x.h);
    let tg = targets(x.cfg, d);
    let field = if th.dark { rgb(0x767680, 0.24) } else { rgb(0x767680, 0.12) };
    match x.size {
        Size::Small => {
            let hov = hovered(d, &tg, Action::Search);
            c.fill_circle(w / 2.0, 66.0, 34.0, if hov { mix(th.accent, rgb(WHITE, 1.0), 0.15) } else { th.accent });
            magnifier(c, w / 2.0, 66.0, 34.0, rgb(WHITE, 1.0));
            c.text("Search", R::new(PAD, 112.0, w - 2.0 * PAD, 22.0), &t(17.0, 600, th.fg).center());
            c.text("Apps, files, web", R::new(PAD, 134.0, w - 2.0 * PAD, 18.0), &t(12.5, 500, th.fg2).center());
        }
        _ => {
            let fr = R::new(PAD, PAD, w - 2.0 * PAD, 48.0);
            let hov = hovered(d, &tg, Action::Search);
            c.fill_rrect(fr, 14.0, if hov { mul_alpha(field, 1.6) } else { field });
            magnifier(c, fr.x + 22.0, fr.cy(), 20.0, th.fg2);
            c.text("Search apps, files and the web", R::new(fr.x + 40.0, fr.y, fr.w - 50.0, fr.h), &t(16.0, 500, th.fg2));
            let items: [(&str, u32); 4] = [("Downloads", 0x0A84FF), ("Documents", 0x5E5CE6), ("Settings", 0x8E8E93), ("All Apps", 0xFF9F0A)];
            let cw = (w - 2.0 * PAD) / 4.0;
            for (i, (lbl, col)) in items.iter().enumerate() {
                let cx = PAD + cw * (i as f32 + 0.5);
                let r = R::new(cx - 24.0, 86.0, 48.0, 48.0);
                let hv = tg.get(i + 1).map(|t| hovered(d, &tg, t.1)).unwrap_or(false);
                c.fill_squircle_vgrad(r, 11.0, mix(rgb(*col, 1.0), rgb(WHITE, 1.0), if hv { 0.3 } else { 0.15 }), rgb(*col, 1.0));
                let ink = rgb(WHITE, 1.0);
                match i {
                    0 => g::arrow_down(c, r.cx(), r.cy(), 26.0, ink),
                    1 => {
                        c.stroke_rrect(R::new(r.cx() - 9.0, r.cy() - 12.0, 18.0, 24.0), 3.0, 2.0, ink);
                        for k in 0..3 {
                            c.line(r.cx() - 5.0, r.cy() - 5.0 + k as f32 * 5.0, r.cx() + 5.0, r.cy() - 5.0 + k as f32 * 5.0, 1.6, ink);
                        }
                    }
                    2 => g::gear(c, r.cx(), r.cy(), 28.0, ink),
                    _ => g::apps(c, r.cx(), r.cy(), 24.0, ink),
                }
                c.text(lbl, R::new(cx - cw / 2.0, 138.0, cw, 16.0), &t(11.5, 500, th.fg2).center());
            }
            let _ = h;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Recycle bin
// ---------------------------------------------------------------------------------------------

fn recycle_btn() -> R {
    R::new(PAD, 124.0, 170.0 - 2.0 * PAD, 30.0)
}

fn fmt_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.1} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.0} MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0} KB", f / 1e3)
    } else {
        format!("{} bytes", b)
    }
}

fn recycle(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let rb = &d.recycle;
    let tg = targets(x.cfg, d);
    let empty = rb.ok && rb.items == 0;
    trash(c, PAD + 18.0, 34.0, 34.0, if empty { th.fg3 } else { th.fg });
    c.text("Recycle Bin", R::new(PAD, 60.0, w - 2.0 * PAD, 20.0), &t(13.0, 600, th.fg2));
    let main = if !rb.ok { "—".to_string() } else if empty { "Empty".into() } else { format!("{} item{}", rb.items, if rb.items == 1 { "" } else { "s" }) };
    c.text(&main, R::new(PAD, 78.0, w - 2.0 * PAD, 28.0), &t(22.0, 600, th.fg));
    if rb.ok && !empty {
        c.text(&fmt_size(rb.bytes), R::new(PAD, 104.0, w - 2.0 * PAD, 16.0), &t(12.0, 500, th.fg3));
    }
    let br = recycle_btn();
    if !empty && rb.ok {
        let hov = hovered(d, &tg, Action::EmptyBin);
        let red = th.sys(Sys::Red);
        pill(c, br, if hov { with_alpha(red, 0.32) } else { with_alpha(red, 0.18) }, "Empty", 14.0, red);
    }
}

// ---------------------------------------------------------------------------------------------
// Volume & brightness (Control Center style)
// ---------------------------------------------------------------------------------------------

/// Slider tracks: (rect, what, vertical).
fn slider_tracks(size: Size) -> Vec<(R, Level, bool)> {
    match size {
        Size::Small => vec![(R::new(PAD + 8.0, PAD, 56.0, 138.0), Level::Brightness, true), (R::new(170.0 - PAD - 64.0, PAD, 56.0, 138.0), Level::Volume, true)],
        _ => vec![(R::new(PAD, 38.0, 364.0 - 2.0 * PAD, 46.0), Level::Brightness, false), (R::new(PAD, 110.0, 364.0 - 2.0 * PAD, 46.0), Level::Volume, false)],
    }
}

fn sliders(c: &mut dyn Canvas, x: &X) {
    let (d, th) = (x.d, &x.th);
    let tracks = slider_tracks(x.size);
    let bg = if th.dark { rgb(WHITE, 0.14) } else { rgb(BLACK, 0.08) };
    let fill = rgb(WHITE, 0.96);
    let ink_on = rgb(0x1C1C1E, 0.85);
    for (r, lvl, vert) in &tracks {
        let (v, ok) = match lvl {
            Level::Volume => (if d.volume.muted { 0.0 } else { d.volume.level }, d.volume.ok),
            Level::Brightness => (d.brightness.unwrap_or(0.0), d.brightness.is_some()),
        };
        let rad = if *vert { 18.0 } else { r.h / 2.0 };
        let pts = squircle_pts(*r, rad * 0.72);
        c.fill_poly(&pts, bg);
        if ok && v > 0.0 {
            // the fill is the track clipped to the level, so its far end stays square like
            // Control Center
            let clipped = if *vert { clip_poly(&pts, r.x, r.bottom() - r.h * v, r.right(), r.bottom()) } else { clip_poly(&pts, r.x, r.y, r.x + r.w * v, r.bottom()) };
            if clipped.len() >= 3 {
                c.fill_poly(&clipped, fill);
            }
        }
        // icon (dark when the fill is under it)
        let (ix, iy) = if *vert { (r.cx(), r.bottom() - 26.0) } else { (r.x + 26.0, r.cy()) };
        let under = if *vert { v > 52.0 / r.h } else { v > 52.0 / r.w };
        let ic = if !ok { th.fg3 } else if under { ink_on } else { th.fg };
        match lvl {
            Level::Volume => g::speaker(c, ix, iy, 22.0, ic, if v > 0.66 { 3 } else if v > 0.33 { 2 } else { 1 }, d.volume.muted),
            Level::Brightness => g::sun(c, ix, iy, 24.0, ic),
        }
        if !*vert {
            let lbl = match lvl {
                Level::Volume => "Volume",
                Level::Brightness => "Brightness",
            };
            let pct = if ok { format!("{}%", (v * 100.0).round() as i32) } else { "Not available".into() };
            c.text(lbl, R::new(r.x + 2.0, r.y - 22.0, 140.0, 18.0), &t(13.0, 600, th.fg2));
            c.text(&pct, R::new(r.right() - 140.0, r.y - 22.0, 138.0, 18.0), &t(13.0, 600, th.fg3).end());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Wallpaper palette
// ---------------------------------------------------------------------------------------------

fn palette_cell(size: Size, i: usize, n: usize) -> R {
    let n = n.max(1) as f32;
    match size {
        Size::Small => {
            let top = 40.0;
            let hh = (170.0 - top - PAD) / n;
            R::new(PAD, top + i as f32 * hh, 170.0 - 2.0 * PAD, hh)
        }
        _ => {
            let ww = (364.0 - 2.0 * PAD) / n;
            R::new(PAD + i as f32 * ww, 40.0, ww, 114.0)
        }
    }
}

fn palette(c: &mut dyn Canvas, x: &X) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let tg = targets(x.cfg, d);
    c.text("Wallpaper Palette", R::new(PAD, 13.0, w - 2.0 * PAD, 20.0), &t(13.0, 600, th.fg2));
    let n = d.palette.len().min(5);
    if n == 0 {
        c.text("Reading your wallpaper…", R::new(PAD, 44.0, w - 2.0 * PAD, 20.0), &t(13.5, 500, th.fg3));
        return;
    }
    // one rounded strip, split into swatches
    let all = if x.size == Size::Small { R::new(PAD, 40.0, w - 2.0 * PAD, 170.0 - 40.0 - PAD) } else { R::new(PAD, 40.0, w - 2.0 * PAD, 114.0) };
    let outline = squircle_pts(all, 14.0);
    for i in 0..n {
        let r = palette_cell(x.size, i, n);
        let col = rgb(d.palette[i], 1.0);
        let piece = clip_poly(&outline, r.x, r.y, r.right(), r.bottom());
        if piece.len() >= 3 {
            c.fill_poly(&piece, col);
        }
        let lum = 0.2126 * col[0] + 0.7152 * col[1] + 0.0722 * col[2];
        let ink = if lum > 0.6 { rgb(BLACK, 0.75) } else { rgb(WHITE, 0.92) };
        let hov = hovered(d, &tg, Action::CopyColor(i));
        let hex = format!("#{:06X}", d.palette[i]);
        if x.size == Size::Small {
            c.text(&hex, R::new(r.x + 10.0, r.y, r.w - 20.0, r.h), &t(12.0, 600, ink));
            if hov {
                c.text("Copy", R::new(r.x, r.y, r.w - 10.0, r.h), &t(12.0, 600, ink).end());
            }
        } else {
            c.text(&hex, R::new(r.x, r.bottom() - 26.0, r.w, 18.0), &t(11.5, 600, ink).center());
            if hov {
                c.text("Copy", R::new(r.x, r.y + 10.0, r.w, 16.0), &t(11.5, 600, ink).center());
            }
        }
    }
}
