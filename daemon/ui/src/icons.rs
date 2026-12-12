//! Line icons drawn as vector paths on a 24-unit grid (no icon font needed, identical on every
//! Windows version and in the Linux preview).

use crate::gfx::{Canvas, Col};
use tiny_skia::PathBuilder;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Home,
    Glass,
    Widgets,
    Gauge,
    Info,
    Close,
    Minimize,
    Plus,
    Trash,
    Check,
    Clock,
    Date,
    Calendar,
    Stats,
    Media,
    Weather,
    Notes,
    Launcher,
    Move,
    Refresh,
    Warning,
    Folder,
    Doc,
    Power,
    Battery,
    Chevron,
    Dock,
    Palette,
    ArrowUp,
    ArrowDown,
    Taskbar,
    Sparkle,
}

impl Icon {
    pub fn for_kind(kind: &str) -> Icon {
        match kind {
            "clock" => Icon::Clock,
            "date" => Icon::Date,
            "calendar" => Icon::Calendar,
            "sysstats" => Icon::Stats,
            "media" => Icon::Media,
            "weather" => Icon::Weather,
            "notes" => Icon::Notes,
            "launcher" => Icon::Launcher,
            "battery" => Icon::Battery,
            "network" | "disks" => Icon::Stats,
            "todo" => Icon::Check,
            "countdown" => Icon::Calendar,
            "timer" | "worldclock" => Icon::Clock,
            "photo" => Icon::Folder,
            "quote" => Icon::Doc,
            "toggles" => Icon::Power,
            _ => Icon::Widgets,
        }
    }
}

struct P<'a> {
    cv: &'a mut Canvas,
    x: f32,
    y: f32,
    k: f32,
    col: Col,
    w: f32,
}

impl P<'_> {
    fn pt(&self, a: f32, b: f32) -> (f32, f32) {
        (self.x + a * self.k, self.y + b * self.k)
    }
    fn poly(&mut self, pts: &[(f32, f32)], close: bool) {
        let mut pb = PathBuilder::new();
        for (i, &(a, b)) in pts.iter().enumerate() {
            let (px, py) = self.pt(a, b);
            if i == 0 {
                pb.move_to(px, py)
            } else {
                pb.line_to(px, py)
            }
        }
        if close {
            pb.close();
        }
        if let Some(p) = pb.finish() {
            self.cv.stroke_path(&p, self.w, self.col);
        }
    }
    fn fill_poly(&mut self, pts: &[(f32, f32)]) {
        let mut pb = PathBuilder::new();
        for (i, &(a, b)) in pts.iter().enumerate() {
            let (px, py) = self.pt(a, b);
            if i == 0 {
                pb.move_to(px, py)
            } else {
                pb.line_to(px, py)
            }
        }
        pb.close();
        if let Some(p) = pb.finish() {
            self.cv.fill_path(&p, self.col);
        }
    }
    fn rr(&mut self, a: f32, b: f32, w: f32, h: f32, r: f32) {
        let (px, py) = self.pt(a, b);
        let ww = self.w;
        self.cv.stroke_rrect(px - ww / 2.0, py - ww / 2.0, w * self.k + ww, h * self.k + ww, r * self.k + ww / 2.0, ww, self.col);
    }
    fn circle(&mut self, a: f32, b: f32, r: f32) {
        let (px, py) = self.pt(a, b);
        self.cv.stroke_circle(px, py, r * self.k, self.w, self.col);
    }
    fn dot(&mut self, a: f32, b: f32, r: f32) {
        let (px, py) = self.pt(a, b);
        self.cv.fill_circle(px, py, r * self.k, self.col);
    }
    fn line(&mut self, a: f32, b: f32, c: f32, d: f32) {
        self.poly(&[(a, b), (c, d)], false);
    }
    fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        let n = 18;
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let t = a0 + (a1 - a0) * i as f32 / n as f32;
                (cx + r * t.cos(), cy + r * t.sin())
            })
            .collect();
        self.poly(&pts, false);
    }
}

/// Draws `icon` inside a `size` x `size` DIP box at (x, y).
pub fn draw(cv: &mut Canvas, icon: Icon, x: f32, y: f32, size: f32, col: Col) {
    if !cv.draw {
        return;
    }
    let k = size / 24.0;
    let w = (1.6 * k).max(1.1);
    let mut p = P { cv, x, y, k, col, w };
    use std::f32::consts::PI;
    match icon {
        Icon::Home => {
            p.poly(&[(3.5, 11.0), (12.0, 4.0), (20.5, 11.0)], false);
            p.poly(&[(5.5, 9.5), (5.5, 20.0), (18.5, 20.0), (18.5, 9.5)], false);
            p.poly(&[(10.0, 20.0), (10.0, 14.5), (14.0, 14.5), (14.0, 20.0)], false);
        }
        Icon::Glass => {
            p.rr(3.0, 5.0, 18.0, 14.0, 3.0);
            p.line(3.5, 9.0, 20.5, 9.0);
            p.line(7.0, 16.0, 11.0, 12.0);
            p.line(10.5, 16.5, 13.0, 14.0);
        }
        Icon::Widgets => {
            p.rr(3.5, 3.5, 7.0, 7.0, 2.0);
            p.rr(13.5, 3.5, 7.0, 7.0, 2.0);
            p.rr(3.5, 13.5, 7.0, 7.0, 2.0);
            p.rr(13.5, 13.5, 7.0, 7.0, 2.0);
        }
        Icon::Gauge => {
            p.arc(12.0, 14.0, 8.5, PI * 0.85, PI * 2.15);
            p.line(12.0, 14.0, 16.0, 9.0);
            p.dot(12.0, 14.0, 1.6);
        }
        Icon::Info => {
            p.circle(12.0, 12.0, 9.0);
            p.line(12.0, 11.0, 12.0, 16.5);
            p.dot(12.0, 7.8, 1.2);
        }
        Icon::Close => {
            p.line(6.0, 6.0, 18.0, 18.0);
            p.line(18.0, 6.0, 6.0, 18.0);
        }
        Icon::Minimize => p.line(6.0, 12.0, 18.0, 12.0),
        Icon::Plus => {
            p.line(12.0, 5.0, 12.0, 19.0);
            p.line(5.0, 12.0, 19.0, 12.0);
        }
        Icon::Trash => {
            p.line(4.5, 6.5, 19.5, 6.5);
            p.poly(&[(9.0, 6.5), (9.5, 4.0), (14.5, 4.0), (15.0, 6.5)], false);
            p.poly(&[(6.5, 6.5), (7.5, 20.0), (16.5, 20.0), (17.5, 6.5)], false);
            p.line(10.5, 10.0, 10.5, 16.5);
            p.line(13.5, 10.0, 13.5, 16.5);
        }
        Icon::Check => p.poly(&[(5.0, 12.5), (10.0, 17.0), (19.0, 7.0)], false),
        Icon::Clock => {
            p.circle(12.0, 12.0, 8.5);
            p.poly(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)], false);
        }
        Icon::Date => {
            p.rr(4.0, 5.0, 16.0, 15.0, 2.5);
            p.line(4.5, 9.5, 19.5, 9.5);
            p.line(8.5, 3.0, 8.5, 6.5);
            p.line(15.5, 3.0, 15.5, 6.5);
            p.dot(12.0, 14.5, 1.6);
        }
        Icon::Calendar => {
            p.rr(4.0, 5.0, 16.0, 15.0, 2.5);
            p.line(4.5, 9.5, 19.5, 9.5);
            for (a, b) in [(8.0, 13.0), (12.0, 13.0), (16.0, 13.0), (8.0, 16.5), (12.0, 16.5)] {
                p.dot(a, b, 1.0);
            }
        }
        Icon::Stats => {
            p.poly(&[(3.0, 13.0), (7.0, 13.0), (9.5, 7.0), (13.0, 18.0), (15.5, 11.0), (21.0, 11.0)], false);
        }
        Icon::Media => {
            p.circle(12.0, 12.0, 9.0);
            p.fill_poly(&[(10.0, 8.5), (16.0, 12.0), (10.0, 15.5)]);
        }
        Icon::Weather => {
            p.circle(9.0, 9.0, 3.5);
            for i in 0..6 {
                let a = PI * 2.0 * i as f32 / 6.0 + 0.3;
                p.line(9.0 + 5.2 * a.cos(), 9.0 + 5.2 * a.sin(), 9.0 + 6.6 * a.cos(), 9.0 + 6.6 * a.sin());
            }
            p.poly(&[(9.0, 20.0), (19.0, 20.0)], false);
            p.arc(15.5, 16.5, 3.5, PI * 1.0, PI * 2.0);
            p.arc(19.0, 17.5, 2.5, PI * 1.5, PI * 2.5);
            p.arc(10.5, 17.5, 2.5, PI * 0.5, PI * 1.5);
        }
        Icon::Notes => {
            p.rr(5.0, 3.5, 14.0, 17.0, 2.5);
            p.line(8.5, 8.5, 15.5, 8.5);
            p.line(8.5, 12.0, 15.5, 12.0);
            p.line(8.5, 15.5, 12.5, 15.5);
        }
        Icon::Launcher => {
            for (a, b) in [(6.5, 6.5), (12.0, 6.5), (17.5, 6.5), (6.5, 12.0), (12.0, 12.0), (17.5, 12.0), (6.5, 17.5), (12.0, 17.5), (17.5, 17.5)] {
                p.dot(a, b, 1.5);
            }
        }
        Icon::Move => {
            p.line(12.0, 3.5, 12.0, 20.5);
            p.line(3.5, 12.0, 20.5, 12.0);
            p.poly(&[(9.5, 6.0), (12.0, 3.5), (14.5, 6.0)], false);
            p.poly(&[(9.5, 18.0), (12.0, 20.5), (14.5, 18.0)], false);
            p.poly(&[(6.0, 9.5), (3.5, 12.0), (6.0, 14.5)], false);
            p.poly(&[(18.0, 9.5), (20.5, 12.0), (18.0, 14.5)], false);
        }
        Icon::Refresh => {
            p.arc(12.0, 12.0, 7.5, PI * 1.25, PI * 2.95);
            p.poly(&[(6.0, 3.5), (6.5, 7.5), (10.5, 7.0)], false);
        }
        Icon::Warning => {
            p.poly(&[(12.0, 3.5), (21.0, 19.5), (3.0, 19.5)], true);
            p.line(12.0, 9.5, 12.0, 14.0);
            p.dot(12.0, 16.8, 1.1);
        }
        Icon::Folder => {
            p.poly(&[(3.5, 7.0), (3.5, 19.0), (20.5, 19.0), (20.5, 8.5), (11.5, 8.5), (9.5, 5.5), (3.5, 5.5), (3.5, 7.0)], false);
        }
        Icon::Doc => {
            p.poly(&[(6.0, 3.5), (14.0, 3.5), (18.5, 8.0), (18.5, 20.5), (6.0, 20.5)], true);
            p.poly(&[(14.0, 3.5), (14.0, 8.0), (18.5, 8.0)], false);
            p.line(9.0, 12.5, 15.5, 12.5);
            p.line(9.0, 16.0, 15.5, 16.0);
        }
        Icon::Power => {
            p.arc(12.0, 13.0, 7.5, PI * 1.65, PI * 3.35);
            p.line(12.0, 3.5, 12.0, 11.0);
        }
        Icon::Battery => {
            p.rr(3.0, 7.5, 16.0, 9.0, 2.0);
            p.line(21.0, 10.5, 21.0, 13.5);
            p.poly(&[(11.5, 9.0), (9.0, 12.5), (12.5, 12.5), (10.5, 15.5)], false);
        }
        Icon::Chevron => p.poly(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)], false),
        Icon::Dock => {
            p.rr(2.5, 14.0, 19.0, 6.5, 3.0);
            p.rr(5.5, 8.5, 4.0, 4.0, 1.2);
            p.rr(10.0, 6.5, 4.0, 6.0, 1.2);
            p.rr(14.5, 8.5, 4.0, 4.0, 1.2);
        }
        Icon::Palette => {
            p.arc(12.0, 12.0, 8.5, PI * 0.15, PI * 1.85);
            p.poly(&[(20.3, 13.6), (16.5, 13.5), (15.5, 16.0), (17.8, 18.4)], false);
            p.dot(8.0, 10.0, 1.4);
            p.dot(11.5, 7.0, 1.4);
            p.dot(15.5, 8.5, 1.4);
            p.dot(8.5, 14.5, 1.4);
        }
        Icon::ArrowUp => {
            p.line(12.0, 5.0, 12.0, 19.0);
            p.poly(&[(6.5, 10.5), (12.0, 5.0), (17.5, 10.5)], false);
        }
        Icon::ArrowDown => {
            p.line(12.0, 5.0, 12.0, 19.0);
            p.poly(&[(6.5, 13.5), (12.0, 19.0), (17.5, 13.5)], false);
        }
        Icon::Taskbar => {
            p.rr(3.0, 4.5, 18.0, 15.0, 2.5);
            p.line(3.5, 15.5, 20.5, 15.5);
            p.dot(7.0, 17.7, 0.9);
            p.dot(10.0, 17.7, 0.9);
        }
        Icon::Sparkle => {
            p.fill_poly(&[(12.0, 3.0), (13.6, 10.4), (21.0, 12.0), (13.6, 13.6), (12.0, 21.0), (10.4, 13.6), (3.0, 12.0), (10.4, 10.4)]);
        }
    }
}

/// Hyalo's logo: a glass disc with a bright rim and a highlight.
pub fn logo(cv: &mut Canvas, cx: f32, cy: f32, r: f32, accent: Col) {
    if !cv.draw {
        return;
    }
    // Modern Windows 11 Fluent Liquid-Glass 4-Pane Logo (crisp rounded 2x2 glass tiles)
    let gap = (r * 0.16).max(1.2);
    let cell = (r * 1.48 - gap) * 0.5;
    let x0 = cx - cell - gap * 0.5;
    let y0 = cy - cell - gap * 0.5;
    let x1 = cx + gap * 0.5;
    let y1 = cy + gap * 0.5;
    let cr = (cell * 0.24).max(1.2);

    // Subtle Fluent luminous glow behind the 4 panes
    cv.glow(cx, cy, r * 1.15, accent.a(0.28));

    // Cohesive ice-white to Fluent sky-blue gradient across the 4 glass panes
    let tl_t = Col::rgb(0xE0F2FE);
    let tl_b = Col::rgb(0x7DD3FC);
    let tr_t = Col::rgb(0xBAE6FD);
    let tr_b = Col::rgb(0x38BDF8);
    let bl_t = Col::rgb(0x93C5FD);
    let bl_b = Col::rgb(0x3B82F6);
    let br_t = Col::rgb(0x60A5FA);
    let br_b = Col::rgb(0x2563EB);

    for (px, py, c0, c1) in [
        (x0, y0, tl_t, tl_b),
        (x1, y0, tr_t, tr_b),
        (x0, y1, bl_t, bl_b),
        (x1, y1, br_t, br_b),
    ] {
        cv.fill_rrect_grad(px, py, cell, cell, cr, &[(0.0, c0), (1.0, c1)], false);
        cv.stroke_rrect(px + 0.3, py + 0.3, cell - 0.6, cell - 0.6, cr, 0.7, Col::white(0.32));
    }
}
