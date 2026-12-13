//! Code-generated Apple-inspired Windows icons (ultra-lightweight: rendered once into cached
//! RGBA pixmaps via tiny-skia, 0% ongoing CPU and < 2 MB RAM).

use crate::core::{Item, Kind};
use danger_ui::gfx::{Canvas, Col, Fonts};
use danger_ui::icons::{self, Icon};
use tiny_skia::{FillRule, Paint, PathBuilder, Transform};

pub fn draw_fallback(cv: &mut Canvas, x: f32, y: f32, s: f32, it: &Item) {
    match it.kind {
        Kind::Downloads => danger_ui::app::stack_icon(cv, x, y, s, false),
        Kind::Bin => danger_ui::app::stack_icon(cv, x, y, s, true),
        _ => danger_ui::app::letter_tile(cv, x, y, s, &it.name),
    }
}

fn squircle(cv: &mut Canvas, x: f32, y: f32, s: f32, top: Col, bot: Col) {
    let r = s * 0.235;
    cv.fill_rrect_grad(x, y, s, s, r, &[(0.0, top), (1.0, bot)], false);
    cv.fill_rrect_grad(x + 1.0, y + 1.0, s - 2.0, s * 0.48, r, &[(0.0, Col::white(0.18)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x, y, s, s, r, (s * 0.014).max(0.8), Col::white(0.18));
}

fn poly(cv: &mut Canvas, pts: &[(f32, f32)], c: Col) {
    let mut pb = PathBuilder::new();
    for (i, &(a, b)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(a, b)
        } else {
            pb.line_to(a, b)
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        cv.fill_path(&p, c);
    }
}

/// Returns a custom code-generated Apple-inspired Windows icon if this app/item is recognized.
/// Falls back to `None` so unknown third-party apps seamlessly use their native Windows icon.
pub fn custom_icon(name: &str, path: &str, kind: Kind, px: u32, fonts: Fonts) -> Option<tiny_skia::Pixmap> {
    let key = match kind {
        Kind::Start => "Start",
        Kind::Home => "Home",
        Kind::Spotlight => "Spotlight",
        Kind::Downloads => "Downloads",
        Kind::Bin => "Recycle Bin",
        Kind::App => {
            let low = format!("{} {}", name, path).to_ascii_lowercase();
            if low.contains("explorer.exe") || low.contains("file explorer") {
                "File Explorer"
            } else if low.contains("brave") {
                "Brave"
            } else if low.contains("msedge") || low.contains("edge") {
                "Microsoft Edge"
            } else if low.contains("chrome") {
                "Google Chrome"
            } else if low.contains("firefox") {
                "Firefox"
            } else if low.contains("powershell") || low.contains("wt.exe") || low.contains("cmd.exe") || low.contains("terminal") {
                "Terminal"
            } else if low.contains("code.exe") || low.contains("visual studio code") {
                "Visual Studio Code"
            } else if low.contains("spotify") {
                "Spotify"
            } else if low.contains("discord") {
                "Discord"
            } else if low.contains("notepad") {
                "Notepad"
            } else if low.contains("dangeros") {
                "Danger OS Settings"
            } else if low.contains("this pc") || low.contains("computer") {
                "This PC"
            } else {
                return None;
            }
        }
    };
    Some(preview_icon(key, px, fonts))
}

/// Renders a crisp code-generated squircle icon into a `px` square pixmap.
pub fn preview_icon(which: &str, px: u32, fonts: Fonts) -> tiny_skia::Pixmap {
    let mut cv = Canvas::new(px, px, px as f32 / 100.0, fonts).unwrap();
    cv.clear();
    let (x, y, s) = (4.0, 4.0, 92.0);
    let k = s / 100.0;
    let p = |a: f32, b: f32| (x + a * k, y + b * k);
    match which {
        "Start" => {
            // Clean borderless Windows 11 4-pane glass logo (no heavy dark box!)
            let gap = 5.5 * k;
            let cell = 31.0 * k;
            let (ox, oy) = p(16.0, 16.0);
            let cols = [
                (0.0, 0.0, Col::rgb(0x55B8FF), Col::rgb(0x2B95F6)),
                (cell + gap, 0.0, Col::rgb(0x47A8FA), Col::rgb(0x1D82E6)),
                (0.0, cell + gap, Col::rgb(0x389CF5), Col::rgb(0x1273DA)),
                (cell + gap, cell + gap, Col::rgb(0x288CEB), Col::rgb(0x0A63C9)),
            ];
            for (dx, dy, c0, c1) in cols {
                cv.fill_rrect_grad(ox + dx, oy + dy, cell, cell, 4.0 * k, &[(0.0, c0), (1.0, c1)], false);
            }
        }
        "Home" => {
            // Clean borderless floating white Home icon
            let roof = [p(50.0, 14.0), p(86.0, 46.0), p(77.0, 46.0), p(50.0, 23.0), p(23.0, 46.0), p(14.0, 46.0)];
            poly(&mut cv, &roof, Col::white(0.96));
            let (a, b) = p(24.0, 44.0);
            cv.fill_rrect(a, b, 52.0 * k, 40.0 * k, 7.0 * k, Col::white(0.94));
            let (a, b) = p(42.0, 58.0);
            cv.fill_rrect(a, b, 16.0 * k, 26.0 * k, 4.0 * k, Col::rgb(0x3B82F6));
        }
        "Spotlight" => {
            // Clean borderless floating magnifying glass icon
            let (cx, cy) = p(43.0, 43.0);
            cv.stroke_circle(cx, cy, 24.0 * k, 7.5 * k, Col::white(0.96));
            let a = p(60.0, 60.0);
            let b = p(82.0, 82.0);
            cv.line(a.0, a.1, b.0, b.1, 8.5 * k, Col::white(0.96));
        }
        "This PC" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x2D3548), Col::rgb(0x161B26));
            let (a, b) = p(20.0, 24.0);
            cv.fill_rrect(a, b, 60.0 * k, 40.0 * k, 6.0 * k, Col::rgb(0xE2E8F0));
            let (a, b) = p(24.0, 28.0);
            cv.fill_rrect_grad(a, b, 52.0 * k, 32.0 * k, 3.5 * k, &[(0.0, Col::rgb(0x3B82F6)), (1.0, Col::rgb(0x1D4ED8))], false);
            let (a, b) = p(44.0, 64.0);
            cv.fill_rrect(a, b, 12.0 * k, 10.0 * k, 2.0 * k, Col::rgb(0xCBD5E1));
            let (a, b) = p(32.0, 72.0);
            cv.fill_rrect(a, b, 36.0 * k, 5.0 * k, 2.5 * k, Col::rgb(0xE2E8F0));
        }
        "File Explorer" => {
            squircle(&mut cv, x, y, s, Col::rgb(0xFFF9EC), Col::rgb(0xEDE2C8));
            let (a, b) = p(16.0, 25.0);
            cv.fill_rrect(a, b, 31.0 * k, 16.0 * k, 4.5 * k, Col::rgb(0xD9981E));
            let (a, b) = p(16.0, 31.0);
            cv.fill_rrect_grad(a, b, 68.0 * k, 49.0 * k, 7.0 * k, &[(0.0, Col::rgb(0xF5BE41)), (1.0, Col::rgb(0xD99416))], false);
            let (a, b) = p(16.0, 40.0);
            cv.fill_rrect_grad(a, b, 68.0 * k, 40.0 * k, 7.0 * k, &[(0.0, Col::rgb(0xFFDC73)), (1.0, Col::rgb(0xF3B63A))], false);
            let (a, b) = p(16.0, 58.0);
            cv.fill_rrect(a, b, 68.0 * k, 7.0 * k, 0.0, Col::rgb(0x3B82F6).a(0.90));
        }
        "Brave" => {
            squircle(&mut cv, x, y, s, Col::rgb(0xFF6B2B), Col::rgb(0xD92D1A));
            let shield = [p(50.0, 18.0), p(76.0, 30.0), p(70.0, 66.0), p(50.0, 82.0), p(30.0, 66.0), p(24.0, 30.0)];
            poly(&mut cv, &shield, Col::white(0.96));
            let face = [p(50.0, 30.0), p(66.0, 42.0), p(58.0, 68.0), p(42.0, 68.0), p(34.0, 42.0)];
            poly(&mut cv, &face, Col::rgb(0xFF551A));
            let nose = [p(44.0, 50.0), p(56.0, 50.0), p(50.0, 62.0)];
            poly(&mut cv, &nose, Col::white(0.95));
        }
        "Google Chrome" => {
            squircle(&mut cv, x, y, s, Col::rgb(0xF8FAFC), Col::rgb(0xE2E8F0));
            let (cx, cy) = p(50.0, 50.0);
            cv.fill_circle(cx, cy, 30.0 * k, Col::rgb(0xEA4335));
            cv.fill_circle(cx + 8.0 * k, cy + 10.0 * k, 20.0 * k, Col::rgb(0xFBBC05));
            cv.fill_circle(cx - 10.0 * k, cy + 10.0 * k, 20.0 * k, Col::rgb(0x34A853));
            cv.fill_circle(cx, cy, 15.0 * k, Col::white(1.0));
            cv.fill_circle(cx, cy, 11.0 * k, Col::rgb(0x4285F4));
        }
        "Firefox" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x311B6E), Col::rgb(0x160C38));
            let (cx, cy) = p(50.0, 50.0);
            cv.fill_circle(cx, cy, 29.0 * k, Col::rgb(0xFF7139));
            cv.fill_circle(cx + 5.0 * k, cy - 4.0 * k, 18.0 * k, Col::rgb(0x3B82F6));
            cv.glow(cx - 8.0 * k, cy - 8.0 * k, 18.0 * k, Col::rgb(0xFDE047).a(0.65));
        }
        "Microsoft Edge" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x0B3D6E), Col::rgb(0x061F3A));
            let (cx, cy) = p(50.0, 52.0);
            cv.stroke_circle(cx, cy, 25.0 * k, 13.0 * k, Col::rgb(0x2DB3F0));
            cv.stroke_circle(cx + 4.0 * k, cy + 3.0 * k, 15.0 * k, 9.0 * k, Col::rgb(0x45D483));
            cv.fill_circle(cx + 10.0 * k, cy - 4.0 * k, 9.0 * k, Col::rgb(0x0B3D6E));
            cv.glow(cx - 10.0 * k, cy - 14.0 * k, 22.0 * k, Col::white(0.25));
        }
        "Visual Studio Code" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x3FA7FF), Col::rgb(0x1468D8));
            let w = 9.0 * k;
            let a = p(36.0, 32.0);
            let b = p(20.0, 50.0);
            let c = p(36.0, 68.0);
            cv.line(a.0, a.1, b.0, b.1, w, Col::white(0.97));
            cv.line(b.0, b.1, c.0, c.1, w, Col::white(0.97));
            let a = p(64.0, 32.0);
            let b = p(80.0, 50.0);
            let c = p(64.0, 68.0);
            cv.line(a.0, a.1, b.0, b.1, w, Col::white(0.97));
            cv.line(b.0, b.1, c.0, c.1, w, Col::white(0.97));
            let a = p(56.0, 26.0);
            let b = p(44.0, 74.0);
            cv.line(a.0, a.1, b.0, b.1, 7.0 * k, Col::white(0.75));
        }
        "Terminal" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x2B3040), Col::rgb(0x12151D));
            let (a, b) = p(12.0, 14.0);
            cv.fill_rrect(a, b, 76.0 * k, 10.0 * k, 3.0 * k, Col::white(0.08));
            let w = 8.0 * k;
            let a = p(24.0, 40.0);
            let b = p(40.0, 52.0);
            let c = p(24.0, 64.0);
            cv.line(a.0, a.1, b.0, b.1, w, Col::rgb(0x5EF0A0));
            cv.line(b.0, b.1, c.0, c.1, w, Col::rgb(0x5EF0A0));
            let (a, b2) = p(48.0, 62.0);
            cv.fill_rrect(a, b2, 26.0 * k, 7.0 * k, 3.5 * k, Col::white(0.85));
        }
        "Spotify" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x23262B), Col::rgb(0x0C0D0F));
            let (cx, cy) = p(50.0, 50.0);
            cv.fill_circle(cx, cy, 30.0 * k, Col::rgb(0x1ED760));
            for (i, (yy, ww)) in [(40.0f32, 36.0f32), (51.0, 30.0), (61.0, 24.0)].iter().enumerate() {
                let (a, b) = p(50.0 - ww / 2.0 - 2.0, *yy);
                cv.fill_rrect(a, b, *ww * k, (6.5 - i as f32) * k, 3.0 * k, Col::rgb(0x0C0D0F));
            }
        }
        "Discord" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x7983F5), Col::rgb(0x4A52D9));
            let (a, b) = p(22.0, 32.0);
            cv.fill_rrect(a, b, 56.0 * k, 38.0 * k, 16.0 * k, Col::white(0.97));
            let (a, b) = p(24.0, 60.0);
            poly(&mut cv, &[(a, b), (a + 10.0 * k, b + 10.0 * k), (a + 14.0 * k, b)], Col::white(0.97));
            let (a, b) = p(66.0, 60.0);
            poly(&mut cv, &[(a + 10.0 * k, b), (a, b + 10.0 * k), (a - 4.0 * k, b)], Col::white(0.97));
            let (a, b) = p(39.0, 50.0);
            cv.fill_circle(a, b, 5.5 * k, Col::rgb(0x5865F2));
            let (a, b) = p(61.0, 50.0);
            cv.fill_circle(a, b, 5.5 * k, Col::rgb(0x5865F2));
        }
        "Notepad" => {
            squircle(&mut cv, x, y, s, Col::rgb(0xE9F2FF), Col::rgb(0xC9DBF5));
            let (a, b) = p(24.0, 18.0);
            cv.fill_rrect(a, b, 52.0 * k, 66.0 * k, 6.0 * k, Col::white(1.0));
            cv.stroke_rrect(a, b, 52.0 * k, 66.0 * k, 6.0 * k, 1.0, Col::rgb(0x9DB6DA));
            for i in 0..5 {
                let (a, b) = p(32.0, 32.0 + i as f32 * 10.0);
                cv.fill_rrect(a, b, (36.0 - (i % 2) as f32 * 10.0) * k, 3.5 * k, 1.7 * k, Col::rgb(0x6B8CC0));
            }
            let (a, b) = p(24.0, 18.0);
            cv.fill_rrect(a, b, 52.0 * k, 8.0 * k, 4.0 * k, Col::rgb(0x2F80ED));
        }
        "Danger OS Settings" => {
            let (cx, cy) = p(50.0, 50.0);
            icons::logo(&mut cv, cx, cy, 46.0 * k, Col::rgb(0x4C8DFF));
        }
        "Downloads" => {
            squircle(&mut cv, x, y, s, Col::rgb(0x6DB4FF), Col::rgb(0x2D6CE0));
            let (a, b) = p(26.0, 22.0);
            icons::draw(&mut cv, Icon::ArrowDown, a, b, 48.0 * k, Col::white(0.97));
            let (a, b) = p(28.0, 74.0);
            cv.fill_rrect(a, b, 44.0 * k, 6.0 * k, 3.0 * k, Col::white(0.97));
        }
        "Recycle Bin" => {
            squircle(&mut cv, x, y, s, Col::rgb(0xEEF2F8), Col::rgb(0xCBD5E1));
            let (a, b) = p(26.0, 28.0);
            cv.fill_rrect_grad(a, b, 48.0 * k, 54.0 * k, 7.0 * k, &[(0.0, Col::rgb(0xFFFFFF).a(0.96)), (1.0, Col::rgb(0x94A3B8).a(0.95))], false);
            for i in 0..4 {
                let (a, b) = p(34.0 + i as f32 * 9.5, 36.0);
                cv.fill_rrect(a, b, 3.0 * k, 38.0 * k, 1.5 * k, Col::rgb(0x64748B));
            }
            let (a, b) = p(21.0, 20.0);
            cv.fill_rrect(a, b, 58.0 * k, 8.0 * k, 4.0 * k, Col::rgb(0x94A3B8));
        }
        other => {
            let it = Item::new("", other, "", Kind::App, true);
            draw_fallback(&mut cv, x, y, s, &it);
        }
    }
    let _ = (FillRule::Winding, Paint::default(), Transform::identity());
    cv.pm
}
