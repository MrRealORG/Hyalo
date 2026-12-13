//! CPU drawing for the settings window: tiny-skia for shapes, fontdue for text.
//! All public coordinates are in DIPs (1/96 inch); the canvas scales to device pixels.
//! The pixmap is premultiplied RGBA. Alpha matters: pixels with alpha < 255 show the
//! window's DWM glass (blur/acrylic) behind them.

use std::collections::HashMap;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, RadialGradient, Mask, Paint, Path, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Col {
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Col {
        Col { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
    }
    pub fn rgb(v: u32) -> Col {
        Col::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
    }
    pub const fn white(a: f32) -> Col {
        Col { r: 1.0, g: 1.0, b: 1.0, a }
    }
    pub const fn black(a: f32) -> Col {
        Col { r: 0.0, g: 0.0, b: 0.0, a }
    }
    pub fn a(self, a: f32) -> Col {
        Col { a: a.clamp(0.0, 1.0), ..self }
    }
    pub fn mul_a(self, m: f32) -> Col {
        Col { a: (self.a * m).clamp(0.0, 1.0), ..self }
    }
    pub fn lerp(self, o: Col, t: f32) -> Col {
        let t = t.clamp(0.0, 1.0);
        Col {
            r: self.r + (o.r - self.r) * t,
            g: self.g + (o.g - self.g) * t,
            b: self.b + (o.b - self.b) * t,
            a: self.a + (o.a - self.a) * t,
        }
    }
    pub fn luma(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
    fn sk(self) -> Color {
        Color::from_rgba(self.r.clamp(0.0, 1.0), self.g.clamp(0.0, 1.0), self.b.clamp(0.0, 1.0), self.a.clamp(0.0, 1.0))
            .unwrap_or(Color::TRANSPARENT)
    }
    pub fn to_u32(self) -> u32 {
        ((self.r * 255.0).round() as u32) << 16 | ((self.g * 255.0).round() as u32) << 8 | (self.b * 255.0).round() as u32
    }
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Col {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Col { r, g, b, a: 1.0 }
}

pub fn rgb_to_hsv(c: Col) -> (f32, f32, f32) {
    let mx = c.r.max(c.g).max(c.b);
    let mn = c.r.min(c.g).min(c.b);
    let d = mx - mn;
    let h = if d == 0.0 {
        0.0
    } else if mx == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0) / 6.0
    } else if mx == c.g {
        ((c.b - c.r) / d + 2.0) / 6.0
    } else {
        ((c.r - c.g) / d + 4.0) / 6.0
    };
    let s = if mx == 0.0 { 0.0 } else { d / mx };
    (h, s, mx)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Weight {
    Regular = 0,
    Semibold = 1,
}

pub struct Fonts {
    fonts: [fontdue::Font; 2],
    cache: HashMap<(u8, char, u32), (fontdue::Metrics, Vec<u8>)>,
    /// Coverage contrast curve (makes light-on-dark text look less thin).
    lut: [u8; 256],
}

impl Fonts {
    pub fn new(regular: &[u8], semibold: &[u8]) -> Option<Fonts> {
        let s = fontdue::FontSettings::default();
        let r = fontdue::Font::from_bytes(regular, s).ok()?;
        let b = fontdue::Font::from_bytes(semibold, fontdue::FontSettings::default()).ok()?;
        let mut lut = [0u8; 256];
        for (i, v) in lut.iter_mut().enumerate() {
            *v = ((i as f32 / 255.0).powf(0.78) * 255.0).round() as u8;
        }
        Some(Fonts { fonts: [r, b], cache: HashMap::new(), lut })
    }

    fn font(&self, w: Weight) -> &fontdue::Font {
        &self.fonts[w as usize]
    }

    /// Width in device pixels of `s` at `px` device pixels.
    pub fn measure_px(&self, w: Weight, px: f32, s: &str) -> f32 {
        let f = self.font(w);
        let mut x = 0.0;
        let mut prev: Option<char> = None;
        for ch in s.chars() {
            if let Some(p) = prev {
                x += f.horizontal_kern(p, ch, px).unwrap_or(0.0);
            }
            x += f.metrics(ch, px).advance_width;
            prev = Some(ch);
        }
        x
    }

    pub fn ascent_px(&self, w: Weight, px: f32) -> f32 {
        self.font(w).horizontal_line_metrics(px).map(|m| m.ascent).unwrap_or(px * 0.8)
    }

    fn glyph(&mut self, w: Weight, ch: char, px: f32) -> &(fontdue::Metrics, Vec<u8>) {
        let key = (w as u8, ch, (px * 4.0).round() as u32);
        if !self.cache.contains_key(&key) {
            if self.cache.len() > 4096 {
                self.cache.clear();
            }
            let g = self.fonts[w as usize].rasterize(ch, px);
            self.cache.insert(key, g);
        }
        &self.cache[&key]
    }
}

pub struct Canvas {
    pub pm: Pixmap,
    pub scale: f32,
    /// false: layout/hit-test pass, nothing is rasterised.
    pub draw: bool,
    pub fonts: Fonts,
    clip_dev: Option<(i32, i32, i32, i32)>,
    clip_mask: Option<Mask>,
    clip_key: Option<(i32, i32, i32, i32)>,
    use_clip: bool,
    /// Global opacity multiplier (page cross-fades). 1.0 = normal.
    pub alpha: f32,
}

pub fn rrect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    push_rrect(&mut pb, x, y, w, h, r);
    pb.finish()
}

fn push_rrect(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    if r <= 0.01 {
        pb.push_rect(Rect::from_xywh(x, y, w, h).unwrap_or(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap()));
        return;
    }
    let k = 0.552_284_8 * r;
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
}

fn paint(c: Col) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c.sk());
    p.anti_alias = true;
    p
}

impl Canvas {
    pub fn new(w_px: u32, h_px: u32, scale: f32, fonts: Fonts) -> Option<Canvas> {
        Some(Canvas {
            pm: Pixmap::new(w_px.max(1), h_px.max(1))?,
            scale,
            draw: true,
            fonts,
            clip_dev: None,
            clip_mask: None,
            clip_key: None,
            use_clip: false,
            alpha: 1.0,
        })
    }

    pub fn resize(&mut self, w_px: u32, h_px: u32, scale: f32) {
        if self.pm.width() != w_px.max(1) || self.pm.height() != h_px.max(1) {
            if let Some(p) = Pixmap::new(w_px.max(1), h_px.max(1)) {
                self.pm = p;
            }
            self.clip_key = None;
            self.clip_mask = None;
        }
        self.scale = scale;
        self.fonts.cache.clear();
    }

    fn tf(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn clear(&mut self) {
        if self.draw {
            self.pm.fill(Color::TRANSPARENT);
        }
    }

    /// Clips following drawing to a DIP rectangle (None = no clip).
    pub fn set_clip(&mut self, r: Option<(f32, f32, f32, f32)>) {
        match r {
            None => {
                self.use_clip = false;
                self.clip_dev = None;
            }
            Some((x, y, w, h)) => {
                let s = self.scale;
                let key = ((x * s).round() as i32, (y * s).round() as i32, (w * s).round() as i32, (h * s).round() as i32);
                self.clip_dev = Some(key);
                self.use_clip = true;
                if self.draw && self.clip_key != Some(key) {
                    if let Some(mut m) = Mask::new(self.pm.width(), self.pm.height()) {
                        if let Some(rc) = Rect::from_xywh(key.0 as f32, key.1 as f32, key.2 as f32, key.3 as f32) {
                            m.fill_path(&PathBuilder::from_rect(rc), FillRule::Winding, false, Transform::identity());
                        }
                        self.clip_mask = Some(m);
                        self.clip_key = Some(key);
                    }
                }
            }
        }
    }

    fn mask(&self) -> Option<&Mask> {
        if self.use_clip {
            self.clip_mask.as_ref()
        } else {
            None
        }
    }

    pub fn fill_path(&mut self, p: &Path, c: Col) {
        let c = c.mul_a(self.alpha);
        if !self.draw || c.a <= 0.0 {
            return;
        }
        let tf = self.tf();
        let pt = paint(c);
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.fill_path(p, &pt, FillRule::Winding, tf, m);
    }

    pub fn stroke_path(&mut self, p: &Path, width: f32, c: Col) {
        let c = c.mul_a(self.alpha);
        if !self.draw || c.a <= 0.0 {
            return;
        }
        let tf = self.tf();
        let pt = paint(c);
        let st = Stroke { width, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.stroke_path(p, &pt, &st, tf, m);
    }

    /// Draws an image scaled into the DIP rect (bicubic), honouring the clip.
    pub fn image(&mut self, x: f32, y: f32, w: f32, h: f32, img: &Pixmap, alpha: f32) {
        if !self.draw || img.width() == 0 || img.height() == 0 {
            return;
        }
        let s = self.scale;
        let t = Transform::from_row(w * s / img.width() as f32, 0.0, 0.0, h * s / img.height() as f32, x * s, y * s);
        let pp = tiny_skia::PixmapPaint { opacity: (alpha * self.alpha).clamp(0.0, 1.0), blend_mode: tiny_skia::BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Bicubic };
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.draw_pixmap(0, 0, img.as_ref(), &pp, t, m);
    }

    /// Copies a DIP rect of what has been drawn so far (for caching static artwork). None when
    /// drawing is off, the canvas is faded, or the rect is not fully inside the canvas / clip.
    pub fn snapshot(&self, x: f32, y: f32, w: f32, h: f32) -> Option<Pixmap> {
        if !self.draw || self.alpha < 0.999 {
            return None;
        }
        let s = self.scale;
        let (x0, y0) = ((x * s).round() as i32, (y * s).round() as i32);
        let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
        if x0 < 0 || y0 < 0 || pw <= 0 || ph <= 0 || x0 + pw > self.pm.width() as i32 || y0 + ph > self.pm.height() as i32 {
            return None;
        }
        if let (true, Some((cx, cy, cw, ch))) = (self.use_clip, self.clip_dev) {
            if x0 < cx || y0 < cy || x0 + pw > cx + cw || y0 + ph > cy + ch {
                return None;
            }
        }
        let mut out = Pixmap::new(pw as u32, ph as u32)?;
        let src = self.pm.data();
        let sw = self.pm.width() as usize * 4;
        let dw = pw as usize * 4;
        let dst = out.data_mut();
        for row in 0..ph as usize {
            let so = (y0 as usize + row) * sw + x0 as usize * 4;
            dst[row * dw..row * dw + dw].copy_from_slice(&src[so..so + dw]);
        }
        Some(out)
    }

    /// Draws a cached snapshot back 1:1 at a DIP position (device-pixel aligned).
    pub fn blit(&mut self, x: f32, y: f32, img: &Pixmap) {
        if !self.draw {
            return;
        }
        let s = self.scale;
        let pp = tiny_skia::PixmapPaint { opacity: self.alpha.clamp(0.0, 1.0), blend_mode: tiny_skia::BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Nearest };
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.draw_pixmap((x * s).round() as i32, (y * s).round() as i32, img.as_ref(), &pp, Transform::identity(), m);
    }

    /// Image with bilinear filtering (cheaper than `image`, for per-frame icon drawing).
    pub fn image_fast(&mut self, x: f32, y: f32, w: f32, h: f32, img: &Pixmap, alpha: f32) {
        if !self.draw || img.width() == 0 || img.height() == 0 {
            return;
        }
        let s = self.scale;
        let t = Transform::from_row(w * s / img.width() as f32, 0.0, 0.0, h * s / img.height() as f32, x * s, y * s);
        let pp = tiny_skia::PixmapPaint { opacity: (alpha * self.alpha).clamp(0.0, 1.0), blend_mode: tiny_skia::BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Bilinear };
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.draw_pixmap(0, 0, img.as_ref(), &pp, t, m);
    }

    /// Fills a rounded rect (DIP) with an image used as a pattern. `img_to_dev` maps image
    /// pixels to canvas device pixels (for a blurred wallpaper map: scale + offset).
    pub fn fill_rrect_pattern(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, img: &Pixmap, img_to_dev: Transform) {
        if !self.draw {
            return;
        }
        let Some(p) = rrect_path(x, y, w, h, r) else { return };
        // the path is in DIPs and drawn with the DIP->device transform; express the pattern in DIPs too
        let inv = 1.0 / self.scale;
        let pat_tf = img_to_dev.post_scale(inv, inv);
        let shader = tiny_skia::Pattern::new(img.as_ref(), SpreadMode::Pad, tiny_skia::FilterQuality::Bilinear, self.alpha, pat_tf);
        let mut pt = Paint::default();
        pt.shader = shader;
        pt.anti_alias = true;
        let tf = self.tf();
        let m = if self.use_clip { self.clip_mask.as_ref() } else { None };
        self.pm.fill_path(&p, &pt, FillRule::Winding, tf, m);
    }

    pub fn fill_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Col) {
        if let Some(p) = rrect_path(x, y, w, h, r) {
            self.fill_path(&p, c);
        }
    }

    pub fn stroke_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Col) {
        let i = width / 2.0;
        if let Some(p) = rrect_path(x + i, y + i, w - width, h - width, (r - i).max(0.0)) {
            self.stroke_path(&p, width, c);
        }
    }

    /// Soft drop shadow under a rounded rect: a few stacked, growing, faint rounded rects.
    /// Cheap (no blur pass) and good enough for knobs, pills and floating panels.
    pub fn soft_shadow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, spread: f32, dy: f32, a: f32) {
        let n = 6;
        for i in 0..n {
            let t = (i as f32 + 1.0) / n as f32;
            let g = spread * t;
            let aa = a * (1.0 - t) * (1.0 - t) * 0.9 + a * 0.02;
            self.fill_rrect(x - g, y - g + dy, w + 2.0 * g, h + 2.0 * g, r + g, Col::black(aa / n as f32 * 2.2));
        }
    }

    /// Vertical or horizontal gradient inside a rounded rect.
    pub fn fill_rrect_grad(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, stops: &[(f32, Col)], horizontal: bool) {
        if !self.draw {
            return;
        }
        let Some(p) = rrect_path(x, y, w, h, r) else { return };
        let (a, b) = if horizontal { (Point::from_xy(x, y), Point::from_xy(x + w, y)) } else { (Point::from_xy(x, y), Point::from_xy(x, y + h)) };
        let ga = self.alpha;
        let st: Vec<GradientStop> = stops.iter().map(|(o, c)| GradientStop::new(*o, c.mul_a(ga).sk())).collect();
        let Some(shader) = LinearGradient::new(a, b, st, SpreadMode::Pad, Transform::identity()) else { return };
        let mut pt = Paint::default();
        pt.shader = shader;
        pt.anti_alias = true;
        let tf = self.tf();
        let m = self.mask();
        let m = m.cloned();
        self.pm.fill_path(&p, &pt, FillRule::Winding, tf, m.as_ref());
    }

    /// A soft radial glow: `c` at the centre fading to transparent at radius r.
    pub fn glow(&mut self, cx: f32, cy: f32, r: f32, c: Col) {
        if !self.draw || r <= 0.0 {
            return;
        }
        let Some(p) = PathBuilder::from_circle(cx, cy, r) else { return };
        let c = c.mul_a(self.alpha);
        let Some(shader) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            r,
            vec![GradientStop::new(0.0, c.sk()), GradientStop::new(1.0, c.a(0.0).sk())],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let mut pt = Paint::default();
        pt.shader = shader;
        pt.anti_alias = true;
        let tf = self.tf();
        let m = self.mask().cloned();
        self.pm.fill_path(&p, &pt, FillRule::Winding, tf, m.as_ref());
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Col) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.01)) {
            self.fill_path(&p, c);
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, c: Col) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.01)) {
            self.stroke_path(&p, width, c);
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Col) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, width, c);
        }
    }

    /// Circular arc from `a0` to `a1` degrees (0 = right, clockwise in screen space), drawn as a polyline.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, width: f32, c: Col) {
        if (a1 - a0).abs() < 0.5 {
            return;
        }
        let n = (((a1 - a0).abs() / 6.0).ceil() as usize).clamp(2, 120);
        let mut pb = PathBuilder::new();
        for i in 0..=n {
            let t = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            let (x, y) = (cx + r * t.cos(), cy + r * t.sin());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, width, c);
        }
    }

    /// Open polyline through `pts`.
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: Col) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, width, c);
        }
    }

    /// Fills the whole canvas with `c`, except a rounded-rect hole (used for the live glass preview).
    pub fn fill_with_hole(&mut self, c: Col, hole: Option<(f32, f32, f32, f32, f32)>) {
        if !self.draw {
            return;
        }
        let w = self.pm.width() as f32 / self.scale;
        let h = self.pm.height() as f32 / self.scale;
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(0.0, 0.0, w, h).unwrap());
        if let Some((x, y, hw, hh, r)) = hole {
            push_rrect(&mut pb, x, y, hw, hh, r);
        }
        let Some(p) = pb.finish() else { return };
        let tf = self.tf();
        let pt = paint(c);
        self.pm.fill_path(&p, &pt, FillRule::EvenOdd, tf, None);
    }

    /// The window base: a rounded rect (radius `r`) filled with a vertical gradient, with an
    /// optional rounded hole (live glass preview). Ignores the clip and the global alpha.
    pub fn fill_base(&mut self, r: f32, stops: &[(f32, Col)], hole: Option<(f32, f32, f32, f32, f32)>) {
        if !self.draw {
            return;
        }
        let w = self.pm.width() as f32 / self.scale;
        let h = self.pm.height() as f32 / self.scale;
        let mut pb = PathBuilder::new();
        push_rrect(&mut pb, 0.0, 0.0, w, h, r);
        if let Some((x, y, hw, hh, hr)) = hole {
            push_rrect(&mut pb, x, y, hw, hh, hr);
        }
        let Some(p) = pb.finish() else { return };
        let st: Vec<GradientStop> = stops.iter().map(|(o, c)| GradientStop::new(*o, c.sk())).collect();
        let Some(shader) = LinearGradient::new(Point::from_xy(0.0, 0.0), Point::from_xy(0.0, h), st, SpreadMode::Pad, Transform::identity()) else { return };
        let mut pt = Paint::default();
        pt.shader = shader;
        pt.anti_alias = true;
        let tf = self.tf();
        self.pm.fill_path(&p, &pt, FillRule::EvenOdd, tf, None);
    }

    /// Saturation/value square for a hue (colour picker).
    pub fn sv_square(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, hue: f32) {
        let pure = hsv_to_rgb(hue, 1.0, 1.0);
        self.fill_rrect_grad(x, y, w, h, r, &[(0.0, Col::white(1.0)), (1.0, pure)], true);
        self.fill_rrect_grad(x, y, w, h, r, &[(0.0, Col::black(0.0)), (1.0, Col::black(1.0))], false);
    }

    pub fn hue_bar(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let stops: Vec<(f32, Col)> = (0..=6).map(|i| (i as f32 / 6.0, hsv_to_rgb(i as f32 / 6.0, 1.0, 1.0))).collect();
        self.fill_rrect_grad(x, y, w, h, r, &stops, true);
    }

    // ------------------------------------------------------------------------------------------
    // Text
    // ------------------------------------------------------------------------------------------
    pub fn text_w(&self, size: f32, w: Weight, s: &str) -> f32 {
        self.fonts.measure_px(w, size * self.scale, s) / self.scale
    }

    /// Draws `s` with its line box top at (x, y). Returns the width in DIPs.
    pub fn text(&mut self, x: f32, y: f32, size: f32, w: Weight, c: Col, s: &str) -> f32 {
        let px = size * self.scale;
        let width = self.fonts.measure_px(w, px, s) / self.scale;
        let c = c.mul_a(self.alpha);
        if !self.draw || c.a <= 0.0 || s.is_empty() {
            return width;
        }
        // Line box: we place the baseline at ascent of a 1.3x line, centred like Segoe UI.
        let asc = self.fonts.ascent_px(w, px);
        let line_h = px * 1.32;
        let baseline = (y * self.scale + (line_h - px * 1.2) / 2.0 + asc).round();
        let mut pen = x * self.scale;
        let mut prev: Option<char> = None;
        let (pw, ph) = (self.pm.width() as i32, self.pm.height() as i32);
        let (cx0, cy0, cx1, cy1) = match (self.use_clip, self.clip_dev) {
            (true, Some((a, b, cw, ch))) => (a.max(0), b.max(0), (a + cw).min(pw), (b + ch).min(ph)),
            _ => (0, 0, pw, ph),
        };
        let (cr, cg, cb, ca) = (c.r, c.g, c.b, c.a);
        let fonts = &mut self.fonts;
        let data = self.pm.data_mut();
        let lut = fonts.lut;
        for ch in s.chars() {
            if let Some(p) = prev {
                pen += fonts.fonts[w as usize].horizontal_kern(p, ch, px).unwrap_or(0.0);
            }
            prev = Some(ch);
            let (m, bmp) = {
                let g = fonts.glyph(w, ch, px);
                (g.0, &g.1)
            };
            let gx = pen.round() as i32 + m.xmin;
            let gy = baseline as i32 - (m.height as i32 + m.ymin);
            pen += m.advance_width;
            if m.width == 0 || m.height == 0 {
                continue;
            }
            for row in 0..m.height as i32 {
                let py = gy + row;
                if py < cy0 || py >= cy1 {
                    continue;
                }
                for col in 0..m.width as i32 {
                    let px_ = gx + col;
                    if px_ < cx0 || px_ >= cx1 {
                        continue;
                    }
                    let cov = bmp[(row * m.width as i32 + col) as usize];
                    if cov == 0 {
                        continue;
                    }
                    let a = lut[cov as usize] as f32 / 255.0 * ca;
                    let i = ((py * pw + px_) * 4) as usize;
                    let inv = 1.0 - a;
                    data[i] = (cr * a * 255.0 + data[i] as f32 * inv) as u8;
                    data[i + 1] = (cg * a * 255.0 + data[i + 1] as f32 * inv) as u8;
                    data[i + 2] = (cb * a * 255.0 + data[i + 2] as f32 * inv) as u8;
                    data[i + 3] = (a * 255.0 + data[i + 3] as f32 * inv) as u8;
                }
            }
        }
        width
    }

    /// Text truncated with an ellipsis to fit `max_w` DIPs.
    pub fn text_fit(&mut self, x: f32, y: f32, size: f32, w: Weight, c: Col, s: &str, max_w: f32) -> f32 {
        if self.text_w(size, w, s) <= max_w {
            return self.text(x, y, size, w, c, s);
        }
        let mut t: String = s.to_string();
        while !t.is_empty() {
            t.pop();
            let cand = format!("{}…", t.trim_end());
            if self.text_w(size, w, &cand) <= max_w {
                return self.text(x, y, size, w, c, &cand);
            }
        }
        0.0
    }

    /// Wraps text into lines no wider than max_w; draws them and returns the height used.
    pub fn text_wrap(&mut self, x: f32, y: f32, size: f32, w: Weight, c: Col, s: &str, max_w: f32, line_h: f32) -> f32 {
        let mut line = String::new();
        let mut yy = y;
        for word in s.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.text_w(size, w, &cand) > max_w && !line.is_empty() {
                self.text(x, yy, size, w, c, &line);
                yy += line_h;
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        if !line.is_empty() {
            self.text(x, yy, size, w, c, &line);
            yy += line_h;
        }
        yy - y
    }

    pub fn wrap_height(&self, size: f32, w: Weight, s: &str, max_w: f32, line_h: f32) -> f32 {
        let mut line = String::new();
        let mut n = 0;
        for word in s.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.text_w(size, w, &cand) > max_w && !line.is_empty() {
                n += 1;
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        if !line.is_empty() {
            n += 1;
        }
        n as f32 * line_h
    }

    /// BGRA premultiplied copy for a Windows DIB section.
    pub fn copy_bgra(&self, out: &mut [u8]) {
        let src = self.pm.data();
        let n = src.len().min(out.len());
        let mut i = 0;
        while i + 3 < n {
            out[i] = src[i + 2];
            out[i + 1] = src[i + 1];
            out[i + 2] = src[i];
            out[i + 3] = src[i + 3];
            i += 4;
        }
    }
}
