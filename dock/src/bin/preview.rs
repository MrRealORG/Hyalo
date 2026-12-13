//! Renders the dock to PNG on any OS with the same drawing code as DangerOS-Dock.exe:
//!   dock-preview <out_dir> <icons_out_dir>
//! Writes v06-dock-*.png into out_dir, and stand-in app icons (named like DangerOS-Dock.exe's icon
//! cache) into icons_out_dir for the settings preview.
use danger_dock::art;
use danger_dock::core::{Backdrop, Dock, Item, Kind, Look, MenuItem, Style};
use danger_ui::gfx::{Canvas, Col, Fonts, Weight};
use danger_ui::preview_kit;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

fn fonts() -> Fonts {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/../daemon/ui/preview/fonts/");
    Fonts::new(&std::fs::read(format!("{d}Inter-Regular.ttf")).unwrap(), &std::fs::read(format!("{d}Inter-SemiBold.ttf")).unwrap()).unwrap()
}

const APPS: [(&str, &str); 8] = [
    ("File Explorer", "C:\\Windows\\explorer.exe"),
    ("Microsoft Edge", "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe"),
    ("Visual Studio Code", "C:\\Users\\you\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe"),
    ("Terminal", "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"),
    ("Spotify", "C:\\Users\\you\\AppData\\Roaming\\Spotify\\Spotify.exe"),
    ("Discord", "C:\\Users\\you\\AppData\\Local\\Discord\\Update.exe"),
    ("Notepad", "C:\\Windows\\System32\\notepad.exe"),
    ("Danger OS Settings", "C:\\Tools\\DangerOS\\DangerOS.exe"),
];

fn build(style: Style, scale: f32, icons_dir: Option<&str>) -> Dock {
    let mut d = Dock::new(Look { icon: 52.0, mag: 84.0, style, indicators: true, reduce_motion: false, ..Look::default() });
    let px = (d.look.mag * scale).ceil() as u32;
    for (i, (name, path)) in APPS.iter().enumerate() {
        let mut it = Item::new(&path.to_ascii_lowercase(), name, path, Kind::App, true);
        it.running = matches!(i, 0 | 1 | 2 | 4);
        it.active = i == 2;
        let icon = art::preview_icon(name, px.max(256), fonts());
        if let Some(dir) = icons_dir {
            let _ = icon.save_png(format!("{dir}/{}.png", danger_ui::app::icon_key(path)));
        }
        it.icon = Some(icon);
        d.items.push(it);
    }
    d.split = d.items.len();
    for (name, key, kind) in [("Downloads", "::downloads", Kind::Downloads), ("Recycle Bin", "::recyclebin", Kind::Bin)] {
        let mut it = Item::new(key, name, key, kind, true);
        let icon = art::preview_icon(name, px.max(256), fonts());
        if let Some(dir) = icons_dir {
            let _ = icon.save_png(format!("{dir}/{}.png", danger_ui::app::icon_key(key)));
        }
        it.icon = Some(icon);
        d.items.push(it);
    }
    d
}

/// Places the dock window at the bottom centre of a `sw` x `sh` DIP screen; returns its origin.
fn place(d: &mut Dock, sw: f32, sh: f32) -> (f32, f32) {
    let (w, h) = d.window_size();
    d.ww = w;
    d.wh = h;
    ((sw - w) / 2.0, sh - h)
}

fn backdrop(blur: &Pixmap, ox: f32, oy: f32, scale: f32) -> Backdrop {
    // the blurred desktop is in device pixels of the whole screen; move it to the window
    Backdrop { img: blur.clone(), to_dev: Transform::from_translate(-ox * scale, -oy * scale) }
}

fn settle(d: &mut Dock) {
    for _ in 0..400 {
        if !d.step(1.0 / 120.0) {
            break;
        }
    }
}

fn render_dock(d: &Dock, scale: f32) -> Pixmap {
    let mut cv = Canvas::new((d.ww * scale) as u32, (d.wh * scale) as u32, scale, fonts()).unwrap();
    d.draw(&mut cv);
    cv.pm
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().cloned().unwrap_or_else(|| ".".into());
    let icons_dir = args.get(1).cloned();
    if let Some(d) = &icons_dir {
        let _ = std::fs::create_dir_all(d);
    }

    // 1. Full desktop, dock at rest, taskbar hidden (1920 x 1080 at 100 %).
    let (sw, sh) = (1920.0, 1080.0);
    let desk = preview_kit::wallpaper(sw as u32, sh as u32);
    let blur = preview_kit::blur(&desk, 26.0);
    let mut d = build(Style::Gallery, 1.0, icons_dir.as_deref());
    let (ox, oy) = place(&mut d, sw, sh);
    d.backdrop = Some(backdrop(&blur, ox, oy, 1.0));
    settle(&mut d);
    let t = std::time::Instant::now();
    let img = render_dock(&d, 1.0);
    let ms_rest = t.elapsed().as_secs_f64() * 1000.0;
    let mut shot = desk.clone();
    shot.draw_pixmap(ox as i32, oy as i32, img.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    shot.save_png(format!("{out}/v06-dock-desktop.png")).unwrap();

    // 2. Magnification + label, rendered at 200 % and cropped around the dock.
    let s2 = 2.0;
    let desk2 = preview_kit::wallpaper((sw * s2) as u32, (sh * s2) as u32);
    let blur2 = preview_kit::blur(&desk2, 26.0 * s2);
    let crop = |img: &Pixmap, x: f32, y: f32, w: f32, h: f32| -> Pixmap {
        let mut c = Pixmap::new((w * s2) as u32, (h * s2) as u32).unwrap();
        c.draw_pixmap(-(x * s2) as i32, -(y * s2) as i32, img.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        c
    };
    let mut d2 = build(Style::Gallery, s2, None);
    let (ox2, oy2) = place(&mut d2, sw, sh);
    d2.backdrop = Some(backdrop(&blur2, ox2, oy2, s2));
    settle(&mut d2);
    // pointer over Visual Studio Code, a little right of its centre
    let geo = d2.geometry();
    let (ix, isz) = geo.xs[2];
    d2.set_pointer(Some((ix + isz * 0.62, d2.wh - 30.0)));
    let mut frames = 0;
    let t = std::time::Instant::now();
    for _ in 0..240 {
        frames += 1;
        let moving = d2.step(1.0 / 60.0);
        d2.set_pointer(Some((ix + isz * 0.62, d2.wh - 30.0)));
        if !moving {
            break;
        }
    }
    let _ = t;
    let tf = std::time::Instant::now();
    let n = 30;
    let mut img2 = render_dock(&d2, s2);
    for _ in 0..n {
        img2 = render_dock(&d2, s2);
    }
    let ms_frame = tf.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let mut full2 = desk2.clone();
    full2.draw_pixmap((ox2 * s2) as i32, (oy2 * s2) as i32, img2.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    let (cw, ch) = (900.0, 300.0);
    crop(&full2, (sw - cw) / 2.0, sh - ch, cw, ch).save_png(format!("{out}/v06-dock-magnify.png")).unwrap();

    // 3. Right-click menu above Spotify.
    let mut d3 = build(Style::Gallery, s2, None);
    let (ox3, oy3) = place(&mut d3, sw, sh);
    d3.backdrop = Some(backdrop(&blur2, ox3, oy3, s2));
    settle(&mut d3);
    d3.hover = None;
    let mut full3 = desk2.clone();
    let img3 = render_dock(&d3, s2);
    full3.draw_pixmap((ox3 * s2) as i32, (oy3 * s2) as i32, img3.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    let items = vec![
        MenuItem::header("Spotify"),
        MenuItem::cmd(1, "Midnight City - M83"),
        MenuItem::sep(),
        MenuItem::cmd(2, "New window"),
        MenuItem::cmd(3, "Keep in Dock").checked(true),
        MenuItem::cmd(4, "Show in Explorer"),
        MenuItem::sep(),
        MenuItem::cmd(5, "Quit"),
    ];
    let mut mcv = Canvas::new(10, 10, s2, fonts()).unwrap();
    let (mw, mh) = danger_dock::core::menu_size(&mcv, &items);
    mcv.resize((mw * s2) as u32, (mh * s2) as u32, s2);
    danger_dock::core::draw_menu(&mut mcv, &items, Some(3), Style::Gallery, Col::rgb(0x4C8DFF), 1.0);
    let g3 = d3.geometry();
    let (sx, ssz) = g3.xs[4];
    let mx = ox3 + sx + ssz / 2.0 - mw / 2.0;
    let my = oy3 + g3.panel.1 - mh + danger_dock::core::MENU_MARGIN - 8.0;
    full3.draw_pixmap((mx * s2) as i32, (my * s2) as i32, mcv.pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    let (cw3, ch3) = (900.0, 430.0);
    crop(&full3, (sw - cw3) / 2.0, sh - ch3, cw3, ch3).save_png(format!("{out}/v06-dock-menu.png")).unwrap();

    // 4. The three styles, stacked (200 %).
    let mut sheet = Pixmap::new((cw * s2) as u32, (3.0 * 130.0 * s2) as u32).unwrap();
    for (k, st) in [Style::Gallery, Style::Frost, Style::Midnight].iter().enumerate() {
        let mut dk = build(*st, s2, None);
        let (oxk, oyk) = place(&mut dk, sw, sh);
        dk.backdrop = Some(backdrop(&blur2, oxk, oyk, s2));
        settle(&mut dk);
        let mut fk = desk2.clone();
        let ik = render_dock(&dk, s2);
        fk.draw_pixmap((oxk * s2) as i32, (oyk * s2) as i32, ik.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let c = crop(&fk, (sw - cw) / 2.0, sh - 130.0, cw, 130.0);
        sheet.draw_pixmap(0, (k as f32 * 130.0 * s2) as i32, c.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let mut lc = Canvas::new(sheet.width(), sheet.height(), s2, fonts()).unwrap();
        lc.clear();
        let name = ["Gallery Dark", "Frost", "Midnight"][k];
        lc.text(16.0, k as f32 * 130.0 + 12.0, 14.0, Weight::Semibold, Col::white(0.9), name);
        sheet.draw_pixmap(0, 0, lc.pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    sheet.save_png(format!("{out}/v06-dock-styles.png")).unwrap();

    // 5. Frame cost while the pointer sweeps along the dock (persistent canvas, icons pre-scaled
    //    to the magnified size like DangerOS-Dock.exe does). 150 % scale, a common laptop setting.
    let s5 = 1.5;
    let mut d5 = build(Style::Gallery, s5, None);
    for it in d5.items.iter_mut() {
        if let Some(src) = it.icon.take() {
            let px = (d5.look.mag * s5).ceil() as u32;
            let mut dst = Pixmap::new(px, px).unwrap();
            let k = px as f32 / src.width() as f32;
            dst.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() }, Transform::from_scale(k, k), None);
            it.icon = Some(dst);
        }
    }
    let (ox5, oy5) = place(&mut d5, sw, sh);
    let desk5 = preview_kit::wallpaper((sw * s5) as u32, (sh * s5) as u32);
    let blur5 = preview_kit::blur(&desk5, 26.0 * s5);
    d5.backdrop = Some(backdrop(&blur5, ox5, oy5, s5));
    settle(&mut d5);
    let mut cv5 = Canvas::new((d5.ww * s5) as u32, (d5.wh * s5) as u32, s5, fonts()).unwrap();
    let t5 = std::time::Instant::now();
    let n5 = 90;
    for f in 0..n5 {
        let x = d5.ww * 0.2 + d5.ww * 0.6 * f as f32 / n5 as f32;
        d5.set_pointer(Some((x, d5.wh - 30.0)));
        d5.step(1.0 / 60.0);
        d5.draw(&mut cv5);
    }
    let ms5 = t5.elapsed().as_secs_f64() * 1000.0 / n5 as f64;
    println!("dock: sweep frame {ms5:.2} ms at 150 % ({}x{} px) incl. physics", cv5.pm.width(), cv5.pm.height());

    println!(
        "dock: rest frame {ms_rest:.2} ms at 100 %; magnified frame {ms_frame:.2} ms at 200 % ({}x{} px); magnification settled in {frames} frames",
        (d2.ww * s2) as u32,
        (d2.wh * s2) as u32
    );
}
