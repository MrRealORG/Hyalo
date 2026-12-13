//! Interactive macOS Sonoma / iOS Liquid Glass Calendar & Focus Timer Hub under the Top Bar Clock.
//! 0% idle CPU when closed; real blurred wallpaper glass; smooth soft shadow; interactive day selection & focus presets.

use crate::core::{Backdrop, Style};
use danger_ui::gfx::{Canvas, Col, Weight};
use tiny_skia::PathBuilder;

pub const CAL_W: f32 = 320.0;
pub const CAL_H: f32 = 434.0;
pub const CAL_MARGIN: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalHit {
    PrevMonth,
    Today,
    NextMonth,
    Day(u32),
    Preset(u32), // minutes: 15, 25, 45
    FocusToggle,
    FocusReset,
}

#[derive(Clone, Debug)]
pub struct CalendarState {
    pub today_y: i32,
    pub today_m: u32, // 1..=12
    pub today_d: u32, // 1..=31
    pub view_y: i32,
    pub view_m: u32,
    pub selected: Option<(i32, u32, u32)>,
    pub time_big: String,
    pub date_sub: String,
    pub focus_secs: u32,
    pub focus_total: u32,
    pub focus_running: bool,
    pub world_clocks: Vec<(String, String)>,
    pub hover: Option<CalHit>,
}

impl Default for CalendarState {
    fn default() -> Self {
        CalendarState {
            today_y: 2026,
            today_m: 12,
            today_d: 5,
            view_y: 2026,
            view_m: 12,
            selected: None,
            time_big: "12:33 AM".into(),
            date_sub: "Saturday, December 5, 2026".into(),
            focus_secs: 25 * 60,
            focus_total: 25 * 60,
            focus_running: false,
            world_clocks: vec![("NYC".into(), "05:02 AM".into()), ("LON".into(), "10:02 AM".into()), ("TYO".into(), "07:02 PM".into())],
            hover: None,
        }
    }
}

impl CalendarState {
    pub fn prev_month(&mut self) {
        if self.view_m <= 1 {
            self.view_m = 12;
            self.view_y -= 1;
        } else {
            self.view_m -= 1;
        }
    }
    pub fn next_month(&mut self) {
        if self.view_m >= 12 {
            self.view_m = 1;
            self.view_y += 1;
        } else {
            self.view_m += 1;
        }
    }
    pub fn go_today(&mut self) {
        self.view_y = self.today_y;
        self.view_m = self.today_m;
        self.selected = None;
    }
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap(y) { 29 } else { 28 },
        _ => 30,
    }
}

/// Sakamoto's algorithm: 0 = Monday .. 6 = Sunday
pub fn first_weekday_mon0(y: i32, m: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = if m < 3 { y - 1 } else { y };
    let sun0 = (yy + yy / 4 - yy / 100 + yy / 400 + T[(m.saturating_sub(1) as usize) % 12] + 1).rem_euclid(7) as u32;
    (sun0 + 6) % 7
}

pub fn month_name(m: u32) -> &'static str {
    const NAMES: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    NAMES[(m.saturating_sub(1) as usize) % 12]
}

pub fn cal_hit(st: &CalendarState, mx: f32, my: f32) -> Option<CalHit> {
    let x = mx - CAL_MARGIN;
    let y = my - CAL_MARGIN;
    if x < 0.0 || y < 0.0 || x > CAL_W || y > CAL_H {
        return None;
    }
    // Top-right "Today" pill (y = 20..44)
    if y >= 18.0 && y <= 44.0 && x >= CAL_W - 76.0 && x <= CAL_W - 18.0 {
        return Some(CalHit::Today);
    }
    // Month navigation buttons (y = 84..112)
    if y >= 82.0 && y <= 112.0 {
        if x >= CAL_W - 72.0 && x < CAL_W - 44.0 {
            return Some(CalHit::PrevMonth);
        }
        if x >= CAL_W - 42.0 && x <= CAL_W - 14.0 {
            return Some(CalHit::NextMonth);
        }
    }
    // Calendar day cells (y = 136..298)
    let gx = 16.0;
    let cw = (CAL_W - 32.0) / 7.0;
    let row_h = 26.5;
    if x >= gx && x <= CAL_W - 16.0 && y >= 134.0 && y <= 134.0 + 6.0 * row_h {
        let col = ((x - gx) / cw).floor() as i32;
        let row = ((y - 134.0) / row_h).floor() as i32;
        if (0..7).contains(&col) && (0..6).contains(&row) {
            let slot = (row * 7 + col) as usize;
            let first = first_weekday_mon0(st.view_y, st.view_m) as usize;
            let total = days_in_month(st.view_y, st.view_m) as usize;
            if slot >= first && slot < first + total {
                return Some(CalHit::Day((slot - first + 1) as u32));
            }
        }
    }
    // Focus card presets (y = 306..332)
    if y >= 352.0 && y <= 378.0 {
        for (i, mins) in [5u32, 15, 25, 45].iter().enumerate() {
            let px = CAL_W - 168.0 + i as f32 * 38.0;
            if x >= px && x <= px + 34.0 {
                return Some(CalHit::Preset(*mins));
            }
        }
    }
    // Focus controls (y = 338..372)
    if y >= 384.0 && y <= 418.0 {
        if x >= CAL_W - 122.0 && x < CAL_W - 56.0 {
            return Some(CalHit::FocusToggle);
        }
        if x >= CAL_W - 52.0 && x <= CAL_W - 22.0 {
            return Some(CalHit::FocusReset);
        }
    }
    None
}

fn center_txt(cv: &mut Canvas, x: f32, y: f32, w: f32, size: f32, wt: Weight, c: Col, s: &str) {
    let tw = cv.text_w(size, wt, s);
    let tx = x + ((w - tw) * 0.5).max(0.0);
    cv.text_fit(tx, y, size, wt, c, s, w);
}

fn draw_chevron(cv: &mut Canvas, cx: f32, cy: f32, left: bool, c: Col) {
    let dx = if left { 2.4 } else { -2.4 };
    let mut pb = PathBuilder::new();
    pb.move_to(cx + dx, cy - 3.8);
    pb.line_to(cx - dx, cy);
    pb.line_to(cx + dx, cy + 3.8);
    if let Some(p) = pb.finish() {
        cv.stroke_path(&p, 1.6, c);
    }
}

fn draw_play_icon(cv: &mut Canvas, cx: f32, cy: f32, c: Col) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 2.6, cy - 3.8);
    pb.line_to(cx - 2.6, cy + 3.8);
    pb.line_to(cx + 3.8, cy);
    pb.close();
    if let Some(p) = pb.finish() {
        cv.fill_path(&p, c);
    }
}

pub fn draw_calendar(cv: &mut Canvas, st: &CalendarState, style: Style, accent: Col, backdrop: Option<&Backdrop>) {
    let x = CAL_MARGIN;
    let y = CAL_MARGIN;
    let w = CAL_W;
    let h = CAL_H;
    let r = 22.0;
    let has_glass = backdrop.is_some();

    let (bg_top, bg_bot, rim, fg, fg2, fg_dim, card_bg, pill_bg) = match style {
        Style::Frost => (
            Col::rgb(0xF8F9FD).a(if has_glass { 0.36 } else { 0.92 }),
            Col::rgb(0xE9EDF5).a(if has_glass { 0.48 } else { 0.94 }),
            Col::white(0.55),
            Col::rgb(0x14161D),
            Col::rgb(0x525A6D),
            Col::rgb(0x525A6D).a(0.36),
            Col::black(0.05),
            Col::black(0.07),
        ),
        Style::Midnight => (
            Col::rgb(0x161722).a(if has_glass { 0.34 } else { 0.92 }),
            Col::rgb(0x0D0E15).a(if has_glass { 0.46 } else { 0.95 }),
            Col::white(0.28),
            Col::white(0.97),
            Col::white(0.60),
            Col::white(0.24),
            Col::white(0.065),
            Col::white(0.095),
        ),
        Style::Gallery => (
            Col::rgb(0x211D34).a(if has_glass { 0.26 } else { 0.90 }),
            Col::rgb(0x141224).a(if has_glass { 0.38 } else { 0.93 }),
            Col::white(0.34),
            Col::white(0.97),
            Col::white(0.64),
            Col::white(0.26),
            Col::white(0.075),
            Col::white(0.105),
        ),
    };

    // Smooth multi-ring macOS soft shadow (zero harsh outer box!)
    cv.soft_shadow(x, y, w, h, r, 14.0, 6.0, 0.34);

    if let Some(bd) = backdrop {
        cv.fill_rrect_pattern(x, y, w, h, r, &bd.img, bd.to_dev);
    }
    cv.fill_rrect_grad(x, y, w, h, r, &[(0.0, bg_top), (1.0, bg_bot)], false);
    // Subtle top-left ambient accent glow + liquid glass top sheen
    cv.glow(x + 64.0, y + 32.0, 96.0, accent.a(0.10));
    cv.fill_rrect_grad(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        34.0,
        r - 1.0,
        &[(0.0, Col::white(0.14)), (1.0, Col::white(0.0))],
        false,
    );
    cv.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, 1.0, rim);

    // Hero Time Header (split main digits + AM/PM for editorial typography)
    let (main_t, ampm) = if let Some((a, b)) = st.time_big.split_once(' ') {
        (a, Some(b))
    } else {
        (st.time_big.as_str(), None)
    };
    let mw = cv.text_w(29.0, Weight::Semibold, main_t);
    cv.text_fit(x + 20.0, y + 16.0, 29.0, Weight::Semibold, fg, main_t, w - 110.0);
    if let Some(ap) = ampm {
        cv.text_fit(x + 24.0 + mw, y + 28.0, 12.0, Weight::Semibold, fg2, ap, 34.0);
    }
    let sub_line = if let Some((sy, sm, sd)) = st.selected {
        format!("Selected · {} {}, {}", month_name(sm), sd, sy)
    } else {
        st.date_sub.clone()
    };
    cv.text_fit(x + 20.0, y + 51.0, 11.5, Weight::Regular, if st.selected.is_some() { accent } else { fg2 }, &sub_line, w - 40.0);

    // Top-right "Today" pill button
    let today_hov = st.hover == Some(CalHit::Today);
    let away = st.view_y != st.today_y || st.view_m != st.today_m || st.selected.is_some();
    let tbg = if today_hov {
        accent.a(0.90)
    } else if away {
        accent.a(0.24)
    } else {
        pill_bg
    };
    cv.fill_rrect(x + w - 74.0, y + 20.0, 54.0, 23.0, 11.5, tbg);
    cv.stroke_rrect(x + w - 73.5, y + 20.5, 53.0, 22.0, 11.0, 0.8, if away { accent.a(0.45) } else { fg.a(0.08) });
    center_txt(
        cv,
        x + w - 74.0,
        y + 25.5,
        54.0,
        10.5,
        Weight::Semibold,
        if today_hov { Col::white(0.98) } else if away { accent } else { fg2 },
        "Today",
    );

    // Subtle hairline divider
    cv.fill_rrect(x + 18.0, y + 73.0, w - 36.0, 1.0, 0.0, fg.a(0.09));

    // Month & Year header + crisp circular ‹ › vector buttons
    let my_lbl = format!("{} {}", month_name(st.view_m), st.view_y);
    cv.text_fit(x + 20.0, y + 88.0, 14.0, Weight::Semibold, fg, &my_lbl, w - 110.0);

    for (hit, bx, is_left) in [
        (CalHit::PrevMonth, w - 70.0, true),
        (CalHit::NextMonth, w - 40.0, false),
    ] {
        let hov = st.hover == Some(hit);
        let cx = x + bx + 12.0;
        let cy = y + 96.0;
        cv.fill_circle(cx, cy, 12.0, if hov { accent.a(0.85) } else { pill_bg });
        cv.stroke_circle(cx, cy, 11.5, 0.8, fg.a(0.09));
        draw_chevron(cv, cx, cy, is_left, if hov { Col::white(0.98) } else { fg });
    }

    // Weekday headers (Mo..Su, weekend tinted)
    const WDS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
    let gx = x + 16.0;
    let cw = (w - 32.0) / 7.0;
    for (c, wd) in WDS.iter().enumerate() {
        let col = if c >= 5 { accent.a(0.80) } else { fg2 };
        center_txt(cv, gx + c as f32 * cw, y + 116.0, cw, 10.5, Weight::Semibold, col, wd);
    }

    // Days grid (6 rows = 42 cells, including soft prev/next month overflow days)
    let first = first_weekday_mon0(st.view_y, st.view_m) as usize;
    let total = days_in_month(st.view_y, st.view_m) as usize;
    let (prev_y, prev_m) = if st.view_m <= 1 { (st.view_y - 1, 12) } else { (st.view_y, st.view_m - 1) };
    let prev_days = days_in_month(prev_y, prev_m) as usize;
    let row_h = 26.5;

    for slot in 0..42usize {
        let col = slot % 7;
        let row = slot / 7;
        let dx = gx + col as f32 * cw;
        let dy = y + 134.0 + row as f32 * row_h;
        let dcx = dx + cw * 0.5;
        let dcy = dy + 12.5;

        if slot < first {
            let d = prev_days - (first - 1 - slot);
            let ds = d.to_string();
            center_txt(cv, dx, dy + 6.5, cw, 11.0, Weight::Regular, fg_dim, &ds);
        } else if slot >= first + total {
            let d = slot - (first + total) + 1;
            let ds = d.to_string();
            center_txt(cv, dx, dy + 6.5, cw, 11.0, Weight::Regular, fg_dim, &ds);
        } else {
            let d = (slot - first + 1) as u32;
            let is_today = st.view_y == st.today_y && st.view_m == st.today_m && d == st.today_d;
            let is_sel = st.selected == Some((st.view_y, st.view_m, d));
            let is_hov = st.hover == Some(CalHit::Day(d));

            if is_today {
                cv.glow(dcx, dcy, 17.0, accent.a(0.32));
                cv.fill_circle(dcx, dcy, 11.5, accent.a(0.95));
            } else if is_sel {
                cv.fill_circle(dcx, dcy, 11.5, accent.a(0.22));
                cv.stroke_circle(dcx, dcy, 11.0, 1.3, accent.a(0.90));
            } else if is_hov {
                cv.fill_circle(dcx, dcy, 11.5, fg.a(0.12));
            }
            let ds = d.to_string();
            let tc = if is_today {
                Col::white(0.99)
            } else if is_sel {
                accent
            } else if col >= 5 {
                fg.a(0.84)
            } else {
                fg
            };
            center_txt(
                cv,
                dx,
                dy + 6.5,
                cw,
                11.5,
                if is_today || is_sel { Weight::Semibold } else { Weight::Regular },
                tc,
                &ds,
            );
        }
    }

    // World Clock Strip (y = 298..338)
    let wcx = x + 14.0;
    let wcy = y + 298.0;
    let wcw = w - 28.0;
    if !st.world_clocks.is_empty() {
        cv.fill_rrect(wcx, wcy, wcw, 38.0, 13.0, card_bg);
        cv.stroke_rrect(wcx + 0.5, wcy + 0.5, wcw - 1.0, 37.0, 13.0, 0.8, fg.a(0.09));
        let n = st.world_clocks.len().min(3) as f32;
        let cw_wc = wcw / n;
        for (i, (city, tm)) in st.world_clocks.iter().take(3).enumerate() {
            let bx = wcx + i as f32 * cw_wc;
            if i > 0 {
                cv.fill_rrect(bx, wcy + 8.0, 1.0, 22.0, 0.0, fg.a(0.08));
            }
            center_txt(cv, bx, wcy + 6.0, cw_wc, 9.0, Weight::Semibold, fg2, city);
            center_txt(cv, bx, wcy + 19.5, cw_wc, 10.5, Weight::Semibold, fg, tm);
        }
    }

    // Bottom Focus Timer Glass Card (y = 346..420)
    let fx = x + 14.0;
    let fy = y + 346.0;
    let fw = w - 28.0;
    let fh = 74.0;
    cv.fill_rrect(fx, fy, fw, fh, 14.0, card_bg);
    cv.stroke_rrect(fx + 0.5, fy + 0.5, fw - 1.0, fh - 1.0, 14.0, 0.9, fg.a(0.10));

    // Top row of Focus card: "FOCUS" label + quick presets (5m / 15m / 25m / 45m)
    cv.text_fit(fx + 12.0, fy + 11.0, 10.0, Weight::Semibold, fg2, "FOCUS", 68.0);
    for (i, mins) in [5u32, 15, 25, 45].iter().enumerate() {
        let px = x + w - 168.0 + i as f32 * 38.0;
        let py = fy + 8.0;
        let active = st.focus_total == mins * 60;
        let hov = st.hover == Some(CalHit::Preset(*mins));
        let pbg = if active {
            accent.a(0.26)
        } else if hov {
            fg.a(0.14)
        } else {
            fg.a(0.06)
        };
        cv.fill_rrect(px, py, 34.0, 20.0, 6.5, pbg);
        if active {
            cv.stroke_rrect(px + 0.5, py + 0.5, 33.0, 19.0, 6.5, 0.8, accent.a(0.55));
        }
        let lbl = format!("{mins}m");
        center_txt(cv, px, py + 4.5, 34.0, 9.5, Weight::Semibold, if active { accent } else { fg2 }, &lbl);
    }

    // Middle row: Big countdown + Play/Pause & Reset buttons
    let fm = st.focus_secs / 60;
    let fs = st.focus_secs % 60;
    let ftxt = format!("{fm:02}:{fs:02}");
    cv.text_fit(fx + 12.0, fy + 33.0, 21.0, Weight::Semibold, if st.focus_running { accent } else { fg }, &ftxt, 96.0);

    // Start / Pause pill button
    let thov = st.hover == Some(CalHit::FocusToggle);
    let tbx = x + w - 122.0;
    let tby = fy + 34.0;
    cv.fill_rrect(tbx, tby, 64.0, 26.0, 9.0, if st.focus_running || thov { accent.a(0.92) } else { fg.a(0.14) });
    if st.focus_running {
        cv.fill_rrect(tbx + 11.0, tby + 9.0, 2.4, 8.0, 0.8, Col::white(0.98));
        cv.fill_rrect(tbx + 15.2, tby + 9.0, 2.4, 8.0, 0.8, Col::white(0.98));
        cv.text_fit(tbx + 22.0, tby + 7.0, 11.0, Weight::Semibold, Col::white(0.98), "Pause", 40.0);
    } else {
        draw_play_icon(cv, tbx + 14.0, tby + 13.0, if thov { Col::white(0.98) } else { fg });
        cv.text_fit(tbx + 22.0, tby + 7.0, 11.0, Weight::Semibold, if thov { Col::white(0.98) } else { fg }, "Start", 40.0);
    }

    // Circular Reset button with crisp vector loop arrow
    let rhov = st.hover == Some(CalHit::FocusReset);
    let rcx = x + w - 37.0;
    let rcy = tby + 13.0;
    cv.fill_circle(rcx, rcy, 13.0, if rhov { fg.a(0.22) } else { fg.a(0.10) });
    cv.stroke_circle(rcx, rcy, 4.8, 1.4, fg2);
    cv.fill_rrect(rcx + 1.5, rcy - 5.5, 4.2, 4.2, 0.5, if rhov { fg.a(0.22) } else { card_bg });
    draw_play_icon(cv, rcx + 3.2, rcy - 3.6, fg2);

    // Bottom live progress bar along the base of the Focus card
    let prog = if st.focus_total > 0 {
        (st.focus_secs as f32 / st.focus_total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bar_x = fx + 12.0;
    let bar_y = fy + fh - 8.0;
    let bar_w = fw - 24.0;
    cv.fill_rrect(bar_x, bar_y, bar_w, 3.0, 1.5, fg.a(0.10));
    if prog > 0.01 {
        cv.fill_rrect(bar_x, bar_y, bar_w * prog, 3.0, 1.5, accent.a(0.88));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn december_2026_starts_on_tuesday() {
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(first_weekday_mon0(2026, 12), 1); // 0=Mon, 1=Tue
    }
}
