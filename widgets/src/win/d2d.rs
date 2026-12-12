//! Direct2D / DirectWrite implementation of `ui::Canvas`, for any render target: the WIC
//! bitmap target of a layered "Glass (cached)" surface, or the HWND target of a Live-blur widget.

use crate::ui::{Align, Canvas, Color, Text, R};
use crate::wlog_once;
use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

pub struct Shared {
    pub d2d: ID2D1Factory,
    pub dw: IDWriteFactory,
    pub wic: Option<IWICImagingFactory>,
    pub family: Vec<u16>,
    pub family_display: Vec<u16>,
    formats: HashMap<(u32, u16, u8, u8, bool), IDWriteTextFormat>,
    round: Option<ID2D1StrokeStyle>,
}

fn has_family(dw: &IDWriteFactory, name: PCWSTR) -> bool {
    unsafe {
        let mut col: Option<IDWriteFontCollection> = None;
        if dw.GetSystemFontCollection(&mut col, false).is_err() {
            return false;
        }
        let Some(col) = col else { return false };
        let mut idx = 0u32;
        let mut exists = BOOL(0);
        col.FindFamilyName(name, &mut idx, &mut exists).is_ok() && exists.as_bool()
    }
}

impl Shared {
    pub fn new() -> windows::core::Result<Shared> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: Option<IWICImagingFactory> = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
            // Segoe UI Variable ships with Windows 11 (and can be installed on 10); Windows 10
            // otherwise falls back to Segoe UI (Light/Semilight/Semibold faces exist).
            let (family, family_display) = if has_family(&dw, w!("Segoe UI Variable Text")) {
                (w!("Segoe UI Variable Text"), w!("Segoe UI Variable Display"))
            } else {
                (w!("Segoe UI"), w!("Segoe UI"))
            };
            let fam = family.as_wide().iter().copied().chain([0]).collect::<Vec<u16>>();
            let famd = family_display.as_wide().iter().copied().chain([0]).collect::<Vec<u16>>();
            wlog_once!("font", "font family: {}", String::from_utf16_lossy(&fam[..fam.len() - 1]));
            let round = d2d
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                    },
                    None,
                )
                .ok();
            Ok(Shared { d2d, dw, wic, family: fam, family_display: famd, formats: HashMap::new(), round })
        }
    }

    fn format(&mut self, size: f32, weight: u16, align: Align, valign: Align, wrap: bool) -> Option<IDWriteTextFormat> {
        let key = ((size * 100.0) as u32, weight, align as u8, valign as u8, wrap);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        if self.formats.len() > 400 {
            self.formats.clear(); // bounded cache
        }
        unsafe {
            let fam = if size >= 28.0 { &self.family_display } else { &self.family };
            let f = self
                .dw
                .CreateTextFormat(PCWSTR(fam.as_ptr()), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-gb"))
                .ok()?;
            let _ = f.SetTextAlignment(match align {
                Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = f.SetParagraphAlignment(match valign {
                Align::Start => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                Align::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                Align::End => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            });
            let _ = f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            let sign = self.dw.CreateEllipsisTrimmingSign(&f).ok();
            let trim = DWRITE_TRIMMING { granularity: if wrap { DWRITE_TRIMMING_GRANULARITY_WORD } else { DWRITE_TRIMMING_GRANULARITY_CHARACTER }, delimiter: 0, delimiterCount: 0 };
            let _ = f.SetTrimming(&trim, sign.as_ref());
            self.formats.insert(key, f.clone());
            Some(f)
        }
    }

    /// HWND render target (Live-blur mode).
    pub fn create_hwnd_target(&self, hwnd: HWND, w: u32, h: u32) -> windows::core::Result<ID2D1HwndRenderTarget> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd, pixelSize: D2D_SIZE_U { width: w.max(1), height: h.max(1) }, presentOptions: D2D1_PRESENT_OPTIONS_NONE };
            let rt = self.d2d.CreateHwndRenderTarget(&props, &hp)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            Ok(rt)
        }
    }

    /// Software render target over a WIC bitmap (Glass mode). Software rasterisation of a small
    /// surface, a few times a minute, costs less than keeping a GPU device per widget and can
    /// never be "lost".
    pub fn create_wic_target(&self, bmp: &IWICBitmap) -> windows::core::Result<ID2D1RenderTarget> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = self.d2d.CreateWicBitmapRenderTarget(bmp, &props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            Ok(rt)
        }
    }

    /// HICON -> D2D bitmap for a render target.
    pub fn icon_bitmap(&self, rt: &ID2D1RenderTarget, icon: HICON) -> Option<ID2D1Bitmap> {
        unsafe {
            let wic = self.wic.as_ref()?;
            let bmp = wic.CreateBitmapFromHICON(icon).ok()?;
            let conv = wic.CreateFormatConverter().ok()?;
            conv.Initialize(&bmp, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
            rt.CreateBitmapFromWicBitmap(&conv, None).ok()
        }
    }
}

/// Straight RGBA image -> premultiplied BGRA D2D bitmap.
pub fn image_bitmap(rt: &ID2D1RenderTarget, img: &crate::glass::Image) -> Option<ID2D1Bitmap> {
    if img.w == 0 || img.h == 0 {
        return None;
    }
    let mut px = vec![0u8; img.w * img.h * 4];
    for i in 0..img.w * img.h {
        let a = img.rgba[i * 4 + 3] as u32;
        px[i * 4] = ((img.rgba[i * 4 + 2] as u32 * a + 127) / 255) as u8;
        px[i * 4 + 1] = ((img.rgba[i * 4 + 1] as u32 * a + 127) / 255) as u8;
        px[i * 4 + 2] = ((img.rgba[i * 4] as u32 * a + 127) / 255) as u8;
        px[i * 4 + 3] = a as u8;
    }
    unsafe {
        let props = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0 };
        rt.CreateBitmap(D2D_SIZE_U { width: img.w as u32, height: img.h as u32 }, Some(px.as_ptr() as *const _), (img.w * 4) as u32, &props).ok()
    }
}

pub fn free_icon(i: HICON) {
    unsafe {
        let _ = DestroyIcon(i);
    }
}

fn cf(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] }
}
fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

pub struct D2DCanvas<'a> {
    pub sh: &'a mut Shared,
    pub rt: &'a ID2D1RenderTarget,
    pub brush: &'a ID2D1SolidColorBrush,
    pub images: &'a HashMap<usize, ID2D1Bitmap>,
    /// Base transform (margin offset + DPI scale); `set_local` composes on top.
    pub base: (f32, f32, f32),
    local: (f32, f32, f32),
}

impl<'a> D2DCanvas<'a> {
    pub fn new(sh: &'a mut Shared, rt: &'a ID2D1RenderTarget, brush: &'a ID2D1SolidColorBrush, images: &'a HashMap<usize, ID2D1Bitmap>, dx: f32, dy: f32, s: f32) -> Self {
        let c = D2DCanvas { sh, rt, brush, images, base: (dx, dy, s), local: (0.0, 0.0, 1.0) };
        c.apply(0.0, 0.0, 1.0);
        c
    }
    fn apply(&self, dx: f32, dy: f32, s: f32) {
        let (bx, by, bs) = self.base;
        let k = bs * s;
        unsafe { self.rt.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: bx + dx * bs, M32: by + dy * bs }) }
    }
    fn b(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&cf(c)) };
        self.brush
    }
    fn rrect(r: R, rad: f32) -> D2D1_ROUNDED_RECT {
        let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }, radiusX: rad, radiusY: rad }
    }
    fn path(&self, pts: &[(f32, f32)], closed: bool, filled: bool) -> Option<ID2D1PathGeometry> {
        if pts.len() < 2 {
            return None;
        }
        unsafe {
            let g = self.sh.d2d.CreatePathGeometry().ok()?;
            let sink = g.Open().ok()?;
            sink.BeginFigure(pt(pts[0].0, pts[0].1), if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            let rest: Vec<D2D_POINT_2F> = pts[1..].iter().map(|p| pt(p.0, p.1)).collect();
            sink.AddLines(&rest);
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close().ok()?;
            Some(g)
        }
    }
}

impl<'a> Canvas for D2DCanvas<'a> {
    fn fill_rrect(&mut self, r: R, radius: f32, c: Color) {
        unsafe { self.rt.FillRoundedRectangle(&Self::rrect(r, radius), self.b(c)) }
    }
    fn fill_rrect_grad(&mut self, r: R, radius: f32, p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color) {
        unsafe {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: cf(c0) }, D2D1_GRADIENT_STOP { position: 1.0, color: cf(c1) }];
            let Ok(coll) = self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else {
                return self.fill_rrect(r, radius, c0);
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(p0.0, p0.1), endPoint: pt(p1.0, p1.1) };
            if let Ok(br) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                self.rt.FillRoundedRectangle(&Self::rrect(r, radius), &br);
            }
        }
    }
    fn stroke_rrect(&mut self, r: R, radius: f32, width: f32, c: Color) {
        unsafe { self.rt.DrawRoundedRectangle(&Self::rrect(r, radius), self.b(c), width, None) }
    }
    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        unsafe { self.rt.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r, radiusY: r }, self.b(c)) }
    }
    fn stroke_arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Color) {
        unsafe {
            if sweep >= 359.9 {
                self.rt.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r, radiusY: r }, self.b(c), width, None);
                return;
            }
            let at = |deg: f32| {
                let a = (deg - 90.0).to_radians();
                pt(cx + r * a.cos(), cy + r * a.sin())
            };
            let Ok(g) = self.sh.d2d.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            sink.BeginFigure(at(start), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(start + sweep),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > 180.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.rt.DrawGeometry(&g, self.b(c), width, self.sh.round.as_ref());
        }
    }
    fn fill_poly(&mut self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 {
            return;
        }
        if let Some(g) = self.path(pts, true, true) {
            unsafe { self.rt.FillGeometry(&g, self.b(c), None) };
        }
    }
    fn stroke_poly(&mut self, pts: &[(f32, f32)], width: f32, c: Color, closed: bool) {
        if let Some(g) = self.path(pts, closed, false) {
            unsafe { self.rt.DrawGeometry(&g, self.b(c), width, self.sh.round.as_ref()) };
        }
    }
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        unsafe { self.rt.DrawLine(pt(x0, y0), pt(x1, y1), self.b(c), width, self.sh.round.as_ref()) }
    }
    fn text(&mut self, s: &str, r: R, t: &Text) {
        let Some(f) = self.sh.format(t.size, t.weight, t.align, t.valign, t.wrap) else { return };
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let rect = D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
            self.rt.DrawText(&ws, &f, &rect, self.b(t.color), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32 {
        let Some(f) = self.sh.format(size, weight, Align::Start, Align::Center, false) else { return 0.0 };
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            if let Ok(l) = self.sh.dw.CreateTextLayout(&ws, &f, 10000.0, 1000.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if l.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace;
                }
            }
        }
        0.0
    }
    fn image(&mut self, slot: usize, r: R, alpha: f32) -> bool {
        match self.images.get(&slot) {
            Some(b) => unsafe {
                let rect = D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
                self.rt.DrawBitmap(b, Some(&rect), alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                true
            },
            None => false,
        }
    }
    fn set_local(&mut self, dx: f32, dy: f32, s: f32) {
        self.local = (dx, dy, s);
        self.apply(dx, dy, s);
    }
    fn get_local(&self) -> (f32, f32, f32) {
        self.local
    }
    fn device(&self) -> (f32, f32, f32) {
        let (bx, by, bs) = self.base;
        let (dx, dy, s) = self.local;
        (bx + dx * bs, by + dy * bs, bs * s)
    }
    fn fill_poly_grad(&mut self, pts: &[(f32, f32)], p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color) {
        if pts.len() < 3 {
            return;
        }
        let Some(g) = self.path(pts, true, true) else { return };
        unsafe {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: cf(c0) }, D2D1_GRADIENT_STOP { position: 1.0, color: cf(c1) }];
            let Ok(coll) = self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else {
                self.rt.FillGeometry(&g, self.b(c0), None);
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(p0.0, p0.1), endPoint: pt(p1.0, p1.1) };
            if let Ok(br) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                self.rt.FillGeometry(&g, &br, None);
            }
        }
    }
}

pub fn is_recreate(e: &windows::core::Error) -> bool {
    e.code() == D2DERR_RECREATE_TARGET
}
