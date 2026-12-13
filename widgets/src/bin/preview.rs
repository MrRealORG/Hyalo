//! Offscreen reference renderer (Linux/macOS): draws the exact widget layout code (`ui`) and
//! the exact glass material (`glass::compose`, same cached-blur pipeline as Windows) with
//! tiny-skia + ab_glyph over a procedural wallpaper. Writes 1920x1080 PNGs.
//! Differences from Windows: the font is Inter (OFL) instead of Segoe UI Variable / Segoe UI,
//! album art / app icons / photos are procedural stand-ins, and text is grayscale-AA like the
//! engine's (DirectWrite grayscale on layered windows) but rasterised by ab_glyph.

#[cfg(windows)]
fn main() {}

#[cfg(not(windows))]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
mod imp {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    use danger_widgets::glass::{self, BaseParams, BlurMap, Fit, Image};
    use danger_widgets::model::*;
    use danger_widgets::ui::{self, chrome, sample, Align, Canvas, Color, Preset, Text, Theme, R};
    use std::collections::HashMap;
    use tiny_skia::*;
    use danger_widgets::model::Size;

    struct Fonts {
        light: FontRef<'static>,
        regular: FontRef<'static>,
        medium: FontRef<'static>,
        semibold: FontRef<'static>,
    }

    fn load(dir: &str, f: &str) -> FontRef<'static> {
        let bytes: &'static [u8] = Box::leak(std::fs::read(format!("{dir}/{f}")).expect("font").into_boxed_slice());
        FontRef::try_from_slice(bytes).expect("font parse")
    }

    impl Fonts {
        fn get(&self, w: u16) -> &FontRef<'static> {
            match w {
                0..=349 => &self.light,
                350..=449 => &self.regular,
                450..=549 => &self.medium,
                _ => &self.semibold,
            }
        }
    }

    struct SkiaCanvas<'a> {
        pm: &'a mut Pixmap,
        s0: f32,
        ox0: f32,
        oy0: f32,
        s: f32,
        ox: f32,
        oy: f32,
        fonts: &'a Fonts,
        images: &'a HashMap<usize, Pixmap>,
        local: (f32, f32, f32),
    }

    fn paint(c: Color) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(tiny_skia::Color::from_rgba(c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), c[3].clamp(0.0, 1.0)).unwrap());
        p.anti_alias = true;
        p
    }

    fn tsc(c: Color) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba(c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), c[3].clamp(0.0, 1.0)).unwrap()
    }

    pub fn rrect_path(r: R, rad: f32) -> Option<Path> {
        let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        let k = 0.5523 * rad;
        let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        let mut pb = PathBuilder::new();
        pb.move_to(x0 + rad, y0);
        pb.line_to(x1 - rad, y0);
        pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
        pb.line_to(x1, y1 - rad);
        pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
        pb.line_to(x0 + rad, y1);
        pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
        pb.line_to(x0, y0 + rad);
        pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
        pb.close();
        pb.finish()
    }

    impl<'a> SkiaCanvas<'a> {
        fn new(pm: &'a mut Pixmap, fonts: &'a Fonts, images: &'a HashMap<usize, Pixmap>, s: f32, ox: f32, oy: f32) -> Self {
            SkiaCanvas { pm, s0: s, ox0: ox, oy0: oy, s, ox, oy, fonts, images, local: (0.0, 0.0, 1.0) }
        }
        fn tf(&self) -> Transform {
            Transform::from_row(self.s, 0.0, 0.0, self.s, self.ox, self.oy)
        }
        fn scaled(&self, f: &FontRef<'static>, size: f32) -> PxScale {
            // DirectWrite sizes are in DIPs (= px at 96 DPI); ab_glyph's PxScale is the em height
            // in px only after converting from the font's units. pt_to_px_scale(size*0.75) gives
            // an em of `size` px.
            f.pt_to_px_scale(size * self.s * 0.75).unwrap()
        }
        fn font_metrics(&self, size: f32, weight: u16) -> (f32, f32, f32) {
            let f = self.fonts.get(weight);
            let sf = f.as_scaled(self.scaled(f, size));
            (sf.ascent(), sf.descent(), sf.line_gap())
        }
        fn width_px(&self, s: &str, size: f32, weight: u16) -> f32 {
            let f = self.fonts.get(weight);
            let sf = f.as_scaled(self.scaled(f, size));
            let mut w = 0.0;
            let mut prev = None;
            for ch in s.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    w += sf.kern(p, id);
                }
                w += sf.h_advance(id);
                prev = Some(id);
            }
            w
        }
        fn draw_line(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u16, c: Color, clip: (f32, f32, f32, f32)) {
            let f = self.fonts.get(weight);
            let scale = self.scaled(f, size);
            let sf = f.as_scaled(scale);
            let mut pen = x;
            let mut prev = None;
            let w = self.pm.width() as i32;
            let h = self.pm.height() as i32;
            let data = self.pm.data_mut();
            for ch in s.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    pen += sf.kern(p, id);
                }
                let gl = id.with_scale_and_position(scale, ab_glyph::point(pen, y));
                pen += sf.h_advance(id);
                prev = Some(id);
                if let Some(o) = f.outline_glyph(gl) {
                    let b = o.px_bounds();
                    o.draw(|gx, gy, cov| {
                        let px = b.min.x as i32 + gx as i32;
                        let py = b.min.y as i32 + gy as i32;
                        if px < 0 || py < 0 || px >= w || py >= h {
                            return;
                        }
                        let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                        if fx < clip.0 || fx > clip.2 || fy < clip.1 || fy > clip.3 {
                            return;
                        }
                        let a = (cov.min(1.0) * c[3]).clamp(0.0, 1.0);
                        let i = ((py * w + px) * 4) as usize;
                        for k in 0..3 {
                            let src = c[k] * a * 255.0;
                            let dst = data[i + k] as f32;
                            data[i + k] = (src + dst * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                        }
                        let dst_a = data[i + 3] as f32;
                        data[i + 3] = (a * 255.0 + dst_a * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                    });
                }
            }
        }
        fn fit(&self, s: &str, max_px: f32, size: f32, weight: u16) -> String {
            if self.width_px(s, size, weight) <= max_px {
                return s.to_string();
            }
            let chars: Vec<char> = s.chars().collect();
            for n in (0..chars.len()).rev() {
                let t: String = chars[..n].iter().collect::<String>().trim_end().to_string() + "…";
                if self.width_px(&t, size, weight) <= max_px {
                    return t;
                }
            }
            "…".into()
        }
    }

    impl<'a> Canvas for SkiaCanvas<'a> {
        fn fill_rrect(&mut self, r: R, radius: f32, c: Color) {
            if let Some(p) = rrect_path(r, radius) {
                self.pm.fill_path(&p, &paint(c), FillRule::Winding, self.tf(), None);
            }
        }
        fn fill_rrect_grad(&mut self, r: R, radius: f32, p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color) {
            if let Some(p) = rrect_path(r, radius) {
                let p1 = if (p0.0 - p1.0).abs() < 0.01 && (p0.1 - p1.1).abs() < 0.01 { (p1.0 + 0.1, p1.1 + 0.1) } else { p1 };
                if let Some(sh) = LinearGradient::new(Point::from_xy(p0.0, p0.1), Point::from_xy(p1.0, p1.1), vec![GradientStop::new(0.0, tsc(c0)), GradientStop::new(1.0, tsc(c1))], SpreadMode::Pad, Transform::identity()) {
                    let mut pt = Paint::default();
                    pt.shader = sh;
                    pt.anti_alias = true;
                    self.pm.fill_path(&p, &pt, FillRule::Winding, self.tf(), None);
                }
            }
        }
        fn stroke_rrect(&mut self, r: R, radius: f32, width: f32, c: Color) {
            if let Some(p) = rrect_path(r, radius) {
                let st = Stroke { width, ..Default::default() };
                self.pm.stroke_path(&p, &paint(c), &st, self.tf(), None);
            }
        }
        fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
            if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
                self.pm.fill_path(&p, &paint(c), FillRule::Winding, self.tf(), None);
            }
        }
        fn stroke_arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Color) {
            let mut pb = PathBuilder::new();
            let n = ((sweep.abs() / 3.0).ceil() as usize).max(2);
            for i in 0..=n {
                let a = (start + sweep * i as f32 / n as f32 - 90.0).to_radians();
                let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
                if i == 0 {
                    pb.move_to(x, y)
                } else {
                    pb.line_to(x, y)
                }
            }
            if sweep >= 359.9 {
                pb.close();
            }
            if let Some(p) = pb.finish() {
                let st = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                self.pm.stroke_path(&p, &paint(c), &st, self.tf(), None);
            }
        }
        fn fill_poly(&mut self, pts: &[(f32, f32)], c: Color) {
            let mut pb = PathBuilder::new();
            for (i, &(x, y)) in pts.iter().enumerate() {
                if i == 0 {
                    pb.move_to(x, y)
                } else {
                    pb.line_to(x, y)
                }
            }
            pb.close();
            if let Some(p) = pb.finish() {
                self.pm.fill_path(&p, &paint(c), FillRule::Winding, self.tf(), None);
            }
        }
        fn stroke_poly(&mut self, pts: &[(f32, f32)], width: f32, c: Color, closed: bool) {
            let mut pb = PathBuilder::new();
            for (i, &(x, y)) in pts.iter().enumerate() {
                if i == 0 {
                    pb.move_to(x, y)
                } else {
                    pb.line_to(x, y)
                }
            }
            if closed {
                pb.close();
            }
            if let Some(p) = pb.finish() {
                let st = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                self.pm.stroke_path(&p, &paint(c), &st, self.tf(), None);
            }
        }
        fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
            self.stroke_poly(&[(x0, y0), (x1, y1)], width, c, false);
        }
        fn text(&mut self, s: &str, r: R, t: &Text) {
            let (asc, desc, gap) = self.font_metrics(t.size, t.weight);
            let lh = asc - desc + gap;
            let dx = self.ox + r.x * self.s;
            let dy = self.oy + r.y * self.s;
            let dw = r.w * self.s;
            let dh = r.h * self.s;
            let clip = (dx - 1.0, dy - 3.0, dx + dw + 1.0, dy + dh + 3.0);
            let lines: Vec<String> = if t.wrap {
                let mut out = Vec::new();
                for para in s.split('\n') {
                    let mut cur = String::new();
                    for word in para.split(' ') {
                        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
                        if self.width_px(&cand, t.size, t.weight) > dw && !cur.is_empty() {
                            out.push(std::mem::take(&mut cur));
                            cur = word.to_string();
                        } else {
                            cur = cand;
                        }
                    }
                    out.push(cur);
                }
                let max_lines = ((dh / lh).floor() as usize).max(1);
                if out.len() > max_lines {
                    out.truncate(max_lines);
                    let last = out.pop().unwrap();
                    out.push(self.fit(&(last + "…"), dw, t.size, t.weight));
                }
                out
            } else {
                vec![self.fit(s, dw, t.size, t.weight)]
            };
            let total = lh * lines.len() as f32;
            let y0 = match t.valign {
                Align::Start => dy,
                Align::Center => dy + (dh - total) / 2.0,
                Align::End => dy + dh - total,
            };
            for (i, l) in lines.iter().enumerate() {
                let lw = self.width_px(l, t.size, t.weight);
                let x = match t.align {
                    Align::Start => dx,
                    Align::Center => dx + (dw - lw) / 2.0,
                    Align::End => dx + dw - lw,
                };
                self.draw_line(l, x, y0 + i as f32 * lh + asc + gap / 2.0, t.size, t.weight, t.color, clip);
            }
        }
        fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32 {
            self.width_px(s, size, weight) / self.s
        }
        fn image(&mut self, slot: usize, r: R, alpha: f32) -> bool {
            let Some(img) = self.images.get(&slot) else { return false };
            let sx = r.w / img.width() as f32;
            let sy = r.h / img.height() as f32;
            let t = self.tf().pre_translate(r.x, r.y).pre_scale(sx, sy);
            let pp = PixmapPaint { opacity: alpha, blend_mode: BlendMode::SourceOver, quality: FilterQuality::Bicubic };
            self.pm.draw_pixmap(0, 0, img.as_ref(), &pp, t, None);
            true
        }
        fn set_local(&mut self, dx: f32, dy: f32, s: f32) {
            self.s = self.s0 * s;
            self.ox = self.ox0 + dx * self.s0;
            self.oy = self.oy0 + dy * self.s0;
            self.local = (dx, dy, s);
        }
        fn get_local(&self) -> (f32, f32, f32) {
            self.local
        }
        fn device(&self) -> (f32, f32, f32) {
            (self.ox, self.oy, self.s)
        }
        fn fill_poly_grad(&mut self, pts: &[(f32, f32)], p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color) {
            let mut pb = PathBuilder::new();
            for (i, &(x, y)) in pts.iter().enumerate() {
                if i == 0 {
                    pb.move_to(x, y)
                } else {
                    pb.line_to(x, y)
                }
            }
            pb.close();
            let Some(p) = pb.finish() else { return };
            let p1 = if (p0.0 - p1.0).abs() < 0.01 && (p0.1 - p1.1).abs() < 0.01 { (p1.0 + 0.1, p1.1 + 0.1) } else { p1 };
            if let Some(sh) = LinearGradient::new(Point::from_xy(p0.0, p0.1), Point::from_xy(p1.0, p1.1), vec![GradientStop::new(0.0, tsc(c0)), GradientStop::new(1.0, tsc(c1))], SpreadMode::Pad, Transform::identity()) {
                let mut pt = Paint::default();
                pt.shader = sh;
                pt.anti_alias = true;
                self.pm.fill_path(&p, &pt, FillRule::Winding, self.tf(), None);
            }
        }
    }

    // --- procedural imagery ---------------------------------------------------------------

    fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }
    fn hex(h: u32) -> [f32; 3] {
        [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0]
    }

    /// Rolling hills at dusk (dark) or a misty morning (light).
    pub fn wallpaper(w: usize, h: usize, light: bool) -> Image {
        let mut img = Image { w, h, rgba: vec![0; w * h * 4] };
        let (sky_top, sky_mid, sky_hor, sun_c) = if light {
            (hex(0x7FB2E8), hex(0xB9D4F0), hex(0xFBE3D2), hex(0xFFF6E8))
        } else {
            (hex(0x0B1030), hex(0x3A2A6E), hex(0xF08A64), hex(0xFFD6A0))
        };
        let layers: Vec<([f32; 3], f32, f32, f32)> = if light {
            vec![
                (hex(0xC4C8E8), 0.56, 0.030, 1.0),
                (hex(0xA8AEDC), 0.62, 0.040, 2.0),
                (hex(0x8B9BCB), 0.70, 0.050, 3.0),
                (hex(0x6E8DAE), 0.79, 0.060, 4.0),
                (hex(0x4F7A8E), 0.90, 0.070, 5.0),
            ]
        } else {
            vec![
                (hex(0x8C4E8A), 0.56, 0.030, 1.0),
                (hex(0x5E3577), 0.62, 0.040, 2.0),
                (hex(0x3B2560), 0.70, 0.050, 3.0),
                (hex(0x221A47), 0.79, 0.060, 4.0),
                (hex(0x120F2C), 0.90, 0.070, 5.0),
            ]
        };
        let (sx, sy) = (0.66 * w as f32, 0.50 * h as f32);
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32 / w as f32;
                let fy = y as f32 / h as f32;
                let mut c = if fy < 0.42 { lerp3(sky_top, sky_mid, (fy / 0.42).powf(0.9)) } else { lerp3(sky_mid, sky_hor, ((fy - 0.42) / 0.16).clamp(0.0, 1.0)) };
                let d = (((x as f32 - sx) / w as f32).powi(2) + ((y as f32 - sy) / w as f32).powi(2)).sqrt();
                let glow = (-d * 9.0).exp() * if light { 0.55 } else { 0.85 };
                c = lerp3(c, sun_c, glow.min(1.0));
                if d < 0.022 {
                    c = lerp3(c, sun_c, 0.9);
                }
                for (li, (col, base, amp, seed)) in layers.iter().enumerate() {
                    let ridge = base - amp * ((fx * (2.0 + seed) * 3.1 + seed * 1.7).sin() * 0.6 + (fx * (5.0 + seed * 2.0) + seed).sin() * 0.3 + (fx * 13.0 + seed * 3.0).sin() * 0.1);
                    if fy > ridge {
                        let haze = 1.0 - li as f32 / layers.len() as f32;
                        let shade = ((fy - ridge) * 2.0).min(0.25);
                        let mut lc = lerp3(*col, sky_hor, haze * 0.25);
                        lc = lerp3(lc, [0.0, 0.0, 0.0], shade * if light { 0.4 } else { 0.8 });
                        c = lc;
                    }
                }
                let i = (y * w + x) * 4;
                img.rgba[i] = (c[0] * 255.0) as u8;
                img.rgba[i + 1] = (c[1] * 255.0) as u8;
                img.rgba[i + 2] = (c[2] * 255.0) as u8;
                img.rgba[i + 3] = 255;
            }
        }
        img
    }

    /// Stand-in album art: a neon city skyline at night.
    fn album_art(n: usize) -> Image {
        let mut img = Image { w: n, h: n, rgba: vec![0; n * n * 4] };
        for y in 0..n {
            for x in 0..n {
                let fx = x as f32 / n as f32;
                let fy = y as f32 / n as f32;
                let mut c = lerp3(hex(0x2A0B5A), hex(0xF04BA0), fy.powf(1.4));
                let d = ((fx - 0.5).powi(2) + (fy - 0.62).powi(2)).sqrt();
                c = lerp3(c, hex(0xFFC27A), (1.0 - d * 3.2).max(0.0).powi(2));
                // skyline
                let bx = (fx * 14.0) as i32;
                let bh = 0.55 + 0.25 * (((bx * 7919) % 13) as f32 / 13.0);
                if fy > bh {
                    c = hex(0x140726);
                    let (wx, wy) = (x % 9, y % 12);
                    let lit = ((x / 9) * 31 + (y / 12) * 17 + bx as usize * 7) % 5 < 2;
                    if wx >= 3 && wx <= 6 && wy >= 4 && wy <= 8 && lit && fy < 0.96 {
                        c = hex(0xFFD98A);
                    }
                }
                let i = (y * n + x) * 4;
                img.rgba[i] = (c[0] * 255.0) as u8;
                img.rgba[i + 1] = (c[1] * 255.0) as u8;
                img.rgba[i + 2] = (c[2] * 255.0) as u8;
                img.rgba[i + 3] = 255;
            }
        }
        img
    }

    fn to_pixmap(img: &Image) -> Pixmap {
        let mut pm = Pixmap::new(img.w as u32, img.h as u32).unwrap();
        let d = pm.data_mut();
        for i in 0..img.w * img.h {
            let a = img.rgba[i * 4 + 3] as f32 / 255.0;
            for k in 0..3 {
                d[i * 4 + k] = (img.rgba[i * 4 + k] as f32 * a).round() as u8;
            }
            d[i * 4 + 3] = img.rgba[i * 4 + 3];
        }
        pm
    }

    /// Stand-in app icons (Windows supplies the real ones from SHGetImageList).
    fn app_icons(fonts: &Fonts, px: u32) -> Vec<Pixmap> {
        let styles: [(u32, u32, &str); 8] = [
            (0xFFCB45, 0xF2A516, "folder"),
            (0x37C6F4, 0x0C6FD8, "edge"),
            (0x3A3A3C, 0x1C1C1E, "term"),
            (0x9AA3AE, 0x5E6773, "gear"),
            (0x6FD3FF, 0x2E9BE8, "note"),
            (0xFF8E6E, 0xE2445C, "photo"),
            (0x2EDB6B, 0x18A84D, "music"),
            (0x5E5CE6, 0x3A38B8, "calc"),
        ];
        let empty = HashMap::new();
        styles
            .iter()
            .map(|&(a, b, kind)| {
                let mut pm = Pixmap::new(px, px).unwrap();
                {
                    let mut c = SkiaCanvas::new(&mut pm, fonts, &empty, px as f32 / 48.0, 0.0, 0.0);
                    let r = R::new(0.0, 0.0, 48.0, 48.0);
                    c.fill_rrect_vgrad(r, 11.0, ui::rgb(a, 1.0), ui::rgb(b, 1.0));
                    let w = ui::rgb(0xFFFFFF, 0.95);
                    use danger_widgets::ui::glyphs as g;
                    match kind {
                        "folder" => {
                            c.fill_rrect(R::new(10.0, 16.0, 28.0, 20.0), 3.0, w);
                            c.fill_rrect(R::new(10.0, 13.0, 12.0, 6.0), 2.0, w);
                        }
                        "edge" => {
                            c.stroke_arc(24.0, 24.0, 11.0, 30.0, 290.0, 5.0, w);
                        }
                        "term" => {
                            c.stroke_poly(&[(14.0, 17.0), (21.0, 24.0), (14.0, 31.0)], 3.0, w, false);
                            c.line(24.0, 32.0, 34.0, 32.0, 3.0, w);
                        }
                        "gear" => g::gear(&mut c, 24.0, 24.0, 30.0, w),
                        "note" => g::note(&mut c, 24.0, 24.0, 30.0, w),
                        "photo" => g::photo(&mut c, 24.0, 24.0, 30.0, w),
                        "music" => g::music(&mut c, 24.0, 24.0, 28.0, w),
                        _ => {
                            for j in 0..3 {
                                for i in 0..3 {
                                    c.fill_rrect(R::new(13.0 + i as f32 * 8.0, 13.0 + j as f32 * 8.0, 6.0, 6.0), 1.5, w);
                                }
                            }
                        }
                    }
                }
                pm
            })
            .collect()
    }

    // --- desktop composition --------------------------------------------------------------

    fn blit_premul_bgra(dst: &mut Pixmap, src: &[u8], sw: usize, sh: usize, x: i32, y: i32) {
        let dw = dst.width() as i32;
        let dh = dst.height() as i32;
        let d = dst.data_mut();
        for j in 0..sh as i32 {
            let yy = y + j;
            if yy < 0 || yy >= dh {
                continue;
            }
            for i in 0..sw as i32 {
                let xx = x + i;
                if xx < 0 || xx >= dw {
                    continue;
                }
                let s = ((j * sw as i32 + i) * 4) as usize;
                let a = src[s + 3] as f32 / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let di = ((yy * dw + xx) * 4) as usize;
                let rgb = [src[s + 2], src[s + 1], src[s]];
                for k in 0..3 {
                    d[di + k] = (rgb[k] as f32 + d[di + k] as f32 * (1.0 - a)).round().min(255.0) as u8;
                }
                d[di + 3] = (src[s + 3] as f32 + d[di + 3] as f32 * (1.0 - a)).round().min(255.0) as u8;
            }
        }
    }

    pub struct Desk<'a> {
        pub pm: Pixmap,
        pub map: BlurMap,
        pub fonts: &'a Fonts,
        pub images: HashMap<usize, Pixmap>,
        pub art: Image,
        pub photo: Image,
    }

    pub struct Placed {
        pub cfg: WidgetCfg,
        pub data: Data,
        pub th: Theme,
    }

    impl<'a> Desk<'a> {
        fn new(fonts: &'a Fonts, light: bool) -> Desk<'a> {
            Desk::sized(fonts, light, 1920, 1080)
        }

        fn sized(fonts: &'a Fonts, light: bool, ww: usize, hh: usize) -> Desk<'a> {
            let wp = wallpaper(ww, hh, light);
            let (fw, fh) = (ww as f32, hh as f32);
            let mut map = glass::layout_wallpaper(Some(&wp), Fit::Fill, (0.0, 0.0, fw, fh), (0.0, 0.0, fw, fh), [0.0; 3]);
            map.blur(glass::BLUR_SIGMA, glass::SATURATION);
            let pm = to_pixmap(&wp);
            let mut images = HashMap::new();
            let mut art = album_art(256);
            let mut thumb = art.clone();
            let (ar, rad) = ui::art_geom(Size::Medium);
            glass::round_corners(&mut thumb, 256.0 * rad / ar.w);
            images.insert(ui::IMG_ART, to_pixmap(&thumb));
            for (i, ic) in app_icons(fonts, 96).into_iter().enumerate() {
                images.insert(ui::IMG_ICON0 + i, ic);
            }
            art.rgba.shrink_to_fit();
            let photo = wallpaper(960, 960, !light);
            Desk { pm, map, fonts, images, art, photo }
        }

        /// Draws one widget exactly like the Windows "Glass (cached)" renderer: compose the
        /// base (shadow + material from the blurred wallpaper, or the album art / photo), then
        /// the content on top.
        fn widget(&mut self, p: &Placed, x: f32, y: f32) {
            self.widget_k(p, x, y, 1.0);
        }

        /// `k` = DPI scale (1.25 = 120 DPI): the card is k times bigger in device pixels, like
        /// the engine on a scaled monitor.
        fn widget_k(&mut self, p: &Placed, x: f32, y: f32, k: f32) {
            let (w, h) = ui::size_for(&p.cfg);
            let bp = BaseParams { w: (w * k).round(), h: (h * k).round(), k, screen_x: x, screen_y: y, radius: p.th.radius * k, lift: p.data.lift };
            let bd = ui::backdrop_for(&p.cfg, &p.data, &p.th);
            let mat = ui::material_for(&p.th, bd);
            let own_map;
            let map = match bd {
                ui::Backdrop::Art => {
                    own_map = BlurMap::cover(&self.art, (x, y, w * k, h * k), ui::ART_BLUR.0 * k, ui::ART_BLUR.1);
                    &own_map
                }
                ui::Backdrop::Photo => {
                    own_map = BlurMap::cover(&self.photo, (x, y, w * k, h * k), 0.0, 1.0);
                    &own_map
                }
                _ => &self.map,
            };
            if ui::kind_of(&p.cfg) == Kind::Media {
                // the engine pre-rounds the art for the widget's size
                let (ar, rad) = ui::art_geom(p.cfg.size);
                let mut thumb = self.art.clone();
                glass::round_corners(&mut thumb, 256.0 * rad / ar.w);
                self.images.insert(ui::IMG_ART, to_pixmap(&thumb));
            }
            let (base, bw, bh) = glass::compose(Some(map), &bp, &mat);
            let m = glass::margin_px(k) as i32;
            if !(p.cfg.kind == "clock" && p.cfg.frameless) {
                blit_premul_bgra(&mut self.pm, &base, bw, bh, x as i32 - m, y as i32 - m);
            }
            let mut c = SkiaCanvas::new(&mut self.pm, self.fonts, &self.images, k, x, y);
            ui::draw_widget(&mut c, &p.cfg, &p.data, &p.th);
        }

        fn label(&mut self, s: &str, x: f32, y: f32, size: f32, light: bool) {
            let mut c = SkiaCanvas::new(&mut self.pm, self.fonts, &self.images, 1.0, 0.0, 0.0);
            let col = if light { ui::rgb(0x111111, 0.9) } else { ui::rgb(0xFFFFFF, 0.95) };
            c.text(s, R::new(x, y, 900.0, size * 1.4), &Text::new(size, 600, col));
        }

        fn panel(&mut self, th: &Theme, x: f32, y: f32, w: f32, h: f32, radius: f32, extra_tint: f32) {
            let bp = BaseParams { w, h, k: 1.0, screen_x: x, screen_y: y, radius, lift: 0.0 };
            let mat = chrome::panel_material(th, extra_tint);
            let (base, bw, bh) = glass::compose(Some(&self.map), &bp, &mat);
            let m = glass::margin_px(1.0) as i32;
            blit_premul_bgra(&mut self.pm, &base, bw, bh, x as i32 - m, y as i32 - m);
        }

        fn taskbar(&mut self, light: bool) {
            let y = 1040.0;
            let c = if light { ui::rgb(0xE9EEF5, 0.86) } else { ui::rgb(0x14161B, 0.86) };
            let mut cv = SkiaCanvas::new(&mut self.pm, self.fonts, &self.images, 1.0, 0.0, 0.0);
            cv.fill_rrect(R::new(0.0, y, 1920.0, 40.0), 0.0, c);
            let fg = if light { ui::rgb(0x111111, 0.85) } else { ui::rgb(0xFFFFFF, 0.9) };
            // start button
            for j in 0..2 {
                for i in 0..2 {
                    cv.fill_rrect(R::new(17.0 + i as f32 * 8.0, y + 13.0 + j as f32 * 8.0, 7.0, 7.0), 0.0, ui::rgb(0x4CC2FF, 1.0));
                }
            }
            cv.fill_rrect(R::new(56.0, y + 6.0, 300.0, 28.0), 2.0, if light { ui::rgb(0xFFFFFF, 0.9) } else { ui::rgb(0x2B2D33, 1.0) });
            cv.text("Type here to search", R::new(70.0, y + 6.0, 200.0, 28.0), &Text::new(12.5, 400, ui::with_alpha(fg, 0.55)));
            let cols = [0xF2C94C, 0x2F80ED, 0x56CCF2, 0x6FCF97];
            for (i, col) in cols.iter().enumerate() {
                let x = 380.0 + i as f32 * 48.0;
                cv.fill_rrect(R::new(x + 12.0, y + 10.0, 22.0, 20.0), 4.0, ui::rgb(*col, 1.0));
                if i < 2 {
                    cv.fill_rrect(R::new(x + 6.0, y + 37.0, 34.0, 3.0), 0.0, ui::rgb(0x4CC2FF, 1.0));
                }
            }
            cv.text("19:22", R::new(1800.0, y + 2.0, 100.0, 18.0), &Text::new(12.0, 400, fg).center());
            cv.text("03/12/2026", R::new(1800.0, y + 20.0, 100.0, 18.0), &Text::new(12.0, 400, fg).center());
        }

        fn save(&self, path: &str) {
            self.pm.save_png(path).expect("save png");
            println!("wrote {path}");
        }
    }

    fn now() -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 3, weekday: 4, hour: 19, minute: 22, second: 41 }
    }

    fn theme(p: Preset) -> Theme {
        Theme::new(p, 0x0A84FF, 0x1C2A3A, 35, 22)
    }

    fn placed(kind: Kind, size: Size, th: &Theme) -> Placed {
        let cfg = sample::cfg(kind, size);
        let data = sample::data(now());
        Placed { cfg, data, th: *th }
    }

    const P: f32 = 97.0; // v0.6 grid pitch (73 + 24)
    const R0: f32 = 1920.0 - 24.0 - 364.0; // right column x (default layout)
    const T0: f32 = 24.0;

    fn put(d: &mut Desk, th: &Theme, kind: Kind, size: Size, x: f32, y: f32, edit: bool, f: &dyn Fn(&mut Placed)) {
        let mut p = placed(kind, size, th);
        p.data.edit_mode = edit;
        f(&mut p);
        d.widget(&p, x, y);
    }

    fn style(s: &'static str) -> impl Fn(&mut Placed) {
        move |p: &mut Placed| p.cfg.style = s.into()
    }

    /// The iOS desktop: the default right column plus a second column of new widgets.
    fn ios_desktop(d: &mut Desk, th: &Theme, edit: bool) {
        let none = |_: &mut Placed| {};
        let r = R0;
        put(d, th, Kind::Clock, Size::Small, r, T0, edit, &|p| {
            p.cfg.style = "analog".into();
            p.cfg.seconds = true;
        });
        put(d, th, Kind::Calendar, Size::Small, r + 2.0 * P, T0, edit, &none);
        put(d, th, Kind::Weather, Size::Medium, r, T0 + 2.0 * P, edit, &none);
        put(d, th, Kind::SysStats, Size::Medium, r, T0 + 4.0 * P, edit, &none);
        put(d, th, Kind::Media, Size::Medium, r, T0 + 6.0 * P, edit, &none);
        put(d, th, Kind::Battery, Size::Small, r, T0 + 8.0 * P, edit, &none);
        put(d, th, Kind::Clock, Size::Small, r + 2.0 * P, T0 + 8.0 * P, edit, &style("pixel"));
        let x2 = r - 4.0 * P;
        put(d, th, Kind::WorldClock, Size::Medium, x2, T0, edit, &none);
        put(d, th, Kind::Todo, Size::Small, x2, T0 + 2.0 * P, edit, &none);
        put(d, th, Kind::Countdown, Size::Small, x2 + 2.0 * P, T0 + 2.0 * P, edit, &none);
        put(d, th, Kind::ScreenTime, Size::Medium, x2, T0 + 4.0 * P, edit, &none);
        put(d, th, Kind::Notes, Size::Medium, x2, T0 + 6.0 * P, edit, &none);
        put(d, th, Kind::Moon, Size::Small, x2, T0 + 8.0 * P, edit, &none);
        put(d, th, Kind::SysGraph, Size::Small, x2 + 2.0 * P, T0 + 8.0 * P, edit, &none);
        // a big Lock Screen clock on the left
        put(d, th, Kind::Clock, Size::Medium, 24.0, T0, edit, &style("ios"));
    }

    /// One kind in all its sizes: small, medium, large side by side (946 DIP wide).
    fn kind_block(d: &mut Desk, th: &Theme, k: Kind, x: f32, y: f32, f: &dyn Fn(&mut Placed), title: &str, light: bool) {
        d.label(title, x, y - 44.0, 20.0, light);
        let xs = [x, x + 194.0, x + 194.0 + 388.0];
        for (i, s) in Size::ALL.iter().enumerate() {
            if !k.sizes().contains(s) {
                continue;
            }
            let mut p = placed(k, *s, th);
            f(&mut p);
            d.widget(&p, xs[i], y);
        }
    }

    fn ios(light: bool) -> Theme {
        theme(if light { Preset::IosLight } else { Preset::Ios })
    }

    fn gallery_shot(d: &mut Desk, th: &Theme, st: &chrome::GalState) {
        let (gw, gh) = chrome::GALLERY;
        let gx = ((1920.0 - gw) / 2.0).round();
        let gy = ((1040.0 - gh) / 2.0).round() + 20.0;
        d.panel(th, gx, gy, gw, gh, 28.0, 0.45);
        // the preview's glass, composed like a widget at its place on screen
        let cfg = chrome::gallery_cfg(st);
        let data = sample::data(now());
        let r = chrome::preview_rect(st.sel.fit_size(st.size));
        let (w, h) = ui::size_for(&cfg);
        let bd = ui::backdrop_for(&cfg, &data, th);
        let mat = ui::material_for(th, bd);
        let bp = BaseParams { w, h, k: 1.0, screen_x: gx + r.x, screen_y: gy + r.y, radius: th.radius, lift: 0.0 };
        let (base, bw, bh) = glass::compose(Some(&d.map), &bp, &mat);
        let m = glass::margin_px(1.0) as i32;
        blit_premul_bgra(&mut d.pm, &base, bw, bh, (gx + r.x) as i32 - m, (gy + r.y) as i32 - m);
        let mut c = SkiaCanvas::new(&mut d.pm, d.fonts, &d.images, 1.0, gx, gy);
        chrome::draw_gallery(&mut c, &chrome::panel_theme(th), st, &mut |_| sample::data(now()));
    }

    fn toolbar(d: &mut Desk, th: &Theme, hover: Option<chrome::ToolHit>) {
        let (tw, thh) = chrome::TOOLBAR;
        let tx = (1920.0 - tw) / 2.0;
        let ty = 18.0;
        d.panel(th, tx, ty, tw, thh, thh / 2.0, 0.25);
        let mut c = SkiaCanvas::new(&mut d.pm, d.fonts, &d.images, 1.0, tx, ty);
        chrome::draw_toolbar(&mut c, &chrome::panel_theme(th), hover, true);
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        let out = args.get(1).cloned().unwrap_or_else(|| ".".into());
        let font_dir = args.get(2).cloned().unwrap_or_else(|| "preview/fonts".into());
        let only = args.get(3).cloned().unwrap_or_default();
        let fonts = Fonts {
            light: load(&font_dir, "Inter-Light.ttf"),
            regular: load(&font_dir, "Inter-Regular.ttf"),
            medium: load(&font_dir, "Inter-Medium.ttf"),
            semibold: load(&font_dir, "Inter-SemiBold.ttf"),
        };
        std::fs::create_dir_all(&out).ok();
        let want = |n: &str| only.is_empty() || n.contains(&only);
        let none = |_: &mut Placed| {};

        for (file, light) in [("v06-widgets-desktop-ios", false), ("v06-widgets-desktop-ios-light", true)] {
            if !want(file) {
                continue;
            }
            let mut d = Desk::new(&fonts, light);
            ios_desktop(&mut d, &ios(light), false);
            d.taskbar(light);
            d.save(&format!("{out}/{file}.png"));
        }

        // Every clock style at every size.
        if want("v06-widgets-clocks") {
            let sheets: [(&str, bool, [(&str, &str); 4]); 2] = [
                ("v06-widgets-clocks-1", false, [("ios", "iOS (Lock Screen)"), ("pixel", "Pixel"), ("flip", "Flip"), ("analog", "Analog iOS")]),
                ("v06-widgets-clocks-2", true, [("minimal", "Minimal"), ("ios", "iOS (Lock Screen), light"), ("flip", "Flip, light"), ("analog", "Analog iOS, light")]),
            ];
            for (file, light_rest, styles) in sheets {
                if !want(file) {
                    continue;
                }
                let mut d = Desk::sized(&fonts, false, 2048, 1000);
                for (i, (st, title)) in styles.iter().enumerate() {
                    let (x, y) = (52.0 + (i % 2) as f32 * 998.0, 70.0 + (i / 2) as f32 * 470.0);
                    let th = if light_rest && i > 0 { ios(true) } else { ios(false) };
                    let s2 = st.to_string();
                    kind_block(&mut d, &th, Kind::Clock, x, y, &move |p| {
                        p.cfg.style = s2.clone();
                        if s2 == "analog" {
                            p.cfg.seconds = true;
                        }
                        if p.cfg.size == Size::Medium && s2 == "ios" {
                            p.cfg.format24 = false;
                        }
                    }, title, false);
                }
                d.save(&format!("{out}/{file}.png"));
            }
        }

        // Pixel clock options, and pixel-snapping at 100 / 125 / 150 %.
        if want("v06-widgets-pixel-clock") {
            let mut d = Desk::sized(&fonts, false, 2048, 1160);
            let th = ios(false);
            let variants: [(&str, &str, bool, bool, u32); 4] = [("Round dots, glow", "round", true, false, 41), ("Square dots, no glow", "square", false, false, 41), ("Colon blink (off frame)", "round", true, true, 41), ("12-hour", "square", true, false, 41)];
            for (i, (title, dot, glow, blink, sec)) in variants.iter().enumerate() {
                let x = 52.0 + i as f32 * 494.0;
                d.label(title, x, 26.0, 18.0, false);
                let (dot, glow, blink, sec) = (dot.to_string(), *glow, *blink, *sec);
                let f = move |p: &mut Placed| {
                    p.cfg.style = "pixel".into();
                    p.cfg.dot = dot.clone();
                    p.cfg.glow = glow;
                    p.cfg.blink = blink;
                    p.data.now.second = sec;
                    if i == 3 {
                        p.cfg.format24 = false;
                    }
                };
                let mut p = placed(Kind::Clock, Size::Small, &th);
                f(&mut p);
                d.widget(&p, x, 66.0);
                let mut p = placed(Kind::Clock, Size::Medium, &th);
                f(&mut p);
                d.widget(&p, x, 66.0 + 194.0);
            }
            // large, light theme, and DPI scales
            d.label("Large", 52.0, 480.0, 18.0, false);
            put(&mut d, &th, Kind::Clock, Size::Large, 52.0, 520.0, false, &style("pixel"));
            d.label("Light", 440.0, 480.0, 18.0, false);
            put(&mut d, &ios(true), Kind::Clock, Size::Small, 440.0, 520.0, false, &style("pixel"));
            put(&mut d, &ios(true), Kind::Clock, Size::Medium, 440.0, 714.0, false, &|p| {
                p.cfg.style = "pixel".into();
                p.cfg.dot = "square".into();
            });
            for (i, k) in [1.0f32, 1.25, 1.5].iter().enumerate() {
                let x = 860.0 + i as f32 * 390.0;
                d.label(&format!("Small at {}%", (k * 100.0).round()), x, 480.0, 18.0, false);
                let mut p = placed(Kind::Clock, Size::Small, &th);
                p.cfg.style = "pixel".into();
                p.cfg.dot = if i == 1 { "square".into() } else { "round".into() };
                d.widget_k(&p, x, 520.0, *k);
            }
            d.save(&format!("{out}/v06-widgets-pixel-clock.png"));
        }

        // Weather skies by condition and time of day.
        if want("v06-widgets-weather") {
            let mut d = Desk::sized(&fonts, false, 2048, 1000);
            let conds: [(u32, bool, &str); 6] = [(0, true, "Clear, day"), (0, false, "Clear, night"), (2, true, "Partly cloudy"), (3, true, "Cloudy"), (63, false, "Rain, night"), (73, true, "Snow")];
            for (i, (code, day, title)) in conds.iter().enumerate() {
                let x = 52.0 + (i % 3) as f32 * 420.0;
                let y = 66.0 + (i / 3) as f32 * 250.0;
                d.label(title, x, y - 40.0, 18.0, false);
                let (code, day) = (*code, *day);
                put(&mut d, &ios(false), Kind::Weather, Size::Medium, x, y, false, &move |p| {
                    p.data.weather.code = code;
                    p.data.weather.is_day = day;
                    for h in p.data.weather.hourly.iter_mut() {
                        h.is_day = day;
                        h.code = code;
                    }
                    if code == 73 {
                        p.data.weather.temp = -2.0;
                    }
                });
            }
            d.label("Large", 1320.0, 26.0, 18.0, false);
            put(&mut d, &ios(false), Kind::Weather, Size::Large, 1320.0, 66.0, false, &none);
            put(&mut d, &ios(false), Kind::Weather, Size::Small, 1320.0 + 384.0 - 170.0 + 194.0, 66.0, false, &|p| {
                p.data.weather.code = 0;
                p.data.weather.is_day = true;
            });
            d.label("Small", 1320.0, 580.0, 18.0, false);
            put(&mut d, &ios(false), Kind::Weather, Size::Small, 1320.0, 620.0, false, &none);
            put(&mut d, &ios(true), Kind::Weather, Size::Small, 1514.0, 620.0, false, &|p| {
                p.data.weather.code = 3;
                p.data.weather.is_day = true;
            });
            d.save(&format!("{out}/v06-widgets-weather.png"));
        }

        // Catalog: every widget kind at every size it supports, 4 per sheet.
        let kinds: Vec<Kind> = Kind::ALL.iter().copied().filter(|k| *k != Kind::Clock).collect();
        for (sheet, ks) in kinds.chunks(4).enumerate() {
            let file = format!("v06-widgets-catalog-{}", sheet + 1);
            if !want(&file) {
                continue;
            }
            let mut d = Desk::sized(&fonts, false, 2048, 1000);
            let th = ios(false);
            for (i, k) in ks.iter().enumerate() {
                let (x, y) = (52.0 + (i % 2) as f32 * 998.0, 70.0 + (i / 2) as f32 * 470.0);
                let kk = *k;
                kind_block(&mut d, &th, *k, x, y, &move |p| {
                    if kk == Kind::Photo && p.cfg.size != Size::Medium {
                        p.data.photo = true;
                        p.data.photo_caption = "Lake District, October".into();
                    }
                    if kk == Kind::Notes {
                        p.cfg.color = match p.cfg.size {
                            Size::Small => "yellow".into(),
                            Size::Medium => String::new(),
                            Size::Large => "pink".into(),
                        };
                    }
                }, &format!("{}  ·  {}", k.label(), sample::description(*k)), false);
            }
            d.save(&format!("{out}/{file}.png"));
        }

        // Edit mode + the gallery panel.
        for (file, st) in [
            ("v06-widgets-gallery", chrome::GalState { sel: Kind::Clock, size: Size::Medium, style: 1, hover: Some(chrome::GalHit::Add), ..Default::default() }),
            ("v06-widgets-gallery-weather", chrome::GalState { sel: Kind::Weather, size: Size::Large, search: "we".into(), search_focus: true, ..Default::default() }),
        ] {
            if !want(file) {
                continue;
            }
            let th = ios(false);
            let mut d = Desk::new(&fonts, false);
            ios_desktop(&mut d, &th, true);
            toolbar(&mut d, &th, Some(chrome::ToolHit::Add));
            gallery_shot(&mut d, &th, &st);
            d.taskbar(false);
            d.save(&format!("{out}/{file}.png"));
        }

        if want("v06-widgets-edit-mode") {
            let th = ios(false);
            let mut d = Desk::new(&fonts, false);
            ios_desktop(&mut d, &th, true);
            toolbar(&mut d, &th, None);
            d.taskbar(false);
            d.save(&format!("{out}/v06-widgets-edit-mode.png"));
        }

        // Gallery thumbnails, like `DangerOS-Widgets.exe --gallery`: each widget at 100 % with its
        // shadow margin, composed over the wallpaper blur at the screen centre.
        if only.is_empty() || only == "gallery" {
            let dir = format!("{out}/gallery");
            std::fs::create_dir_all(&dir).ok();
            let d = Desk::new(&fonts, false);
            let mut data = sample::data(now());
            data.media.has_art = false;
            data.icons = Vec::new();
            let export = |th: &Theme, cfg: &WidgetCfg, file: &str| {
                let (w, h) = ui::size_for(cfg);
                let (x, y) = ((960.0 - w / 2.0).round(), (540.0 - h / 2.0).round());
                let bp = BaseParams { w, h, k: 1.0, screen_x: x, screen_y: y, radius: th.radius, lift: 0.0 };
                let mat = ui::material_for(th, ui::backdrop_for(cfg, &data, th));
                let (base, bw, bh) = glass::compose(Some(&d.map), &bp, &mat);
                let mut pm = Pixmap::new(bw as u32, bh as u32).unwrap();
                blit_premul_bgra(&mut pm, &base, bw, bh, 0, 0);
                let m = glass::margin_px(1.0) as f32;
                let empty = HashMap::new();
                let mut c = SkiaCanvas::new(&mut pm, &fonts, &empty, 1.0, m, m);
                ui::draw_widget(&mut c, cfg, &data, th);
                pm.save_png(format!("{dir}/{file}")).unwrap();
            };
            let th = ios(false);
            for k in Kind::ALL {
                for s in Size::ALL {
                    // every size gets a file (unsupported sizes show the nearest supported one)
                    let cfg = sample::cfg(k, k.fit_size(s));
                    export(&th, &cfg, &format!("{}-{}.png", k.name(), s.name()));
                }
            }
            for p in [Preset::Ios, Preset::IosLight, Preset::Liquid, Preset::Frost, Preset::Midnight, Preset::Accent] {
                export(&theme(p), &sample::cfg(Kind::Battery, Size::Small), &format!("preset-{}.png", p.name()));
            }
            println!("wrote {dir}/*.png");

        }
        // v0.7 Showcase: 3 new animated clocks (Kinetic, Stacked, Horizon) - No-BG Floating vs Glassy Card
        {
            let mut d = Desk::sized(&fonts, false, 1340, 560);
            let th = ios(false);
            d.label("Danger OS v0.7 — 3 New Animated Clocks  (Top: No-BG Floating Text  ·  Bottom: Glassy Card)", 42.0, 22.0, 17.0, false);
            for (col, (st_id, lbl)) in [("kinetic", "Kinetic"), ("stacked", "Stacked"), ("horizon", "Horizon")].iter().enumerate() {
                let x = 42.0 + (col as f32) * 424.0;
                d.label(lbl, x + 8.0, 58.0, 13.0, false);
                put(&mut d, &th, Kind::Clock, Size::Medium, x, 82.0, false, &|p| {
                    p.cfg.style = (*st_id).into();
                    p.cfg.frameless = true;
                    p.cfg.seconds = true;
                    p.data.now.hour = 19;
                    p.data.now.minute = 42;
                    p.data.now.second = 38;
                });
                put(&mut d, &th, Kind::Clock, Size::Medium, x, 318.0, false, &|p| {
                    p.cfg.style = (*st_id).into();
                    p.cfg.frameless = false;
                    p.cfg.seconds = true;
                    p.data.now.hour = 19;
                    p.data.now.minute = 42;
                    p.data.now.second = 38;
                });
            }
            d.save(&format!("{out}/danger-v0.7-clocks-preview.png"));
        }
    }
}
