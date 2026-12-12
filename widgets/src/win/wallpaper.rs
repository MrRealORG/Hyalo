//! Reads the desktop wallpaper per monitor and builds the cached blur maps used by the
//! "Glass (cached)" renderer. Runs at startup and when the wallpaper, resolution or DPI
//! changes (WM_SETTINGCHANGE SPI_SETDESKWALLPAPER, WM_DISPLAYCHANGE, WM_DPICHANGED) - never
//! per frame.
//!
//! Sources, in order: IDesktopWallpaper (per-monitor path, position, background colour;
//! Windows 8+), then SystemParametersInfo(SPI_GETDESKWALLPAPER) + the WallpaperStyle /
//! TileWallpaper registry values, then %APPDATA%\Microsoft\Windows\Themes\TranscodedWallpaper.
//! Anything that cannot be decoded falls back to the solid background colour.

use super::cfgio::wide;
use crate::glass::{self, BlurMap, Fit, Image};
use crate::{wlog, wlog_once};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub struct MonMap {
    /// Monitor rect (physical px) and work area.
    pub rect: RECT,
    pub work: RECT,
    pub name: String,
    pub map: BlurMap,
    pub dpi: u32,
}

#[derive(Clone, Debug)]
pub struct Mon {
    pub rect: RECT,
    pub work: RECT,
    pub name: String,
    pub dpi: u32,
}

pub fn monitors() -> Vec<Mon> {
    unsafe extern "system" fn cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<Mon>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(h, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            let mut dx = 96u32;
            let mut dy = 96u32;
            let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(h, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            v.push(Mon { rect: mi.monitorInfo.rcMonitor, work: mi.monitorInfo.rcWork, name: String::from_utf16_lossy(&mi.szDevice[..n]), dpi: dx.max(96) });
        }
        TRUE
    }
    let mut v: Vec<Mon> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn reg_sz(key: PCWSTR, name: PCWSTR) -> Option<String> {
    unsafe {
        let mut buf = [0u16; 64];
        let mut sz = (buf.len() * 2) as u32;
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut sz)).ok().ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

fn colorref_rgb(c: COLORREF) -> [f32; 3] {
    let v = c.0;
    [(v & 0xFF) as f32 / 255.0, ((v >> 8) & 0xFF) as f32 / 255.0, ((v >> 16) & 0xFF) as f32 / 255.0]
}

/// Decodes an image file with WIC, downscaled so its longer side is at most `max_side`.
pub fn decode_file(wic: &IWICImagingFactory, path: &str, max_side: u32) -> Option<Image> {
    unsafe {
        let wp = wide(path);
        let dec = wic.CreateDecoderFromFilename(PCWSTR(wp.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        decode_frame(wic, &dec, max_side)
    }
}

pub fn decode_bytes(wic: &IWICImagingFactory, bytes: &[u8], max_side: u32) -> Option<Image> {
    unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let dec = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        decode_frame(wic, &dec, max_side)
    }
}

unsafe fn decode_frame(wic: &IWICImagingFactory, dec: &IWICBitmapDecoder, max_side: u32) -> Option<Image> {
    let frame = dec.GetFrame(0).ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    frame.GetSize(&mut w, &mut h).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let k = (max_side as f32 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
    let src: IWICBitmapSource = if k < 1.0 {
        let sc = wic.CreateBitmapScaler().ok()?;
        sc.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
        sc.into()
    } else {
        frame.into()
    };
    let conv = wic.CreateFormatConverter().ok()?;
    conv.Initialize(&src, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
    let mut rgba = vec![0u8; (tw * th * 4) as usize];
    conv.CopyPixels(std::ptr::null(), tw * 4, &mut rgba).ok()?;
    Some(Image { w: tw as usize, h: th as usize, rgba })
}

struct Source {
    path: String,
    fit: Fit,
    bg: [f32; 3],
}

/// Per-monitor wallpaper sources via IDesktopWallpaper, keyed by monitor rect.
fn sources_idw() -> Vec<(RECT, Source)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(dw) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) else {
            wlog_once!("idw", "wallpaper: IDesktopWallpaper unavailable; using SPI_GETDESKWALLPAPER");
            return out;
        };
        let fit = dw.GetPosition().map(|p| Fit::from_position(p.0)).unwrap_or(Fit::Fill);
        let bg = dw.GetBackgroundColor().map(colorref_rgb).unwrap_or([0.0, 0.2, 0.4]);
        let n = dw.GetMonitorDevicePathCount().unwrap_or(0);
        for i in 0..n {
            let Ok(id) = dw.GetMonitorDevicePathAt(i) else { continue };
            let rect = dw.GetMonitorRECT(PCWSTR(id.0)).unwrap_or_default();
            let path = dw.GetWallpaper(PCWSTR(id.0)).map(|p: PWSTR| p.to_string().unwrap_or_default()).unwrap_or_default();
            CoTaskMemFree(Some(id.0 as *const _));
            out.push((rect, Source { path, fit, bg }));
        }
    }
    out
}

fn source_spi() -> Source {
    unsafe {
        let mut buf = [0u16; 520];
        let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        let path = String::from_utf16_lossy(&buf[..n]);
        let key = w!("Control Panel\\Desktop");
        let style = reg_sz(key, w!("WallpaperStyle")).and_then(|s| s.trim().parse().ok()).unwrap_or(10);
        let tile = reg_sz(key, w!("TileWallpaper")).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let bg = colorref_rgb(COLORREF(GetSysColor(COLOR_BACKGROUND)));
        Source { path, fit: Fit::from_registry(style, tile), bg }
    }
}

fn transcoded() -> String {
    std::env::var("APPDATA").map(|a| format!("{a}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper")).unwrap_or_default()
}

fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Builds blur maps for every monitor. Returns the maps and the time taken (ms).
pub fn build(wic: Option<&IWICImagingFactory>) -> (Vec<MonMap>, f64) {
    let t0 = std::time::Instant::now();
    let mons = monitors();
    let idw = sources_idw();
    let spi = source_spi();
    let (vl, vt, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let mut cache: Vec<(String, Option<Image>)> = Vec::new();
    let mut out = Vec::new();
    for m in &mons {
        let s = idw.iter().find(|(r, _)| rect_eq(r, &m.rect)).map(|(_, s)| s).unwrap_or(&spi);
        let mut path = if s.path.is_empty() { spi.path.clone() } else { s.path.clone() };
        if path.is_empty() || !std::path::Path::new(&path).exists() {
            path = transcoded();
        }
        let img = match cache.iter().find(|(p, _)| *p == path) {
            Some((_, i)) => i.clone(),
            None => {
                let i = wic.and_then(|w| decode_file(w, &path, 1600));
                if i.is_none() {
                    wlog!("wallpaper: could not decode '{}'; using the background colour", path);
                }
                cache.push((path.clone(), i.clone()));
                i
            }
        };
        let mon = (m.rect.left as f32, m.rect.top as f32, (m.rect.right - m.rect.left) as f32, (m.rect.bottom - m.rect.top) as f32);
        let canvas = if s.fit == Fit::Span { (vl as f32, vt as f32, vw as f32, vh as f32) } else { mon };
        let mut map = glass::layout_wallpaper(img.as_ref(), s.fit, canvas, mon, s.bg);
        map.blur(glass::BLUR_SIGMA * m.dpi as f32 / 96.0, glass::SATURATION);
        wlog_once!("wp_first", "wallpaper: monitor {} {}x{} fit {:?} image {} -> map {}x{}", m.name, mon.2, mon.3, s.fit, if img.is_some() { "ok" } else { "none" }, map.w, map.h);
        out.push(MonMap { rect: m.rect, work: m.work, name: m.name.clone(), map, dpi: m.dpi });
    }
    (out, t0.elapsed().as_secs_f64() * 1000.0)
}

/// Windows accent colour (0xRRGGBB), for the Accent preset.
pub fn system_accent() -> Option<u32> {
    unsafe {
        let mut v: u32 = 0;
        let mut sz = 4u32;
        RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"), w!("AccentColorMenu"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz)).ok().ok()?;
        // stored as 0xAABBGGRR
        Some(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF))
    }
}
