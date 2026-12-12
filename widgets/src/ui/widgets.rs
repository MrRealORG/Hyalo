//! Widget entry point (dispatch, hit targets, edit-mode chrome) and the v0.5 designs that are
//! kept as they were (Date, Network, Timer, Quote, Apps, Drives, Quick Toggles). Those are
//! laid out on v0.5's 164/344 grid and drawn scaled into Apple's sizes; everything else is
//! in `ios.rs`. Hit targets are computed by the same geometry helpers the drawing uses, so
//! clicks always land where the pixels are.
#![allow(dead_code)]

use super::glyphs as g;
use super::*;
use crate::cal;
use crate::model::{Data, Kind, Size, WidgetCfg};
use crate::weather::Sky;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Level {
    Volume,
    Brightness,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    Launch(usize),
    TodoToggle(usize),
    TodoDelete(usize),
    TodoAdd,
    TimerStartPause,
    TimerReset,
    TimerSkip,
    ToggleDark,
    NightLight,
    Mute,
    /// A level slider: what it sets, its track rect (card DIP) and whether it is vertical.
    /// The engine maps the pointer onto the track while the button is held.
    Slider(Level, R, bool),
    Open(&'static str),
    PhotoNext,
    /// Calculator key (see `calc::Calc::press`).
    Calc(char),
    /// Clipboard history: copy item n back, turn capture on/off, clear.
    ClipCopy(usize),
    ClipCapture(bool),
    ClipClear,
    EmptyBin,
    /// Opens Windows Search (Win+S).
    Search,
    /// Wallpaper palette: copy swatch n's hex code.
    CopyColor(usize),
    /// Edit mode: the remove badge.
    Remove,
}

const GREEN: u32 = 0x30D158;
const ORANGE: u32 = 0xFF9F0A;
const RED: u32 = 0xFF453A;
const BLUE: u32 = 0x5AC8FA;
const WHITE: u32 = 0xFFFFFF;

struct Cx<'a> {
    cfg: &'a WidgetCfg,
    d: &'a Data,
    th: Theme,
    w: f32,
    h: f32,
    size: Size,
}

/// Kinds still drawn with their v0.5 layout.
pub fn legacy(kind: Kind) -> bool {
    matches!(kind, Kind::Date | Kind::Network | Kind::Timer | Kind::Quote | Kind::Launcher | Kind::Disks | Kind::Toggles)
}

/// v0.5 card sizes (the legacy layouts' coordinate space).
pub fn dims_v5(size: Size) -> (f32, f32) {
    match size {
        Size::Small => (164.0, 164.0),
        Size::Medium => (344.0, 164.0),
        Size::Large => (344.0, 344.0),
    }
}

/// Legacy layout -> card: offset and uniform scale that centre it in the Apple size.
pub fn legacy_xf(size: Size) -> (f32, f32, f32) {
    let (ow, oh) = dims_v5(size);
    let (nw, nh) = dims(size);
    let s = (nw / ow).min(nh / oh);
    (((nw - ow * s) / 2.0).round(), ((nh - oh * s) / 2.0).round(), s)
}

fn xf_rect(r: R, (ox, oy, s): (f32, f32, f32)) -> R {
    R::new(ox + r.x * s, oy + r.y * s, r.w * s, r.h * s)
}

// ---------------------------------------------------------------------------------------------
// Geometry shared by drawing and hit-testing (legacy layouts, v0.5 coordinates)
// ---------------------------------------------------------------------------------------------

fn launcher_grid(size: Size) -> (usize, usize, R) {
    match size {
        Size::Small => (2, 2, R::new(12.0, 12.0, 140.0, 140.0)),
        Size::Medium => (4, 2, R::new(12.0, 10.0, 320.0, 144.0)),
        Size::Large => (4, 4, R::new(12.0, 12.0, 320.0, 320.0)),
    }
}

/// Cell `i` of `n` items; a large launcher with fewer rows is centred vertically.
fn launcher_cell(size: Size, i: usize, n: usize) -> R {
    let (cols, rows, a) = launcher_grid(size);
    let cw = a.w / cols as f32;
    let ch = a.h / rows as f32;
    let used = ((n.max(1) + cols - 1) / cols).min(rows);
    let oy = if size == Size::Large { (rows - used) as f32 * ch / 2.0 } else { 0.0 };
    R::new(a.x + (i % cols) as f32 * cw, a.y + oy + (i / cols) as f32 * ch, cw, ch)
}

fn launcher_max(size: Size) -> usize {
    let (c, r, _) = launcher_grid(size);
    c * r
}

fn timer_btns(size: Size, w: f32, pomodoro: bool) -> Vec<(R, Action)> {
    match size {
        Size::Small => vec![(R::new(10.0, 124.0, 30.0, 30.0), Action::TimerReset), (R::new(w - 10.0 - 30.0, 124.0, 30.0, 30.0), Action::TimerStartPause)],
        Size::Medium => vec![(R::new(168.0, 104.0, 92.0, 40.0), Action::TimerStartPause), (R::new(268.0, 104.0, 40.0, 40.0), Action::TimerReset)],
        Size::Large => {
            let mut v = vec![(R::new(122.0, 288.0, 100.0, 44.0), Action::TimerStartPause), (R::new(66.0, 288.0, 44.0, 44.0), Action::TimerReset)];
            if pomodoro {
                v.push((R::new(234.0, 288.0, 44.0, 44.0), Action::TimerSkip));
            }
            v
        }
    }
}

fn toggles_layout(size: Size, w: f32) -> Vec<(R, Action)> {
    match size {
        Size::Small => {
            let cell = |i: usize| R::new(PAD + (i % 2) as f32 * 68.0, PAD + (i / 2) as f32 * 68.0, 64.0, 64.0);
            vec![(cell(0), Action::ToggleDark), (cell(1), Action::NightLight), (cell(2), Action::Mute), (cell(3), Action::Open("ms-settings:display"))]
        }
        Size::Medium => vec![
            (R::new(PAD, PAD, 150.0, 62.0), Action::ToggleDark),
            (R::new(PAD, PAD + 70.0, 150.0, 62.0), Action::NightLight),
            (R::new(190.0, 54.0, 126.0, 34.0), Action::Slider(Level::Volume, R::new(194.0, 68.0, 118.0, 6.0), false)),
            (R::new(186.0, 100.0, 142.0, 36.0), Action::Mute),
        ],
        Size::Large => vec![
            (R::new(PAD, PAD, 150.0, 88.0), Action::ToggleDark),
            (R::new(w - PAD - 150.0, PAD, 150.0, 88.0), Action::NightLight),
            (R::new(PAD, 112.0, 150.0, 88.0), Action::Mute),
            (R::new(w - PAD - 150.0, 112.0, 150.0, 88.0), Action::Open("ms-settings:display")),
            (R::new(40.0, 240.0, w - 80.0, 32.0), Action::Slider(Level::Volume, R::new(48.0, 253.0, w - 96.0, 7.0), false)),
            (R::new(PAD, 292.0, 150.0, 36.0), Action::Open("ms-settings:sound")),
            (R::new(w - PAD - 150.0, 292.0, 150.0, 36.0), Action::Open("ms-settings:personalization")),
        ],
    }
}

/// Legacy targets in v0.5 coordinates.
fn legacy_targets(cfg: &WidgetCfg) -> Vec<(R, Action)> {
    let (w, _) = dims_v5(cfg.size);
    match kind_of(cfg) {
        Kind::Launcher => {
            let n = cfg.items.len().min(launcher_max(cfg.size));
            (0..n).map(|i| (launcher_cell(cfg.size, i, n), Action::Launch(i))).collect()
        }
        Kind::Timer => timer_btns(cfg.size, w, cfg.mode != "timer"),
        Kind::Toggles => toggles_layout(cfg.size, w),
        _ => Vec::new(),
    }
}

/// Clickable rects for a widget, in DIP card coordinates. The index of an entry is what
/// `Data::hover` refers to.
pub fn targets(cfg: &WidgetCfg, d: &Data) -> Vec<(R, Action)> {
    if d.edit_mode {
        return vec![(R::new(-10.0, -10.0, 28.0, 28.0), Action::Remove)];
    }
    let kind = kind_of(cfg);
    if legacy(kind) {
        let xf = legacy_xf(cfg.size);
        return legacy_targets(cfg)
            .into_iter()
            .map(|(r, a)| {
                let a = match a {
                    Action::Slider(l, t, v) => Action::Slider(l, xf_rect(t, xf), v),
                    a => a,
                };
                (xf_rect(r, xf), a)
            })
            .collect();
    }
    ios::targets(cfg, d)
}

pub fn hit(cfg: &WidgetCfg, d: &Data, x: f32, y: f32) -> Option<(usize, Action)> {
    targets(cfg, d).into_iter().enumerate().find(|(_, (r, _))| r.contains(x, y)).map(|(i, (_, a))| (i, a))
}

fn hovered(d: &Data, targets: &[(R, Action)], a: Action) -> bool {
    d.hover.and_then(|i| targets.get(i)).map(|t| t.1 == a).unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------

pub fn draw_widget(c: &mut dyn Canvas, cfg: &WidgetCfg, d: &Data, th: &Theme) {
    let kind = kind_of(cfg);
    let (w, h) = dims(cfg.size);
    let th2 = content_theme(cfg, d, th);
    if th.live {
        live_rim(c, w, h, th);
    }
    if d.lift > 0.0 {
        // hover: a touch brighter (the glass base adds the lifted shadow)
        c.fill_squircle(R::new(0.0, 0.0, w, h), th.radius, rgb(WHITE, 0.035 * d.lift));
    }
    if legacy(kind) {
        let (ox, oy, s) = legacy_xf(cfg.size);
        let (lw, lh) = dims_v5(cfg.size);
        let prev = c.push_local(ox, oy, s);
        let x = Cx { cfg, d, th: th2, w: lw, h: lh, size: cfg.size };
        match kind {
            Kind::Date => date(c, &x),
            Kind::Network => network(c, &x),
            Kind::Timer => timer(c, &x),
            Kind::Quote => quote(c, &x),
            Kind::Launcher => launcher(c, &x),
            Kind::Disks => disks(c, &x),
            Kind::Toggles => toggles(c, &x),
            _ => {}
        }
        c.set_local(prev.0, prev.1, prev.2);
    } else {
        ios::draw(c, cfg, d, &th2, w, h);
    }
    if d.edit_mode {
        // iOS edit mode: a grey minus badge straddling the top-left corner
        let hov = d.hover == Some(0);
        c.fill_circle(4.0, 4.0, 11.5, if hov { rgb(RED, 1.0) } else { rgb(0x5A5A5E, 0.96) });
        c.stroke_arc(4.0, 4.0, 11.5, 0.0, 360.0, 1.0, rgb(WHITE, 0.22));
        g::minus(c, 4.0, 4.0, 16.0, rgb(WHITE, 1.0));
        if cfg.locked {
            c.fill_circle(w - 4.0, 4.0, 11.5, rgb(0x5A5A5E, 0.96));
            g::lock(c, w - 4.0, 4.0, 13.0, rgb(WHITE, 1.0));
        }
    }
}

/// Live-blur mode: DWM supplies the blur; draw a sheen and the rim so it still reads as glass.
fn live_rim(c: &mut dyn Canvas, w: f32, h: f32, th: &Theme) {
    let full = R::new(0.0, 0.0, w, h);
    let r = th.radius;
    if th.dark {
        c.fill_squircle_vgrad(full, r, rgb(WHITE, 0.07), rgb(WHITE, 0.0));
        c.stroke_squircle(full.inset(0.5), (r - 0.5).max(0.0), 1.0, rgb(WHITE, 0.16));
    } else {
        c.fill_squircle_vgrad(full, r, rgb(WHITE, 0.40), rgb(WHITE, 0.06));
        c.stroke_squircle(full.inset(0.5), (r - 0.5).max(0.0), 1.0, rgb(WHITE, 0.65));
    }
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

pub(crate) fn label(c: &mut dyn Canvas, s: &str, r: R, col: Color) {
    c.text(s, r, &Text::new(12.5, 600, col));
}

/// Big number + small suffix sharing a baseline. Returns the total width.
pub(crate) fn num_unit(c: &mut dyn Canvas, x: f32, top: f32, num: &str, size: f32, weight: u16, col: Color, unit: &str, usize_: f32, ucol: Color) -> f32 {
    let nw = c.measure(num, size, weight);
    let lh = size * 1.25;
    c.text(num, R::new(x, top, nw + 6.0, lh), &Text::new(size, weight, col));
    if unit.is_empty() {
        return nw;
    }
    let uw = c.measure(unit, usize_, 600);
    // baseline of the big text sits ~0.36 * size below the box centre
    let base = top + lh / 2.0 + size * 0.36;
    let ux = x + nw + size * 0.035;
    c.text(unit, R::new(ux, base - usize_ * 1.08, uw + 4.0, usize_ * 1.25), &Text::new(usize_, 600, ucol));
    nw + size * 0.035 + uw
}

/// Largest size <= `max` at which `s` fits `width`.
pub(crate) fn fit_size(c: &mut dyn Canvas, s: &str, max: f32, min: f32, weight: u16, width: f32) -> f32 {
    let mut z = max;
    while z > min && c.measure(s, z, weight) > width {
        z -= 2.0;
    }
    z
}

pub(crate) fn ring(c: &mut dyn Canvas, cx: f32, cy: f32, r: f32, width: f32, v: f32, col: Color, track: Color) {
    c.stroke_arc(cx, cy, r, 0.0, 360.0, width, track);
    let v = v.clamp(0.0, 1.0);
    if v > 0.003 {
        c.stroke_arc(cx, cy, r, 0.0, (v * 360.0).max(3.0), width, col);
    }
}

pub(crate) fn bar(c: &mut dyn Canvas, r: R, v: f32, col: Color, track: Color) {
    c.fill_rrect(r, r.h / 2.0, track);
    let v = v.clamp(0.0, 1.0);
    if v > 0.0 {
        c.fill_rrect(R::new(r.x, r.y, (r.w * v).max(r.h), r.h), r.h / 2.0, col);
    }
}

pub(crate) fn round_btn(c: &mut dyn Canvas, r: R, fill: Color) {
    c.fill_circle(r.cx(), r.cy(), r.w.min(r.h) / 2.0, fill);
}

pub(crate) fn short_wd(wd: u32) -> &'static str {
    &cal::WEEKDAYS[wd as usize % 7][..3]
}

pub(crate) fn month_name(m: u32) -> &'static str {
    cal::MONTHS[(m.clamp(1, 12) - 1) as usize]
}

pub(crate) fn hover_fill(th: &Theme) -> Color {
    if th.dark {
        rgb(WHITE, 0.10)
    } else {
        rgb(0x000000, 0.06)
    }
}

// ---------------------------------------------------------------------------------------------
// Clock
// ---------------------------------------------------------------------------------------------



/// Analog clock face. `day` selects a light (Some(true)) or dark (Some(false)) face for world
/// clocks; None draws the themed face.
pub(crate) fn face(c: &mut dyn Canvas, th: &Theme, cx: f32, cy: f32, r: f32, h: u32, m: u32, s: Option<u32>, day: Option<bool>) {
    let (fill, ink, ink2) = match day {
        Some(true) => (rgb(0xF5F6F8, 0.95), rgb(0x111318, 1.0), rgb(0x111318, 0.45)),
        Some(false) => (rgb(0x000000, 0.38), rgb(WHITE, 1.0), rgb(WHITE, 0.45)),
        None => (th.fill, th.fg, th.fg3),
    };
    c.fill_circle(cx, cy, r, fill);
    if day.is_none() {
        c.stroke_arc(cx, cy, r - 0.5, 0.0, 360.0, 1.0, th.sep);
    }
    let big = r >= 70.0;
    for i in 0..60 {
        let hour = i % 5 == 0;
        if !hour && r < 40.0 {
            continue;
        }
        let a = (i as f32 * 6.0 - 90.0).to_radians();
        let (sn, cs) = a.sin_cos();
        let (r0, wdt, col) = if hour { (r * 0.86, (r * 0.028).max(1.6), ink) } else { (r * 0.92, (r * 0.010).max(0.8), ink2) };
        let r1 = r * 0.96;
        c.line(cx + cs * r0, cy + sn * r0, cx + cs * r1, cy + sn * r1, wdt, col);
    }
    if big {
        for (i, n) in ["12", "3", "6", "9"].iter().enumerate() {
            let a = (i as f32 * 90.0 - 90.0).to_radians();
            let rr = r * 0.70;
            let (px, py) = (cx + a.cos() * rr, cy + a.sin() * rr);
            let z = r * 0.16;
            c.text(n, R::new(px - z, py - z * 0.7, 2.0 * z, z * 1.4), &Text::new(z, 500, ink).center());
        }
    }
    let hand = |c: &mut dyn Canvas, deg: f32, len: f32, wd: f32, col: Color, tail: f32| {
        let a = (deg - 90.0).to_radians();
        let (sn, cs) = a.sin_cos();
        c.line(cx - cs * tail, cy - sn * tail, cx + cs * len, cy + sn * len, wd, col);
    };
    let hd = (h % 12) as f32 * 30.0 + m as f32 * 0.5;
    let md = m as f32 * 6.0 + s.unwrap_or(0) as f32 * 0.1;
    hand(c, hd, r * 0.50, (r * 0.065).max(2.4), ink, 0.0);
    hand(c, md, r * 0.78, (r * 0.045).max(1.8), ink, 0.0);
    c.fill_circle(cx, cy, (r * 0.055).max(2.5), ink);
    if let Some(sv) = s {
        let acc = th.accent;
        hand(c, sv as f32 * 6.0, r * 0.86, (r * 0.016).max(1.0), acc, r * 0.16);
        c.fill_circle(cx, cy, (r * 0.03).max(1.6), acc);
    }
}


// ---------------------------------------------------------------------------------------------
// Date & calendar
// ---------------------------------------------------------------------------------------------

/// Month grid in `a`. `font` is the day-number size.
pub(crate) fn month_grid(c: &mut dyn Canvas, th: &Theme, a: R, y: i32, m: u32, today: u32, monday: bool, font: f32, others: bool) {
    let heads = if monday { ["M", "T", "W", "T", "F", "S", "S"] } else { ["S", "M", "T", "W", "T", "F", "S"] };
    let cw = a.w / 7.0;
    let hh = (font * 1.45).round();
    for (i, hd) in heads.iter().enumerate() {
        let weekend = if monday { i >= 5 } else { i == 0 || i == 6 };
        c.text(hd, R::new(a.x + i as f32 * cw, a.y, cw, hh), &Text::new(font * 0.82, 600, if weekend { th.fg3 } else { th.fg2 }).center());
    }
    let first = cal::weekday(y, m, 1);
    let offset = if monday { (first + 6) % 7 } else { first } as i32;
    let dim = cal::days_in_month(y, m) as i32;
    let rows = ((offset + dim + 6) / 7).max(5);
    let rh = (a.h - hh) / rows as f32;
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let pdim = cal::days_in_month(py, pm) as i32;
    for cell in 0..rows * 7 {
        let day = cell - offset + 1;
        let col = (cell % 7) as f32;
        let row = (cell / 7) as f32;
        let r = R::new(a.x + col * cw, a.y + hh + row * rh, cw, rh);
        let weekend = if monday { col >= 5.0 } else { col == 0.0 || col == 6.0 };
        if day < 1 || day > dim {
            if others {
                let n = if day < 1 { pdim + day } else { day - dim };
                c.text(&n.to_string(), r, &Text::new(font, 400, mul_alpha(th.fg3, 0.6)).center());
            }
            continue;
        }
        let is_today = day as u32 == today;
        if is_today {
            let rr = (cw.min(rh) * 0.44).max(font * 0.8);
            c.fill_circle(r.cx(), r.cy(), rr, th.accent);
        }
        let colr = if is_today { rgb(WHITE, 1.0) } else if weekend { th.fg2 } else { th.fg };
        c.text(&day.to_string(), r, &Text::new(font, if is_today { 700 } else { 500 }, colr).center());
    }
}

fn date(c: &mut dyn Canvas, x: &Cx) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let wd = cal::WEEKDAYS[d.now.weekday as usize % 7].to_uppercase();
    let month = month_name(d.now.month);
    let week = cal::iso_week(d.now.year, d.now.month.max(1), d.now.day.max(1));
    let days_in_year = if cal::is_leap(d.now.year) { 366 } else { 365 };
    match x.size {
        Size::Small | Size::Medium => {
            label(c, &wd, R::new(PAD, 14.0, 140.0, 18.0), th.accent);
            c.text(&d.now.day.to_string(), R::new(PAD - 3.0, 28.0, 140.0, 80.0), &Text::new(72.0, 300, th.fg));
            c.text(month, R::new(PAD, 106.0, 140.0, 20.0), &Text::new(15.5, 600, th.fg));
            c.text(&format!("{} · Week {}", d.now.year, week), R::new(PAD, 126.0, 140.0, 18.0), &Text::new(12.5, 400, th.fg2));
            if x.size == Size::Medium {
                let a = R::new(170.0, 22.0, w - 170.0 - PAD, 60.0);
                let cw = a.w / 7.0;
                let monday = !x.cfg.week_start.eq_ignore_ascii_case("sunday");
                let wd_now = d.now.weekday as i32;
                let start_off = if monday { (wd_now + 6) % 7 } else { wd_now };
                let base = d.now.abs_minutes() / 1440 - start_off as i64;
                for i in 0..7 {
                    let (_, _, dd) = cal::civil_from_days(base + i as i64);
                    let wdi = (if monday { i + 1 } else { i }) % 7;
                    let cx = a.x + cw * (i as f32 + 0.5);
                    c.text(&cal::WEEKDAYS[wdi as usize][..1], R::new(cx - cw / 2.0, a.y, cw, 16.0), &Text::new(11.0, 600, th.fg3).center());
                    let today = i == start_off;
                    if today {
                        c.fill_circle(cx, a.y + 36.0, 14.0, th.accent);
                    }
                    c.text(&dd.to_string(), R::new(cx - cw / 2.0, a.y + 24.0, cw, 24.0), &Text::new(14.5, if today { 700 } else { 500 }, if today { rgb(WHITE, 1.0) } else { th.fg }).center());
                }
                let doy = d.now.day_of_year();
                c.text(&format!("Day {} of {}", doy, days_in_year), R::new(a.x + 4.0, 96.0, a.w, 18.0), &Text::new(13.0, 600, th.fg));
                bar(c, R::new(a.x + 4.0, 120.0, a.w - 8.0, 6.0), doy as f32 / days_in_year as f32, th.accent, th.track);
                c.text(&format!("{}% of {}", doy * 100 / days_in_year, d.now.year), R::new(a.x + 4.0, 130.0, a.w - 8.0, 16.0), &Text::new(11.5, 400, th.fg3));
            }
        }
        Size::Large => {
            label(c, &wd, R::new(PAD, 18.0, 200.0, 18.0), th.accent);
            c.text(&format!("{} {}", d.now.day, month), R::new(PAD - 1.0, 36.0, w - 2.0 * PAD, 40.0), &Text::new(32.0, 300, th.fg));
            c.text(&format!("{} · Week {}", d.now.year, week), R::new(PAD, 76.0, w - 2.0 * PAD, 18.0), &Text::new(13.0, 400, th.fg2));
            c.line(PAD, 104.0, w - PAD, 104.0, 1.0, th.sep);
            let monday = !x.cfg.week_start.eq_ignore_ascii_case("sunday");
            month_grid(c, th, R::new(10.0, 114.0, w - 20.0, 218.0), d.now.year, d.now.month, d.now.day, monday, 13.5, true);
        }
    }
}


// ---------------------------------------------------------------------------------------------
// Weather
// ---------------------------------------------------------------------------------------------

pub(crate) fn weather_icon(c: &mut dyn Canvas, sky: Sky, day: bool, x: f32, y: f32, s: f32, th: &Theme) {
    let sun = rgb(0xFFC83D, 1.0);
    let cloud = if th.dark { rgb(0xF2F5FA, 1.0) } else { rgb(0xAEB9CA, 1.0) };
    let cloud_shade = if th.dark { rgb(0xBAC4D3, 1.0) } else { rgb(0x8796AC, 1.0) };
    let k = s / 64.0;
    let sun_at = |c: &mut dyn Canvas, cx: f32, cy: f32, r: f32| {
        if day {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::PI / 4.0;
                let (sn, cs) = a.sin_cos();
                c.line(cx + cs * r * 1.38, cy + sn * r * 1.38, cx + cs * r * 1.72, cy + sn * r * 1.72, 3.2 * k, sun);
            }
            c.fill_circle(cx, cy, r, sun);
        } else {
            g::moon(c, cx, cy, r * 2.6, rgb(0xEDE7C9, 1.0));
        }
    };
    let cloud_at = |c: &mut dyn Canvas, cx: f32, cy: f32, sc: f32, col: Color| {
        let u = k * sc;
        c.fill_circle(cx - 10.0 * u, cy + 2.0 * u, 10.0 * u, col);
        c.fill_circle(cx + 3.0 * u, cy - 5.0 * u, 14.0 * u, col);
        c.fill_circle(cx + 15.0 * u, cy + 4.0 * u, 9.0 * u, col);
        c.fill_rrect(R::new(cx - 20.0 * u, cy + 2.0 * u, 44.0 * u, 11.0 * u), 5.5 * u, col);
    };
    let cx = x + s / 2.0;
    let cy = y + s / 2.0;
    match sky {
        Sky::Clear => sun_at(c, cx, cy, 13.0 * k),
        Sky::PartlyCloudy => {
            sun_at(c, cx - 8.0 * k, cy - 8.0 * k, 11.0 * k);
            cloud_at(c, cx + 4.0 * k, cy + 8.0 * k, 0.95, cloud);
        }
        Sky::Cloudy => {
            cloud_at(c, cx + 8.0 * k, cy - 6.0 * k, 0.75, cloud_shade);
            cloud_at(c, cx - 2.0 * k, cy + 6.0 * k, 1.0, cloud);
        }
        Sky::Fog => {
            cloud_at(c, cx, cy - 6.0 * k, 0.95, cloud_shade);
            for i in 0..3 {
                let yy = cy + (12.0 + i as f32 * 7.0) * k;
                c.line(cx - 20.0 * k, yy, cx + 20.0 * k, yy, 3.0 * k, with_alpha(cloud, 0.8));
            }
        }
        Sky::Drizzle | Sky::Rain | Sky::Storm => {
            let drop = rgb(0x5AB8FF, 1.0);
            let n = if sky == Sky::Drizzle { 3 } else { 4 };
            for i in 0..n {
                let xx = cx - 14.0 * k + i as f32 * (28.0 / (n - 1) as f32) * k;
                let len = if sky == Sky::Drizzle { 5.0 } else { 9.0 };
                c.line(xx, cy + 14.0 * k, xx - 3.0 * k, cy + (14.0 + len) * k, 3.0 * k, drop);
            }
            cloud_at(c, cx, cy - 6.0 * k, 1.0, if sky == Sky::Storm { cloud_shade } else { cloud });
            if sky == Sky::Storm {
                g::bolt(c, cx + 1.0 * k, cy + 18.0 * k, 26.0 * k, rgb(0xFFD60A, 1.0));
            }
        }
        Sky::Snow => {
            cloud_at(c, cx, cy - 6.0 * k, 1.0, cloud);
            for i in 0..3 {
                let xx = cx - 12.0 * k + i as f32 * 12.0 * k;
                c.fill_circle(xx, cy + 18.0 * k + (i % 2) as f32 * 5.0 * k, 2.6 * k, cloud);
            }
        }
    }
}

pub(crate) fn fmt_temp(t: f32) -> String {
    if t.is_finite() {
        let v = t.round() as i32;
        if v < 0 {
            format!("−{}°", -v)
        } else {
            format!("{}°", v)
        }
    } else {
        "–".into()
    }
}



// ---------------------------------------------------------------------------------------------
// System stats
// ---------------------------------------------------------------------------------------------

pub(crate) fn spark(c: &mut dyn Canvas, a: R, vals: &[f32], max: f32, col: Color, fill: bool) {
    if vals.len() < 2 {
        return;
    }
    let n = vals.len();
    let pts: Vec<(f32, f32)> = vals
        .iter()
        .enumerate()
        .map(|(i, v)| (a.x + a.w * i as f32 / (n - 1) as f32, a.bottom() - a.h * (v / max.max(1e-6)).clamp(0.0, 1.0)))
        .collect();
    if fill {
        let mut poly = pts.clone();
        poly.push((a.right(), a.bottom()));
        poly.push((a.x, a.bottom()));
        c.fill_poly(&poly, with_alpha(col, 0.16));
    }
    c.stroke_poly(&pts, 2.0, col, false);
}


// ---------------------------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------------------------






// ---------------------------------------------------------------------------------------------
// Battery
// ---------------------------------------------------------------------------------------------




// ---------------------------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------------------------

/// bytes/s -> ("12.4", "Mb/s")
pub fn fmt_rate(bps: f64) -> (String, &'static str) {
    let b = bps.max(0.0) * 8.0;
    if b >= 1e9 {
        (format!("{:.1}", b / 1e9), "Gb/s")
    } else if b >= 1e8 {
        (format!("{:.0}", b / 1e6), "Mb/s")
    } else if b >= 1e6 {
        (format!("{:.1}", b / 1e6), "Mb/s")
    } else {
        (format!("{:.0}", b / 1e3), "kb/s")
    }
}

pub(crate) fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

fn rate_row(c: &mut dyn Canvas, th: &Theme, x: f32, y: f32, up: bool, bps: f64, size: f32) {
    let col = if up { rgb(GREEN, 1.0) } else { th.accent };
    let (v, u) = fmt_rate(bps);
    if up {
        g::arrow_up(c, x + 8.0, y + size * 0.62, size * 0.55, col);
    } else {
        g::arrow_down(c, x + 8.0, y + size * 0.62, size * 0.55, col);
    }
    num_unit(c, x + 22.0, y, &v, size, 300, th.fg, u, size * 0.40, th.fg2);
    c.text(if up { "Upload" } else { "Download" }, R::new(x + 22.0, y + size * 1.2, 120.0, 14.0), &Text::new(11.0, 500, th.fg3));
}

fn network(c: &mut dyn Canvas, x: &Cx) {
    let (n, th, w) = (&x.d.net, &x.th, x.w);
    let header = |c: &mut dyn Canvas, wdt: f32| {
        g::network(c, PAD + 8.0, 22.0, 17.0, th.fg2);
        c.text("Network", R::new(PAD + 22.0, 13.0, wdt, 18.0), &Text::new(13.0, 600, th.fg2));
    };
    let chart = |c: &mut dyn Canvas, a: R| {
        let max = n.down_hist.iter().chain(n.up_hist.iter()).cloned().fold(125_000.0f32, f32::max); // >= 1 Mb/s
        for k in 0..3 {
            let y = a.y + a.h * k as f32 / 2.0;
            c.line(a.x, y, a.right(), y, 1.0, th.sep);
        }
        spark(c, a, &n.up_hist, max, rgb(GREEN, 1.0), true);
        spark(c, a, &n.down_hist, max, th.accent, true);
    };
    match x.size {
        Size::Small => {
            header(c, 110.0);
            rate_row(c, th, PAD - 4.0, 40.0, false, n.down_bps, 30.0);
            rate_row(c, th, PAD - 4.0, 94.0, true, n.up_bps, 30.0);
        }
        Size::Medium => {
            header(c, 120.0);
            rate_row(c, th, PAD - 4.0, 40.0, false, n.down_bps, 30.0);
            rate_row(c, th, PAD - 4.0, 94.0, true, n.up_bps, 30.0);
            chart(c, R::new(176.0, 24.0, w - 176.0 - PAD, 118.0));
        }
        Size::Large => {
            header(c, 200.0);
            if !n.name.is_empty() {
                c.text(&n.name, R::new(w / 2.0, 13.0, w / 2.0 - PAD, 18.0), &Text::new(12.0, 400, th.fg3).end());
            }
            rate_row(c, th, PAD - 4.0, 42.0, false, n.down_bps, 36.0);
            rate_row(c, th, w / 2.0, 42.0, true, n.up_bps, 36.0);
            chart(c, R::new(PAD, 126.0, w - 2.0 * PAD, 156.0));
            c.text(
                &format!("This session  ↓ {}   ↑ {}", fmt_bytes(n.session_down), fmt_bytes(n.session_up)),
                R::new(PAD, 302.0, w - 2.0 * PAD, 20.0),
                &Text::new(12.5, 500, th.fg2),
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// To-do
// ---------------------------------------------------------------------------------------------



// ---------------------------------------------------------------------------------------------
// Countdown
// ---------------------------------------------------------------------------------------------


// ---------------------------------------------------------------------------------------------
// Timer / Pomodoro
// ---------------------------------------------------------------------------------------------

fn timer(c: &mut dyn Canvas, x: &Cx) {
    let (cfg, t, th, w) = (x.cfg, &x.d.timer, &x.th, x.w);
    let pomodoro = cfg.mode != "timer";
    let total = if t.total_s > 0 { t.total_s } else { cfg.minutes * 60 };
    let rem = if t.total_s > 0 { t.remaining_s } else { total };
    let frac = if total > 0 { rem as f32 / total as f32 } else { 0.0 };
    let col = if t.on_break { rgb(GREEN, 1.0) } else { th.accent };
    let time = format!("{:02}:{:02}", rem / 60, rem % 60);
    let phase = if !pomodoro { "TIMER" } else if t.on_break { "BREAK" } else { "FOCUS" };
    let tg = targets(cfg, x.d);
    let btn = |c: &mut dyn Canvas, r: R, a: Action, big: bool| {
        let hov = hovered(x.d, &tg, a);
        match a {
            Action::TimerStartPause => {
                if r.w > r.h + 4.0 {
                    c.fill_rrect(r, r.h / 2.0, if hov { mix(col, rgb(WHITE, 1.0), 0.12) } else { col });
                    let lbl = if t.running { "Pause" } else if rem < total { "Resume" } else { "Start" };
                    let lw = c.measure(lbl, 14.0, 600);
                    let gx = r.cx() - (lw + 22.0) / 2.0 + 7.0;
                    if t.running {
                        g::pause(c, gx, r.cy(), 16.0, rgb(WHITE, 1.0));
                    } else {
                        g::play(c, gx, r.cy(), 16.0, rgb(WHITE, 1.0));
                    }
                    c.text(lbl, R::new(gx + 13.0, r.y, lw + 4.0, r.h), &Text::new(14.0, 600, rgb(WHITE, 1.0)));
                } else {
                    round_btn(c, r, if hov { mix(col, rgb(WHITE, 1.0), 0.12) } else { col });
                    if t.running {
                        g::pause(c, r.cx(), r.cy(), r.w * 0.55, rgb(WHITE, 1.0));
                    } else {
                        g::play(c, r.cx() + 1.0, r.cy(), r.w * 0.55, rgb(WHITE, 1.0));
                    }
                }
            }
            Action::TimerReset => {
                round_btn(c, r, if hov { mul_alpha(th.fill, 1.8) } else { th.fill });
                g::reset(c, r.cx(), r.cy(), r.w * if big { 0.5 } else { 0.62 }, th.fg);
            }
            _ => {
                round_btn(c, r, if hov { mul_alpha(th.fill, 1.8) } else { th.fill });
                g::skip(c, r.cx(), r.cy(), r.w * 0.5, th.fg, 1.0);
            }
        }
    };
    let dots = |c: &mut dyn Canvas, x0: f32, y: f32, center: bool| {
        if !pomodoro {
            return;
        }
        let n = 4;
        let filled = (t.done % 4) as usize;
        let total_w = n as f32 * 8.0 + (n - 1) as f32 * 8.0;
        let sx = if center { x0 - total_w / 2.0 } else { x0 };
        for i in 0..n {
            let cx = sx + 4.0 + i as f32 * 16.0;
            if i < filled {
                c.fill_circle(cx, y, 4.0, th.accent);
            } else {
                c.stroke_arc(cx, y, 3.5, 0.0, 360.0, 1.4, th.fg3);
            }
        }
    };
    match x.size {
        Size::Small => {
            let (cx, cy) = (w / 2.0, 72.0);
            ring(c, cx, cy, 50.0, 7.0, frac, col, th.track);
            c.text(&time, R::new(cx - 46.0, cy - 20.0, 92.0, 34.0), &Text::new(27.0, 300, th.fg).center());
            c.text(phase, R::new(cx - 46.0, cy + 12.0, 92.0, 16.0), &Text::new(10.5, 700, th.fg2).center());
            for (r, a) in timer_btns(x.size, w, pomodoro) {
                btn(c, r, a, false);
            }
            if pomodoro {
                dots(c, w / 2.0, 140.0, true);
            }
        }
        Size::Medium => {
            let (cx, cy) = (PAD + 62.0, 82.0);
            ring(c, cx, cy, 60.0, 8.0, frac, col, th.track);
            c.text(&time, R::new(cx - 54.0, cy - 22.0, 108.0, 38.0), &Text::new(31.0, 300, th.fg).center());
            c.text(phase, R::new(cx - 54.0, cy + 14.0, 108.0, 16.0), &Text::new(10.5, 700, th.fg2).center());
            let rx = 168.0;
            let title = if !pomodoro { "Timer" } else if t.on_break { "Break" } else { "Focus" };
            c.text(title, R::new(rx, 20.0, w - rx - PAD, 24.0), &Text::new(18.0, 600, th.fg));
            let sub = if pomodoro { format!("{} min focus · {} min break", cfg.minutes, cfg.break_minutes) } else { format!("{} minutes", cfg.minutes) };
            c.text(&sub, R::new(rx, 44.0, w - rx - PAD, 18.0), &Text::new(12.5, 400, th.fg2));
            dots(c, rx, 80.0, false);
            for (r, a) in timer_btns(x.size, w, pomodoro) {
                btn(c, r, a, false);
            }
        }
        Size::Large => {
            let (cx, cy) = (w / 2.0, 144.0);
            ring(c, cx, cy, 110.0, 12.0, frac, col, th.track);
            c.text(phase, R::new(cx - 90.0, cy - 52.0, 180.0, 18.0), &Text::new(12.0, 700, col).center());
            c.text(&time, R::new(cx - 96.0, cy - 34.0, 192.0, 70.0), &Text::new(58.0, 200, th.fg).center());
            let sub = if pomodoro { format!("{} done today", t.done) } else { format!("{} min", cfg.minutes) };
            c.text(&sub, R::new(cx - 90.0, cy + 36.0, 180.0, 18.0), &Text::new(12.5, 500, th.fg2).center());
            dots(c, cx, 272.0, true);
            for (r, a) in timer_btns(x.size, w, pomodoro) {
                btn(c, r, a, true);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// World clocks
// ---------------------------------------------------------------------------------------------





// ---------------------------------------------------------------------------------------------
// Photo, quote, launcher, disks, toggles, notes
// ---------------------------------------------------------------------------------------------


fn quote(c: &mut dyn Canvas, x: &Cx) {
    let (th, w, h) = (&x.th, x.w, x.h);
    let (q, who) = super::quotes::for_day(x.d.now.day_of_year());
    match x.size {
        Size::Small => {
            g::quote(c, PAD, 16.0, 16.0, th.accent);
            c.text(q, R::new(PAD, 38.0, w - 2.0 * PAD, 92.0), &Text::new(13.5, 600, th.fg).wrap().valign(Align::Center));
            c.text(&format!("— {who}"), R::new(PAD, h - 32.0, w - 2.0 * PAD, 18.0), &Text::new(11.5, 500, th.fg2));
        }
        Size::Medium => {
            g::quote(c, PAD, 16.0, 18.0, th.accent);
            c.text(q, R::new(PAD, 40.0, w - 2.0 * PAD, 84.0), &Text::new(17.0, 500, th.fg).wrap().valign(Align::Center));
            c.text(&format!("— {who}"), R::new(PAD, h - 34.0, w - 2.0 * PAD, 18.0), &Text::new(12.5, 500, th.fg2));
        }
        Size::Large => {
            g::quote(c, PAD, 24.0, 30.0, th.accent);
            c.text(q, R::new(PAD, 70.0, w - 2.0 * PAD, 210.0), &Text::new(25.0, 300, th.fg).wrap().valign(Align::Center));
            c.text(&format!("— {who}"), R::new(PAD, h - 48.0, w - 2.0 * PAD, 22.0), &Text::new(14.5, 600, th.fg2));
        }
    }
}

fn launcher(c: &mut dyn Canvas, x: &Cx) {
    let (cfg, d, th) = (x.cfg, x.d, &x.th);
    if cfg.items.is_empty() {
        g::apps(c, x.w / 2.0, x.h / 2.0 - 14.0, 34.0, th.fg3);
        c.text("Add apps in Widget settings", R::new(8.0, x.h / 2.0 + 10.0, x.w - 16.0, 20.0), &Text::new(13.0, 500, th.fg2).center());
        return;
    }
    let tg = targets(cfg, d);
    let (icon, labels) = match x.size {
        Size::Small => (50.0, false),
        Size::Medium => (40.0, true),
        Size::Large => (52.0, true),
    };
    let n = cfg.items.len().min(launcher_max(x.size));
    for (i, it) in cfg.items.iter().take(n).enumerate() {
        let cell = launcher_cell(x.size, i, n);
        if hovered(d, &tg, Action::Launch(i)) {
            c.fill_rrect(cell.inset(3.0), 14.0, hover_fill(th));
        }
        let iy = if labels { cell.y + (cell.h - icon - 18.0) / 2.0 } else { cell.y + (cell.h - icon) / 2.0 };
        let ir = R::new(cell.x + (cell.w - icon) / 2.0, iy, icon, icon);
        let loaded = d.icons.get(i).copied().unwrap_or(false);
        if !(loaded && c.image(IMG_ICON0 + i, ir, 1.0)) {
            c.fill_rrect_grad(ir, icon * 0.24, (ir.x, ir.y), (ir.x, ir.bottom()), mix(th.accent, rgb(WHITE, 1.0), 0.15), mix(th.accent, rgb(0x000000, 1.0), 0.25));
            let ch: String = it.name.chars().next().unwrap_or('?').to_uppercase().collect();
            c.text(&ch, ir, &Text::new(icon * 0.45, 600, rgb(WHITE, 1.0)).center());
        }
        if labels {
            let name = if it.name.is_empty() { file_stem(&it.path) } else { it.name.clone() };
            c.text(&name, R::new(cell.x + 2.0, ir.bottom() + 3.0, cell.w - 4.0, 16.0), &Text::new(11.5, 500, th.fg).center());
        }
    }
}

fn disks(c: &mut dyn Canvas, x: &Cx) {
    let (ds, th, w) = (&x.d.disks, &x.th, x.w);
    g::drive(c, PAD + 8.0, 22.0, 18.0, th.fg2);
    c.text("Drives", R::new(PAD + 22.0, 13.0, 120.0, 18.0), &Text::new(13.0, 600, th.fg2));
    if ds.is_empty() {
        c.text("No drives found", R::new(PAD, 50.0, w - 2.0 * PAD, 20.0), &Text::new(13.0, 500, th.fg3));
        return;
    }
    let (max, y0, rh) = match x.size {
        Size::Small => (2, 42.0, 54.0),
        Size::Medium => (3, 40.0, 40.0),
        Size::Large => (7, 46.0, 41.0),
    };
    for (i, dk) in ds.iter().take(max).enumerate() {
        let y = y0 + i as f32 * rh;
        let used = if dk.total_gb > 0.0 { 1.0 - dk.free_gb / dk.total_gb } else { 0.0 };
        let col = if used >= 0.9 { rgb(ORANGE, 1.0) } else { th.accent };
        let name = if x.size == Size::Small || dk.label.is_empty() { dk.letter.clone() } else { format!("{}  {}", dk.letter, dk.label) };
        let free = |g: f32| if g >= 1000.0 { format!("{:.1} TB", g / 1000.0) } else { format!("{:.0} GB", g) };
        if x.size == Size::Small {
            c.text(&name, R::new(PAD, y, 60.0, 20.0), &Text::new(15.0, 600, th.fg));
            c.text(&format!("{} free", free(dk.free_gb)), R::new(PAD + 30.0, y, w - 2.0 * PAD - 30.0, 20.0), &Text::new(12.0, 500, th.fg2).end());
            bar(c, R::new(PAD, y + 26.0, w - 2.0 * PAD, 6.0), used, col, th.track);
            c.text(&format!("of {}", free(dk.total_gb)), R::new(PAD, y + 34.0, w - 2.0 * PAD, 14.0), &Text::new(10.5, 400, th.fg3));
        } else {
            c.text(&name, R::new(PAD, y, 170.0, 18.0), &Text::new(13.5, 600, th.fg));
            c.text(&format!("{} free of {}", free(dk.free_gb), free(dk.total_gb)), R::new(w / 2.0 - 20.0, y, w / 2.0 - PAD + 20.0, 18.0), &Text::new(12.0, 500, th.fg2).end());
            bar(c, R::new(PAD, y + 22.0, w - 2.0 * PAD, 6.0), used, col, th.track);
        }
    }
}

fn tile(c: &mut dyn Canvas, th: &Theme, r: R, active: bool, hover: bool, glyph: &dyn Fn(&mut dyn Canvas, f32, f32, f32, Color), title: &str, state: &str, compact: bool) {
    let fill = if active { th.accent } else { th.fill };
    let fill = if hover { mix(fill, if th.dark { rgb(WHITE, 1.0) } else { rgb(0x000000, 1.0) }, 0.08) } else { fill };
    if compact {
        round_btn(c, r.inset(6.0), fill);
        glyph(c, r.cx(), r.cy(), 24.0, if active { rgb(WHITE, 1.0) } else { th.fg });
        return;
    }
    c.fill_rrect(r, 18.0, fill);
    let gc = R::new(r.x + 10.0, r.y + (if r.h > 70.0 { 12.0 } else { (r.h - 36.0) / 2.0 }), 36.0, 36.0);
    round_btn(c, gc, if active { rgb(WHITE, 0.95) } else { th.fill });
    glyph(c, gc.cx(), gc.cy(), 20.0, if active { th.accent } else { th.fg });
    let txt = if active { rgb(WHITE, 1.0) } else { th.fg };
    let sub = if active { rgb(WHITE, 0.75) } else { th.fg2 };
    if r.h > 70.0 {
        c.text(title, R::new(r.x + 12.0, r.y + 52.0, r.w - 20.0, 18.0), &Text::new(13.5, 600, txt));
        c.text(state, R::new(r.x + 12.0, r.y + 68.0, r.w - 20.0, 16.0), &Text::new(11.5, 500, sub));
    } else {
        c.text(title, R::new(gc.right() + 10.0, r.y + r.h / 2.0 - 17.0, r.w - 60.0, 18.0), &Text::new(13.0, 600, txt));
        c.text(state, R::new(gc.right() + 10.0, r.y + r.h / 2.0 + 1.0, r.w - 60.0, 16.0), &Text::new(11.5, 500, sub));
    }
}

fn toggles(c: &mut dyn Canvas, x: &Cx) {
    let (d, th, w) = (x.d, &x.th, x.w);
    let tg = toggles_layout(x.size, w);
    let hov = |a: Action| hovered(d, &tg, a);
    let vol = &d.volume;
    let compact = x.size == Size::Small;
    for (r, a) in &tg {
        match a {
            Action::ToggleDark => tile(c, th, *r, d.dark_mode, hov(*a), &|c, x, y, s, col| g::moon(c, x, y, s, col), "Dark mode", if d.dark_mode { "On" } else { "Off" }, compact),
            Action::NightLight => tile(c, th, *r, false, hov(*a), &|c, x, y, s, col| g::night_light(c, x, y, s, col), "Night light", "Settings", compact),
            Action::Mute => tile(c, th, *r, vol.muted, hov(*a), &move |c, x, y, s, col| g::speaker(c, x, y, s, col, 2, vol.muted), if vol.muted { "Muted" } else { "Sound" }, if !vol.ok { "Unavailable" } else if vol.muted { "Tap to unmute" } else { "Tap to mute" }, compact),
            Action::Open(uri) if uri.contains("display") => tile(c, th, *r, false, hov(*a), &|c, x, y, s, col| g::gear(c, x, y, s, col), "Display", "Settings", compact),
            Action::Open(uri) => {
                c.fill_rrect(*r, r.h / 2.0, if hov(*a) { mul_alpha(th.fill, 1.8) } else { th.fill });
                let t = if uri.contains("sound") { "Sound settings" } else { "Personalise" };
                c.text(t, *r, &Text::new(12.5, 600, th.fg).center());
            }
            Action::Slider(_, track, _) => {
                let lvl = if vol.ok { vol.level } else { 0.0 };
                if x.size == Size::Medium {
                    c.text("Volume", R::new(194.0, 22.0, 80.0, 18.0), &Text::new(13.0, 600, th.fg));
                    c.text(&format!("{}%", (lvl * 100.0).round() as i32), R::new(w - PAD - 60.0, 22.0, 60.0, 18.0), &Text::new(12.5, 500, th.fg2).end());
                } else {
                    c.text("Volume", R::new(PAD, 214.0, 80.0, 18.0), &Text::new(13.0, 600, th.fg));
                    c.text(&format!("{}%", (lvl * 100.0).round() as i32), R::new(w - PAD - 60.0, 214.0, 60.0, 18.0), &Text::new(12.5, 500, th.fg2).end());
                    g::speaker(c, PAD + 10.0, track.cy(), 16.0, th.fg2, 0, false);
                    g::speaker(c, w - PAD - 10.0, track.cy(), 16.0, th.fg2, 3, false);
                }
                bar(c, *track, lvl, if vol.muted { th.fg3 } else { th.accent }, th.track);
                let kx = track.x + track.w * lvl.clamp(0.0, 1.0);
                c.fill_circle(kx, track.cy(), 9.0, rgb(WHITE, 1.0));
                c.stroke_arc(kx, track.cy(), 9.0, 0.0, 360.0, 1.0, rgb(0x000000, 0.18));
            }
            _ => {}
        }
    }
    if x.size == Size::Medium {
        c.line(176.0, PAD + 4.0, 176.0, x.h - PAD - 4.0, 1.0, th.sep);
    }
}

