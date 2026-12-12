//! Renders the settings window to PNG files on any OS, composited onto a stand-in desktop with
//! the blur DWM would draw behind it. Usage:
//!   cargo run -p hyalo-ui --example preview --features png -- <out_dir> [unused] [scale] [thumbs_dir] [dock_icons_dir]
//! thumbs_dir holds the widget gallery PNGs (`widgets-preview <out> <fonts> gallery` writes them,
//! the same files `hyalo-widgets.exe --gallery` writes on Windows); dock_icons_dir the app icons
//! the dock preview writes (on Windows hyalo-dock.exe caches the real ones in the same format).
use hyalo_ui::app::{App, Page, ProcStat, Status, H, RADIUS, W};
use hyalo_ui::config::Config;
use hyalo_ui::core::{Input, UiState};
use hyalo_ui::dock_cfg::DockDoc;
use hyalo_ui::gfx::{Canvas, Fonts};
use hyalo_ui::preview_kit;
use hyalo_ui::widgets_cfg::WidgetsDoc;
use std::time::Instant;
use tiny_skia::Pixmap;

fn load_dir(dir: Option<&String>) -> Vec<(String, Pixmap)> {
    let mut v = vec![];
    if let Some(dir) = dir {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if let (Some(stem), Ok(px)) = (p.file_stem().and_then(|s| s.to_str()), Pixmap::load_png(&p)) {
                    v.push((stem.to_string(), px));
                }
            }
        }
    }
    v
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().cloned().unwrap_or_else(|| ".".into());
    let scale: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let fdir = concat!(env!("CARGO_MANIFEST_DIR"), "/preview/fonts/");
    let reg = std::fs::read(format!("{fdir}Inter-Regular.ttf")).expect("font");
    let sb = std::fs::read(format!("{fdir}Inter-SemiBold.ttf")).expect("font");
    let (pw, ph) = ((W * scale) as u32, (H * scale) as u32);
    let mut cv = Canvas::new(pw, ph, scale, Fonts::new(&reg, &sb).unwrap()).unwrap();

    let cfg = Config::default(); // v0.6 default: Gallery Dark
    let mut wdoc = WidgetsDoc::default();
    wdoc.set_bool("enabled", true);
    wdoc.add("clock", "medium", 1920);
    wdoc.add("weather", "medium", 1920);
    let ddoc = DockDoc::with_apps(&[
        ("File Explorer", "C:\\Windows\\explorer.exe"),
        ("Microsoft Edge", "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe"),
        ("Visual Studio Code", "C:\\Users\\you\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe"),
        ("Terminal", "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"),
        ("Spotify", "C:\\Users\\you\\AppData\\Roaming\\Spotify\\Spotify.exe"),
        ("Discord", "C:\\Users\\you\\AppData\\Local\\Discord\\Update.exe"),
        ("Notepad", "C:\\Windows\\System32\\notepad.exe"),
    ]);
    let status = Status {
        version: env!("CARGO_PKG_VERSION").into(),
        os_build: 19045,
        win11: false,
        engine_procs: 1,
        engine_outdated: false,
        widgets_running: true,
        widgets_found: true,
        on_battery: false,
        screen_w: 1920,
        dock_running: true,
        dock_found: true,
        monitors: 2,
    };
    let mut app = App::new(cfg, wdoc, status);
    app.ddoc = ddoc;
    for (k, px) in load_dir(args.get(3)) {
        app.thumbs.insert(k, px);
    }
    for (k, px) in load_dir(args.get(4)) {
        app.dock_icons.insert(k, px);
    }
    app.stats = vec![
        ProcStat { name: "Hyalo (tray + settings)".into(), note: "hyalo.exe, sleeping unless you change something".into(), cpu: Some(0.4), ram_mb: Some(6.4) },
        ProcStat { name: "Desktop widgets".into(), note: "hyalo-widgets.exe".into(), cpu: Some(0.1), ram_mb: Some(9.8) },
        ProcStat { name: "Dock".into(), note: "hyalo-dock.exe, wakes on hover and app start/stop".into(), cpu: Some(0.0), ram_mb: Some(7.9) },
        ProcStat { name: "Glass engine".into(), note: "Runs inside explorer.exe (1 process), only while it paints".into(), cpu: None, ram_mb: None },
    ];

    // desktop with a margin around the window
    let margin = (70.0 * scale) as u32;
    let (dw, dh) = (pw + 2 * margin, ph + 2 * margin);
    let desk = preview_kit::wallpaper(dw, dh);
    let blurred = preview_kit::blur(&desk, 30.0 * scale);

    let shots: [(&str, Page, f32); 10] = [
        ("v06-settings-home", Page::Home, 0.0),
        ("v06-settings-themes", Page::Themes, 0.0),
        ("v06-settings-explorer", Page::Glass, 0.0),
        ("v06-settings-explorer-2", Page::Glass, 760.0),
        ("v06-settings-widgets", Page::Widgets, 0.0),
        ("v06-settings-dock", Page::Dock, 0.0),
        ("v06-settings-dock-2", Page::Dock, 700.0),
        ("v06-settings-dock-3", Page::Dock, 1400.0),
        ("v06-settings-performance", Page::Perf, 0.0),
        ("v06-settings-about", Page::About, 0.0),
    ];
    let mut st = UiState::default();
    st.dt = 1.0;
    for (name, page, scroll) in shots {
        app.set_page(page);
        let mut inp = Input::default();
        inp.mx = -100.0;
        for _ in 0..4 {
            app.set_scroll(scroll);
            hyalo_ui::run_frame(&mut app, &mut cv, &inp, &mut st, true);
        }
        let t = Instant::now();
        let n = 10;
        for _ in 0..n {
            hyalo_ui::run_frame(&mut app, &mut cv, &inp, &mut st, true);
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        inp.end_frame();
        let mut img = desk.clone();
        preview_kit::composite_window(&mut img, &blurred, &cv.pm, margin as i32, margin as i32, RADIUS * scale);
        let path = format!("{out}/{name}.png");
        img.save_png(&path).unwrap();
        println!("{path}: paint {ms:.2} ms/frame ({pw}x{ph})");
    }
}
