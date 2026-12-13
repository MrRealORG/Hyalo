//! Concept renders of File Explorer (Windows 10, dark mode) under the v0.6 Explorer looks.
//! These are mock-ups drawn with Danger OS's own canvas, not screenshots: they show what each look
//! is designed to do, with Windows 10's limits drawn honestly (the caption buttons keep
//! Windows' dark frame behind them).
//!   cargo run -p danger-ui --example explorer_concept --features png -- <out_dir>
use danger_ui::config::Config;
use danger_ui::gfx::{Canvas, Col, Fonts, Weight};
use danger_ui::icons::{self, Icon};
use danger_ui::preview_kit;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

struct Look {
    tint: Col,
    alpha: f32,
    band: bool,
    pills: bool,
    nav_shade: f32,
    collapse: bool,
    shadow: f32,
    accent: Col,
    name: &'static str,
    note: &'static str,
}

fn look(key: &str) -> Look {
    let c = Config::default().with_style(key);
    let tint = Col::rgb(c.tint_display(true));
    let alpha = if key == "clear" { 0.35f32.max(0.30) } else { c.opacity as f32 / 100.0 };
    Look {
        tint,
        alpha,
        band: c.band_solid,
        pills: c.pill_selection,
        nav_shade: c.nav_shade as f32 / 100.0,
        collapse: c.collapse_ribbon,
        shadow: c.text_shadow as f32 / 100.0,
        accent: Col::rgb(0x4C8DFF),
        name: match key {
            "gallery" => "Gallery Dark (new default)",
            "clear" => "Clear glass (the v0.5 look)",
            _ => "Frost",
        },
        note: match key {
            "gallery" => "Tint #1A1826 at 66 %, one-colour toolbar band, collapsed ribbon, accent pills, shaded navigation pane",
            "clear" => "Auto tint at 35 %: the ribbon and title strip stay Windows-black, the address row grey",
            _ => "Tint #39435A at 52 %, band, collapsed ribbon, pills",
        },
    }
}

fn fonts() -> Fonts {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/preview/fonts/");
    Fonts::new(&std::fs::read(format!("{d}Inter-Regular.ttf")).unwrap(), &std::fs::read(format!("{d}Inter-SemiBold.ttf")).unwrap()).unwrap()
}

fn folder(cv: &mut Canvas, x: f32, y: f32, s: f32) {
    cv.fill_rrect(x, y + s * 0.05, s * 0.45, s * 0.25, s * 0.06, Col::rgb(0xD9A12A));
    cv.fill_rrect_grad(x, y + s * 0.18, s, s * 0.7, s * 0.08, &[(0.0, Col::rgb(0xFFD866)), (1.0, Col::rgb(0xF0B23A))], false);
}

fn doc_icon(cv: &mut Canvas, x: f32, y: f32, s: f32, c: Col) {
    cv.fill_rrect(x + s * 0.15, y, s * 0.7, s * 0.95, s * 0.1, Col::white(0.92));
    cv.fill_rrect(x + s * 0.15, y + s * 0.62, s * 0.7, s * 0.33, s * 0.1, c);
}

/// Text with the readability shadow (like the DLL's glass text).
fn text_sh(cv: &mut Canvas, x: f32, y: f32, size: f32, w: Weight, c: Col, s: &str, shadow: f32) {
    if shadow > 0.0 {
        cv.text(x + 1.0, y + 1.0, size, w, Col::black(0.6 * shadow), s);
    }
    cv.text(x, y, size, w, c, s);
}

fn draw_window(cv: &mut Canvas, blur: &Pixmap, wx: f32, wy: f32, w: f32, h: f32, l: &Look) {
    let s = cv.scale;
    // glass = blurred desktop + tint (what DWM's blur accent does)
    cv.fill_rrect_pattern(wx, wy, w, h, 0.0, blur, Transform::identity());
    cv.fill_rrect(wx, wy, w, h, 0.0, l.tint.a(l.alpha));
    let fg = Col::white(0.94);
    let fg2 = Col::white(0.62);
    let sh = l.shadow;
    let (t_h, tab_h, rib_h, adr_h) = (30.0, 26.0, if l.collapse { 0.0 } else { 94.0 }, 40.0);
    let band_h = t_h + tab_h + rib_h + adr_h;
    if l.band {
        cv.fill_rrect(wx, wy, w, band_h, 0.0, l.tint);
        cv.fill_rrect(wx, wy + band_h, w, 1.0, 0.0, Col::white(0.07));
        // Windows 10 keeps its own dark frame behind the caption buttons
        cv.fill_rrect(wx + w - 138.0, wy, 138.0, t_h, 0.0, Col::rgb(0x000000));
    } else {
        cv.fill_rrect(wx, wy, w, t_h + tab_h, 0.0, Col::rgb(0x000000));
        if rib_h > 0.0 {
            cv.fill_rrect(wx, wy + t_h + tab_h, w, rib_h, 0.0, Col::rgb(0x0A0A0A));
        }
        cv.fill_rrect(wx, wy + t_h + tab_h + rib_h, w, adr_h, 0.0, Col::rgb(0x2B2B2B).a(0.92));
    }
    // title strip
    folder(cv, wx + 10.0, wy + 7.0, 16.0);
    cv.text(wx + 36.0, wy + 6.0, 12.5, Weight::Regular, fg, "Documents");
    for (i, ic) in [Icon::Minimize, Icon::Glass, Icon::Close].iter().enumerate() {
        let bx = wx + w - 138.0 + i as f32 * 46.0;
        if *ic == Icon::Glass {
            cv.stroke_rrect(bx + 18.0, wy + 10.0, 10.0, 10.0, 0.0, 1.0, Col::white(0.9));
        } else {
            icons::draw(cv, *ic, bx + 16.0, wy + 8.0, 14.0, Col::white(0.9));
        }
    }
    // tabs
    let ty = wy + t_h;
    cv.fill_rrect(wx + 6.0, ty + 1.0, 50.0, tab_h - 2.0, 0.0, Col::rgb(0x1979CA));
    cv.text(wx + 18.0, ty + 4.0, 12.0, Weight::Regular, Col::white(1.0), "File");
    for (i, t) in ["Home", "Share", "View"].iter().enumerate() {
        text_sh(cv, wx + 72.0 + i as f32 * 62.0, ty + 4.0, 12.0, Weight::Regular, fg, t, if l.band { 0.0 } else { sh });
    }
    icons::draw(cv, Icon::Chevron, wx + w - 50.0, ty + 6.0, 13.0, fg2);
    // ribbon (expanded, Windows' own black)
    if rib_h > 0.0 {
        let ry = ty + tab_h;
        let groups = [("Clipboard", 3), ("Organise", 4), ("New", 2), ("Open", 3), ("Select", 3)];
        let mut gx = wx + 12.0;
        for (name, n) in groups {
            for k in 0..n {
                let bx = gx + k as f32 * 52.0;
                cv.fill_rrect(bx + 12.0, ry + 12.0, 28.0, 28.0, 4.0, Col::white(0.75).a(0.65));
                cv.text(bx + 4.0, ry + 46.0, 10.5, Weight::Regular, Col::white(0.85), ["Pin", "Copy", "Paste", "Move", "Rename", "New", "Open"][k % 7]);
            }
            let gw = n as f32 * 52.0;
            let tw = cv.text_w(10.5, Weight::Regular, name);
            cv.text(gx + (gw - tw) / 2.0, ry + 72.0, 10.5, Weight::Regular, Col::white(0.55), name);
            gx += gw + 10.0;
            cv.fill_rrect(gx - 6.0, ry + 8.0, 1.0, 78.0, 0.0, Col::white(0.12));
        }
    }
    // address row
    let ay = ty + tab_h + rib_h;
    for (i, ic) in [Icon::ArrowUp, Icon::ArrowUp, Icon::ArrowUp].iter().enumerate() {
        let _ = ic;
        let bx = wx + 12.0 + i as f32 * 28.0;
        let c = if i == 1 { fg2.mul_a(0.6) } else { fg2 };
        let a = ["‹", "›", "↑"][i];
        cv.text(bx + 4.0, ay + 7.0, 18.0, Weight::Regular, c, a);
    }
    let (ax, aw) = (wx + 100.0, w - 100.0 - 300.0);
    if l.band {
        cv.fill_rrect(ax, ay + 7.0, aw, adr_h - 14.0, (adr_h - 14.0) / 2.0, Col::white(0.075));
        cv.stroke_rrect(ax, ay + 7.0, aw, adr_h - 14.0, (adr_h - 14.0) / 2.0, 1.0, Col::white(0.09));
        cv.fill_rrect(wx + w - 288.0, ay + 7.0, 276.0, adr_h - 14.0, (adr_h - 14.0) / 2.0, Col::white(0.075));
        cv.stroke_rrect(wx + w - 288.0, ay + 7.0, 276.0, adr_h - 14.0, (adr_h - 14.0) / 2.0, 1.0, Col::white(0.09));
    } else {
        cv.fill_rrect(ax, ay + 7.0, aw, adr_h - 14.0, 0.0, Col::rgb(0x191919));
        cv.stroke_rrect(ax, ay + 7.0, aw, adr_h - 14.0, 0.0, 1.0, Col::white(0.12));
        cv.fill_rrect(wx + w - 288.0, ay + 7.0, 276.0, adr_h - 14.0, 0.0, Col::rgb(0x191919));
        cv.stroke_rrect(wx + w - 288.0, ay + 7.0, 276.0, adr_h - 14.0, 0.0, 1.0, Col::white(0.12));
    }
    folder(cv, ax + 12.0, ay + 13.0, 14.0);
    cv.text(ax + 34.0, ay + 11.0, 12.0, Weight::Regular, fg, "This PC   ›   Documents");
    cv.text(wx + w - 270.0, ay + 11.0, 12.0, Weight::Regular, fg2, "Search Documents");
    // navigation pane
    let by = wy + band_h + 1.0;
    let st_h = 24.0;
    let bh = h - band_h - 1.0 - st_h;
    let nav_w = 230.0;
    if l.nav_shade > 0.0 {
        cv.fill_rrect(wx, by, nav_w, bh, 0.0, Col::black(l.nav_shade));
    }
    let nav = [
        ("Quick access", true, 0),
        ("Desktop", false, 1),
        ("Downloads", false, 1),
        ("Documents", false, 1),
        ("Pictures", false, 1),
        ("This PC", true, 0),
        ("3D Objects", false, 1),
        ("Music", false, 1),
        ("Videos", false, 1),
        ("Local Disk (C:)", false, 1),
        ("Network", true, 0),
    ];
    for (i, (n, top, ind)) in nav.iter().enumerate() {
        let ry = by + 10.0 + i as f32 * 28.0;
        if ry + 26.0 > by + bh {
            break;
        }
        let x0 = wx + 14.0 + *ind as f32 * 16.0;
        if *n == "Documents" {
            if l.pills {
                cv.fill_rrect(wx + 8.0, ry, nav_w - 16.0, 26.0, 9.0, l.accent.a(0.33));
                cv.stroke_rrect(wx + 8.0, ry, nav_w - 16.0, 26.0, 9.0, 1.0, l.accent.a(0.59));
            } else {
                cv.fill_rrect(wx, ry, nav_w, 26.0, 0.0, Col::rgb(0x777777).a(0.42));
            }
        } else if *n == "Downloads" && l.pills {
            cv.fill_rrect(wx + 8.0, ry, nav_w - 16.0, 26.0, 9.0, Col::white(0.08));
        }
        if *top {
            icons::draw(cv, if i == 0 { Icon::Sparkle } else { Icon::Taskbar }, x0, ry + 5.0, 16.0, Col::rgb(0x6CB8FF));
        } else {
            folder(cv, x0, ry + 5.0, 16.0);
        }
        text_sh(cv, x0 + 24.0, ry + 4.0, 12.5, Weight::Regular, fg, n, sh);
    }
    // content: details view
    let cx = wx + nav_w + 1.0;
    let cw = w - nav_w - 1.0;
    let cols = [("Name", 0.0), ("Date modified", 0.42), ("Type", 0.66), ("Size", 0.86)];
    for (n, f) in cols {
        text_sh(cv, cx + 24.0 + f * (cw - 40.0), by + 8.0, 12.0, Weight::Regular, fg2, n, sh);
    }
    cv.fill_rrect(cx + 12.0, by + 32.0, cw - 24.0, 1.0, 0.0, Col::white(0.07));
    let rows = [
        ("Danger OS", "04/12/2026 15:22", "File folder", "", true),
        ("Invoices", "02/12/2026 09:10", "File folder", "", true),
        ("Photos 2026", "28/11/2026 19:47", "File folder", "", true),
        ("Projects", "04/12/2026 11:03", "File folder", "", true),
        ("Trip to Lisbon", "21/11/2026 08:30", "File folder", "", true),
        ("budget-2027.xlsx", "03/12/2026 22:15", "Microsoft Excel", "48 KB", false),
        ("contract-draft.pdf", "01/12/2026 14:02", "PDF Document", "312 KB", false),
        ("notes.txt", "04/12/2026 10:41", "Text Document", "3 KB", false),
        ("presentation.pptx", "30/11/2026 17:55", "PowerPoint", "2.1 MB", false),
        ("readme.md", "26/11/2026 12:12", "Markdown", "6 KB", false),
        ("screenshot.png", "04/12/2026 15:30", "PNG image", "854 KB", false),
    ];
    for (i, (n, d, t, sz, isf)) in rows.iter().enumerate() {
        let ry = by + 40.0 + i as f32 * 30.0;
        if ry + 28.0 > by + bh {
            break;
        }
        if i == 3 {
            if l.pills {
                cv.fill_rrect(cx + 10.0, ry, cw - 20.0, 28.0, 9.0, l.accent.a(0.33));
                cv.stroke_rrect(cx + 10.0, ry, cw - 20.0, 28.0, 9.0, 1.0, l.accent.a(0.59));
            } else {
                cv.fill_rrect(cx, ry, cw, 28.0, 0.0, Col::rgb(0x777777).a(0.42));
                cv.stroke_rrect(cx, ry, cw, 28.0, 0.0, 1.0, Col::rgb(0x999999).a(0.6));
            }
        } else if i == 6 {
            if l.pills {
                cv.fill_rrect(cx + 10.0, ry, cw - 20.0, 28.0, 9.0, Col::white(0.08));
            } else {
                cv.fill_rrect(cx, ry, cw, 28.0, 0.0, Col::white(0.10));
            }
        }
        if *isf {
            folder(cv, cx + 24.0, ry + 6.0, 17.0);
        } else {
            let c = match i {
                5 => Col::rgb(0x21A366),
                6 => Col::rgb(0xE5484D),
                8 => Col::rgb(0xD35230),
                10 => Col::rgb(0x8E6CEF),
                _ => Col::rgb(0x6C8EBF),
            };
            doc_icon(cv, cx + 25.0, ry + 5.0, 17.0, c);
        }
        let colx = |f: f32| cx + 24.0 + f * (cw - 40.0);
        text_sh(cv, cx + 52.0, ry + 6.0, 12.5, Weight::Regular, fg, n, sh);
        text_sh(cv, colx(0.42), ry + 6.0, 12.5, Weight::Regular, fg2, d, sh);
        text_sh(cv, colx(0.66), ry + 6.0, 12.5, Weight::Regular, fg2, t, sh);
        text_sh(cv, colx(0.86), ry + 6.0, 12.5, Weight::Regular, fg2, sz, sh);
    }
    // status bar
    text_sh(cv, wx + 12.0, wy + h - st_h + 4.0, 11.5, Weight::Regular, fg2, "11 items    1 item selected", sh);
    cv.stroke_rrect(wx, wy, w, h, 0.0, 1.0, Col::white(0.16));
    let _ = s;
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let scale = 1.0;
    let (dw, dh) = (1600.0f32, 1000.0f32);
    let desk = preview_kit::wallpaper((dw * scale) as u32, (dh * scale) as u32);
    let blur = preview_kit::blur(&desk, 28.0 * scale);
    let mut sheet: Vec<Pixmap> = vec![];
    for key in ["gallery", "clear", "frost"] {
        let l = look(key);
        let mut cv = Canvas::new((dw * scale) as u32, (dh * scale) as u32, scale, fonts()).unwrap();
        cv.clear();
        let (wx, wy, ww, wh) = (180.0, 120.0, 1240.0, 780.0);
        // window shadow
        cv.soft_shadow(wx, wy, ww, wh, 2.0, 30.0, 14.0, 0.9);
        draw_window(&mut cv, &blur, wx, wy, ww, wh, &l);
        // label
        let tag = "CONCEPT · drawn by Danger OS's preview tool, not a Windows screenshot";
        let tw = cv.text_w(12.0, Weight::Semibold, tag) + 28.0;
        cv.fill_rrect(24.0, 24.0, tw, 30.0, 15.0, Col::rgb(0x1E1B2E).a(0.92));
        cv.stroke_rrect(24.0, 24.0, tw, 30.0, 15.0, 1.0, Col::white(0.14));
        cv.text(38.0, 30.0, 12.0, Weight::Semibold, Col::rgb(0xFFC857), tag);
        cv.text(180.0, 68.0, 20.0, Weight::Semibold, Col::white(0.96), l.name);
        cv.text(180.0, 96.0, 12.5, Weight::Regular, Col::white(0.7), l.note);
        let mut img = desk.clone();
        img.draw_pixmap(0, 0, cv.pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let name = match key {
            "gallery" => "v06-explorer-gallery-dark",
            "clear" => "v06-explorer-clear-glass",
            _ => "v06-explorer-frost",
        };
        img.save_png(format!("{out}/{name}.png")).unwrap();
        sheet.push(img);
        println!("{out}/{name}.png");
    }
    // Optional: Gallery Dark over a bright photo wallpaper (the hard case for readability).
    if let Some(bp) = std::env::args().nth(2) {
        if let Ok(src) = Pixmap::load_png(&bp) {
            let mut bright = Pixmap::new(dw as u32, dh as u32).unwrap();
            let k = (dw / src.width() as f32).max(dh / src.height() as f32);
            bright.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() }, Transform::from_scale(k, k), None);
            let bblur = preview_kit::blur(&bright, 28.0);
            let l = look("gallery");
            let mut cv = Canvas::new(dw as u32, dh as u32, 1.0, fonts()).unwrap();
            cv.clear();
            let (wx, wy, ww, wh) = (180.0, 120.0, 1240.0, 780.0);
            cv.soft_shadow(wx, wy, ww, wh, 2.0, 30.0, 14.0, 0.9);
            draw_window(&mut cv, &bblur, wx, wy, ww, wh, &l);
            let tag = "CONCEPT · Gallery Dark over a bright photo wallpaper";
            let tw = cv.text_w(12.0, Weight::Semibold, tag) + 28.0;
            cv.fill_rrect(24.0, 24.0, tw, 30.0, 15.0, Col::rgb(0x1E1B2E).a(0.92));
            cv.text(38.0, 30.0, 12.0, Weight::Semibold, Col::rgb(0xFFC857), tag);
            let mut img = bright.clone();
            img.draw_pixmap(0, 0, cv.pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            img.save_png(format!("{out}/v06-explorer-gallery-dark-bright-wallpaper.png")).unwrap();
            println!("{out}/v06-explorer-gallery-dark-bright-wallpaper.png");
        }
    }
}
