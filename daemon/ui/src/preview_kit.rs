//! Linux preview helpers (feature "png"): a stand-in wallpaper, a Gaussian-ish blur that plays
//! the part of DWM's blur, and compositing of a window onto a desktop. Used by the settings
//! preview example and the dock preview; never compiled into DangerOS.exe.

use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Rect, SpreadMode, Transform};

/// Dusk wallpaper with layered dunes (violet sky, warm horizon), 1920 x 1080 or any size.
pub fn wallpaper(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let (wf, hf) = (w as f32, h as f32);
    let sky = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, hf),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0x14, 0x13, 0x33, 255)),
            GradientStop::new(0.30, Color::from_rgba8(0x2E, 0x25, 0x5C, 255)),
            GradientStop::new(0.52, Color::from_rgba8(0x7A, 0x45, 0x7E, 255)),
            GradientStop::new(0.64, Color::from_rgba8(0xE0, 0x8A, 0x6A, 255)),
            GradientStop::new(0.72, Color::from_rgba8(0x8E, 0x4C, 0x74, 255)),
            GradientStop::new(1.0, Color::from_rgba8(0x24, 0x1A, 0x38, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    let mut p = Paint::default();
    p.shader = sky;
    pm.fill_rect(Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
    // sun glow
    if let Some(g) = RadialGradient::new(
        Point::from_xy(wf * 0.62, hf * 0.62),
        Point::from_xy(wf * 0.62, hf * 0.62),
        hf * 0.45,
        vec![GradientStop::new(0.0, Color::from_rgba8(255, 200, 150, 150)), GradientStop::new(1.0, Color::from_rgba8(255, 160, 120, 0))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut p = Paint::default();
        p.shader = g;
        pm.fill_rect(Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
    }
    // stars
    let mut seed = 0x2545F491u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10000) as f32 / 10000.0
    };
    for _ in 0..160 {
        let (x, y, r) = (rnd() * wf, rnd() * hf * 0.42, 0.5 + rnd() * 1.2);
        let mut p = Paint::default();
        p.set_color_rgba8(255, 255, 255, (60.0 + rnd() * 140.0) as u8);
        p.anti_alias = true;
        if let Some(c) = PathBuilder::from_circle(x, y, r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
    // dunes, back to front
    let layers: [(f32, f32, f32, [u8; 3], [u8; 3]); 5] = [
        (0.60, 0.035, 1.3, [0x5C, 0x3A, 0x6E], [0x3E, 0x2A, 0x55]),
        (0.68, 0.045, 0.9, [0x4A, 0x2E, 0x5E], [0x2F, 0x21, 0x48]),
        (0.76, 0.05, 1.7, [0x3A, 0x25, 0x50], [0x24, 0x1A, 0x3B]),
        (0.85, 0.05, 1.1, [0x2A, 0x1D, 0x40], [0x1A, 0x14, 0x2E]),
        (0.93, 0.04, 2.1, [0x1D, 0x16, 0x30], [0x12, 0x0F, 0x22]),
    ];
    for (i, (base, amp, freq, top, bot)) in layers.iter().enumerate() {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, hf);
        let n = 120;
        for k in 0..=n {
            let x = wf * k as f32 / n as f32;
            let t = x / wf * std::f32::consts::TAU;
            let y = hf * (base + amp * ((t * freq + i as f32 * 1.7).sin() * 0.7 + (t * freq * 2.3 + i as f32).sin() * 0.3));
            pb.line_to(x, y);
        }
        pb.line_to(wf, hf);
        pb.close();
        let path = pb.finish().unwrap();
        let g = LinearGradient::new(
            Point::from_xy(0.0, hf * (base - amp)),
            Point::from_xy(0.0, hf),
            vec![GradientStop::new(0.0, Color::from_rgba8(top[0], top[1], top[2], 255)), GradientStop::new(1.0, Color::from_rgba8(bot[0], bot[1], bot[2], 255))],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        let mut p = Paint::default();
        p.shader = g;
        p.anti_alias = true;
        pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
    }
    pm
}

/// Blur with sigma ~ `sigma` px: downscale by 4, three box passes, scale back up.
pub fn blur(src: &Pixmap, sigma: f32) -> Pixmap {
    let k = 4u32;
    let (w, h) = ((src.width() / k).max(1), (src.height() / k).max(1));
    let mut small = Pixmap::new(w, h).unwrap();
    let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    small.draw_pixmap(0, 0, src.as_ref(), &pp, Transform::from_scale(1.0 / k as f32, 1.0 / k as f32), None);
    let mut buf: Vec<[f32; 4]> = small.data().chunks(4).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]).collect();
    let r = ((sigma / k as f32) * 0.9).round().max(1.0) as isize;
    for _ in 0..3 {
        for horiz in [true, false] {
            let (n, m) = if horiz { (w as isize, h as isize) } else { (h as isize, w as isize) };
            let mut out = buf.clone();
            for j in 0..m {
                let idx = |i: isize| -> usize { if horiz { (j * w as isize + i) as usize } else { (i * w as isize + j) as usize } };
                let mut acc = [0f32; 4];
                for t in -r..=r {
                    let p = buf[idx(t.clamp(0, n - 1))];
                    for c in 0..4 {
                        acc[c] += p[c];
                    }
                }
                let win = (2 * r + 1) as f32;
                for i in 0..n {
                    let o = &mut out[idx(i)];
                    for c in 0..4 {
                        o[c] = acc[c] / win;
                    }
                    let a = buf[idx((i + r + 1).min(n - 1))];
                    let s = buf[idx((i - r).max(0))];
                    for c in 0..4 {
                        acc[c] += a[c] - s[c];
                    }
                }
            }
            buf = out;
        }
    }
    for (d, s) in small.data_mut().chunks_mut(4).zip(buf.iter()) {
        for c in 0..4 {
            d[c] = s[c].round().clamp(0.0, 255.0) as u8;
        }
    }
    let mut big = Pixmap::new(src.width(), src.height()).unwrap();
    big.draw_pixmap(0, 0, small.as_ref(), &pp, Transform::from_scale(k as f32, k as f32), None);
    big
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> tiny_skia::Path {
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish().unwrap()
}

/// Composites a glass window (premultiplied pixels with alpha) onto `desktop` at (x, y):
/// a soft shadow, the blurred desktop behind it (what DWM's blur shows) clipped to a rounded
/// rect of radius `r` px, then the window itself.
pub fn composite_window(desktop: &mut Pixmap, blurred: &Pixmap, win: &Pixmap, x: i32, y: i32, r: f32) {
    let (w, h) = (win.width() as f32, win.height() as f32);
    let (xf, yf) = (x as f32, y as f32);
    for i in 0..14 {
        let t = i as f32 / 14.0;
        let g = 4.0 + 46.0 * t;
        let mut p = Paint::default();
        p.set_color_rgba8(0, 0, 0, ((1.0 - t) * (1.0 - t) * 22.0) as u8);
        p.anti_alias = true;
        desktop.fill_path(&rrect(xf - g * 0.6, yf - g * 0.4 + 18.0 * (1.0 - t) + 6.0, w + 1.2 * g, h + g, r + g), &p, FillRule::Winding, Transform::identity(), None);
    }
    let mut mask = Mask::new(desktop.width(), desktop.height()).unwrap();
    mask.fill_path(&rrect(xf, yf, w, h, r), FillRule::Winding, true, Transform::identity());
    desktop.draw_pixmap(0, 0, blurred.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
    desktop.draw_pixmap(x, y, win.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}
