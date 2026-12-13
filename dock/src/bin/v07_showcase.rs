use danger_dock::control_center::{draw_control_center, ControlCenterState, CC_H, CC_MARGIN, CC_W};
use danger_dock::core::{Backdrop, Style};
use danger_dock::island::{draw_island, IslandHit, IslandNotif, IslandState, ISLAND_H, ISLAND_MARGIN, ISLAND_W};
use danger_dock::topbar::{draw_topbar, TopBarState, TOPBAR_H};
use danger_ui::gfx::{Canvas, Col, Fonts, Weight};
use std::path::PathBuf;

fn load_fonts() -> Fonts {
    let reg = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")
        .or_else(|_| std::fs::read("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"))
        .expect("regular font");
    let bold = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf")
        .or_else(|_| std::fs::read("/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"))
        .unwrap_or_else(|_| reg.clone());
    Fonts::new(&reg, &bold).expect("fonts")
}

fn make_wallpaper(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    let px = pm.data_mut();
    for y in 0..h {
        let ty = y as f32 / h as f32;
        for x in 0..w {
            let tx = x as f32 / w as f32;
            let dx1 = tx - 0.25;
            let dy1 = ty - 0.35;
            let g1 = (-((dx1 * dx1 + dy1 * dy1) * 4.5)).exp();
            let dx2 = tx - 0.78;
            let dy2 = ty - 0.52;
            let g2 = (-((dx2 * dx2 + dy2 * dy2) * 4.0)).exp();
            let dx3 = tx - 0.52;
            let dy3 = ty - 0.85;
            let g3 = (-((dx3 * dx3 + dy3 * dy3) * 5.0)).exp();
            let r = (18.0 + 48.0 * g1 + 145.0 * g2 + 40.0 * g3).clamp(0.0, 255.0) as u8;
            let g = (24.0 + 112.0 * g1 + 66.0 * g2 + 120.0 * g3).clamp(0.0, 255.0) as u8;
            let b = (52.0 + 175.0 * g1 + 150.0 * g2 + 165.0 * g3).clamp(0.0, 255.0) as u8;
            let i = ((y * w + x) * 4) as usize;
            px[i] = r;
            px[i + 1] = g;
            px[i + 2] = b;
            px[i + 3] = 255;
        }
    }
    pm
}

fn blit_over(dst: &mut tiny_skia::Pixmap, src: &tiny_skia::Pixmap, ox: i32, oy: i32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let sdata = src.data();
    let ddata = dst.data_mut();
    for sy in 0..sh {
        let dy = oy + sy;
        if dy < 0 || dy >= dh { continue; }
        for sx in 0..sw {
            let dx = ox + sx;
            if dx < 0 || dx >= dw { continue; }
            let si = ((sy * sw + sx) * 4) as usize;
            let di = ((dy * dw + dx) * 4) as usize;
            let sa = sdata[si + 3] as f32 / 255.0;
            if sa <= 0.001 { continue; }
            let inv = 1.0 - sa;
            ddata[di] = (sdata[si] as f32 + ddata[di] as f32 * inv).clamp(0.0, 255.0) as u8;
            ddata[di + 1] = (sdata[si + 1] as f32 + ddata[di + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
            ddata[di + 2] = (sdata[si + 2] as f32 + ddata[di + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
            ddata[di + 3] = 255;
        }
    }
}

fn crop_backdrop(wall: &tiny_skia::Pixmap, x: u32, y: u32, w: u32, h: u32) -> Backdrop {
    let ww = wall.width();
    let s = wall.data();
    let mut pm = tiny_skia::Pixmap::new(w, h).expect("bd");
    let out = pm.data_mut();
    for ry in 0..h {
        for rx in 0..w {
            let si = (((y + ry) * ww + (x + rx)) * 4) as usize;
            let di = ((ry * w + rx) * 4) as usize;
            out[di] = s[si];
            out[di + 1] = s[si + 1];
            out[di + 2] = s[si + 2];
            out[di + 3] = 255;
        }
    }
    Backdrop { img: pm, to_dev: tiny_skia::Transform::identity() }
}

fn main() {
    let out_dir = PathBuf::from("/working_dir/c_78aa5db25f4d7cce/artifacts/file_generation/ttl=63d/output");
    std::fs::create_dir_all(&out_dir).ok();

    let w = 1240u32;
    let h = 490u32;
    let mut scene = make_wallpaper(w, h);
    let accent = Col::rgb(0x4F9CF9);
    let style = Style::Gallery;

    // Top Bar
    let tb_h = TOPBAR_H as u32;
    let mut tb_cv = Canvas::new(w, tb_h, 1.0, load_fonts()).expect("tb");
    let tb_bd = crop_backdrop(&scene, 0, 0, w, tb_h);
    let tb_st = TopBarState {
        width: w as f32,
        active_app: "Brave Browser".into(),
        show_app: true,
        show_desktops: true,
        time_str: "Sat Dec 5  5:11 PM".into(),
        cpu_pct: Some(12),
        ram_pct: Some(46),
        show_media: true,
        show_snip: true,
        battery_pct: Some(92),
        charging: true,
        focus_pill: Some("18:42".into()),
        hover: None,
    };
    draw_topbar(&mut tb_cv, &tb_st, style, accent, Some(&tb_bd));
    blit_over(&mut scene, &tb_cv.pm, 0, 0);

    // Left Column: 3 Dynamic Island v4.0 Modes (Compact Always-On, Expanded iOS Hub, Live Notification Banner)
    let iw = (ISLAND_W + 2.0 * ISLAND_MARGIN) as u32;
    let ih = (ISLAND_H + 2.0 * ISLAND_MARGIN) as u32;
    let mut lbl_cv = Canvas::new(w, h, 1.0, load_fonts()).expect("lbl");

    // Mode 1: Compact Always-On Pill
    {
        let (ix, iy) = (120u32, 46u32);
        let st = IslandState { open_t: 0.0, target_open: 0.0, always_on: true, focus_running: true, focus_secs: 18 * 60 + 42, ..Default::default() };
        let mut icv = Canvas::new(iw, ih, 1.0, load_fonts()).expect("isl1");
        draw_island(&mut icv, &st, style, accent, None);
        blit_over(&mut scene, &icv.pm, ix as i32, iy as i32);
        let t = "1. Always-On Compact Pill (Resting)";
        let tw = lbl_cv.text_w(12.0, Weight::Semibold, t);
        lbl_cv.text_fit(ix as f32 + (iw as f32 - tw) * 0.5, iy as f32 + 52.0, 12.0, Weight::Semibold, Col::white(0.88), t, 360.0);
    }
    // Mode 2: Full Expanded iOS Dynamic Island Hub (Hover Close -> Apple Red + Media + Focus + Snip/Mute/Spotlight)
    {
        let (ix, iy) = (120u32, 130u32);
        let st = IslandState { open_t: 1.0, target_open: 1.0, always_on: true, show_media: true, show_app: true, focus_running: true, focus_secs: 18 * 60 + 42, hov_close: 1.0, hover: Some(IslandHit::Close), ..Default::default() };
        let mut icv = Canvas::new(iw, ih, 1.0, load_fonts()).expect("isl2");
        draw_island(&mut icv, &st, style, accent, None);
        blit_over(&mut scene, &icv.pm, ix as i32, iy as i32);
        let t = "2. Expanded iOS Dynamic Island (Close · Media · Focus · Actions)";
        let tw = lbl_cv.text_w(12.0, Weight::Semibold, t);
        lbl_cv.text_fit(ix as f32 + (iw as f32 - tw) * 0.5, iy as f32 + ih as f32 - 4.0, 12.0, Weight::Semibold, Col::white(0.88), t, 420.0);
    }
    // Mode 3: Live iOS Notification Banner inside Dynamic Island
    {
        let (ix, iy) = (120u32, 310u32);
        let st = IslandState {
            open_t: 1.0,
            target_open: 1.0,
            notif: Some(IslandNotif { title: "Snip & Sketch".into(), body: "Snip saved to clipboard — tap × to dismiss".into(), progress: 0.74 }),
            ..Default::default()
        };
        let mut icv = Canvas::new(iw, ih, 1.0, load_fonts()).expect("isl3");
        draw_island(&mut icv, &st, style, accent, None);
        blit_over(&mut scene, &icv.pm, ix as i32, iy as i32);
        let t = "3. Live Windows Notifications in Dynamic Island";
        let tw = lbl_cv.text_w(12.0, Weight::Semibold, t);
        lbl_cv.text_fit(ix as f32 + (iw as f32 - tw) * 0.5, iy as f32 + 96.0, 12.0, Weight::Semibold, Col::white(0.88), t, 380.0);
    }
    blit_over(&mut scene, &lbl_cv.pm, 0, 0);

    // Right: Crystal-Clear Liquid Glass Control Center (shows vibrant wallpaper right through!)
    let ccw = (CC_W + 2.0 * CC_MARGIN) as u32;
    let cch = (CC_H + 2.0 * CC_MARGIN) as u32;
    let ccx = w - ccw - 30;
    let ccy = tb_h + 6;
    let mut cc_cv = Canvas::new(ccw, cch, 1.0, load_fonts()).expect("cc");
    let cc_bd = crop_backdrop(&scene, ccx, ccy, ccw, cch);
    let cc_st = ControlCenterState {
        dark_mode: true,
        focus_running: true,
        autohide: true,
        topbar_autohide: true,
        taskbar_mode: "hide".into(),
        theme_name: "Gallery".into(),
        volume: 0.68,
        muted: false,
        ram_pct: Some(46),
        hover: None,
        dragging_vol: false,
    };
    draw_control_center(&mut cc_cv, &cc_st, style, accent, Some(&cc_bd));
    blit_over(&mut scene, &cc_cv.pm, ccx as i32, ccy as i32);

    let out_path = out_dir.join("danger-v4.0-liquid-island-preview.png");
    scene.save_png(&out_path).expect("save png");
    println!("Wrote {}", out_path.display());
}
