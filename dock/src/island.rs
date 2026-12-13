//! Full iOS Dynamic Island v4.0 — 3 Morphing States (60fps spring, 0% idle CPU):
//!   1. Compact Always-On Pill (146x28): sleek jet-obsidian pill with live dot + clock/focus
//!   2. Expanded iOS Hub (352x96): App name + [– Minimize] [▢ Restore] [× Apple Red Close]
//!      + Row 2: Media (⏮ ▶ ⏭) · Live Focus Timer · Snip · Mute · Spotlight
//!   3. Live iOS Notification Banner (352x68): intercepts Windows notifications & system alerts
//!      with glowing bell badge, title, body, dismiss ×, and smooth auto-dismiss progress bar.

use crate::core::{Backdrop, Style};
use danger_ui::gfx::{Canvas, Col, Weight};
use tiny_skia::PathBuilder;

pub const ISLAND_W: f32 = 352.0;
pub const ISLAND_H: f32 = 96.0;
pub const ISLAND_MARGIN: f32 = 18.0;
pub const ISLAND_TOP_PAD: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandHit {
    Minimize,
    Restore,
    Close,
    MediaPrev,
    MediaPlay,
    MediaNext,
    FocusToggle,
    Snip,
    Mute,
    Spotlight,
    NotifDismiss,
}

#[derive(Clone, Debug)]
pub struct IslandNotif {
    pub title: String,
    pub body: String,
    pub progress: f32, // 1.0 -> 0.0 remaining lifetime
}

#[derive(Clone, Debug)]
pub struct IslandState {
    pub open_t: f32,      // 0.0 (collapsed/compact) .. 1.0 (expanded)
    pub target_open: f32, // 0.0 or 1.0
    pub always_on: bool,
    pub show_media: bool,
    pub show_app: bool,
    pub is_maximized: bool,
    pub app_name: String,
    pub compact_label: String,
    pub focus_secs: u32,
    pub focus_running: bool,
    pub muted: bool,
    pub notif: Option<IslandNotif>,
    pub hov_min: f32,
    pub hov_rest: f32,
    pub hov_close: f32,
    pub hover: Option<IslandHit>,
}

impl Default for IslandState {
    fn default() -> Self {
        IslandState {
            open_t: 0.0,
            target_open: 0.0,
            always_on: true,
            show_media: true,
            show_app: true,
            is_maximized: true,
            app_name: "Brave Browser".into(),
            compact_label: "5:11 PM".into(),
            focus_secs: 25 * 60,
            focus_running: false,
            muted: false,
            notif: None,
            hov_min: 0.0,
            hov_rest: 0.0,
            hov_close: 0.0,
            hover: None,
        }
    }
}

impl IslandState {
    pub fn step(&mut self, dt: f32) -> bool {
        let rate_open = (dt * 15.0).clamp(0.06, 0.48);
        let rate_hov = (dt * 18.0).clamp(0.07, 0.52);

        let mut active = false;
        let approach = |cur: &mut f32, tgt: f32, r: f32, active: &mut bool| {
            let d = tgt - *cur;
            if d.abs() > 0.004 {
                *cur += d * r;
                *active = true;
            } else {
                *cur = tgt;
            }
        };

        let effective_target = if self.notif.is_some() { 1.0 } else { self.target_open };
        approach(&mut self.open_t, effective_target, rate_open, &mut active);
        approach(&mut self.hov_min, if self.hover == Some(IslandHit::Minimize) { 1.0 } else { 0.0 }, rate_hov, &mut active);
        approach(&mut self.hov_rest, if self.hover == Some(IslandHit::Restore) { 1.0 } else { 0.0 }, rate_hov, &mut active);
        approach(&mut self.hov_close, if self.hover == Some(IslandHit::Close) { 1.0 } else { 0.0 }, rate_hov, &mut active);

        if let Some(n) = &mut self.notif {
            n.progress = (n.progress - dt / 4.5).max(0.0);
            active = true;
            if n.progress <= 0.0 {
                self.notif = None;
            }
        }
        active
    }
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

fn center_txt(cv: &mut Canvas, x: f32, y: f32, w: f32, size: f32, wt: Weight, c: Col, s: &str) {
    let tw = cv.text_w(size, wt, s);
    let tx = x + ((w - tw) * 0.5).max(0.0);
    cv.text_fit(tx, y, size, wt, c, s, w);
}

pub fn island_hit(st: &IslandState, mx: f32, my: f32) -> Option<IslandHit> {
    let x = mx - ISLAND_MARGIN;
    let y = my - ISLAND_TOP_PAD;
    if x < 0.0 || y < 0.0 || x > ISLAND_W || y > ISLAND_H {
        return None;
    }
    // Notification mode: dismiss button on top-right
    if st.notif.is_some() {
        let dx = x - (ISLAND_W - 24.0);
        let dy = y - 34.0;
        if dx * dx + dy * dy <= 18.0 * 18.0 {
            return Some(IslandHit::NotifDismiss);
        }
        return None;
    }
    if st.open_t < 0.55 {
        return None;
    }
    // Row 1: Window controls (y = 6..42)
    let r1_y = 24.0;
    for (hit, bx) in [
        (IslandHit::Minimize, ISLAND_W - 102.0),
        (IslandHit::Restore, ISLAND_W - 64.0),
        (IslandHit::Close, ISLAND_W - 25.0),
    ] {
        let dx = x - bx;
        let dy = y - r1_y;
        if dx * dx + dy * dy <= 17.0 * 17.0 {
            return Some(hit);
        }
    }
    // Row 2: Rich iOS Action Strip (y = 50..88)
    if st.show_media && y >= 48.0 && y <= 90.0 {
        if x >= 14.0 && x < 42.0 { return Some(IslandHit::MediaPrev); }
        if x >= 42.0 && x < 72.0 { return Some(IslandHit::MediaPlay); }
        if x >= 72.0 && x < 100.0 { return Some(IslandHit::MediaNext); }
        if x >= 112.0 && x < 214.0 { return Some(IslandHit::FocusToggle); }
        if x >= 224.0 && x < 262.0 { return Some(IslandHit::Snip); }
        if x >= 266.0 && x < 304.0 { return Some(IslandHit::Mute); }
        if x >= 308.0 && x <= 344.0 { return Some(IslandHit::Spotlight); }
    }
    None
}

pub fn draw_island(cv: &mut Canvas, st: &IslandState, _style: Style, accent: Col, _backdrop: Option<&Backdrop>) {
    let t = st.open_t.clamp(0.0, 1.0);
    if !st.always_on && t <= 0.01 && st.notif.is_none() {
        return;
    }

    let is_notif = st.notif.is_some();
    let target_w = if is_notif {
        ISLAND_W
    } else if st.show_media {
        ISLAND_W
    } else {
        276.0
    };
    let target_h = if is_notif {
        68.0
    } else if st.show_media {
        ISLAND_H
    } else {
        46.0
    };

    let compact_w = 144.0;
    let compact_h = 26.0;
    let cur_w = compact_w + (target_w - compact_w) * t;
    let cur_h = compact_h + (target_h - compact_h) * t;
    let alpha = if st.always_on { 1.0 } else { t };
    let x = ISLAND_MARGIN + (ISLAND_W - cur_w) * 0.5;
    let y = ISLAND_TOP_PAD + if st.always_on { 0.0 } else { (1.0 - t) * -10.0 };
    let r = (cur_h * 0.5).min(24.0);

    // Smooth macOS soft shadow + glossy jet-obsidian Apple Dynamic Island body
    cv.soft_shadow(x, y, cur_w, cur_h, r, 14.0, 6.0, 0.46 * alpha);
    cv.fill_rrect_grad(
        x,
        y,
        cur_w,
        cur_h,
        r,
        &[
            (0.0, Col::rgb(0x13141D).a(0.95 * alpha)),
            (1.0, Col::rgb(0x07080C).a(0.98 * alpha)),
        ],
        false,
    );

    // Subtle top specular sheen + crimson rim glow on Close hover
    if st.hov_close > 0.02 && !is_notif {
        cv.glow(ISLAND_MARGIN + ISLAND_W - 25.0, y + 24.0, 44.0, Col::rgb(0xFF3B30).a(0.34 * st.hov_close * alpha));
    } else if is_notif {
        cv.glow(x + 36.0, y + 34.0, 42.0, accent.a(0.24 * alpha));
    }
    cv.fill_rrect_grad(
        x + 2.0,
        y + 1.0,
        (cur_w - 4.0).max(4.0),
        (cur_h * 0.34).min(20.0),
        (r - 1.0).max(2.0),
        &[(0.0, Col::white(0.14 * alpha)), (1.0, Col::white(0.0))],
        false,
    );
    let rim = if st.hov_close > 0.02 && !is_notif {
        Col::white(0.20 * alpha).lerp(Col::rgb(0xFF453A).a(0.65 * alpha), st.hov_close)
    } else if is_notif {
        accent.a(0.45 * alpha)
    } else {
        Col::white(0.20 * alpha)
    };
    cv.stroke_rrect(x + 0.5, y + 0.5, cur_w - 1.0, cur_h - 1.0, r, 1.0, rim);

    // MODE 1: Compact Resting Pill (when open_t < 0.35 and always_on)
    if t < 0.35 && !is_notif {
        let ct = 1.0 - (t / 0.35);
        let cy = y + cur_h * 0.5;
        cv.fill_circle(x + 15.0, cy, 3.2, accent.a(0.95 * ct));
        cv.glow(x + 15.0, cy, 9.0, accent.a(0.35 * ct));
        let lbl = if st.focus_running {
            format!("{:02}:{:02}", st.focus_secs / 60, st.focus_secs % 60)
        } else {
            st.compact_label.clone()
        };
        center_txt(cv, x + 22.0, cy - 6.5, cur_w - 34.0, 10.5, Weight::Semibold, Col::white(0.88 * ct), &lbl);
        return;
    }

    let ct = ((t - 0.42) / 0.58).clamp(0.0, 1.0);
    if ct <= 0.01 {
        return;
    }

    // MODE 3: LIVE iOS NOTIFICATION BANNER
    if let Some(n) = &st.notif {
        let bx = x + 30.0;
        let by = y + 32.0;
        cv.fill_circle(bx, by, 15.0, accent.a(0.24 * ct));
        cv.stroke_circle(bx, by, 14.5, 0.9, accent.a(0.55 * ct));
        // Crisp bell silhouette
        cv.fill_circle(bx, by - 1.5, 4.5, Col::white(0.95 * ct));
        cv.fill_rrect(bx - 6.0, by + 1.5, 12.0, 3.0, 1.5, Col::white(0.95 * ct));
        cv.fill_circle(bx, by + 5.6, 1.8, accent.a(0.95 * ct));

        cv.text_fit(x + 54.0, y + 14.0, 12.5, Weight::Semibold, Col::white(0.96 * ct), &n.title, cur_w - 104.0);
        cv.text_fit(x + 54.0, y + 33.0, 11.0, Weight::Regular, Col::white(0.68 * ct), &n.body, cur_w - 104.0);

        // Dismiss × circle on right
        let dcx = x + cur_w - 24.0;
        let dcy = y + 32.0;
        let dhov = st.hover == Some(IslandHit::NotifDismiss);
        cv.fill_circle(dcx, dcy, 12.0, Col::white((if dhov { 0.24 } else { 0.10 }) * ct));
        cv.line(dcx - 3.6, dcy - 3.6, dcx + 3.6, dcy + 3.6, 1.6, Col::white(0.90 * ct));
        cv.line(dcx + 3.6, dcy - 3.6, dcx - 3.6, dcy + 3.6, 1.6, Col::white(0.90 * ct));

        // Smooth auto-dismiss progress bar along the base
        let bar_w = cur_w - 36.0;
        cv.fill_rrect(x + 18.0, y + cur_h - 8.0, bar_w, 2.8, 1.4, Col::white(0.10 * ct));
        if n.progress > 0.01 {
            cv.fill_rrect(x + 18.0, y + cur_h - 8.0, bar_w * n.progress.clamp(0.0, 1.0), 2.8, 1.4, accent.a(0.90 * ct));
        }
        return;
    }

    // MODE 2: EXPANDED iOS DYNAMIC ISLAND HUB
    let r1_cy = y + 24.0;
    if st.show_app {
        cv.fill_circle(x + 20.0, r1_cy, 3.4, accent.a(0.95 * ct));
        cv.glow(x + 20.0, r1_cy, 10.0, accent.a(0.32 * ct));
        cv.text_fit(x + 31.0, r1_cy - 7.5, 12.5, Weight::Semibold, Col::white(0.94 * ct), &st.app_name, cur_w - 156.0);
    }

    // Row 1 Buttons: [ – Minimize ] [ ▢ Restore ] [ × Apple Red Close ]
    for (hit, bx) in [
        (IslandHit::Minimize, ISLAND_W - 102.0),
        (IslandHit::Restore, ISLAND_W - 64.0),
        (IslandHit::Close, ISLAND_W - 25.0),
    ] {
        let cx = ISLAND_MARGIN + bx;
        let cy = r1_cy;
        match hit {
            IslandHit::Minimize => {
                let h = st.hov_min;
                let br = 12.5 + 2.2 * h;
                if h > 0.02 { cv.glow(cx, cy, 18.0, Col::white(0.22 * h * ct)); }
                cv.fill_circle(cx, cy, br, Col::white((0.09 + 0.19 * h) * ct));
                cv.stroke_circle(cx, cy, br - 0.5, 0.85, Col::white((0.13 + 0.25 * h) * ct));
                let w_bar = 4.5 + 0.8 * h;
                cv.line(cx - w_bar, cy, cx + w_bar, cy, 1.9, Col::white((0.88 + 0.12 * h) * ct));
            }
            IslandHit::Restore => {
                let h = st.hov_rest;
                let br = 12.5 + 2.2 * h;
                if h > 0.02 { cv.glow(cx, cy, 18.0, Col::white(0.22 * h * ct)); }
                cv.fill_circle(cx, cy, br, Col::white((0.09 + 0.19 * h) * ct));
                cv.stroke_circle(cx, cy, br - 0.5, 0.85, Col::white((0.13 + 0.25 * h) * ct));
                let s = 3.9 + 0.5 * h;
                cv.stroke_rrect(cx - s, cy - s, s * 2.0, s * 2.0, 2.0, 1.5, Col::white((0.86 + 0.14 * h) * ct));
            }
            IslandHit::Close => {
                let h = st.hov_close;
                let br = 14.0 + 3.0 * h;
                let base_bg = Col::white(0.13 * ct);
                let red_bg = Col::rgb(0xFF3B30).a(0.98 * ct);
                if h > 0.02 { cv.glow(cx, cy, 26.0, Col::rgb(0xFF3B30).a(0.55 * h * ct)); }
                cv.fill_circle(cx, cy, br, base_bg.lerp(red_bg, h));
                cv.stroke_circle(cx, cy, br - 0.5, 0.95, Col::white((0.16 + 0.34 * h) * ct));
                let arm = 4.4 + 1.0 * h;
                let lw = 1.85 + 0.35 * h;
                cv.line(cx - arm, cy - arm, cx + arm, cy + arm, lw, Col::white(0.96 * ct));
                cv.line(cx + arm, cy - arm, cx - arm, cy + arm, lw, Col::white(0.96 * ct));
            }
            _ => {}
        }
    }

    // Row 2: Rich iOS Action Strip (Media ⏮ ▶ ⏭ · Focus Timer · Snip · Mute · Spotlight)
    if st.show_media {
        cv.fill_rrect(x + 14.0, y + 46.0, cur_w - 28.0, 1.0, 0.0, Col::white(0.08 * ct));
        let r2_y = y + 54.0;
        let r2_h = 30.0;
        let r2_cy = r2_y + r2_h * 0.5;

        // Media pill (x = 14..100)
        cv.fill_rrect(x + 14.0, r2_y, 86.0, r2_h, 15.0, Col::white(0.07 * ct));
        for (hit, bx) in [(IslandHit::MediaPrev, 28.0), (IslandHit::MediaPlay, 57.0), (IslandHit::MediaNext, 86.0)] {
            let cx = x + bx;
            if st.hover == Some(hit) {
                cv.fill_circle(cx, r2_cy, 12.0, Col::white(0.16 * ct));
            }
            match hit {
                IslandHit::MediaPrev => {
                    cv.fill_rrect(cx - 4.8, r2_cy - 3.8, 1.5, 7.6, 0.6, Col::white(0.84 * ct));
                    draw_tri(cv, cx - 2.6, r2_cy, cx + 3.8, r2_cy - 4.0, cx + 3.8, r2_cy + 4.0, Col::white(0.84 * ct));
                }
                IslandHit::MediaPlay => {
                    draw_tri(cv, cx - 3.2, r2_cy - 4.6, cx - 3.2, r2_cy + 4.6, cx + 4.4, r2_cy, Col::white(0.96 * ct));
                }
                _ => {
                    draw_tri(cv, cx - 3.8, r2_cy - 4.0, cx - 3.8, r2_cy + 4.0, cx + 2.6, r2_cy, Col::white(0.84 * ct));
                    cv.fill_rrect(cx + 3.2, r2_cy - 3.8, 1.5, 7.6, 0.6, Col::white(0.84 * ct));
                }
            }
        }

        // Live Focus Timer pill (x = 110..214)
        let fhov = st.hover == Some(IslandHit::FocusToggle);
        let fbg = if st.focus_running {
            accent.a((if fhov { 0.36 } else { 0.24 }) * ct)
        } else if fhov {
            Col::white(0.16 * ct)
        } else {
            Col::white(0.07 * ct)
        };
        cv.fill_rrect(x + 110.0, r2_y, 104.0, r2_h, 15.0, fbg);
        if st.focus_running {
            cv.stroke_rrect(x + 110.5, r2_y + 0.5, 103.0, r2_h - 1.0, 15.0, 0.8, accent.a(0.55 * ct));
        }
        cv.fill_circle(x + 124.0, r2_cy, 3.0, if st.focus_running { accent.a(ct) } else { Col::white(0.55 * ct) });
        let ftxt = format!("Focus {:02}:{:02}", st.focus_secs / 60, st.focus_secs % 60);
        cv.text_fit(x + 132.0, r2_cy - 6.0, 10.5, Weight::Semibold, if st.focus_running { accent.lerp(Col::white(1.0), 0.35).a(ct) } else { Col::white(0.88 * ct) }, &ftxt, 78.0);

        // 3 Quick Action circles: Snip, Mute, Spotlight (x = 224..338)
        for (hit, bx) in [(IslandHit::Snip, 242.0), (IslandHit::Mute, 282.0), (IslandHit::Spotlight, 322.0)] {
            let cx = x + bx;
            let hov = st.hover == Some(hit);
            let bg = if hit == IslandHit::Mute && st.muted {
                Col::rgb(0xFF3B30).a(0.85 * ct)
            } else if hov {
                Col::white(0.18 * ct)
            } else {
                Col::white(0.07 * ct)
            };
            cv.fill_circle(cx, r2_cy, 14.0, bg);
            let ic = Col::white(0.92 * ct);
            match hit {
                IslandHit::Snip => {
                    let a = 2.6;
                    cv.line(cx - 4.6, r2_cy - 3.6, cx - 4.6 + a, r2_cy - 3.6, 1.3, ic);
                    cv.line(cx - 4.6, r2_cy - 3.6, cx - 4.6, r2_cy - 3.6 + a, 1.3, ic);
                    cv.line(cx + 4.6 - a, r2_cy - 3.6, cx + 4.6, r2_cy - 3.6, 1.3, ic);
                    cv.line(cx + 4.6, r2_cy - 3.6, cx + 4.6, r2_cy - 3.6 + a, 1.3, ic);
                    cv.line(cx - 4.6, r2_cy + 3.6 - a, cx - 4.6, r2_cy + 3.6, 1.3, ic);
                    cv.line(cx - 4.6, r2_cy + 3.6, cx - 4.6 + a, r2_cy + 3.6, 1.3, ic);
                    cv.line(cx + 4.6 - a, r2_cy + 3.6, cx + 4.6, r2_cy + 3.6, 1.3, ic);
                    cv.line(cx + 4.6, r2_cy + 3.6 - a, cx + 4.6, r2_cy + 3.6, 1.3, ic);
                    cv.fill_circle(cx, r2_cy, 1.2, ic);
                }
                IslandHit::Mute => {
                    if st.muted {
                        cv.line(cx - 3.6, r2_cy - 3.6, cx + 3.6, r2_cy + 3.6, 1.6, ic);
                        cv.line(cx + 3.6, r2_cy - 3.6, cx - 3.6, r2_cy + 3.6, 1.6, ic);
                    } else {
                        cv.fill_rrect(cx - 5.2, r2_cy - 2.0, 2.8, 4.0, 0.8, ic);
                        draw_tri(cv, cx - 3.0, r2_cy, cx + 1.4, r2_cy - 4.4, cx + 1.4, r2_cy + 4.4, ic);
                        cv.line(cx + 3.8, r2_cy - 2.2, cx + 3.8, r2_cy + 2.2, 1.4, ic.a(0.8 * ct));
                    }
                }
                _ => {
                    cv.stroke_circle(cx - 1.2, r2_cy - 1.2, 4.2, 1.5, ic);
                    cv.line(cx + 2.0, r2_cy + 2.0, cx + 5.0, r2_cy + 5.0, 1.6, ic);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_hit_detects_controls_and_media() {
        let st = IslandState { open_t: 1.0, show_media: true, ..Default::default() };
        assert_eq!(island_hit(&st, ISLAND_MARGIN + ISLAND_W - 25.0, ISLAND_TOP_PAD + 24.0), Some(IslandHit::Close));
        assert_eq!(island_hit(&st, ISLAND_MARGIN + 57.0, ISLAND_TOP_PAD + 69.0), Some(IslandHit::MediaPlay));
        assert_eq!(island_hit(&st, ISLAND_MARGIN + 150.0, ISLAND_TOP_PAD + 69.0), Some(IslandHit::FocusToggle));
    }

    #[test]
    fn island_notif_auto_dismisses_cleanly() {
        let mut st = IslandState {
            notif: Some(IslandNotif { title: "Snip & Sketch".into(), body: "Snip saved".into(), progress: 1.0 }),
            ..Default::default()
        };
        for _ in 0..320 {
            st.step(0.016);
        }
        assert!(st.notif.is_none());
    }
}
