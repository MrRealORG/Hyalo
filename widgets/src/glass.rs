//! "Glass (cached)" material, shared by the Windows engine and the preview renderer.
//!
//! The wallpaper is read once per monitor, laid out with Windows' fit mode at 1/4 resolution,
//! blurred (3 box passes ~ Gaussian) and saturation-boosted into a `BlurMap`. Each widget then
//! composes its background from that map: rounded-rect coverage (analytic, anti-aliased),
//! edge refraction, tint gradient, inner glow, specular rim, grain and a soft drop shadow, all
//! into one premultiplied BGRA bitmap that the engine presents with per-pixel alpha
//! (UpdateLayeredWindow). Nothing here runs per frame: the base is recomposed only when the
//! widget moves, resizes, changes theme, or the wallpaper / display changes.

/// A blurred image positioned in screen pixel space.
#[derive(Clone, Debug)]
pub struct BlurMap {
    pub w: usize,
    pub h: usize,
    /// Screen position of the map's (0,0) and screen pixels per map pixel.
    pub x0: f32,
    pub y0: f32,
    pub sx: f32,
    pub sy: f32,
    /// Linear RGB 0..1 (sRGB-encoded values; blending is done in sRGB like Windows does).
    pub px: Vec<[f32; 3]>,
}

/// Windows wallpaper position (IDesktopWallpaper / WallpaperStyle registry values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

impl Fit {
    /// From the registry pair (WallpaperStyle, TileWallpaper).
    pub fn from_registry(style: u32, tile: u32) -> Fit {
        if tile == 1 {
            return Fit::Tile;
        }
        match style {
            0 => Fit::Center,
            2 => Fit::Stretch,
            6 => Fit::Fit,
            10 => Fit::Fill,
            22 => Fit::Span,
            _ => Fit::Fill,
        }
    }
    /// From DESKTOP_WALLPAPER_POSITION (IDesktopWallpaper::GetPosition).
    pub fn from_position(p: i32) -> Fit {
        match p {
            0 => Fit::Center,
            1 => Fit::Tile,
            2 => Fit::Stretch,
            3 => Fit::Fit,
            4 => Fit::Fill,
            5 => Fit::Span,
            _ => Fit::Fill,
        }
    }
}

/// A decoded RGBA8 image (straight alpha).
#[derive(Clone, Debug, Default)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

impl Image {
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        // bilinear, clamped
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |xx: usize, yy: usize| {
            let i = (yy * self.w + xx) * 4;
            [self.rgba[i] as f32 / 255.0, self.rgba[i + 1] as f32 / 255.0, self.rgba[i + 2] as f32 / 255.0]
        };
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        let mut o = [0.0; 3];
        for k in 0..3 {
            o[k] = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
        }
        o
    }
    /// Box-filtered average over a source rect (for downscaling without aliasing).
    fn area(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 3] {
        let n = (w.max(h).ceil() as usize).clamp(1, 4);
        let mut acc = [0.0; 3];
        for j in 0..n {
            for i in 0..n {
                let c = self.at(x + (i as f32 + 0.5) / n as f32 * w - 0.5, y + (j as f32 + 0.5) / n as f32 * h - 0.5);
                for k in 0..3 {
                    acc[k] += c[k];
                }
            }
        }
        let inv = 1.0 / (n * n) as f32;
        [acc[0] * inv, acc[1] * inv, acc[2] * inv]
    }
}

/// Downscale factor of the cached wallpaper (screen px per map px).
pub const MAP_DOWNSCALE: f32 = 4.0;
/// Blur sigma in screen pixels.
pub const BLUR_SIGMA: f32 = 34.0;
pub const SATURATION: f32 = 1.45;

/// Lays the wallpaper out on a monitor the way Windows does and returns the 1/4 scale
/// unblurred map. `canvas` is the area the fit mode applies to: the monitor rect, or for Span
/// the bounding box of all monitors; `mon` is the monitor rect (screen px).
pub fn layout_wallpaper(img: Option<&Image>, fit: Fit, canvas: (f32, f32, f32, f32), mon: (f32, f32, f32, f32), bg: [f32; 3]) -> BlurMap {
    let (mx, my, mw, mh) = mon;
    let w = ((mw / MAP_DOWNSCALE).round() as usize).max(8);
    let h = ((mh / MAP_DOWNSCALE).round() as usize).max(8);
    let sx = mw / w as f32;
    let sy = mh / h as f32;
    let mut px = vec![bg; w * h];
    if let Some(img) = img.filter(|i| i.w > 0 && i.h > 0 && i.rgba.len() >= i.w * i.h * 4) {
        let (cx, cy, cw, ch) = canvas;
        let (iw, ih) = (img.w as f32, img.h as f32);
        // Placement of the image in screen space: (ox, oy, scale x, scale y).
        let (ox, oy, kx, ky) = match fit {
            Fit::Stretch => (cx, cy, cw / iw, ch / ih),
            Fit::Fit => {
                let k = (cw / iw).min(ch / ih);
                (cx + (cw - iw * k) / 2.0, cy + (ch - ih * k) / 2.0, k, k)
            }
            Fit::Fill | Fit::Span => {
                let k = (cw / iw).max(ch / ih);
                (cx + (cw - iw * k) / 2.0, cy + (ch - ih * k) / 2.0, k, k)
            }
            Fit::Center => (cx + (cw - iw) / 2.0, cy + (ch - ih) / 2.0, 1.0, 1.0),
            Fit::Tile => (cx, cy, 1.0, 1.0),
        };
        for j in 0..h {
            for i in 0..w {
                let scr_x = mx + i as f32 * sx;
                let scr_y = my + j as f32 * sy;
                let mut ix = (scr_x - ox) / kx;
                let mut iy = (scr_y - oy) / ky;
                if fit == Fit::Tile {
                    ix = ix.rem_euclid(iw);
                    iy = iy.rem_euclid(ih);
                } else if ix < 0.0 || iy < 0.0 || ix >= iw || iy >= ih {
                    continue; // background colour shows (Fit / Center letterbox)
                }
                px[j * w + i] = img.area(ix, iy, sx / kx, sy / ky);
            }
        }
    }
    BlurMap { w, h, x0: mx, y0: my, sx, sy, px }
}

/// Box sizes approximating a Gaussian with `sigma` in `n` passes (Kovesi).
fn boxes_for_gauss(sigma: f32, n: usize) -> Vec<usize> {
    let w_ideal = (12.0 * sigma * sigma / n as f32 + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - (n as i32 * wl * wl) as f32 - 4.0 * n as f32 * wl as f32 - 3.0 * n as f32) / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round() as i32;
    (0..n as i32).map(|i| (((if i < m { wl } else { wu }) - 1) / 2).max(0) as usize).collect()
}

fn box_pass(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize, horiz: bool) {
    let (n, m) = if horiz { (w, h) } else { (h, w) };
    let idx = |i: usize, j: usize| if horiz { j * w + i } else { i * w + j };
    let win = (2 * r + 1) as f32;
    for j in 0..m {
        // clamp-to-edge window
        let mut acc = [0.0f32; 3];
        for t in 0..=2 * r {
            let ii = (t as isize - r as isize).clamp(0, n as isize - 1) as usize;
            let p = src[idx(ii, j)];
            for k in 0..3 {
                acc[k] += p[k];
            }
        }
        for i in 0..n {
            let o = &mut dst[idx(i, j)];
            for k in 0..3 {
                o[k] = acc[k] / win;
            }
            let add = (i + r + 1).min(n - 1);
            let sub = (i as isize - r as isize).max(0) as usize;
            let (pa, ps) = (src[idx(add, j)], src[idx(sub, j)]);
            for k in 0..3 {
                acc[k] += pa[k] - ps[k];
            }
        }
    }
}

impl BlurMap {
    pub fn solid(c: [f32; 3], mon: (f32, f32, f32, f32)) -> BlurMap {
        BlurMap { w: 8, h: 8, x0: mon.0, y0: mon.1, sx: mon.2 / 8.0, sy: mon.3 / 8.0, px: vec![c; 64] }
    }

    /// Gaussian blur (sigma in screen px) + saturation boost, in place.
    pub fn blur(&mut self, sigma_screen: f32, saturation: f32) {
        let sigma = sigma_screen / self.sx.max(0.01);
        if sigma >= 0.5 {
            let mut tmp = vec![[0.0f32; 3]; self.px.len()];
            for r in boxes_for_gauss(sigma, 3) {
                box_pass(&self.px, &mut tmp, self.w, self.h, r, true);
                box_pass(&tmp, &mut self.px, self.w, self.h, r, false);
            }
        }
        if (saturation - 1.0).abs() > 0.001 {
            for p in self.px.iter_mut() {
                let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
                for k in 0..3 {
                    p[k] = (l + (p[k] - l) * saturation).clamp(0.0, 1.0);
                }
            }
        }
    }

    /// An image laid out to cover a widget (screen rect), optionally blurred: album art behind
    /// the media widget (blurred) or the photo frame's photo (sharp, `sigma_screen` = 0).
    pub fn cover(img: &Image, rect: (f32, f32, f32, f32), sigma_screen: f32, saturation: f32) -> BlurMap {
        let (x, y, w, h) = rect;
        // map resolution: full for a sharp photo, reduced for a blurred backdrop
        let down = if sigma_screen > 0.0 { MAP_DOWNSCALE } else { 1.0 };
        let mw = ((w / down).round() as usize).max(4);
        let mh = ((h / down).round() as usize).max(4);
        let (iw, ih) = (img.w as f32, img.h as f32);
        let k = (w / iw).max(h / ih);
        let ox = (w - iw * k) / 2.0;
        let oy = (h - ih * k) / 2.0;
        let sx = w / mw as f32;
        let sy = h / mh as f32;
        let mut px = vec![[0.0; 3]; mw * mh];
        for j in 0..mh {
            for i in 0..mw {
                let lx = (i as f32 + 0.5) * sx;
                let ly = (j as f32 + 0.5) * sy;
                px[j * mw + i] = img.area((lx - ox) / k - 0.5 * sx / k, (ly - oy) / k - 0.5 * sy / k, sx / k, sy / k);
            }
        }
        let mut m = BlurMap { w: mw, h: mh, x0: x, y0: y, sx, sy, px };
        m.blur(sigma_screen, saturation);
        m
    }

    /// Bilinear sample at a screen position (clamped to the map).
    #[inline]
    pub fn sample(&self, sx: f32, sy: f32) -> [f32; 3] {
        let fx = ((sx - self.x0) / self.sx - 0.5).clamp(0.0, (self.w - 1) as f32);
        let fy = ((sy - self.y0) / self.sy - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let a = self.px[y0 * self.w + x0];
        let b = self.px[y0 * self.w + x1];
        let c = self.px[y1 * self.w + x0];
        let d = self.px[y1 * self.w + x1];
        let mut o = [0.0; 3];
        for k in 0..3 {
            o[k] = (a[k] + (b[k] - a[k]) * tx) * (1.0 - ty) + (c[k] + (d[k] - c[k]) * tx) * ty;
        }
        o
    }

    /// Average luminance under a screen rect (picks readable text colours for Auto).
    pub fn luma(&self, r: (f32, f32, f32, f32)) -> f32 {
        let mut acc = 0.0;
        let n = 6;
        for j in 0..n {
            for i in 0..n {
                let p = self.sample(r.0 + (i as f32 + 0.5) / n as f32 * r.2, r.1 + (j as f32 + 0.5) / n as f32 * r.3);
                acc += 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            }
        }
        acc / (n * n) as f32
    }
}

/// Material parameters (from the theme preset).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Tint colour at top / bottom and its strength (0..1).
    pub tint_top: [f32; 3],
    pub tint_bot: [f32; 3],
    pub tint_a_top: f32,
    pub tint_a_bot: f32,
    /// Specular rim strength (0..1) and inner glow strength.
    pub rim: f32,
    pub glow: f32,
    /// Top sheen (white gradient over the upper part).
    pub sheen: f32,
    /// Edge refraction strength (0 = off).
    pub refraction: f32,
    /// Grain amplitude (0.025 = 2.5 %).
    pub noise: f32,
    /// Drop shadow opacity.
    pub shadow: f32,
    /// Vibrancy: extra saturation of the backdrop (1 = as cached).
    pub vibrancy: f32,
    /// Luminosity range the backdrop is compressed into ([0, 1] = unchanged). Apple's widget
    /// materials keep text readable by mapping the backdrop's lightness into a narrow band.
    pub lum: [f32; 2],
    /// Optional opaque header band (Notes): colour + alpha, height in DIP.
    pub band: [f32; 4],
    pub band_h: f32,
}

impl Material {
    /// Neutral values for the v0.6 fields (use with struct update syntax).
    pub const NEUTRAL: Material = Material {
        tint_top: [0.0; 3],
        tint_bot: [0.0; 3],
        tint_a_top: 0.0,
        tint_a_bot: 0.0,
        rim: 0.0,
        glow: 0.0,
        sheen: 0.0,
        refraction: 0.0,
        noise: 0.0,
        shadow: 0.0,
        vibrancy: 1.0,
        lum: [0.0, 1.0],
        band: [0.0; 4],
        band_h: 0.0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct BaseParams {
    /// Card size in physical px.
    pub w: f32,
    pub h: f32,
    /// DIP -> px factor (DPI scale * widget scale).
    pub k: f32,
    /// Screen position of the card's top-left (physical px).
    pub screen_x: f32,
    pub screen_y: f32,
    pub radius: f32, // px
    /// Hover lift 0..1 (bigger shadow, a touch brighter).
    pub lift: f32,
}

/// Shadow margin around the card, in DIP.
pub const SHADOW_MARGIN: f32 = 30.0;

pub fn margin_px(k: f32) -> usize {
    (SHADOW_MARGIN * k).ceil() as usize
}

/// Signed distance to a rounded rect (0,0,w,h) radius r, plus the outward normal.
#[inline]
fn sdf_rrect(px: f32, py: f32, w: f32, h: f32, r: f32) -> (f32, f32, f32) {
    let hx = w * 0.5;
    let hy = h * 0.5;
    let dx = px - hx;
    let dy = py - hy;
    let qx = dx.abs() - (hx - r);
    let qy = dy.abs() - (hy - r);
    let sx = if dx < 0.0 { -1.0 } else { 1.0 };
    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt();
        (l - r, sx * qx / l.max(1e-6), sy * qy / l.max(1e-6))
    } else if qx > qy {
        (qx - r, sx, 0.0)
    } else {
        (qy - r, 0.0, sy)
    }
}

/// Apple-style continuous-curvature corner ("squircle"): each corner is a superellipse
/// |x|^n + |y|^n = e^n spanning e = 1.52 r, which meets the straight edges with zero curvature
/// (no visible kink where a circular arc would start) and has about the same visual size as a
/// circular corner of radius r. Shared with `ui::squircle_pts` so outlines drawn by the
/// content pass line up with the glass base.
pub const SQ_EXTENT: f32 = 1.52;
pub const SQ_N: f32 = 3.6;

/// Signed distance (approx., exact on the straight edges) to the continuous-corner rounded
/// rect (0,0,w,h) with corner size r, plus the outward normal.
#[inline]
pub fn sdf_squircle(px: f32, py: f32, w: f32, h: f32, r: f32) -> (f32, f32, f32) {
    let hx = w * 0.5;
    let hy = h * 0.5;
    let e = (r * SQ_EXTENT).min(hx).min(hy).max(0.0);
    if e < 0.5 {
        return sdf_rrect(px, py, w, h, 0.0);
    }
    let dx = px - hx;
    let dy = py - hy;
    let qx = dx.abs() - (hx - e);
    let qy = dy.abs() - (hy - e);
    let sx = if dx < 0.0 { -1.0 } else { 1.0 };
    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
    if qx > 0.0 && qy > 0.0 {
        let n = SQ_N;
        let (ax, ay) = (qx / e, qy / e);
        let pxn = ax.powf(n);
        let pyn = ay.powf(n);
        let f = (pxn + pyn).powf(1.0 / n);
        // gradient of f (unit-free); distance ~ (f - 1) * e / |grad|
        let fx = ax.powf(n - 1.0) / f.powf(n - 1.0);
        let fy = ay.powf(n - 1.0) / f.powf(n - 1.0);
        let g = (fx * fx + fy * fy).sqrt().max(1e-6);
        ((f - 1.0) * e / g, sx * fx / g, sy * fy / g)
    } else if qx > qy {
        (qx - e, sx, 0.0)
    } else {
        (qy - e, 0.0, sy)
    }
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Composes the widget background (card + shadow) as premultiplied BGRA, size
/// (w + 2m) x (h + 2m) where m = `margin_px(k)`. `map` is the wallpaper blur under the widget
/// (or the album art / photo map); None paints the tint alone.
pub fn compose(map: Option<&BlurMap>, p: &BaseParams, m: &Material) -> (Vec<u8>, usize, usize) {
    let mg = margin_px(p.k);
    let (cw, ch) = (p.w.round().max(1.0), p.h.round().max(1.0));
    let ow = cw as usize + 2 * mg;
    let oh = ch as usize + 2 * mg;
    let mut out = vec![0u8; ow * oh * 4];
    let r = p.radius.min(cw / 2.0).min(ch / 2.0).max(0.0);
    let k = p.k;
    // shadow: offset and softness grow with the hover lift
    let sh_dy = (7.0 + 5.0 * p.lift) * k;
    let sh_sigma = (13.0 + 5.0 * p.lift) * k;
    let sh_a = m.shadow * (1.0 + 0.25 * p.lift);
    // a second, tight contact shadow keeps the edge crisp
    let ct_dy = 1.0 * k;
    let ct_sigma = 2.5 * k;
    let ct_a = m.shadow * 0.55;
    let band = 11.0 * k; // refraction band
    let rim_w = 1.1 * k;
    let glow_w = 9.0 * k;
    // (the hover brightening is a content overlay, so the base only changes the shadow)
    let bright = 0.0;
    let fallback = [m.tint_top[0], m.tint_top[1], m.tint_top[2]];
    for y in 0..oh {
        let ly = y as f32 + 0.5 - mg as f32;
        let row = y * ow * 4;
        for x in 0..ow {
            let lx = x as f32 + 0.5 - mg as f32;
            let (d, nx, ny) = sdf_squircle(lx, ly, cw, ch, r);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            // soft drop shadow (outside only matters; the card covers the rest)
            let mut sa = 0.0;
            if cov < 1.0 && m.shadow > 0.0 {
                let (ds, _, _) = sdf_squircle(lx, ly - sh_dy, cw, ch, r);
                let f = 1.0 - smoothstep(-sh_sigma * 0.6, sh_sigma * 1.9, ds);
                let (dc, _, _) = sdf_squircle(lx, ly - ct_dy, cw, ch, r);
                let fc = 1.0 - smoothstep(-ct_sigma * 0.5, ct_sigma * 1.5, dc);
                sa = (sh_a * f * f + ct_a * fc * fc).min(0.9);
            }
            let i = row + x * 4;
            if cov <= 0.0 {
                let a = (sa * 255.0).round() as u8;
                out[i + 3] = a; // premultiplied black
                continue;
            }
            // edge proximity 0 (interior) .. 1 (at the edge)
            let t = (1.0 + d / band).clamp(0.0, 1.0);
            // refraction: near the rim the glass shows wallpaper from slightly outside its
            // edge, compressed, like light bending through a thick lens.
            let off = m.refraction * band * t * t * 1.4;
            let sxp = p.screen_x + lx + nx * off;
            let syp = p.screen_y + ly + ny * off;
            let mut c = match map {
                Some(mp) => mp.sample(sxp, syp),
                None => fallback,
            };
            // vibrancy: saturate, then compress the backdrop's lightness into the material's band
            if m.vibrancy != 1.0 || m.lum != [0.0, 1.0] {
                let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                let l2 = m.lum[0] + (m.lum[1] - m.lum[0]) * l;
                for kk in 0..3 {
                    c[kk] = (l2 + (c[kk] - l) * m.vibrancy).clamp(0.0, 1.0);
                }
            }
            // tint gradient
            let v = (ly / ch).clamp(0.0, 1.0);
            let ta = m.tint_a_top + (m.tint_a_bot - m.tint_a_top) * v;
            for kk in 0..3 {
                let tc = m.tint_top[kk] + (m.tint_bot[kk] - m.tint_top[kk]) * v;
                c[kk] = c[kk] * (1.0 - ta) + tc * ta;
            }
            // header band (Notes)
            if m.band_h > 0.0 && m.band[3] > 0.0 {
                let bh = m.band_h * k;
                let f = (bh - ly + 0.5).clamp(0.0, 1.0) * m.band[3];
                for kk in 0..3 {
                    c[kk] = c[kk] * (1.0 - f) + m.band[kk] * f;
                }
            }
            // top sheen
            let sheen = m.sheen * (1.0 - smoothstep(0.0, 0.55, v)) + bright;
            // inner glow along the edge
            let g = smoothstep(-glow_w, 0.0, d);
            let glow = m.glow * g * g;
            // specular rim: brightest facing the light at the top-left, a weaker echo at the
            // bottom-right (light passing through the slab)
            let rim_t = (1.0 - (-d) / rim_w).clamp(0.0, 1.0);
            let lit = (-nx * 0.62 - ny * 0.78).max(0.0);
            let back = (nx * 0.62 + ny * 0.78).max(0.0);
            let rim = m.rim * rim_t * (0.18 + 0.82 * lit.powf(1.5) + 0.45 * back.powf(2.0));
            let add = (sheen + glow + rim).min(1.0);
            let nz = (hash(x as u32, y as u32) - 0.5) * 2.0 * m.noise;
            for kk in 0..3 {
                c[kk] = (c[kk] + (1.0 - c[kk]) * add + nz).clamp(0.0, 1.0);
            }
            // composite card over shadow (premultiplied)
            let a = cov + sa * (1.0 - cov);
            out[i] = (c[2] * cov * 255.0).round() as u8;
            out[i + 1] = (c[1] * cov * 255.0).round() as u8;
            out[i + 2] = (c[0] * cov * 255.0).round() as u8;
            out[i + 3] = (a * 255.0).round().min(255.0) as u8;
        }
    }
    (out, ow, oh)
}

/// Rounds the corners of an RGBA image in place (straight alpha), for album art / app tiles.
pub fn round_corners(img: &mut Image, radius: f32) {
    let (w, h) = (img.w as f32, img.h as f32);
    for y in 0..img.h {
        for x in 0..img.w {
            let (d, _, _) = sdf_squircle(x as f32 + 0.5, y as f32 + 0.5, w, h, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov < 1.0 {
                let i = (y * img.w + x) * 4 + 3;
                img.rgba[i] = (img.rgba[i] as f32 * cov).round() as u8;
            }
        }
    }
}

/// Simple nearest-area resize of an RGBA image (used for thumbnails).
pub fn resize(img: &Image, w: usize, h: usize) -> Image {
    let mut out = Image { w, h, rgba: vec![0; w * h * 4] };
    if img.w == 0 || img.h == 0 {
        return out;
    }
    let kx = img.w as f32 / w as f32;
    let ky = img.h as f32 / h as f32;
    for y in 0..h {
        for x in 0..w {
            let n = (kx.max(ky).ceil() as usize).clamp(1, 4);
            let mut acc = [0f32; 4];
            for j in 0..n {
                for i in 0..n {
                    let sx = ((x as f32 + (i as f32 + 0.5) / n as f32) * kx) as usize;
                    let sy = ((y as f32 + (j as f32 + 0.5) / n as f32) * ky) as usize;
                    let s = (sy.min(img.h - 1) * img.w + sx.min(img.w - 1)) * 4;
                    let a = img.rgba[s + 3] as f32;
                    for c in 0..3 {
                        acc[c] += img.rgba[s + c] as f32 * a;
                    }
                    acc[3] += a;
                }
            }
            let o = (y * w + x) * 4;
            let nn = (n * n) as f32;
            if acc[3] > 0.0 {
                for c in 0..3 {
                    out.rgba[o + c] = (acc[c] / acc[3]).round() as u8;
                }
            }
            out.rgba[o + 3] = (acc[3] / nn).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_layout_covers_monitor() {
        let img = Image { w: 4, h: 2, rgba: vec![200; 32] };
        let m = layout_wallpaper(Some(&img), Fit::Fill, (0.0, 0.0, 1920.0, 1080.0), (0.0, 0.0, 1920.0, 1080.0), [0.0; 3]);
        assert_eq!(m.w, 480);
        assert!(m.px.iter().all(|p| (p[0] - 200.0 / 255.0).abs() < 0.01));
        // Fit leaves letterbox bars in the background colour
        let img = Image { w: 4, h: 4, rgba: vec![255; 64] };
        let m = layout_wallpaper(Some(&img), Fit::Fit, (0.0, 0.0, 1920.0, 1080.0), (0.0, 0.0, 1920.0, 1080.0), [0.0; 3]);
        assert_eq!(m.px[0], [0.0; 3]);
        assert!(m.px[m.w / 2][0] > 0.99);
    }

    #[test]
    fn span_uses_virtual_desktop() {
        // two 1920 monitors side by side; the right half of the image lands on monitor 2
        let mut rgba = vec![0u8; 2 * 1 * 4];
        rgba[4..8].copy_from_slice(&[255, 255, 255, 255]);
        let img = Image { w: 2, h: 1, rgba };
        let m2 = layout_wallpaper(Some(&img), Fit::Span, (0.0, 0.0, 3840.0, 1080.0), (1920.0, 0.0, 1920.0, 1080.0), [0.0; 3]);
        assert!(m2.px[m2.w - 1][0] > 0.9);
    }

    #[test]
    fn blur_keeps_flat_colour_and_compose_has_alpha() {
        let mut m = BlurMap::solid([0.5, 0.25, 0.75], (0.0, 0.0, 1920.0, 1080.0));
        m.blur(30.0, 1.0);
        assert!((m.sample(500.0, 500.0)[0] - 0.5).abs() < 1e-3);
        let mat = Material { tint_top: [0.0; 3], tint_bot: [0.0; 3], tint_a_top: 0.2, tint_a_bot: 0.3, rim: 0.5, glow: 0.05, sheen: 0.05, refraction: 1.0, noise: 0.02, shadow: 0.4, ..Material::NEUTRAL };
        let p = BaseParams { w: 164.0, h: 164.0, k: 1.0, screen_x: 100.0, screen_y: 100.0, radius: 22.0, lift: 0.0 };
        let (px, w, h) = compose(Some(&m), &p, &mat);
        assert_eq!(w, 164 + 60);
        let centre = (h / 2 * w + w / 2) * 4;
        assert_eq!(px[centre + 3], 255);
        // corner pixel of the card is transparent-ish (rounded), far corner of the bitmap empty
        assert!(px[3] < 5);
        let card_corner = (30 * w + 30) * 4;
        assert!(px[card_corner + 3] < 200);
    }
}

/// Premultiplied BGRA "over" blit of `src` into `dst` at (x, y) (gallery thumbnails).
pub fn blit_over(dst: &mut [u8], dw: usize, dh: usize, src: &[u8], sw: usize, sh: usize, x: i32, y: i32) {
    for j in 0..sh as i32 {
        let yy = y + j;
        if yy < 0 || yy >= dh as i32 {
            continue;
        }
        for i in 0..sw as i32 {
            let xx = x + i;
            if xx < 0 || xx >= dw as i32 {
                continue;
            }
            let s = ((j as usize) * sw + i as usize) * 4;
            let a = src[s + 3] as u32;
            if a == 0 {
                continue;
            }
            let d = ((yy as usize) * dw + xx as usize) * 4;
            for k in 0..4 {
                dst[d + k] = (src[s + k] as u32 + (dst[d + k] as u32 * (255 - a) + 127) / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod squircle_tests {
    use super::*;
    #[test]
    fn squircle_edges_and_corner() {
        // straight edges are exact
        assert!((sdf_squircle(100.0, 0.0, 200.0, 200.0, 22.0).0).abs() < 1e-4);
        // the corner is cut a bit deeper than a circular one... but not much
        let (dq, _, _) = sdf_squircle(4.0, 4.0, 200.0, 200.0, 22.0);
        let (dc, _, _) = sdf_rrect(4.0, 4.0, 200.0, 200.0, 22.0);
        assert!(dq > 0.0 && dc > 0.0);
        // points on the curve: distance ~ 0, and continuity where the curve meets the edge
        let e = 22.0 * SQ_EXTENT;
        let (d0, _, _) = sdf_squircle(e, 0.0, 200.0, 200.0, 22.0);
        assert!(d0.abs() < 0.05);
        let (d1, _, _) = sdf_squircle(e + 0.01, 0.0, 200.0, 200.0, 22.0);
        assert!((d0 - d1).abs() < 0.05);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    #[test]
    #[ignore]
    fn bench_compose() {
        let img = Image { w: 1600, h: 900, rgba: (0..1600 * 900 * 4).map(|i| (i % 251) as u8).collect() };
        let t = std::time::Instant::now();
        let mut m = layout_wallpaper(Some(&img), Fit::Fill, (0.0, 0.0, 1920.0, 1080.0), (0.0, 0.0, 1920.0, 1080.0), [0.0; 3]);
        m.blur(BLUR_SIGMA, SATURATION);
        eprintln!("wallpaper cache 1080p: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        let mat = Material { tint_top: [0.0; 3], tint_bot: [0.0; 3], tint_a_top: 0.2, tint_a_bot: 0.3, rim: 0.6, glow: 0.07, sheen: 0.07, refraction: 1.0, noise: 0.02, shadow: 0.4, ..Material::NEUTRAL };
        for (name, w, h, k) in [("small 100%", 164.0, 164.0, 1.0), ("medium 100%", 344.0, 164.0, 1.0), ("large 150%", 516.0, 516.0, 1.5)] {
            let p = BaseParams { w, h, k, screen_x: 300.0, screen_y: 200.0, radius: 22.0 * k, lift: 0.0 };
            let t = std::time::Instant::now();
            for _ in 0..10 {
                let _ = compose(Some(&m), &p, &mat);
            }
            eprintln!("compose {name}: {:.2} ms", t.elapsed().as_secs_f64() * 100.0);
        }
    }
}

/// Dominant colours of a (blurred) wallpaper map: a coarse 4-bit-per-channel histogram,
/// weighted towards saturated colours, then up to `n` picks that differ from each other.
/// Returns 0xRRGGBB values, most prominent first.
pub fn palette(map: &BlurMap, n: usize) -> Vec<u32> {
    let mut bins: std::collections::HashMap<u32, (f32, [f32; 3])> = std::collections::HashMap::new();
    let step = ((map.w * map.h) / 6000).max(1);
    for p in map.px.iter().step_by(step) {
        let q = |v: f32| ((v.clamp(0.0, 1.0) * 15.0).round() as u32).min(15);
        let key = (q(p[0]) << 8) | (q(p[1]) << 4) | q(p[2]);
        let mx = p[0].max(p[1]).max(p[2]);
        let mn = p[0].min(p[1]).min(p[2]);
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        let wgt = 0.35 + sat;
        let e = bins.entry(key).or_insert((0.0, [0.0; 3]));
        e.0 += wgt;
        for k in 0..3 {
            e.1[k] += p[k] * wgt;
        }
    }
    let mut v: Vec<(f32, [f32; 3])> = bins.into_values().map(|(w, c)| (w, [c[0] / w, c[1] / w, c[2] / w])).collect();
    v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<[f32; 3]> = Vec::new();
    for min_d in [0.22f32, 0.12, 0.05] {
        for (_, c) in &v {
            if out.len() >= n {
                break;
            }
            let far = out.iter().all(|o| ((o[0] - c[0]).powi(2) + (o[1] - c[1]).powi(2) + (o[2] - c[2]).powi(2)).sqrt() >= min_d);
            if far {
                out.push(*c);
            }
        }
    }
    out.into_iter().map(|c| ((c[0] * 255.0).round() as u32) << 16 | ((c[1] * 255.0).round() as u32) << 8 | (c[2] * 255.0).round() as u32).collect()
}

#[cfg(test)]
mod palette_tests {
    use super::*;
    #[test]
    fn two_colour_map() {
        let mut m = BlurMap::solid([1.0, 0.0, 0.0], (0.0, 0.0, 80.0, 80.0));
        for p in m.px.iter_mut().take(20) {
            *p = [0.0, 0.0, 1.0];
        }
        let p = palette(&m, 5);
        assert_eq!(p[0], 0xFF0000);
        assert!(p.contains(&0x0000FF));
        assert_eq!(p.len(), 2);
    }
}
