//! Renders the settings window to PNG files on any OS, composited onto a stand-in desktop with
//! the blur DWM would draw behind it. Usage:
//!   cargo run -p danger-ui --example preview --features png -- <out_dir> [unused] [scale] [thumbs_dir] [dock_icons_dir]
//! thumbs_dir holds the widget gallery PNGs (`widgets-preview <out> <fonts> gallery` writes them,
//! the same files `DangerOS-Widgets.exe --gallery` writes on Windows); dock_icons_dir the app icons
//! the dock preview writes (on Windows DangerOS-Dock.exe caches the real ones in the same format).
use danger_ui::app::{App, Page, ProcStat, Status, H, RADIUS, W};
use danger_ui::config::Config;
use danger_ui::core::{Input, UiState};
use danger_ui::dock_cfg::DockDoc;
use danger_ui::gfx::{Canvas, Fonts};
use danger_ui::preview_kit;
use danger_ui::widgets_cfg::WidgetsDoc;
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
        ProcStat { name: "Danger OS (tray + settings)".into(), note: "DangerOS.exe, sleeping unless you change something".into(), cpu: Some(0.4), ram_mb: Some(6.4) },
        ProcStat { name: "Desktop widgets".into(), note: "DangerOS-Widgets.exe".into(), cpu: Some(0.1), ram_mb: Some(9.8) },
        ProcStat { name: "Dock".into(), note: "DangerOS-Dock.exe, wakes on hover and app start/stop".into(), cpu: Some(0.0), ram_mb: Some(7.9) },
        ProcStat { name: "Glass engine".into(), note: "Runs inside explorer.exe (1 process), only while it paints".into(), cpu: None, ram_mb: None },
    ];

    {
        use danger_ui::optimize::*;
        let o = &mut app.opt;
        o.build = 19045;
        o.sys = Some(Sys {
            cpu: 14.0,
            ram_used: 9_800_000_000,
            ram_total: 16_000_000_000,
            commit_used: 12_000_000_000,
            commit_total: 24_000_000_000,
            standby: Some(3_400_000_000),
            modified: Some(120_000_000),
            free_list: Some(900_000_000),
            disk_free: 38_000_000_000,
            disk_total: 256_000_000_000,
            uptime_s: 9 * 86_400 + 4 * 3600,
            net_rx: 1_400_000.0,
            net_tx: 90_000.0,
            processes: 212,
        });
        for k in 0..60 {
            o.cpu_hist.push(10.0 + 8.0 * ((k as f32) * 0.4).sin().abs());
            o.ram_hist.push(58.0 + 3.0 * ((k as f32) * 0.2).cos());
        }
        o.procs = vec![
            ProcRow { name: "chrome.exe".into(), pids: vec![1; 23], cpu: 9.4, ram: 2_100_000_000, io: 380_000.0, critical: false },
            ProcRow { name: "Code.exe".into(), pids: vec![2; 9], cpu: 3.1, ram: 1_200_000_000, io: 22_000.0, critical: false },
            ProcRow { name: "Discord.exe".into(), pids: vec![3; 6], cpu: 1.2, ram: 610_000_000, io: 4_000.0, critical: false },
            ProcRow { name: "explorer.exe".into(), pids: vec![4], cpu: 0.6, ram: 180_000_000, io: 1_000.0, critical: false },
            ProcRow { name: "dwm.exe".into(), pids: vec![5], cpu: 1.9, ram: 150_000_000, io: 0.0, critical: true },
        ];
        for (n, src, imp, on) in [
            ("Steam", "Registry (you)", 3u8, true),
            ("Discord", "Registry (you)", 3, true),
            ("Spotify", "Registry (you)", 2, true),
            ("OneDrive", "Registry (you)", 2, true),
            ("Realtek Audio Console", "Registry (all users)", 1, true),
            ("Zoom", "Startup folder (you)", 2, false),
        ] {
            o.startup.push(StartupRow { id: n.into(), name: n.into(), command: format!("C:\\Program Files\\{n}\\{n}.exe --minimized"), source: src.into(), enabled: on, impact: imp, admin: src.contains("all"), ours: false });
        }
        o.tasks = vec![
            TaskRow { path: "\\GoogleUpdateTaskMachineCore".into(), name: "GoogleUpdateTaskMachineCore".into(), author: "Google LLC".into(), enabled: true, microsoft: false },
            TaskRow { path: "\\Adobe Acrobat Update Task".into(), name: "Adobe Acrobat Update Task".into(), author: "Adobe Systems".into(), enabled: true, microsoft: false },
        ];
        o.junk_scanned = true;
        for (k, l, d, b, sel) in [
            ("temp", "Your temporary files", "%TEMP%, files older than a day", 2_300_000_000u64, true),
            ("thumbs", "Thumbnail cache", "Windows makes the pictures again when needed", 180_000_000, true),
            ("chrome", "Chrome cache", "Cached web files; history, passwords and sign-ins stay", 940_000_000, true),
            ("recycle", "Recycle Bin", "Emptied for good", 3_100_000_000, false),
            ("wu", "Windows Update downloads", "Installed update files", 1_600_000_000, false),
        ] {
            o.junk.push(JunkRow { key: k.into(), label: l.into(), desc: d.into(), bytes: Some(b), files: 100, admin: k == "wu", blocked: None, selected: sel });
        }
        for (k, g, t, d, on) in [
            ("game_mode", "tweaks", "Game Mode", "Windows gives the game you play priority.", true),
            ("hags", "tweaks", "Hardware-accelerated GPU scheduling", "Lower latency on supported GPUs.", false),
            ("startup_delay", "tweaks", "Start startup apps without delay", "Windows normally waits after sign-in.", false),
            ("ad_id", "privacy", "Advertising ID", "Lets apps show you ads based on your app activity.", true),
            ("tips", "privacy", "Tips and suggestions", "Windows' tips, tricks and suggestions.", true),
        ] {
            o.tweaks.push(TweakRow { key: k.into(), group: g.into(), title: t.into(), desc: d.into(), on: Some(on), admin: k == "hags", restart: k == "hags" });
        }
        o.plans = vec![
            Plan { guid: "a".into(), name: "Balanced".into(), active: true },
            Plan { guid: "b".into(), name: "High performance".into(), active: false },
            Plan { guid: "c".into(), name: "Power saver".into(), active: false },
        ];
        o.hiber = Some((true, 6_400_000_000));
        o.visual_perf = Some(false);
        o.undo_count = 0;
        o.loaded = TABS.iter().map(|t| t.0).collect();
    }

    // desktop with a margin around the window
    let margin = (70.0 * scale) as u32;
    let (dw, dh) = (pw + 2 * margin, ph + 2 * margin);
    let desk = preview_kit::wallpaper(dw, dh);
    let blurred = preview_kit::blur(&desk, 30.0 * scale);

    let opt_tabs = [
        ("v10-optimize-overview", danger_ui::optimize::Tab::Overview),
        ("v10-optimize-apps", danger_ui::optimize::Tab::Apps),
        ("v10-optimize-startup", danger_ui::optimize::Tab::Startup),
        ("v10-optimize-cleanup", danger_ui::optimize::Tab::Cleanup),
        ("v10-optimize-tweaks", danger_ui::optimize::Tab::Tweaks),
        ("v10-optimize-tools", danger_ui::optimize::Tab::Tools),
    ];
    let shots: [(&str, Page, f32); 11] = [
        ("v06-settings-home", Page::Home, 0.0),
        ("v10-settings-home-2", Page::Home, 900.0),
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
    let mut all: Vec<(String, Page, f32, Option<danger_ui::optimize::Tab>)> = shots.iter().map(|(n, p, s)| (n.to_string(), *p, *s, None)).collect();
    for (n, t) in opt_tabs {
        all.push((n.to_string(), Page::Optimize, 0.0, Some(t)));
    }
    for (name, page, scroll, tab) in all {
        if let Some(t) = tab {
            app.opt.tab = t;
        }
        app.set_page(page);
        let mut inp = Input::default();
        inp.mx = -100.0;
        for _ in 0..4 {
            app.set_scroll(scroll);
            danger_ui::run_frame(&mut app, &mut cv, &inp, &mut st, true);
        }
        let t = Instant::now();
        let n = 10;
        for _ in 0..n {
            danger_ui::run_frame(&mut app, &mut cv, &inp, &mut st, true);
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
