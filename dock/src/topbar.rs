//! Ultra-low-end macOS-style Liquid Glass Top Menu Bar (30px tall, 0% idle CPU, cached glass backdrop).
//!
//! Left:  Danger OS logo · Active App · Virtual Desktops pill (‹ Desktops › +)
//! Right: Media pill (⏮ ⏯ ⏭) · CPU % · RAM % · Snip icon · Battery capsule · Wi-Fi · Sound · Spotlight · Control Center · Focus Pill · Clock

use crate::core::{Backdrop, Style};
use danger_ui::gfx::{Canvas, Col, Weight};
use danger_ui::icons;
use tiny_skia::PathBuilder;

pub const TOPBAR_H: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopHit {
    DangerOSMenu,
    ActiveApp,
    PrevDesktop,
    TaskView,
    NextDesktop,
    NewDesktop,
    Settings,
    MediaPrev,
    MediaPlay,
    MediaNext,
    SysStats,
    Snip,
    Battery,
    Wifi,
    Sound,
    Spotlight,
    ControlCenter,
    FocusPill,
    Clock,
}

#[derive(Clone, Debug)]
pub struct TopBarState {
    pub width: f32,
    pub active_app: String,
    pub show_app: bool,
    pub show_desktops: bool,
    pub time_str: String,
    pub cpu_pct: Option<u8>,
    pub ram_pct: Option<u8>,
    pub show_media: bool,
    pub show_snip: bool,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub focus_pill: Option<String>,
    pub hover: Option<TopHit>,
}

impl Default for TopBarState {
    fn default() -> Self {
        TopBarState {
            width: 1920.0,
            active_app: "Desktop".into(),
            show_app: true,
            show_desktops: true,
            time_str: "Fri Dec 4  11:05 PM".into(),
            cpu_pct: Some(14),
            ram_pct: Some(46),
            show_media: true,
            show_snip: true,
            battery_pct: None,
            charging: false,
            focus_pill: None,
            hover: None,
        }
    }
}

struct Slot {
    hit: TopHit,
    x: f32,
    w: f32,
}

fn layout_slots(cv: &Canvas, st: &TopBarState) -> Vec<Slot> {
    let mut slots = Vec::with_capacity(20);
    // Left side
    let mut lx = 10.0;
    slots.push(Slot { hit: TopHit::DangerOSMenu, x: lx, w: 28.0 });
    lx += 32.0;

    if st.show_app {
        let app_w = (cv.text_w(12.5, Weight::Semibold, &st.active_app) + 16.0).clamp(56.0, 190.0);
        slots.push(Slot { hit: TopHit::ActiveApp, x: lx, w: app_w });
        lx += app_w + 8.0;
    }

    if st.show_desktops {
        slots.push(Slot { hit: TopHit::PrevDesktop, x: lx, w: 22.0 });
        lx += 22.0;
        let desk_w = cv.text_w(11.5, Weight::Semibold, "Desktops") + 14.0;
        slots.push(Slot { hit: TopHit::TaskView, x: lx, w: desk_w });
        lx += desk_w;
        slots.push(Slot { hit: TopHit::NextDesktop, x: lx, w: 22.0 });
        lx += 22.0;
        slots.push(Slot { hit: TopHit::NewDesktop, x: lx, w: 24.0 });
        lx += 28.0;
    }
    let left_end = lx + 6.0;

    // Right side (right-to-left)
    let mut rx = st.width - 10.0;
    let clk_w = (cv.text_w(12.0, Weight::Semibold, &st.time_str) + 18.0).max(118.0);
    rx -= clk_w;
    slots.push(Slot { hit: TopHit::Clock, x: rx, w: clk_w });
    rx -= 6.0;

    // Live Focus Timer pill (only when Focus Timer is running)
    if let Some(ref fp) = st.focus_pill {
        let fw = cv.text_w(11.0, Weight::Semibold, fp) + 24.0;
        if rx - fw > left_end {
            rx -= fw;
            slots.push(Slot { hit: TopHit::FocusPill, x: rx, w: fw });
            rx -= 6.0;
        }
    }

    for (hit, w) in [
        (TopHit::ControlCenter, 28.0),
        (TopHit::Spotlight, 26.0),
        (TopHit::Sound, 26.0),
        (TopHit::Wifi, 26.0),
    ] {
        rx -= w;
        slots.push(Slot { hit, x: rx, w });
        rx -= 2.0;
    }

    // Battery capsule + percentage (laptops)
    if let Some(pct) = st.battery_pct {
        let lbl = format!("{pct}%");
        let bw = cv.text_w(11.0, Weight::Semibold, &lbl) + 36.0;
        if rx - bw > left_end {
            rx -= bw;
            slots.push(Slot { hit: TopHit::Battery, x: rx, w: bw });
            rx -= 4.0;
        }
    }

    // Snip capture icon
    if st.show_snip && rx - 30.0 > left_end {
        rx -= 28.0;
        slots.push(Slot { hit: TopHit::Snip, x: rx, w: 28.0 });
        rx -= 6.0;
    }

    // Combined CPU / RAM compact glass pill
    if st.cpu_pct.is_some() || st.ram_pct.is_some() {
        let lbl = match (st.cpu_pct, st.ram_pct) {
            (Some(c), Some(r)) => format!("CPU {c}% · RAM {r}%"),
            (Some(c), None) => format!("CPU {c}%"),
            (None, Some(r)) => format!("RAM {r}%"),
            (None, None) => String::new(),
        };
        let rw = cv.text_w(10.5, Weight::Semibold, &lbl) + 28.0;
        if rx - rw > left_end {
            rx -= rw;
            slots.push(Slot { hit: TopHit::SysStats, x: rx, w: rw });
            rx -= 8.0;
        }
    }

    // Hardware media pill (⏮ ⏯ ⏭)
    if st.show_media && st.width >= 960.0 && rx - 82.0 > left_end {
        for (hit, w) in [
            (TopHit::MediaNext, 25.0),
            (TopHit::MediaPlay, 26.0),
            (TopHit::MediaPrev, 25.0),
        ] {
            rx -= w;
            slots.push(Slot { hit, x: rx, w });
        }
    }

    slots
}

pub fn topbar_hit(cv: &Canvas, st: &TopBarState, mx: f32, my: f32) -> Option<TopHit> {
    if my < 0.0 || my > TOPBAR_H {
        return None;
    }
    for s in layout_slots(cv, st) {
        if mx >= s.x && mx <= s.x + s.w {
            return Some(s.hit);
        }
    }
    None
}

fn center_txt(cv: &mut Canvas, x: f32, y: f32, w: f32, size: f32, wt: Weight, c: Col, s: &str) {
    let tw = cv.text_w(size, wt, s);
    let tx = x + ((w - tw) * 0.5).max(0.0);
    cv.text_fit(tx, y, size, wt, c, s, w);
}

fn draw_tri(cv: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, c: Col) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    pb.line_to(x2, y2);
    pb.close();
    if let Some(p) = pb.finish() {
        cv.fill_path(&p, c);
    }
}

fn draw_chevron(cv: &mut Canvas, cx: f32, cy: f32, left: bool, c: Col) {
    let dx = if left { 2.4 } else { -2.4 };
    let mut pb = PathBuilder::new();
    pb.move_to(cx + dx, cy - 3.6);
    pb.line_to(cx - dx, cy);
    pb.line_to(cx + dx, cy + 3.6);
    if let Some(p) = pb.finish() {
        cv.stroke_path(&p, 1.5, c);
    }
}

pub fn draw_topbar(cv: &mut Canvas, st: &TopBarState, style: Style, accent: Col, backdrop: Option<&Backdrop>) {
    let w = st.width;
    let h = TOPBAR_H;
    let cy = h * 0.5;
    let has_glass = backdrop.is_some();

    let (bg_top, bg_bot, rim, fg, fg2, pill_bg, hov_bg) = match style {
        Style::Frost => (
            Col::rgb(0xF6F7FB).a(if has_glass { 0.58 } else { 0.90 }),
            Col::rgb(0xEAECEF).a(if has_glass { 0.66 } else { 0.92 }),
            Col::black(0.10),
            Col::rgb(0x14161D),
            Col::rgb(0x454C5C),
            Col::black(0.055),
            Col::black(0.11),
        ),
        Style::Midnight => (
            Col::rgb(0x111218).a(if has_glass { 0.56 } else { 0.92 }),
            Col::rgb(0x0B0C11).a(if has_glass { 0.66 } else { 0.94 }),
            Col::white(0.12),
            Col::white(0.96),
            Col::white(0.76),
            Col::white(0.075),
            Col::white(0.16),
        ),
        Style::Gallery => (
            Col::rgb(0x1B192B).a(if has_glass { 0.48 } else { 0.88 }),
            Col::rgb(0x121120).a(if has_glass { 0.58 } else { 0.92 }),
            Col::white(0.16),
            Col::white(0.96),
            Col::white(0.78),
            Col::white(0.085),
            Col::white(0.17),
        ),
    };

    if let Some(bd) = backdrop {
        cv.fill_rrect_pattern(0.0, 0.0, w, h, 0.0, &bd.img, bd.to_dev);
    }
    cv.fill_rrect_grad(0.0, 0.0, w, h, 0.0, &[(0.0, bg_top), (1.0, bg_bot)], false);
    cv.fill_rrect(0.0, 0.0, w, 1.0, 0.0, Col::white(0.14));
    cv.fill_rrect(0.0, h - 1.0, w, 1.0, 0.0, rim);

    let slots = layout_slots(cv, st);

    if let (Some(first), Some(last)) = (
        slots.iter().find(|s| s.hit == TopHit::PrevDesktop),
        slots.iter().find(|s| s.hit == TopHit::NewDesktop),
    ) {
        let gw = (last.x + last.w) - first.x;
        cv.fill_rrect(first.x, 4.0, gw, h - 8.0, 7.0, pill_bg);
        cv.stroke_rrect(first.x + 0.5, 4.5, gw - 1.0, h - 9.0, 7.0, 0.8, fg.a(0.08));
    }

    if let (Some(first), Some(last)) = (
        slots.iter().find(|s| s.hit == TopHit::MediaPrev),
        slots.iter().find(|s| s.hit == TopHit::MediaNext),
    ) {
        let gw = (last.x + last.w) - first.x;
        cv.fill_rrect(first.x, 4.0, gw, h - 8.0, 7.0, pill_bg);
        cv.stroke_rrect(first.x + 0.5, 4.5, gw - 1.0, h - 9.0, 7.0, 0.8, fg.a(0.08));
    }

    for s in &slots {
        if st.hover == Some(s.hit) {
            cv.fill_rrect(s.x, 4.0, s.w, h - 8.0, 7.0, hov_bg);
        }
        let cx = s.x + s.w * 0.5;
        match s.hit {
            TopHit::DangerOSMenu => icons::logo(cv, cx, cy, 9.0, accent),
            TopHit::ActiveApp => center_txt(cv, s.x, 7.5, s.w, 12.5, Weight::Semibold, fg, &st.active_app),
            TopHit::PrevDesktop => draw_chevron(cv, cx, cy, true, fg2),
            TopHit::TaskView => center_txt(cv, s.x, 8.0, s.w, 11.5, Weight::Semibold, fg2, "Desktops"),
            TopHit::NextDesktop => draw_chevron(cv, cx, cy, false, fg2),
            TopHit::NewDesktop => {
                cv.line(cx - 3.8, cy, cx + 3.8, cy, 1.5, fg2);
                cv.line(cx, cy - 3.8, cx, cy + 3.8, 1.5, fg2);
            }
            TopHit::Settings => center_txt(cv, s.x, 8.0, s.w, 11.5, Weight::Regular, fg2, "Settings"),
            TopHit::MediaPrev => {
                cv.fill_rrect(cx - 4.6, cy - 3.8, 1.5, 7.6, 0.6, fg2);
                draw_tri(cv, cx - 2.6, cy, cx + 3.8, cy - 4.0, cx + 3.8, cy + 4.0, fg2);
            }
            TopHit::MediaPlay => {
                draw_tri(cv, cx - 3.2, cy - 4.4, cx - 3.2, cy + 4.4, cx + 4.2, cy, fg);
            }
            TopHit::MediaNext => {
                draw_tri(cv, cx - 3.8, cy - 4.0, cx - 3.8, cy + 4.0, cx + 2.6, cy, fg2);
                cv.fill_rrect(cx + 3.1, cy - 3.8, 1.5, 7.6, 0.6, fg2);
            }
            TopHit::SysStats => {
                let lbl = match (st.cpu_pct, st.ram_pct) {
                    (Some(c), Some(r)) => format!("CPU {c}% · RAM {r}%"),
                    (Some(c), None) => format!("CPU {c}%"),
                    (None, Some(r)) => format!("RAM {r}%"),
                    (None, None) => String::new(),
                };
                if !lbl.is_empty() {
                    cv.fill_rrect(s.x, 4.0, s.w, h - 8.0, 7.0, pill_bg);
                    cv.stroke_rrect(s.x + 0.5, 4.5, s.w - 1.0, h - 9.0, 7.0, 0.8, fg.a(0.08));
                    let peak = st.cpu_pct.unwrap_or(0).max(st.ram_pct.unwrap_or(0));
                    let dot_c = if peak >= 85 {
                        Col::rgb(0xFF5C6C)
                    } else if peak >= 70 {
                        Col::rgb(0xFFB347)
                    } else {
                        accent
                    };
                    cv.fill_circle(s.x + 9.0, cy, 2.8, dot_c);
                    cv.text_fit(s.x + 16.0, 8.5, 10.5, Weight::Semibold, fg, &lbl, s.w - 20.0);
                }
            }
            TopHit::Snip => {
                let x0 = cx - 5.5;
                let y0 = cy - 4.5;
                let x1 = cx + 5.5;
                let y1 = cy + 4.5;
                let arm = 3.2;
                let lw = 1.4;
                cv.line(x0, y0, x0 + arm, y0, lw, fg2);
                cv.line(x0, y0, x0, y0 + arm, lw, fg2);
                cv.line(x1 - arm, y0, x1, y0, lw, fg2);
                cv.line(x1, y0, x1, y0 + arm, lw, fg2);
                cv.line(x0, y1 - arm, x0, y1, lw, fg2);
                cv.line(x0, y1, x0 + arm, y1, lw, fg2);
                cv.line(x1 - arm, y1, x1, y1, lw, fg2);
                cv.line(x1, y1 - arm, x1, y1, lw, fg2);
                cv.fill_circle(cx, cy, 1.3, fg2);
            }
            TopHit::Battery => {
                if let Some(pct) = st.battery_pct {
                    let lbl = format!("{pct}%");
                    let tw = cv.text_w(11.0, Weight::Semibold, &lbl);
                    cv.text_fit(s.x + 5.0, 8.5, 11.0, Weight::Semibold, fg2, &lbl, tw + 2.0);
                    let bx = s.x + 9.0 + tw;
                    let by = cy - 5.0;
                    let bw = 19.0;
                    let bh = 10.0;
                    cv.stroke_rrect(bx, by, bw, bh, 2.8, 1.1, fg2);
                    cv.fill_rrect(bx + bw + 1.2, cy - 2.2, 1.6, 4.4, 0.8, fg2);
                    let fill_c = if st.charging {
                        Col::rgb(0x4ADE80)
                    } else if pct <= 20 {
                        Col::rgb(0xFF5C6C)
                    } else {
                        fg
                    };
                    let fw = ((bw - 4.0) * (pct.min(100) as f32 / 100.0)).max(2.0);
                    cv.fill_rrect(bx + 2.0, by + 2.0, fw, bh - 4.0, 1.4, fill_c);
                }
            }
            TopHit::Wifi => {
                let by = cy + 5.5;
                cv.fill_rrect(cx - 5.8, by - 3.6, 2.4, 3.6, 1.0, fg);
                cv.fill_rrect(cx - 1.2, by - 7.2, 2.4, 7.2, 1.0, fg);
                cv.fill_rrect(cx + 3.4, by - 10.8, 2.4, 10.8, 1.0, fg);
            }
            TopHit::Sound => {
                cv.fill_rrect(cx - 6.2, cy - 2.4, 3.4, 4.8, 0.9, fg);
                draw_tri(cv, cx - 3.6, cy, cx + 1.6, cy - 5.2, cx + 1.6, cy + 5.2, fg);
                cv.line(cx + 4.2, cy - 2.6, cx + 4.2, cy + 2.6, 1.5, fg.a(0.85));
                cv.line(cx + 6.5, cy - 4.4, cx + 6.5, cy + 4.4, 1.4, fg.a(0.55));
            }
            TopHit::Spotlight => {
                let sx = cx - 1.4;
                let sy = cy - 1.4;
                cv.stroke_circle(sx, sy, 4.6, 1.6, fg);
                cv.line(sx + 3.3, sy + 3.3, sx + 6.2, sy + 6.2, 1.7, fg);
            }
            TopHit::ControlCenter => {
                cv.stroke_rrect(cx - 6.5, cy - 5.2, 13.0, 4.4, 2.2, 1.15, fg);
                cv.fill_circle(cx + 3.6, cy - 3.0, 1.5, fg);
                cv.stroke_rrect(cx - 6.5, cy + 0.8, 13.0, 4.4, 2.2, 1.15, fg);
                cv.fill_circle(cx - 3.6, cy + 3.0, 1.5, fg);
            }
            TopHit::FocusPill => {
                if let Some(ref fp) = st.focus_pill {
                    cv.fill_rrect(s.x, 4.0, s.w, h - 8.0, 9.0, accent.a(0.24));
                    cv.stroke_rrect(s.x + 0.5, 4.5, s.w - 1.0, h - 9.0, 9.0, 0.9, accent.a(0.55));
                    cv.fill_circle(s.x + 9.0, cy, 3.0, accent);
                    cv.text_fit(s.x + 16.0, 8.2, 11.0, Weight::Semibold, accent.lerp(Col::white(1.0), 0.35), fp, s.w - 18.0);
                }
            }
            TopHit::Clock => center_txt(cv, s.x, 7.8, s.w, 12.0, Weight::Semibold, fg, &st.time_str),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topbar_height_is_compact() {
        assert_eq!(TOPBAR_H, 30.0);
    }
}
