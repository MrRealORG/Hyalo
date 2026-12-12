//! A per-pixel-alpha layered surface ("Glass (cached)" renderer):
//!   CPU glass base (glass::compose, cached) -> WIC bitmap -> Direct2D software content pass
//!   -> 32-bit DIB -> UpdateLayeredWindow.
//! Rounded corners are anti-aliased (no window region), the shadow is part of the same bitmap
//! (no separate shadow window), and nothing is drawn unless content changed.

use super::d2d::{self, Shared};
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Surface {
    pub w: u32,
    pub h: u32,
    wic: IWICBitmap,
    pub rt: ID2D1RenderTarget,
    pub brush: ID2D1SolidColorBrush,
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    /// Image slots (album art, launcher icons) created on this render target.
    pub images: HashMap<usize, ID2D1Bitmap>,
    /// Which image generation the slots belong to (reloaded when it changes).
    pub images_gen: u64,
}

impl Surface {
    pub fn new(sh: &Shared, w: u32, h: u32) -> Option<Surface> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let wic = sh.wic.as_ref()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).ok()?;
            let rt = sh.create_wic_target(&wic).ok()?;
            let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None).ok()?;
            let screen = GetDC(HWND::default());
            let dc = CreateCompatibleDC(screen);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0);
            ReleaseDC(HWND::default(), screen);
            let Ok(dib) = dib else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, dib);
            Some(Surface { w, h, wic, rt, brush, dc, dib, old, bits: bits as *mut u8, images: HashMap::new(), images_gen: 0 })
        }
    }

    /// Copies a premultiplied BGRA base (same size) into the WIC bitmap.
    pub fn load_base(&self, base: &[u8]) -> bool {
        unsafe {
            let rc = WICRect { X: 0, Y: 0, Width: self.w as i32, Height: self.h as i32 };
            let Ok(lock) = self.wic.Lock(&rc, WICBitmapLockWrite.0 as u32) else { return false };
            let mut size = 0u32;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            if lock.GetDataPointer(&mut size, &mut ptr).is_err() || ptr.is_null() {
                return false;
            }
            let stride = lock.GetStride().unwrap_or(self.w * 4) as usize;
            let row = (self.w * 4) as usize;
            for y in 0..self.h as usize {
                let src = &base[y * row..(y + 1) * row];
                std::ptr::copy_nonoverlapping(src.as_ptr(), ptr.add(y * stride), row);
            }
            true
        }
    }

    /// Clears to transparent (live data drawn without a base, e.g. guides).
    pub fn clear(&self) {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            let _ = self.rt.EndDraw(None, None);
        }
    }

    /// Pushes the WIC bitmap to the layered window at screen position (x, y).
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) -> windows::core::Result<()> {
        unsafe {
            let buf = std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize);
            self.wic.CopyPixels(std::ptr::null(), self.w * 4, buf)?;
            self.ulw(hwnd, x, y, alpha)
        }
    }

    /// Moves the layered window and/or changes its overall opacity without re-uploading the
    /// bitmap (drag, fades, jiggle).
    pub fn move_alpha(hwnd: HWND, x: i32, y: i32, alpha: u8) {
        unsafe {
            let dst = POINT { x, y };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, HDC::default(), Some(&dst), None, HDC::default(), None, COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// A copy of the rendered bitmap (premultiplied BGRA), for cached animation frames.
    pub fn snapshot(&self) -> Option<Vec<u8>> {
        let mut v = vec![0u8; (self.w * self.h * 4) as usize];
        unsafe { self.wic.CopyPixels(std::ptr::null(), self.w * 4, &mut v).ok()? };
        Some(v)
    }

    /// Presents a ready frame (same size as the surface) without touching Direct2D: a memcpy
    /// into the DIB and one UpdateLayeredWindow. `mix` blends towards a second frame (hover
    /// lift: 0 = `a`, 1 = `b`).
    pub fn present_frames(&self, hwnd: HWND, a: &[u8], b: Option<&[u8]>, mix: f32, x: i32, y: i32, alpha: u8) -> windows::core::Result<()> {
        let n = (self.w * self.h * 4) as usize;
        if a.len() < n {
            return Ok(());
        }
        unsafe {
            let buf = std::slice::from_raw_parts_mut(self.bits, n);
            match b {
                Some(b) if b.len() >= n && mix > 0.001 => {
                    if mix >= 0.999 {
                        buf.copy_from_slice(&b[..n]);
                    } else {
                        let t = (mix * 256.0) as u32;
                        let u = 256 - t;
                        for i in 0..n {
                            buf[i] = ((a[i] as u32 * u + b[i] as u32 * t) >> 8) as u8;
                        }
                    }
                }
                _ => buf.copy_from_slice(&a[..n]),
            }
            self.ulw(hwnd, x, y, alpha)
        }
    }

    unsafe fn ulw(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) -> windows::core::Result<()> {
        let screen = GetDC(HWND::default());
        let dst = POINT { x, y };
        let size = SIZE { cx: self.w as i32, cy: self.h as i32 };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        let r = UpdateLayeredWindow(hwnd, screen, Some(&dst), Some(&size), self.dc, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        ReleaseDC(HWND::default(), screen);
        r
    }

    /// Encodes the current bitmap as PNG (gallery export for the settings app).
    pub fn save_png(&self, sh: &Shared, path: &std::path::Path) -> bool {
        unsafe {
            let Some(wic) = sh.wic.as_ref() else { return false };
            let wp = super::cfgio::wide_path(path);
            let Ok(stream) = wic.CreateStream() else { return false };
            if stream.InitializeFromFilename(windows::core::PCWSTR(wp.as_ptr()), GENERIC_WRITE.0).is_err() {
                return false;
            }
            let Ok(enc) = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) else { return false };
            if enc.Initialize(&stream, WICBitmapEncoderNoCache).is_err() {
                return false;
            }
            let mut frame: Option<IWICBitmapFrameEncode> = None;
            if enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).is_err() {
                return false;
            }
            let Some(frame) = frame else { return false };
            if frame.Initialize(None).is_err() || frame.SetSize(self.w, self.h).is_err() {
                return false;
            }
            let mut fmt = GUID_WICPixelFormat32bppPBGRA;
            let _ = frame.SetPixelFormat(&mut fmt);
            if frame.WriteSource(&self.wic, std::ptr::null()).is_err() {
                return false;
            }
            frame.Commit().is_ok() && enc.Commit().is_ok()
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Converts a straight-RGBA image into image slot `slot` on this surface.
pub fn set_image(s: &mut Surface, slot: usize, img: &crate::glass::Image) {
    match d2d::image_bitmap(&s.rt, img) {
        Some(b) => {
            s.images.insert(slot, b);
        }
        None => {
            s.images.remove(&slot);
        }
    }
}
