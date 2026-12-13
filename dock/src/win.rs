//! DangerOS-Dock.exe: the Windows host.
//!
//! * One per-pixel-alpha layered window (WS_EX_LAYERED | TOPMOST | TOOLWINDOW | NOACTIVATE),
//!   presented with UpdateLayeredWindow from a CPU-drawn premultiplied bitmap. Transparent
//!   pixels are not hit-tested, so the area above the dock stays clickable.
//! * Event driven, nothing polls: shell-hook messages (window created / destroyed / activated)
//!   update the running dots, a directory change notification reloads dock.toml, WM_SETTINGCHANGE
//!   rebuilds the wallpaper blur. Animations run on a ~60 fps timer only while something moves
//!   (springs settle exactly), so a dock you are not touching costs 0 % CPU.
//! * Taskbar: "hide" sets the taskbar to auto-hide and hides its windows, with the previous
//!   state written to %APPDATA%\DangerOS\taskbar-hidden.txt first; every exit path (quit, crash,
//!   panic, session end) restores it, and DangerOS.exe / disable.cmd restore it from that file if the
//!   dock dies. "glass" sets a blur accent on the taskbar windows and re-applies it on events.
//! * Guards: a 10 s CPU watchdog (as in the other Danger OS processes), rate-limited log.

use crate::core::{
    draw_hover_preview, hover_preview_hit, hover_preview_size, hover_preview_thumb_rect, menu_hit, menu_size, Backdrop,
    Dock, HoverPreview, Item, Kind, Look, MenuItem, PreviewHit, PreviewProfile, PreviewWin, Spring, Style, MENU_MARGIN,
};
use crate::profiles;
use crate::spotlight::{self, SpotlightState};
use crate::calendar_pop::{self, CalHit, CalendarState, CAL_H, CAL_MARGIN, CAL_W};
use crate::island::{self, IslandHit, IslandNotif, IslandState, ISLAND_H, ISLAND_MARGIN, ISLAND_W};
use crate::control_center::{self, CcHit, ControlCenterState, CC_H, CC_MARGIN, CC_W};
use crate::topbar::{self, TopBarState, TopHit, TOPBAR_H};
use danger_ui::dock_cfg::DockDoc;
use danger_ui::gfx::{Canvas, Col, Fonts};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, Transform};
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_CLOAKED, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD};
use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, GetProcessTimes, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, KEYEVENTF_KEYUP, MOD_ALT, TME_LEAVE, TRACKMOUSEEVENT, VK_A, VK_BACK, VK_C, VK_CONTROL, VK_D,
    VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    VK_RETURN, VK_RIGHT, VK_S, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_V,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ==============================================================================================
// Log (rate-limited, size-capped; %APPDATA%\DangerOS\dock.log)
// ==============================================================================================
fn dir() -> PathBuf {
    danger_ui::config::dir()
}

static LOG_SEC: AtomicU32 = AtomicU32::new(0);
static LOG_N: AtomicU32 = AtomicU32::new(0);

pub fn log(msg: &str) {
    let sec = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) & 0xFFFF_FFFF) as u32;
    if LOG_SEC.swap(sec, Ordering::Relaxed) != sec {
        LOG_N.store(0, Ordering::Relaxed);
    }
    if LOG_N.fetch_add(1, Ordering::Relaxed) >= 20 {
        return;
    }
    let p = dir().join("dock.log");
    if std::fs::metadata(&p).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&p, dir().join("dock.old.log"));
    }
    let _ = std::fs::create_dir_all(dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let _ = writeln!(f, "[dock pid {} t{}] {msg}", std::process::id(), t);
    }
}

macro_rules! dlog {
    ($($t:tt)*) => { log(&format!($($t)*)) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ==============================================================================================
// Taskbar: hide / restore / glass
// ==============================================================================================
mod taskbar {
    use super::*;

    pub fn marker() -> PathBuf {
        dir().join("taskbar-hidden.txt")
    }

    pub fn windows() -> Vec<HWND> {
        let mut v = vec![];
        unsafe {
            if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
                if !h.is_invalid() {
                    v.push(h);
                }
            }
            let mut after = HWND::default();
            while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
                if h.is_invalid() {
                    break;
                }
                v.push(h);
                after = h;
            }
        }
        v
    }

    fn appbar_state() -> u32 {
        unsafe {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
            SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32
        }
    }

    fn set_autohide(on: bool) {
        unsafe {
            let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default();
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: tray, ..Default::default() };
            abd.lParam = LPARAM(if on { ABS_AUTOHIDE as isize } else { 0 });
            SHAppBarMessage(ABM_SETSTATE, &mut abd);
        }
    }

    /// Hides the taskbar(s). The previous auto-hide state is written to the marker first, so
    /// any later process can undo it.
    pub fn hide() {
        if !marker().exists() {
            let was = appbar_state() & ABS_AUTOHIDE != 0;
            let _ = std::fs::create_dir_all(dir());
            if std::fs::write(marker(), format!("autohide_was={}\n", if was { 1 } else { 0 })).is_err() {
                dlog!("taskbar: could not write the restore marker; not hiding the taskbar");
                return;
            }
            if !was {
                set_autohide(true); // frees the work area the taskbar reserves
            }
            dlog!("taskbar: hidden (auto-hide was {})", if was { "on" } else { "off" });
        }
        for h in windows() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }

    /// Re-hides a taskbar window Explorer showed again (Start menu, Explorer restart).
    pub fn rehide(h: HWND) {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }

    /// Restores what `hide` changed. Safe to call at any time and from a crash handler.
    pub fn restore(why: &str) {
        let text = std::fs::read_to_string(marker()).ok();
        if let Some(t) = &text {
            let was = t.lines().find_map(|l| l.trim().strip_prefix("autohide_was=")).map(|v| v.trim() == "1").unwrap_or(false);
            set_autohide(was);
        }
        let mut shown = 0;
        for h in windows() {
            unsafe {
                if !IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_SHOWNA);
                    shown += 1;
                }
            }
        }
        let _ = std::fs::remove_file(marker());
        if text.is_some() || shown > 0 {
            dlog!("taskbar: restored ({why})");
        }
    }

    #[repr(C)]
    struct AccentPolicy {
        state: i32,
        flags: i32,
        color: u32,
        anim: i32,
    }
    #[repr(C)]
    struct WcaData {
        attrib: i32,
        data: *mut core::ffi::c_void,
        size: usize,
    }
    type SetWca = unsafe extern "system" fn(HWND, *mut WcaData) -> i32;

    fn swca(h: HWND, state: i32, color: u32) -> bool {
        unsafe {
            let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return false };
            let Some(p) = windows::Win32::System::LibraryLoader::GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else { return false };
            let f: SetWca = std::mem::transmute(p);
            let mut ap = AccentPolicy { state, flags: 2, color, anim: 0 };
            let mut d = WcaData { attrib: 19, data: &mut ap as *mut _ as _, size: std::mem::size_of::<AccentPolicy>() };
            f(h, &mut d) != 0
        }
    }

    /// Blur accent in the tint (`rgb`, `opacity` 0..100) on every taskbar.
    pub fn glass(rgb: u32, opacity: u32) -> bool {
        let a = (opacity.min(100) * 255 / 100).max(1);
        let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
        let abgr = (a << 24) | (b << 16) | (g << 8) | r;
        let mut ok = true;
        for h in windows() {
            ok &= swca(h, 3 /* ACCENT_ENABLE_BLURBEHIND */, abgr);
        }
        ok
    }

    /// Gives the taskbar its own look back.
    pub fn unglass() {
        for h in windows() {
            swca(h, 0, 0);
            unsafe {
                let s = wide("ImmersiveColorSet");
                let mut res = 0usize;
                let _ = SendMessageTimeoutW(h, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.as_ptr() as isize), SMTO_ABORTIFHUNG, 300, Some(&mut res));
            }
        }
        dlog!("taskbar: glass removed");
    }
}

/// `DangerOS-Dock.exe --restore-taskbar` (disable.cmd, uninstall).
fn restore_only() {
    taskbar::restore("--restore-taskbar");
}

// Crash paths: put the taskbar back no matter what.
unsafe extern "system" fn on_crash(_e: *const EXCEPTION_POINTERS) -> i32 {
    taskbar::restore("crash");
    0 // EXCEPTION_CONTINUE_SEARCH
}

// ==============================================================================================
// Icons (IShellItemImageFactory, cached as PNG in %APPDATA%\DangerOS\dock-icons)
// ==============================================================================================
mod icons {
    use super::*;

    pub fn cache_dir() -> PathBuf {
        dir().join("dock-icons")
    }

    fn hbitmap_to_pixmap(hbmp: HBITMAP) -> Option<Pixmap> {
        unsafe {
            let mut bm = BITMAP::default();
            if GetObjectW(hbmp, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
            if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
                return None;
            }
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let lines = GetDIBits(dc, hbmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if lines == 0 {
                return None;
            }
            let any_alpha = buf.chunks(4).any(|p| p[3] != 0);
            let straight = buf.chunks(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
            let mut pm = Pixmap::new(w as u32, h as u32)?;
            for (d, s) in pm.data_mut().chunks_mut(4).zip(buf.chunks(4)) {
                let a = if any_alpha { s[3] as u32 } else { 255 };
                let (b, g, r) = (s[0] as u32, s[1] as u32, s[2] as u32);
                let (r, g, b) = if any_alpha && straight { (r * a / 255, g * a / 255, b * a / 255) } else { (r.min(a), g.min(a), b.min(a)) };
                d[0] = r as u8;
                d[1] = g as u8;
                d[2] = b as u8;
                d[3] = a as u8;
            }
            Some(trim(pm))
        }
    }

    /// Icons smaller than their canvas (a 48 px icon in the corner of a 256 px jumbo bitmap)
    /// are cropped to their content and centred in a square.
    fn trim(pm: Pixmap) -> Pixmap {
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let d = pm.data();
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
        for y in 0..h {
            for x in 0..w {
                if d[((y * w + x) * 4 + 3) as usize] > 8 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x1 < 0 {
            return pm;
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        if bw as f32 >= w as f32 * 0.7 && bh as f32 >= h as f32 * 0.7 {
            return pm;
        }
        let side = bw.max(bh) as u32;
        let Some(mut out) = Pixmap::new(side, side) else { return pm };
        out.draw_pixmap(-x0 + (side as i32 - bw) / 2, -y0 + (side as i32 - bh) / 2, pm.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        out
    }

    /// The shell's own icon for a path (exe, lnk, folder, ::{CLSID}) at up to 256 px.
    pub fn extract(path: &str) -> Option<Pixmap> {
        unsafe {
            let p = HSTRING::from(path);
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&p, None).ok()?;
            let flags = SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY;
            let hbmp = f.GetImage(SIZE { cx: 256, cy: 256 }, flags).ok()?;
            let pm = hbitmap_to_pixmap(hbmp);
            let _ = DeleteObject(hbmp);
            pm
        }
    }

    /// Scales an icon to `px` (bicubic, done once per size).
    pub fn scaled(src: &Pixmap, px: u32) -> Pixmap {
        let mut dst = Pixmap::new(px.max(1), px.max(1)).unwrap();
        let k = px as f32 / src.width().max(src.height()) as f32;
        let pp = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
        dst.draw_pixmap(0, 0, src.as_ref(), &pp, Transform::from_scale(k, k), None);
        dst
    }

    /// Icon for `path` from the PNG cache, or extracted (and cached) now. `key_path` is the
    /// string the settings app looks the icon up by (the dock.toml path, or "::downloads").
    pub fn get(key_path: &str, shell_path: &str) -> Option<Pixmap> {
        let file = cache_dir().join(format!("{}.png", danger_ui::app::icon_key(key_path)));
        let src_m = std::fs::metadata(shell_path).and_then(|m| m.modified()).ok();
        let cache_m = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let fresh = match (cache_m, src_m) {
            (Some(c), Some(s)) => c >= s,
            (Some(_), None) => !key_path.starts_with("::recyclebin"),
            _ => false,
        };
        if fresh {
            if let Ok(p) = Pixmap::load_png(&file) {
                return Some(p);
            }
        }
        let p = extract(shell_path)?;
        let _ = std::fs::create_dir_all(cache_dir());
        let _ = p.save_png(&file);
        Some(p)
    }
}

// ==============================================================================================
// Wallpaper: read once, lay out like Windows, blur the dock's strip (1/4 resolution)
// ==============================================================================================
mod wallpaper {
    use super::*;

    fn path() -> Option<String> {
        let tw = std::env::var("APPDATA").ok().map(|a| format!("{a}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper"));
        if let Some(t) = tw.filter(|p| std::path::Path::new(p).exists()) {
            return Some(t);
        }
        let mut buf = [0u16; 520];
        unsafe {
            SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n]))
    }

    fn fit() -> (u32, u32) {
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
        let read = |name: PCWSTR| -> u32 {
            let mut buf = [0u16; 16];
            let mut cb = (buf.len() * 2) as u32;
            unsafe {
                if RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut cb)).is_ok() {
                    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
                    return String::from_utf16_lossy(&buf[..n]).trim().parse().unwrap_or(10);
                }
            }
            10
        };
        (read(w!("WallpaperStyle")), read(w!("TileWallpaper")))
    }

    /// Decodes the wallpaper scaled to (w, h) with WIC, premultiplied BGRA.
    fn decode(path: &str, size: impl Fn(u32, u32) -> (u32, u32)) -> Option<(Vec<u8>, u32, u32, u32, u32)> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let p = HSTRING::from(path);
            let dec = f.CreateDecoderFromFilename(&p, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = dec.GetFrame(0).ok()?;
            let (mut iw, mut ih) = (0u32, 0u32);
            frame.GetSize(&mut iw, &mut ih).ok()?;
            let (tw, th) = size(iw, ih);
            let (tw, th) = (tw.clamp(1, 8192), th.clamp(1, 8192));
            let scaler = f.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
            let conv = f.CreateFormatConverter().ok()?;
            conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let mut buf = vec![0u8; (tw * th * 4) as usize];
            conv.CopyPixels(std::ptr::null(), tw * 4, &mut buf).ok()?;
            Some((buf, tw, th, iw, ih))
        }
    }

    fn box_blur(px: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
        let mut tmp = px.to_vec();
        for pass in 0..3 {
            let _ = pass;
            for (horiz, n, m) in [(true, w, h), (false, h, w)] {
                for j in 0..m {
                    let idx = |i: usize| if horiz { j * w + i } else { i * w + j };
                    let mut acc = [0f32; 3];
                    for t in 0..=2 * r {
                        let ii = (t as isize - r as isize).clamp(0, n as isize - 1) as usize;
                        for c in 0..3 {
                            acc[c] += px[idx(ii)][c];
                        }
                    }
                    let win = (2 * r + 1) as f32;
                    for i in 0..n {
                        for c in 0..3 {
                            tmp[idx(i)][c] = acc[c] / win;
                        }
                        let a = px[idx((i + r + 1).min(n - 1))];
                        let s = px[idx((i as isize - r as isize).max(0) as usize)];
                        for c in 0..3 {
                            acc[c] += a[c] - s[c];
                        }
                    }
                }
                px.copy_from_slice(&tmp);
            }
        }
    }

    thread_local! {
        /// The monitor's wallpaper laid out at 1/4 resolution, decoded once per wallpaper.
        static MAP: RefCell<Option<((i32, i32, i32, i32), String, Option<std::time::SystemTime>, u32, u32, usize, usize, Vec<[f32; 3]>)>> = const { RefCell::new(None) };
    }

    /// Forget the decoded wallpaper (it changed).
    pub fn invalidate() {
        MAP.with(|m| *m.borrow_mut() = None);
    }

    /// The blurred wallpaper under `region` (screen px) of monitor `mon`, at 1/4 resolution,
    /// and the transform that maps it onto the dock window's device pixels.
    pub fn backdrop(mon: RECT, region: RECT) -> Option<Backdrop> {
        let t0 = Instant::now();
        const K: f32 = 4.0;
        let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
        let (style, tile) = fit();
        let p = path();
        let (mapw, maph) = ((mw / K).ceil() as usize, (mh / K).ceil() as usize);
        let key = (mon.left, mon.top, mon.right, mon.bottom);
        let pstr = p.clone().unwrap_or_default();
        let pm_time = p.as_ref().and_then(|x| std::fs::metadata(x).and_then(|m| m.modified()).ok());
        let cached = MAP.with(|m| {
            m.borrow().as_ref().and_then(|c| (c.0 == key && c.1 == pstr && c.2 == pm_time && c.3 == style && c.4 == tile).then(|| c.7.clone()))
        });
        let map = match cached {
            Some(m) => m,
            None => {
                let m = layout(mon, style, tile, p.as_deref(), mapw, maph);
                MAP.with(|c| *c.borrow_mut() = Some((key, pstr, pm_time, style, tile, mapw, maph, m.clone())));
                m
            }
        };
        crop_blur(&map, mapw, maph, mon, region, t0)
    }

    /// Lays the wallpaper out on the monitor at 1/4 resolution, the way Windows places it.
    fn layout(mon: RECT, style: u32, tile: u32, p: Option<&str>, mapw: usize, maph: usize) -> Vec<[f32; 3]> {
        const K: f32 = 4.0;
        let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
        let bg = unsafe { GetSysColor(COLOR_DESKTOP) };
        let bgc = [(bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0];
        let mut map = vec![bgc; mapw * maph];
        if let Some(p) = p {
            let decoded = decode(p, |iw, ih| {
                let (iw, ih) = (iw as f32, ih as f32);
                match (style, tile) {
                    (_, 1) | (0, _) => ((iw / K).ceil() as u32, (ih / K).ceil() as u32), // tile / centre: natural size
                    (2, _) => (mapw as u32, maph as u32),                                  // stretch
                    (6, _) => {
                        let k = (mw / iw).min(mh / ih) / K;
                        ((iw * k).round() as u32, (ih * k).round() as u32)
                    }
                    _ => {
                        let k = (mw / iw).max(mh / ih) / K; // fill (and span, approximated per monitor)
                        ((iw * k).round() as u32, (ih * k).round() as u32)
                    }
                }
            });
            if let Some((buf, tw, th, _, _)) = decoded {
                let (tw, th) = (tw as i64, th as i64);
                let tiled = tile == 1;
                let (ox, oy) = if tiled { (0, 0) } else { ((mapw as i64 - tw) / 2, (maph as i64 - th) / 2) };
                for y in 0..maph as i64 {
                    for x in 0..mapw as i64 {
                        let (mut sx, mut sy) = (x - ox, y - oy);
                        if tiled {
                            sx = sx.rem_euclid(tw);
                            sy = sy.rem_euclid(th);
                        } else if sx < 0 || sy < 0 || sx >= tw || sy >= th {
                            continue;
                        }
                        let i = ((sy * tw + sx) * 4) as usize;
                        map[(y as usize) * mapw + x as usize] = [buf[i + 2] as f32 / 255.0, buf[i + 1] as f32 / 255.0, buf[i] as f32 / 255.0];
                    }
                }
            } else {
                dlog!("wallpaper: could not decode {p:?}; using the desktop colour");
            }
        }
        map
    }

    fn crop_blur(map: &[[f32; 3]], mapw: usize, maph: usize, mon: RECT, region: RECT, t0: Instant) -> Option<Backdrop> {
        const K: f32 = 4.0;
        // crop the region (plus a margin so the blur has context), blur, saturate
        let m = 12i32;
        let rx0 = (((region.left - mon.left) as f32 / K) as i32 - m).max(0);
        let ry0 = (((region.top - mon.top) as f32 / K) as i32 - m).max(0);
        let rx1 = ((((region.right - mon.left) as f32 / K).ceil() as i32) + m).min(mapw as i32);
        let ry1 = ((((region.bottom - mon.top) as f32 / K).ceil() as i32) + m).min(maph as i32);
        if rx1 <= rx0 || ry1 <= ry0 {
            return None;
        }
        let (cw, ch) = ((rx1 - rx0) as usize, (ry1 - ry0) as usize);
        let mut crop = vec![[0f32; 3]; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                crop[y * cw + x] = map[(ry0 as usize + y) * mapw + rx0 as usize + x];
            }
        }
        box_blur(&mut crop, cw, ch, 5);
        let mut pm = Pixmap::new(cw as u32, ch as u32)?;
        for (d, s) in pm.data_mut().chunks_mut(4).zip(crop.iter()) {
            let l = 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2];
            for c in 0..3 {
                d[c] = ((l + (s[c] - l) * 1.35).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            d[3] = 255;
        }
        // map pixel (i, j) -> screen (mon.left + (rx0 + i) * K, ...) -> window device px
        let tx = mon.left as f32 + rx0 as f32 * K - region.left as f32;
        let ty = mon.top as f32 + ry0 as f32 * K - region.top as f32;
        dlog!("wallpaper: blur cache {}x{} built in {} ms", cw, ch, t0.elapsed().as_millis());
        Some(Backdrop { img: pm, to_dev: Transform::from_row(K, 0.0, 0.0, K, tx, ty) })
    }
}

// ==============================================================================================
// Windows of running apps
// ==============================================================================================
#[derive(Clone)]
struct AppWin {
    hwnd: HWND,
    exe: String, // lower-case full path
}

fn exe_of_pid(pid: u32, cache: &mut HashMap<u32, String>) -> Option<String> {
    if let Some(e) = cache.get(&pid) {
        return Some(e.clone());
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n as usize]).to_ascii_lowercase();
        cache.insert(pid, s.clone());
        Some(s)
    }
}

fn is_app_window(h: HWND, own: HWND) -> bool {
    unsafe {
        if h == own || !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let tool = ex & WS_EX_TOOLWINDOW.0 != 0;
        let appw = ex & WS_EX_APPWINDOW.0 != 0;
        if tool && !appw {
            return false;
        }
        if !appw && GetWindow(h, GW_OWNER).map(|o| !o.is_invalid()).unwrap_or(false) {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok() && cloaked != 0 {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls) as usize;
        let c = String::from_utf16_lossy(&cls[..n]);
        if matches!(c.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "DangerOSDockWnd" | "DangerOSDockMenu" | "DangerOSDockEdge") {
            return false;
        }
        GetWindowTextLengthW(h) > 0
    }
}

struct Scan {
    own: HWND,
    out: Vec<HWND>,
}

unsafe extern "system" fn enum_proc(h: HWND, lp: LPARAM) -> BOOL {
    let s = &mut *(lp.0 as *mut Scan);
    if is_app_window(h, s.own) {
        s.out.push(h);
    }
    TRUE
}

struct ChildFind {
    host_pid: u32,
    found: u32,
}
unsafe extern "system" fn child_proc(h: HWND, lp: LPARAM) -> BOOL {
    let s = &mut *(lp.0 as *mut ChildFind);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid != 0 && pid != s.host_pid {
        s.found = pid;
        return FALSE;
    }
    TRUE
}

/// All taskbar-style windows, top of the z-order first, with their exe.
fn scan_windows(own: HWND, cache: &mut HashMap<u32, String>) -> Vec<AppWin> {
    let mut s = Scan { own, out: vec![] };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut s as *mut _ as isize));
    }
    let mut out = vec![];
    for h in s.out {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
        }
        let Some(mut exe) = exe_of_pid(pid, cache) else { continue };
        if exe.ends_with("\\applicationframehost.exe") {
            // UWP app: the real process owns a child CoreWindow
            let mut cf = ChildFind { host_pid: pid, found: 0 };
            unsafe {
                let _ = EnumChildWindows(h, Some(child_proc), LPARAM(&mut cf as *mut _ as isize));
            }
            match (cf.found != 0).then(|| exe_of_pid(cf.found, cache)).flatten() {
                Some(e) => exe = e,
                None => continue,
            }
        }
        out.push(AppWin { hwnd: h, exe });
    }
    out
}

/// Resolves a .lnk to its target exe (lower-case); other paths are returned lower-cased.
fn target_of(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".lnk") {
        return lower;
    }
    unsafe {
        let r: Option<String> = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let pf: IPersistFile = link.cast().ok()?;
            pf.Load(&HSTRING::from(path), STGM_READ).ok()?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            (n > 0).then(|| String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase())
        })();
        r.unwrap_or(lower)
    }
}

/// FileDescription from the exe's version info, else its file name.
fn app_name(exe: &str) -> String {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let stem = danger_ui::dock_cfg::name_from_path(exe);
    unsafe {
        let p = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return capitalise(&stem);
        }
        let mut buf = vec![0u8; n as usize];
        if GetFileVersionInfoW(&p, 0, n, buf.as_mut_ptr() as *mut _).is_err() {
            return capitalise(&stem);
        }
        let mut tr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let mut lang = (0x0409u16, 0x04B0u16);
        if VerQueryValueW(buf.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut tr, &mut len).as_bool() && len >= 4 {
            let t = tr as *const u16;
            lang = (*t, *t.add(1));
        }
        let q = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.0, lang.1));
        let mut val: *mut core::ffi::c_void = std::ptr::null_mut();
        if VerQueryValueW(buf.as_ptr() as *const _, &q, &mut val, &mut len).as_bool() && len > 1 {
            let s = std::slice::from_raw_parts(val as *const u16, (len as usize).saturating_sub(1));
            let s = String::from_utf16_lossy(s).trim().to_string();
            if !s.is_empty() && s.len() < 60 {
                return s;
            }
        }
        capitalise(&stem)
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn downloads_dir() -> Option<String> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// Windows' "Animation effects" switch is off (SPI_GETCLIENTAREAANIMATION).
fn os_animations_off() -> bool {
    let mut on = windows::Win32::Foundation::BOOL(1);
    unsafe {
        let ok = windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut _ as *mut core::ffi::c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        ok.is_ok() && !on.as_bool()
    }
}

/// A Danger OS section pin's icon at `px` device pixels (drawn by danger_ui::dock_look, the same art the settings previews use).
fn section_icon(sec: danger_ui::dock_look::Section, px: u32) -> Option<tiny_skia::Pixmap> {
    let fonts = load_fonts()?;
    let mut cv = danger_ui::gfx::Canvas::new(px, px, 1.0, fonts)?;
    cv.clear();
    danger_ui::dock_look::draw_section(&mut cv, sec, 0.0, 0.0, px as f32);
    Some(cv.pm)
}

fn shell_open(file: &str, params: &str) -> bool {
    let f = HSTRING::from(file);
    let p = HSTRING::from(params);
    unsafe {
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(f.as_ptr()),
            lpParameters: if params.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut sei).is_ok()
    }
}

// ==============================================================================================
// The layered surface
// ==============================================================================================
struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Surface {
    fn new(w: i32, h: i32) -> Option<Surface> {
        unsafe {
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bmp);
            Some(Surface { dc, bmp, old, bits: bits as *mut u8, w, h })
        }
    }

    fn present(&mut self, hwnd: HWND, cv: &Canvas, x: i32, y: i32) {
        let len = (self.w * self.h * 4) as usize;
        let out = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        cv.copy_bgra(out);
        unsafe {
            let pt = POINT { x, y };
            let sz = SIZE { cx: self.w, cy: self.h };
            let src = POINT { x: 0, y: 0 };
            let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, None, Some(&pt), Some(&sz), self.dc, Some(&src), COLORREF(0), Some(&bf), ULW_ALPHA);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

// ==============================================================================================
// Host state
// ==============================================================================================
const TIMER_FRAME: usize = 1;
const TIMER_SCAN: usize = 2;
const TIMER_HIDE: usize = 3;
const TIMER_WATCHDOG: usize = 4;
const TIMER_GLASS: usize = 5;
const TIMER_MENU: usize = 6;
const TIMER_PREVIEW: usize = 7;
const TIMER_PREVIEW_CLOSE: usize = 8;
const TIMER_HOVER_GUARD: usize = 9;
const TIMER_TOPBAR: usize = 10;
const TIMER_TOPBAR_HIDE: usize = 11;
const TIMER_FOCUS: usize = 12;
const TIMER_ISLAND: usize = 13;
const TIMER_ISLAND_HIDE: usize = 14;
const HOTKEY_SPOTLIGHT: i32 = 1;
const WM_APPBAR: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

#[allow(dead_code)]
struct PreviewPopup {
    hwnd: HWND,
    item_idx: usize,
    data: HoverPreview,
    wins: Vec<HWND>,
    thumbs: Vec<isize>,
    exe: String,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    tracking: bool,
}

struct SpotWin {
    hwnd: HWND,
    st: SpotlightState,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    bd_h: i32,
    x: i32,
    y: i32,
}

struct TopBarWin {
    hwnd: HWND,
    st: TopBarState,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    tracking: bool,
}

struct CcWin {
    hwnd: HWND,
    st: ControlCenterState,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    x: i32,
    y: i32,
}

struct IslandWin {
    hwnd: HWND,
    st: IslandState,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    x: i32,
    y: i32,
    target_hwnd: HWND,
    tracking: bool,
    last: Instant,
}

struct CalWin {
    hwnd: HWND,
    st: CalendarState,
    cv: Canvas,
    surf: Surface,
    backdrop: Option<Backdrop>,
    x: i32,
    y: i32,
}

struct Menu {
    hwnd: HWND,
    items: Vec<MenuItem>,
    target: Option<usize>,
    hover: Option<usize>,
    cv: Canvas,
    surf: Surface,
    x: i32,
    y: i32,
    appear: Spring,
    last: Instant,
    /// Window handles of the target app (for the window list entries, ids 100+).
    wins: Vec<HWND>,
    /// Recent downloads (ids 200+).
    files: Vec<String>,
}

struct Host {
    hwnd: HWND,
    edge: HWND,
    doc: DockDoc,
    dock: Dock,
    cv: Canvas,
    surf: Option<Surface>,
    scale: f32,
    mon: RECT,
    win_x: i32,
    win_y: i32,
    anim: bool,
    last_frame: Instant,
    anim_since: Option<Instant>,
    wins: Vec<AppWin>,
    pid_exe: HashMap<u32, String>,
    /// Pinned item key -> the exe it runs as.
    targets: HashMap<String, String>,
    tracking: bool,
    pressed_at: Option<(i32, i32)>,
    menu: Option<Menu>,
    appbar: bool,
    shell_msg: u32,
    taskbar_created: u32,
    tb_mode: String,
    hooks: Vec<HWINEVENTHOOK>,
    accent: Col,
    rehide_count: (Instant, u32),
    // watchdog
    frames: u32,
    scans: u32,
    cpu_last: (Instant, u64),
    force_reduce: bool,
    scan_delay: u32,
    fullscreen: bool,
    backdrop_region: RECT,
    /// The menu's canvas (with its own copy of the fonts), kept between menus.
    menu_cv: Option<Canvas>,
    preview: Option<PreviewPopup>,
    preview_pending: Option<usize>,
    spot: Option<SpotWin>,
    spot_index: Vec<spotlight::IndexedEntry>,
    spot_icons: HashMap<String, Pixmap>,
    topbar: Option<TopBarWin>,
    top_edge: HWND,
    topbar_shown: bool,
    cc: Option<CcWin>,
    cal: Option<CalWin>,
    island: Option<IslandWin>,
    island_edge: HWND,
    focus_secs: u32,
    focus_total: u32,
    focus_running: bool,
    cpu_prev: (u64, u64),
    audio: Option<IAudioEndpointVolume>,
    /// 4 invisible 10x10px clickable hot corners: [BL=Start, BR=ShowDesktop/Home, TL=TaskView, TR=ControlCenter]
    corners: [HWND; 4],
    appbar_rc: RECT,
    last_poschanged: Instant,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn load_fonts() -> Option<Fonts> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let d = format!("{windir}\\Fonts\\");
    for (r, b) in [("segoeui.ttf", "seguisb.ttf"), ("segoeui.ttf", "segoeuib.ttf"), ("arial.ttf", "arialbd.ttf")] {
        if let (Ok(rb), Ok(bb)) = (std::fs::read(format!("{d}{r}")), std::fs::read(format!("{d}{b}"))) {
            if let Some(f) = Fonts::new(&rb, &bb) {
                return Some(f);
            }
        }
    }
    None
}

fn monitors() -> Vec<(HMONITOR, RECT, RECT, bool)> {
    unsafe extern "system" fn cb(m: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<(HMONITOR, RECT, RECT, bool)>);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut mi).as_bool() {
            v.push((m, mi.rcMonitor, mi.rcWork, mi.dwFlags & 1 != 0));
        }
        TRUE
    }
    let mut v: Vec<(HMONITOR, RECT, RECT, bool)> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|m| (!m.3, m.1.left, m.1.top));
    v
}

impl Host {
    fn look_from_doc(&self) -> Look {
        // Windows' own "Animation effects" switch (Settings > Accessibility > Visual effects) counts too
        let rm = self.doc.get_bool("reduce_motion", false) || self.force_reduce || os_animations_off();
        let icon = self.doc.icon_size();
        Look {
            icon,
            mag: if rm { icon } else { self.doc.magnify_size() },
            style: Style::parse(&self.doc.get_str("style", "gallery")),
            indicators: self.doc.get_bool("indicators", true),
            reduce_motion: rm,
            shape: danger_ui::dock_look::Shape::of(&self.doc.preset()),
            ..Look::default()
        }
    }

    /// Rebuilds the item list (pinned, running-unpinned, stacks), keeping animation state.
    fn rebuild_items(&mut self) {
        let px = (self.dock.look.mag.max(self.dock.look.icon) * self.scale).ceil() as u32;
        // where every icon is drawn now, so a reordered icon slides to its new place
        let old_pos = self.dock.positions();
        let mut old: HashMap<String, Item> = self.dock.items.drain(..).map(|i| (i.key.clone(), i)).collect();
        let mut items: Vec<Item> = vec![];
        let mut take = |key: &str, name: &str, path: &str, kind: Kind, pinned: bool, icon_key: &str, shell: &str| -> Item {
            let mut it = old.remove(key).unwrap_or_else(|| Item::new(key, name, path, kind, pinned));
            it.name = name.into();
            it.path = path.into();
            it.kind = kind;
            it.pinned = pinned;
            let need = it.icon.as_ref().map(|i| i.width() != px).unwrap_or(true);
            if need {
                if let Some(sec) = danger_ui::dock_look::Section::parse(path) {
                    // a Danger OS section: its drawn tile, sharp at any size
                    it.icon = section_icon(sec, px);
                } else if matches!(kind, Kind::Start | Kind::Home | Kind::Spotlight) {
                    if let Some(f) = load_fonts() {
                        it.icon = crate::art::custom_icon(name, path, kind, px.max(96), f).map(|p| icons::scaled(&p, px));
                    }
                } else {
                    // Always use real native Windows default shell icons for apps, Downloads, and Recycle Bin
                    it.icon = icons::get(icon_key, shell).map(|p| icons::scaled(&p, px));
                }
            }
            it
        };
        self.targets.clear();
        if self.doc.get_bool("show_start", true) {
            items.push(take("::start", "Start", "::start", Kind::Start, true, "::start", ""));
        }
        if self.doc.get_bool("show_home", true) {
            items.push(take("::home", "Home (Desktop)", "::home", Kind::Home, true, "::home", ""));
        }
        if self.doc.get_bool("show_spotlight", true) {
            items.push(take("::spotlight", "Spotlight AI (Alt+Space)", "::spotlight", Kind::Spotlight, true, "::spotlight", ""));
        }
        for (name, path) in self.doc.apps() {
            let target = target_of(&path);
            let key = path.to_ascii_lowercase();
            self.targets.insert(key.clone(), target);
            items.push(take(&key, &name, &path, Kind::App, true, &path, &path));
        }
        if self.doc.get_bool("show_running", true) {
            let mut seen: Vec<String> = vec![];
            let pinned: Vec<String> = self.targets.values().cloned().collect();
            for w in &self.wins {
                if pinned.contains(&w.exe) || seen.contains(&w.exe) {
                    continue;
                }
                if w.exe.ends_with("\\DangerOS.exe") || w.exe.ends_with("\\DangerOS-Dock.exe") || w.exe.ends_with("\\DangerOS-Widgets.exe") {
                    continue;
                }
                seen.push(w.exe.clone());
                let name = if w.exe.ends_with("\\explorer.exe") { "File Explorer".to_string() } else { app_name(&w.exe) };
                let mut it = take(&w.exe, &name, &w.exe, Kind::App, false, &w.exe, &w.exe);
                it.pinned = false;
                items.push(it);
            }
        }
        let split = items.len();
        if self.doc.get_bool("stacks", true) {
            if let Some(dl) = downloads_dir() {
                items.push(take("::downloads", "Downloads", &dl, Kind::Downloads, true, "::downloads", &dl));
            }
            items.push(take("::recyclebin", "Recycle Bin", RECYCLE_BIN, Kind::Bin, true, "::recyclebin", RECYCLE_BIN));
        }
        self.dock.set_items(items, split, &old_pos);
        self.mark_running();
        self.refresh_topbar(false);
    }

    fn exe_for_item(&self, it: &Item) -> Option<String> {
        if it.kind != Kind::App {
            return None;
        }
        Some(self.targets.get(&it.key).cloned().unwrap_or_else(|| it.key.clone()))
    }

    fn windows_of(&self, i: usize) -> Vec<HWND> {
        let Some(it) = self.dock.items.get(i) else { return vec![] };
        let Some(exe) = self.exe_for_item(it) else { return vec![] };
        self.wins.iter().filter(|w| w.exe == exe).map(|w| w.hwnd).collect()
    }

    /// Updates the running / active flags; returns true when any changed.
    fn mark_running(&mut self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        let n = self.dock.items.len();
        let mut changed = false;
        for i in 0..n {
            let ws = self.windows_of(i);
            let running = !ws.is_empty();
            let active = ws.contains(&fg);
            let count = ws.len();
            let it = &mut self.dock.items[i];
            changed |= it.active != active || it.running != running || it.win_count != count;
            it.active = active;
            it.win_count = count;
            if running && it.is_bouncing() {
                self.dock.stop_bounce(i);
            }
            self.dock.items[i].running = running;
        }
        changed
    }

    /// Re-reads the open windows; rebuilds items when the set of unpinned apps changed.
    fn rescan(&mut self) {
        self.scans += 1;
        self.pid_exe.clear(); // pids are reused; a scan of ~30 windows is well under 1 ms
        self.wins = scan_windows(self.hwnd, &mut self.pid_exe);
        let had: Vec<String> = self.dock.items.iter().filter(|i| !i.pinned && i.kind == Kind::App).map(|i| i.key.clone()).collect();
        let pinned: Vec<String> = self.targets.values().cloned().collect();
        let mut now: Vec<String> = vec![];
        if self.doc.get_bool("show_running", true) {
            for w in &self.wins {
                if !pinned.contains(&w.exe) && !now.contains(&w.exe) && !w.exe.ends_with("\\DangerOS.exe") && !w.exe.ends_with("\\DangerOS-Dock.exe") && !w.exe.ends_with("\\DangerOS-Widgets.exe") {
                    now.push(w.exe.clone());
                }
            }
        }
        if had != now {
            self.rebuild_items();
            self.relayout(false);
            self.kick();
        } else if self.mark_running() {
            self.redraw();
            self.kick();
        }
    }

    /// Positions the window, the appbar and the backdrop for the current monitor and items.
    fn relayout(&mut self, new_backdrop: bool) {
        let mons = monitors();
        let want = self.doc.get_str("monitor", "primary");
        let idx = want.parse::<usize>().ok().filter(|n| *n >= 1 && *n <= mons.len()).map(|n| n - 1).unwrap_or(0);
        let Some(&(hmon, mon, work, _)) = mons.get(idx).or(mons.first()) else { return };
        let mut dx = 96u32;
        let mut dy = 96u32;
        unsafe {
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        }
        let scale = dx.max(96) as f32 / 96.0;
        let scale_changed = (scale - self.scale).abs() > 0.01;
        self.scale = scale;
        self.dock.look = self.look_from_doc();
        if scale_changed {
            for it in self.dock.items.iter_mut() {
                it.icon = None;
            }
            self.rebuild_items();
        }
        let (ww, wh) = self.dock.window_size();
        self.dock.ww = ww;
        self.dock.wh = wh;
        let (pw, ph) = ((ww * scale).ceil() as i32, (wh * scale).ceil() as i32);
        let autohide = self.doc.get_bool("autohide", false);
        let reserve = self.doc.enabled() && !autohide && self.doc.get_bool("reserve_space", true);
        // bottom edge the dock stands on
        let mut bottom = if self.tb_mode == "hide" { mon.bottom } else { work.bottom };
        self.appbar_set(mon, if reserve { ((self.dock.panel_h() + self.dock.bottom_margin() + 6.0) * scale) as i32 } else { 0 }, &mut bottom);
        if reserve && self.tb_mode != "hide" {
            // the appbar rect already sits on top of the taskbar
        }
        self.mon = mon;
        self.win_x = mon.left + ((mon.right - mon.left) - pw) / 2;
        self.win_y = bottom - ph;
        if self.surf.as_ref().map(|s| s.w != pw || s.h != ph).unwrap_or(true) {
            self.surf = Surface::new(pw, ph);
            self.cv.resize(pw as u32, ph as u32, scale);
        } else {
            self.cv.resize(pw as u32, ph as u32, scale);
        }
        let region = RECT { left: self.win_x, top: self.win_y, right: self.win_x + pw, bottom: self.win_y + ph };
        if new_backdrop {
            wallpaper::invalidate();
        }
        if new_backdrop || self.dock.backdrop.is_none() || scale_changed || region != self.backdrop_region {
            // the decoded wallpaper is cached; this only crops and blurs the dock's strip
            self.dock.backdrop = wallpaper::backdrop(mon, region);
            self.dock.backdrop_gen = self.dock.backdrop_gen.wrapping_add(1);
            self.backdrop_region = region;
        }
        self.dock.hide_target = if autohide && self.dock.pointer.is_none() && self.menu.is_none() { 1.0 } else { 0.0 };
        self.update_edge(autohide);
        self.sync_topbar();
        self.sync_corners();
        self.redraw();
    }

    fn appbar_set(&mut self, mon: RECT, height: i32, bottom: &mut i32) {
        unsafe {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, uCallbackMessage: WM_APPBAR, ..Default::default() };
            if !self.appbar {
                self.appbar = SHAppBarMessage(ABM_NEW, &mut abd) != 0;
            }
            if !self.appbar {
                return;
            }
            abd.uEdge = ABE_BOTTOM;
            abd.rc = RECT { left: mon.left, top: mon.bottom - height, right: mon.right, bottom: mon.bottom };
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            abd.rc.top = abd.rc.bottom - height;
            // Setting the same position again would make every appbar re-layout (and notify us
            // back): only send real changes.
            if abd.rc != self.appbar_rc {
                SHAppBarMessage(ABM_SETPOS, &mut abd);
                self.appbar_rc = abd.rc;
            }
            if height > 0 {
                *bottom = abd.rc.bottom;
            }
        }
    }

    fn appbar_remove(&mut self) {
        if self.appbar {
            unsafe {
                let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, ..Default::default() };
                SHAppBarMessage(ABM_REMOVE, &mut abd);
            }
            self.appbar = false;
            self.appbar_rc = RECT::default();
        }
    }

    fn update_edge(&mut self, autohide: bool) {
        unsafe {
            if autohide && self.doc.enabled() {
                let m = self.mon;
                let h = 2;
                let _ = SetWindowPos(self.edge, HWND_TOPMOST, m.left, m.bottom - h, m.right - m.left, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                let _ = ShowWindow(self.edge, SW_HIDE);
            }
        }
    }

    fn redraw(&mut self) {
        if !self.doc.enabled() || self.fullscreen {
            return;
        }
        self.dock.draw(&mut self.cv);
        if let Some(s) = &mut self.surf {
            s.present(self.hwnd, &self.cv, self.win_x, self.win_y);
        }
    }

    /// Starts the frame timer if anything animates.
    fn kick(&mut self) {
        if !self.anim {
            self.anim = true;
            self.last_frame = Instant::now();
            self.anim_since.get_or_insert_with(Instant::now);
            unsafe {
                SetTimer(self.hwnd, TIMER_FRAME, 15, None);
            }
        }
    }

    /// Checks the REAL OS cursor position so the dock can NEVER get stuck magnified even if
    /// Windows drops WM_MOUSELEAVE over transparent layered pixels or an overlay toast.
    fn check_hover_leave(&mut self) {
        if self.dock.pointer.is_none() && self.preview.is_none() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER_GUARD);
            }
            return;
        }
        if self.menu.is_some() || self.dock.pressed.is_some() {
            return;
        }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let fx = (pt.x - self.win_x) as f32 / self.scale;
        let fy = (pt.y - self.win_y) as f32 / self.scale;
        let in_dock = self.dock.in_interactive_band(fx, fy);
        let in_preview = self.preview.as_ref().map(|p| {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(p.hwnd, &mut rc) }.is_ok() {
                // Include a small vertical bridge between the preview bottom and dock top
                pt.x >= rc.left - 8 && pt.x <= rc.right + 8 && pt.y >= rc.top - 8 && pt.y <= rc.bottom + 26
            } else {
                false
            }
        }).unwrap_or(false);

        if !in_dock && !in_preview {
            self.tracking = false;
            self.preview_pending = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_PREVIEW);
                let _ = KillTimer(self.hwnd, TIMER_PREVIEW_CLOSE);
                let _ = KillTimer(self.hwnd, TIMER_HOVER_GUARD);
            }
            self.close_preview();
            self.dock.set_pointer(None);
            if self.doc.get_bool("autohide", false) {
                self.schedule_hide();
            }
            self.kick();
        }
    }

    fn frame(&mut self) {
        self.check_hover_leave();
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;
        self.frames += 1;
        let moving = self.dock.step(dt);
        self.redraw();
        let too_long = self.anim_since.map(|t| t.elapsed() > Duration::from_secs(20)).unwrap_or(false);
        if !moving || too_long {
            if too_long {
                dlog!("animation did not settle within 20 s; frame timer stopped");
            }
            self.anim = false;
            self.anim_since = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_FRAME);
            }
        }
    }

    // ---- actions ----
    fn activate(&mut self, i: usize, new_instance: bool) {
        let Some(it) = self.dock.items.get(i) else { return };
        let (kind, path, args) = (it.kind, it.path.clone(), it.args.clone());
        match kind {
            Kind::Start => {
                unsafe {
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                return;
            }
            Kind::Home => {
                unsafe {
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_D.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_D.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                return;
            }
            Kind::Spotlight => {
                self.toggle_spotlight();
                return;
            }
            Kind::Downloads => {
                shell_open(&path, "");
                return;
            }
            Kind::Bin => {
                shell_open("explorer.exe", "shell:RecycleBinFolder");
                return;
            }
            Kind::App => {}
        }
        if let Some(sec) = danger_ui::dock_look::Section::parse(&path) {
            if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("DangerOS.exe"))) {
                if shell_open(&exe.to_string_lossy(), sec.args()) {
                    self.dock.start_pulse(i);
                    self.kick();
                }
            }
            return;
        }
        let ws = self.windows_of(i);
        if !ws.is_empty() && !new_instance {
            // brought forward: its indicator pulses once
            self.dock.start_pulse(i);
            self.kick();
        }
        if ws.is_empty() || new_instance {
            if shell_open(&path, &args) {
                if ws.is_empty() && self.doc.get_bool("bounce", true) {
                    self.dock.start_bounce(i);
                    self.kick();
                }
            } else {
                dlog!("could not start {path}");
            }
            return;
        }
        unsafe {
            let fg = GetForegroundWindow();
            if ws.contains(&fg) && !IsIconic(fg).as_bool() {
                if ws.len() > 1 {
                    // several windows: bring the next one forward instead of minimising
                    let pos = ws.iter().position(|h| *h == fg).unwrap_or(0);
                    let next = ws[(pos + 1) % ws.len()];
                    focus(next);
                } else {
                    let _ = ShowWindow(fg, SW_MINIMIZE);
                }
            } else {
                focus(ws[0]);
            }
        }
    }

    fn open_menu(&mut self, target: Option<usize>) {
        self.close_menu();
        let mut items = vec![];
        let mut wins = vec![];
        let mut files = vec![];
        match target.and_then(|i| self.dock.items.get(i).map(|it| (i, it.kind, it.name.clone(), it.pinned, it.path.clone()))) {
            Some((i, Kind::App, name, pinned, path)) => {
                items.push(MenuItem::header(&name));
                wins = self.windows_of(i);
                for (k, h) in wins.iter().take(6).enumerate() {
                    let t = window_title(*h);
                    items.push(MenuItem::cmd(100 + k as u32, if t.is_empty() { &name } else { &t }));
                }
                items.push(MenuItem::sep());
                items.push(MenuItem::cmd(2, "New window"));
                items.push(MenuItem::cmd(3, "Keep in Dock").checked(pinned));
                if std::path::Path::new(&path).exists() {
                    items.push(MenuItem::cmd(4, "Show in Explorer"));
                }
                if !wins.is_empty() {
                    items.push(MenuItem::sep());
                    items.push(MenuItem::cmd(5, if wins.len() > 1 { "Close all windows" } else { "Close" }));
                }
            }
            Some((_, Kind::Downloads, _, _, path)) => {
                items.push(MenuItem::header("Downloads"));
                if let Ok(rd) = std::fs::read_dir(&path) {
                    let mut v: Vec<(std::time::SystemTime, PathBuf)> =
                        rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
                    v.sort_by(|a, b| b.0.cmp(&a.0));
                    for (k, (_, p)) in v.into_iter().take(8).enumerate() {
                        let n = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        items.push(MenuItem::cmd(200 + k as u32, &n));
                        files.push(p.to_string_lossy().into_owned());
                    }
                }
                items.push(MenuItem::sep());
                items.push(MenuItem::cmd(6, "Open Downloads"));
            }
            Some((_, Kind::Bin, ..)) => {
                items.push(MenuItem::header("Recycle Bin"));
                items.push(MenuItem::cmd(7, "Open"));
                items.push(MenuItem::cmd(8, "Empty Recycle Bin…"));
            }
            Some((_, Kind::Start | Kind::Home | Kind::Spotlight, name, _, _)) => {
                items.push(MenuItem::header(&name));
            }
            None => {
                items.push(MenuItem::cmd(20, "Automatically hide").checked(self.doc.get_bool("autohide", false)));
                items.push(MenuItem::cmd(21, "Magnification").checked(self.doc.get_bool("magnify", true)));
                items.push(MenuItem::sep());
                items.push(MenuItem::header("Dock style"));
                let cur = self.doc.preset();
                for (k, (key, label, _)) in danger_ui::dock_look::PRESETS.iter().enumerate() {
                    items.push(MenuItem::cmd(300 + k as u32, label).checked(cur == *key));
                }
                items.push(MenuItem::sep());
                items.push(MenuItem::cmd(22, "Dock settings…"));
                items.push(MenuItem::cmd(23, "Turn off the dock"));
            }
        }
        let Some(mut cv) = self.menu_cv.take() else { return };
        cv.resize(8, 8, self.scale);
        let (mw, mh) = menu_size(&cv, &items);
        let (pw, ph) = ((mw * self.scale).ceil() as i32, (mh * self.scale).ceil() as i32);
        cv.resize(pw as u32, ph as u32, self.scale);
        let Some(surf) = Surface::new(pw, ph) else {
            self.menu_cv = Some(cv);
            return;
        };
        let geo = self.dock.geometry();
        let cx = match target.and_then(|i| geo.xs.get(i)) {
            Some((x, s)) => x + s / 2.0,
            None => self.dock.pointer.map(|p| p.0).unwrap_or(self.dock.ww / 2.0),
        };
        let mut x = self.win_x + ((cx - mw / 2.0) * self.scale) as i32;
        let y = self.win_y + ((geo.panel.1 - mh + MENU_MARGIN - 8.0) * self.scale) as i32;
        x = x.clamp(self.mon.left, self.mon.right - pw);
        let hwnd = unsafe {
            let inst = GetModuleHandleW(None).unwrap_or_default();
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("DangerOSDockMenu"),
                w!("Danger OS Dock menu"),
                WS_POPUP,
                x,
                y,
                pw,
                ph,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            self.menu_cv = Some(cv);
            return;
        }
        let rm = self.dock.look.reduce_motion;
        self.menu = Some(Menu { hwnd, items, target, hover: None, cv, surf, x, y, appear: Spring::new(if rm { 1.0 } else { 0.0 }), last: Instant::now(), wins, files });
        self.dock.pressed = None;
        self.dock.hover = None;
        self.dock.hide_target = 0.0;
        self.paint_menu();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            SetTimer(self.hwnd, TIMER_MENU, 15, None);
        }
        self.kick();
    }

    fn paint_menu(&mut self) {
        let accent = self.accent;
        let style = self.dock.look.style;
        if let Some(m) = &mut self.menu {
            crate::core::draw_menu(&mut m.cv, &m.items, m.hover, style, accent, m.appear.x);
            let (x, y) = (m.x, m.y);
            m.surf.present(m.hwnd, &m.cv, x, y);
        }
    }

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            unsafe {
                let _ = DestroyWindow(m.hwnd);
                let _ = KillTimer(self.hwnd, TIMER_MENU);
            }
            self.menu_cv = Some(m.cv);
            if self.doc.get_bool("autohide", false) && self.dock.pointer.is_none() {
                self.schedule_hide();
            }
        }
    }

    fn menu_command(&mut self, idx: usize) {
        let Some(m) = &self.menu else { return };
        let Some(it) = m.items.get(idx) else { return };
        let (id, target, wins, files) = (it.id, m.target, m.wins.clone(), m.files.clone());
        self.close_menu();
        let item = target.and_then(|i| self.dock.items.get(i)).map(|it| (it.name.clone(), it.path.clone(), it.pinned));
        match id {
            300..=309 => {
                if let Some((key, _, _)) = danger_ui::dock_look::PRESETS.get((id - 300) as usize) {
                    let mut d = self.doc.clone();
                    d.apply_preset(key);
                    // "Islands" hands the dock to Danger Files: Danger OS stops this process and starts that one
                    self.save_doc(d);
                }
            }
            100..=105 => {
                if let Some(h) = wins.get((id - 100) as usize) {
                    focus(*h);
                }
            }
            200..=207 => {
                if let Some(f) = files.get((id - 200) as usize) {
                    shell_open(f, "");
                }
            }
            2 => {
                if let Some(i) = target {
                    self.activate(i, true);
                }
            }
            3 => {
                if let Some((name, path, pinned)) = item {
                    let mut d = self.doc.clone();
                    if pinned {
                        let pos = d.apps().iter().position(|(_, p)| p.eq_ignore_ascii_case(&path));
                        if let Some(p) = pos {
                            d.remove_app(p);
                        }
                    } else {
                        d.add_app(&name, &path);
                    }
                    self.save_doc(d);
                }
            }
            4 => {
                if let Some((_, path, _)) = item {
                    shell_open("explorer.exe", &format!("/select,\"{path}\""));
                }
            }
            5 => {
                for h in wins {
                    unsafe {
                        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            6 => {
                if let Some((_, path, _)) = item {
                    shell_open(&path, "");
                }
            }
            7 => {
                shell_open("explorer.exe", "shell:RecycleBinFolder");
            }
            8 => unsafe {
                let _ = SHEmptyRecycleBinW(self.hwnd, PCWSTR::null(), 0);
            },
            20 | 21 => {
                let mut d = self.doc.clone();
                let k = if id == 20 { "autohide" } else { "magnify" };
                let v = !d.get_bool(k, id == 21);
                d.set_bool(k, v);
                self.save_doc(d);
            }
            22 => {
                if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("DangerOS.exe"))) {
                    shell_open(&exe.to_string_lossy(), "--settings dock");
                }
            }
            23 => {
                let mut d = self.doc.clone();
                d.set_bool("enabled", false);
                if d.taskbar() == "hide" {
                    d.set_str("taskbar", "keep");
                }
                self.save_doc(d);
            }
            _ => {}
        }
    }

    fn save_doc(&mut self, d: DockDoc) {
        if let Err(e) = d.save() {
            dlog!("could not save dock.toml: {e}");
        }
        // our own write also wakes the directory watch; apply it right away
        self.apply_doc(d);
    }

    /// Applies a (new) dock.toml.
    fn apply_doc(&mut self, d: DockDoc) {
        let first = self.tb_mode.is_empty();
        self.doc = d;
        self.accent = danger_ui::config::parse_hex(&danger_ui::config::load_accent()).map(Col::rgb).unwrap_or(Col::rgb(0x4C8DFF));
        // taskbar mode transitions
        let want = if self.doc.enabled() { self.doc.taskbar() } else if self.doc.taskbar() == "glass" { "glass".into() } else { "keep".into() };
        if want != self.tb_mode || first {
            match self.tb_mode.as_str() {
                "hide" if want != "hide" => taskbar::restore("taskbar setting changed"),
                "glass" if want != "glass" => taskbar::unglass(),
                _ => {}
            }
            self.tb_mode = want.clone();
            match want.as_str() {
                "hide" => taskbar::hide(),
                "glass" => {
                    self.apply_glass();
                }
                _ => {
                    if taskbar::marker().exists() {
                        taskbar::restore("left over from an earlier run");
                    }
                }
            }
        } else if want == "glass" {
            self.apply_glass();
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if self.doc.enabled() { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if !self.doc.enabled() {
            self.appbar_remove();
            let _ = unsafe { ShowWindow(self.edge, SW_HIDE) };
        }
        self.dock.look = self.look_from_doc();
        for it in self.dock.items.iter_mut() {
            it.icon = None; // sizes may have changed; re-scaled from the PNG cache
        }
        self.rebuild_items();
        self.relayout(false);
    }

    fn apply_glass(&mut self) {
        let tint = danger_ui::config::parse_hex(&self.doc.get_str("taskbar_tint", "#1A1826")).unwrap_or(0x1A1826);
        let op = self.doc.get_int("taskbar_opacity", 60).clamp(0, 100) as u32;
        if !taskbar::glass(tint, op) {
            dlog!("taskbar: SetWindowCompositionAttribute failed");
        }
    }

    fn schedule_hide(&mut self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_HIDE, 450, None);
        }
    }

    // ---- v0.7.1 REAL LIVE DWM Window Thumbnails & Browser-Profile Preview ----
    fn open_preview(&mut self, i: usize) {
        if !self.doc.get_bool("hover_preview", true) || self.menu.is_some() {
            return;
        }
        if self.preview.as_ref().map(|p| p.item_idx == i).unwrap_or(false) {
            return;
        }
        let Some(it) = self.dock.items.get(i) else { return };
        if it.kind != Kind::App {
            self.close_preview();
            return;
        }
        let exe = self.exe_for_item(it).unwrap_or_else(|| it.path.clone());
        let ws = self.windows_of(i);
        let profs = profiles::list_profiles(&exe);
        if ws.is_empty() && profs.is_empty() {
            self.close_preview();
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        let windows: Vec<PreviewWin> = ws
            .iter()
            .take(4)
            .enumerate()
            .map(|(idx, &h)| {
                let raw = window_title(h);
                let title = if raw.is_empty() { it.name.clone() } else { raw };
                let sub = if exe.ends_with("\\explorer.exe") {
                    "File Explorer".to_string()
                } else if h == fg {
                    "Active".to_string()
                } else {
                    "Running".to_string()
                };
                let topmost = (unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0) != 0;
                PreviewWin { id: idx, title, subtitle: sub, active: h == fg, topmost, thumb: None }
            })
            .collect();
        let preview_profs: Vec<PreviewProfile> = profs
            .into_iter()
            .map(|p| PreviewProfile { name: p.name, launch_args: p.launch_args })
            .collect();
        let has_private = profiles::incognito_args(&exe).is_some();
        let hp = HoverPreview {
            app_name: it.name.clone(),
            windows,
            profiles: preview_profs,
            has_private,
            hover_hit: None,
        };
        let (pw, ph) = hover_preview_size(&hp);
        let tw = (pw * self.scale).ceil() as i32;
        let th = (ph * self.scale).ceil() as i32;
        let geo = self.dock.geometry();
        let (ix, isz) = geo.xs.get(i).copied().unwrap_or((self.dock.ww * 0.5, 48.0));
        let anchor_x = self.win_x + ((ix + isz * 0.5) * self.scale).round() as i32;
        let mut x = anchor_x - tw / 2;
        x = x.clamp(self.mon.left + 8, (self.mon.right - tw - 8).max(self.mon.left + 8));
        let y = (self.win_y + ((geo.panel.1 - 14.0) * self.scale).round() as i32 - th).max(self.mon.top + 8);

        self.close_preview();
        let Some(f) = load_fonts() else { return };
        let Some(cv) = Canvas::new(tw as u32, th as u32, self.scale, f) else { return };
        let Some(surf) = Surface::new(tw, th) else { return };
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("DangerOSDockPreview"),
                w!("Danger OS Preview"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return;
        }
        unsafe {
            let rad = (16.0 * self.scale).round() as i32;
            let rgn = CreateRoundRectRgn(0, 0, tw + 1, th + 1, rad * 2, rad * 2);
            let _ = SetWindowRgn(hwnd, rgn, false);
            let pref: u32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, 4);
        }

        let mut thumbs = Vec::new();
        for (wi, &target_hwnd) in ws.iter().take(4).enumerate() {
            unsafe {
                if let Ok(th_handle) = DwmRegisterThumbnail(hwnd, target_hwnd) {
                    let (rx1, ry1, rx2, ry2) = hover_preview_thumb_rect(&hp, wi, 0.0, self.scale);
                    let box_w = (rx2 - rx1).max(1) as f32;
                    let box_h = (ry2 - ry1).max(1) as f32;
                    let mut dst = RECT { left: rx1, top: ry1, right: rx2, bottom: ry2 };
                    if let Ok(sz) = DwmQueryThumbnailSourceSize(th_handle) {
                        if sz.cx > 0 && sz.cy > 0 {
                            let sr = sz.cx as f32 / sz.cy as f32;
                            let br = box_w / box_h;
                            let (dw, dh) = if sr > br { (box_w, box_w / sr) } else { (box_h * sr, box_h) };
                            let dx = ((box_w - dw) * 0.5).round() as i32;
                            let dy = ((box_h - dh) * 0.5).round() as i32;
                            dst = RECT {
                                left: rx1 + dx,
                                top: ry1 + dy,
                                right: rx1 + dx + dw.round() as i32,
                                bottom: ry1 + dy + dh.round() as i32,
                            };
                        }
                    }
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: dst,
                        opacity: 255,
                        fVisible: TRUE,
                        fSourceClientAreaOnly: TRUE,
                        ..Default::default()
                    };
                    let _ = DwmUpdateThumbnailProperties(th_handle, &props);
                    thumbs.push(th_handle);
                }
            }
        }

        let region = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let bd = wallpaper::backdrop(self.mon, region);
        self.dock.suppress_label = true;
        self.preview = Some(PreviewPopup {
            hwnd,
            item_idx: i,
            data: hp,
            wins: ws,
            thumbs,
            exe,
            cv,
            surf,
            backdrop: bd,
            x,
            y,
            w: tw,
            h: th,
            tracking: false,
        });
        self.paint_preview();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(hwnd, None, false);
        }
        self.redraw();
    }

    fn paint_preview(&mut self) {
        let style = self.dock.look.style;
        let accent = self.accent;
        if let Some(p) = &mut self.preview {
            p.cv.clear();
            draw_hover_preview(&mut p.cv, &p.data, style, accent, 0.0, true, p.backdrop.as_ref());
            unsafe {
                let dst = std::slice::from_raw_parts_mut(p.surf.bits, (p.w * p.h * 4) as usize);
                p.cv.copy_bgra(dst);
                let _ = InvalidateRect(p.hwnd, None, false);
            }
        }
    }

    fn close_preview(&mut self) {
        self.preview_pending = None;
        self.dock.suppress_label = false;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_PREVIEW);
            let _ = KillTimer(self.hwnd, TIMER_PREVIEW_CLOSE);
        }
        if let Some(p) = self.preview.take() {
            unsafe {
                for th in p.thumbs {
                    let _ = DwmUnregisterThumbnail(th);
                }
                let _ = DestroyWindow(p.hwnd);
            }
            self.redraw();
        }
    }

    // ---- v0.7.1 Authentic Apple macOS-Style Spotlight + AI ----
    fn toggle_spotlight(&mut self) {
        if self.spot.is_some() {
            self.close_spotlight();
            return;
        }
        self.close_menu();
        self.close_preview();
        if self.spot_index.is_empty() {
            self.spot_index = spotlight::build_local_index(&self.doc.apps());
        }
        let mut st = SpotlightState::default();
        st.index = self.spot_index.clone();
        let (sw, sh) = spotlight::spotlight_size(&st);
        let m = spotlight::SPOT_MARGIN;
        let tw = ((sw + 2.0 * m) * self.scale).ceil() as i32;
        let th = ((sh + 2.0 * m) * self.scale).ceil() as i32;
        let x = self.mon.left + ((self.mon.right - self.mon.left) - tw) / 2;
        let y = self.mon.top + ((self.mon.bottom - self.mon.top) / 5);
        let Some(f) = load_fonts() else { return };
        let Some(cv) = Canvas::new(tw as u32, th as u32, self.scale, f) else { return };
        let Some(surf) = Surface::new(tw, th) else { return };
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("DangerOSSpotlight"),
                w!("Danger OS Spotlight"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return;
        }
        let region = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let bd = wallpaper::backdrop(self.mon, region);
        self.spot = Some(SpotWin { hwnd, st, cv, surf, backdrop: bd, bd_h: th, x, y });
        self.paint_spotlight();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn paint_spotlight(&mut self) {
        let style = self.dock.look.style;
        let accent = self.accent;
        let s = self.scale;
        if let Some(sp) = &mut self.spot {
            let (sw, sh) = spotlight::spotlight_size(&sp.st);
            let m = spotlight::SPOT_MARGIN;
            let tw = ((sw + 2.0 * m) * s).ceil() as i32;
            let th = ((sh + 2.0 * m) * s).ceil() as i32;
            if sp.surf.w != tw || sp.surf.h != th {
                if let Some(ns) = Surface::new(tw, th) {
                    sp.surf = ns;
                    sp.cv.resize(tw as u32, th as u32, s);
                }
            }
            if sp.bd_h != th || sp.backdrop.is_none() {
                let region = RECT { left: sp.x, top: sp.y, right: sp.x + tw, bottom: sp.y + th };
                sp.backdrop = wallpaper::backdrop(self.mon, region);
                sp.bd_h = th;
            }
            sp.cv.clear();
            spotlight::draw_spotlight(&mut sp.cv, &sp.st, style, accent, sp.backdrop.as_ref());
            sp.surf.present(sp.hwnd, &sp.cv, sp.x, sp.y);
        }
    }

    fn close_spotlight(&mut self) {
        if let Some(sp) = self.spot.take() {
            unsafe {
                let _ = DestroyWindow(sp.hwnd);
            }
        }
    }

    fn paste_from_clipboard() -> Option<String> {
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let out = GetClipboardData(13 /* CF_UNICODETEXT */).ok().and_then(|h| {
                let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while len < 512 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                let _ = GlobalUnlock(HGLOBAL(h.0));
                Some(s.replace(|c: char| c.is_control(), " "))
            });
            let _ = CloseClipboard();
            out
        }
    }

    fn spot_refresh(&mut self) {
        let Some(sp) = &mut self.spot else { return };
        let mut results = spotlight::evaluate(&sp.st.query, sp.st.ai_mode, &sp.st.index);
        let px = (48.0 * self.scale).ceil() as u32;
        for r in &mut results {
            if matches!(r.kind, spotlight::SpotKind::App | spotlight::SpotKind::File) && !r.payload.is_empty() {
                let key = r.payload.to_ascii_lowercase();
                if let Some(pm) = self.spot_icons.get(&key) {
                    r.icon = Some(pm.clone());
                } else if let Some(raw) = icons::get(&r.payload, &r.payload) {
                    let scaled = icons::scaled(&raw, px);
                    self.spot_icons.insert(key, scaled.clone());
                    r.icon = Some(scaled);
                }
            }
        }
        sp.st.results = results;
        sp.st.selected = 0;
        sp.st.copied_flash = false;
    }

    fn copy_to_clipboard(text: &str) {
        let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = w.len() * 2;
        unsafe {
            if OpenClipboard(None).is_ok() {
                let _ = EmptyClipboard();
                if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                    let ptr = GlobalLock(hmem) as *mut u16;
                    if !ptr.is_null() {
                        std::ptr::copy_nonoverlapping(w.as_ptr(), ptr, w.len());
                        let _ = GlobalUnlock(hmem);
                        let _ = SetClipboardData(13 /* CF_UNICODETEXT */, HANDLE(hmem.0));
                    }
                }
                let _ = CloseClipboard();
            }
        }
    }

    fn spotlight_execute(&mut self) {
        let chosen = self.spot.as_ref().and_then(|sp| sp.st.results.get(sp.st.selected).cloned());
        let Some(res) = chosen else { return };
        if let Some(val) = res.payload.strip_prefix("copy:") {
            Self::copy_to_clipboard(val);
            if let Some(sp) = &mut self.spot {
                sp.st.copied_flash = true;
            }
            self.paint_spotlight();
            return;
        }
        if let Some(url) = res.payload.strip_prefix("url:") {
            shell_open(url, "");
        } else if let Some(cmd) = res.payload.strip_prefix("cmd:") {
            match cmd {
                "lock" => { shell_open("rundll32.exe", "user32.dll,LockWorkStation"); }
                "sleep" => { shell_open("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0"); }
                "restart" => { shell_open("shutdown.exe", "/r /t 0"); }
                "shutdown" => { shell_open("shutdown.exe", "/s /t 0"); }
                "empty_bin" => unsafe { let _ = SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND); },
                "danger_settings" => {
                    if let Ok(exe) = std::env::current_exe() {
                        if let Some(p) = exe.parent().map(|d| d.join("DangerOS.exe")) {
                            shell_open(&p.to_string_lossy(), "--settings");
                        }
                    }
                }
                _ => {}
            }
        } else {
            shell_open(&res.payload, "");
        }
        self.close_spotlight();
    }

    // ---- v0.7 Drag-and-Drop pinning & reordering ----
    fn handle_drop_files(&mut self, hdrop: HDROP, drop_x: i32, drop_y: i32) {
        let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
        if count == 0 {
            return;
        }
        let s = self.scale;
        let hit = self.dock.hit(drop_x as f32 / s, drop_y as f32 / s);
        let mut pinned_any = false;
        let mut d = self.doc.clone();
        for idx in 0..count {
            let len = unsafe { DragQueryFileW(hdrop, idx, None) } as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            unsafe {
                DragQueryFileW(hdrop, idx, Some(&mut buf));
            }
            let path = String::from_utf16_lossy(&buf[..len]);
            if let Some(ti) = hit {
                if let Some(target_item) = self.dock.items.get(ti) {
                    if target_item.kind == Kind::App {
                        let quoted = format!("\"{path}\"");
                        shell_open(&target_item.path, &quoted);
                        continue;
                    }
                }
            }
            let name = danger_ui::dock_cfg::name_from_path(&path);
            d.add_app(&name, &path);
            pinned_any = true;
        }
        if pinned_any {
            self.save_doc(d);
        }
    }

    fn reorder_pinned(&mut self, from_item: usize, to_item: usize) {
        let Some(a) = self.dock.items.get(from_item) else { return };
        let Some(b) = self.dock.items.get(to_item) else { return };
        if a.kind != Kind::App || b.kind != Kind::App || !a.pinned || !b.pinned {
            return;
        }
        let mut apps = self.doc.apps();
        let pa = apps.iter().position(|(_, p)| p.eq_ignore_ascii_case(&a.path));
        let pb = apps.iter().position(|(_, p)| p.eq_ignore_ascii_case(&b.path));
        if let (Some(ia), Some(ib)) = (pa, pb) {
            if ia != ib {
                let item = apps.remove(ia);
                apps.insert(ib, item);
                let mut d = self.doc.clone();
                d.set_apps(&apps);
                self.save_doc(d);
            }
        }
    }

    // ---- v0.8 macOS-Style Glass Top Menu Bar ----
    fn format_now_topbar(use_24h: bool, show_secs: bool) -> String {
        const WDS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const MOS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let st = unsafe { GetLocalTime() };
        let wd = WDS[(st.wDayOfWeek as usize) % 7];
        let mo = MOS[(st.wMonth.saturating_sub(1) as usize) % 12];
        let h24 = st.wHour;
        if use_24h {
            if show_secs {
                format!("{wd} {mo} {}  {:02}:{:02}:{:02}", st.wDay, h24, st.wMinute, st.wSecond)
            } else {
                format!("{wd} {mo} {}  {:02}:{:02}", st.wDay, h24, st.wMinute)
            }
        } else {
            let ampm = if h24 >= 12 { "PM" } else { "AM" };
            let h12 = match h24 % 12 { 0 => 12, x => x };
            if show_secs {
                format!("{wd} {mo} {}  {h12}:{:02}:{:02} {ampm}", st.wDay, st.wMinute, st.wSecond)
            } else {
                format!("{wd} {mo} {}  {h12}:{:02} {ampm}", st.wDay, st.wMinute)
            }
        }
    }

    fn read_cpu_pct(&mut self) -> Option<u8> {
        let mut idle = FILETIME::default();
        let mut kern = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)) }.is_err() {
            return None;
        }
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | (f.dwLowDateTime as u64);
        let id = ft(idle);
        let tot = ft(kern).wrapping_add(ft(user));
        let (pid, ptot) = self.cpu_prev;
        self.cpu_prev = (id, tot);
        if ptot == 0 || tot <= ptot {
            return Some(0);
        }
        let did = id.saturating_sub(pid);
        let dtot = tot.saturating_sub(ptot);
        let busy = dtot.saturating_sub(did);
        Some(((busy as f64 / dtot as f64) * 100.0).round().clamp(0.0, 100.0) as u8)
    }

    fn format_world_clocks(use_24h: bool, enabled: bool) -> Vec<(String, String)> {
        if !enabled {
            return Vec::new();
        }
        let utc = unsafe { GetSystemTime() };
        let base_min = utc.wHour as i32 * 60 + utc.wMinute as i32;
        [("NYC", -5 * 60), ("LON", 0), ("TYO", 9 * 60)]
            .into_iter()
            .map(|(city, off)| {
                let m = (base_min + off).rem_euclid(24 * 60);
                let hh = m / 60;
                let mm = m % 60;
                let s = if use_24h {
                    format!("{hh:02}:{mm:02}")
                } else {
                    let ap = if hh >= 12 { "PM" } else { "AM" };
                    let h12 = match hh % 12 { 0 => 12, x => x };
                    format!("{h12}:{mm:02} {ap}")
                };
                (city.to_string(), s)
            })
            .collect()
    }

    fn read_ram_pct() -> Option<u8> {
        let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
            Some(ms.dwMemoryLoad.min(100) as u8)
        } else {
            None
        }
    }

    fn read_battery() -> (Option<u8>, bool) {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() && sps.BatteryLifePercent <= 100 && sps.BatteryFlag != 128 {
            (Some(sps.BatteryLifePercent), sps.ACLineStatus == 1)
        } else {
            (None, false)
        }
    }

    fn active_app_title(&self) -> String {
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_invalid() || fg == self.hwnd {
            return "Desktop".into();
        }
        if let Some(w) = self.wins.iter().find(|w| w.hwnd == fg) {
            if w.exe.ends_with("\\explorer.exe") {
                return "File Explorer".into();
            }
            return app_name(&w.exe);
        }
        "Desktop".into()
    }

    fn sync_island_edge(&mut self) {
        let want = self.doc.get_bool("island_controls", true) && self.doc.enabled();
        if !want {
            if !self.island_edge.is_invalid() {
                unsafe { let _ = ShowWindow(self.island_edge, SW_HIDE); }
            }
            self.close_island_now();
            return;
        }
        let mw = (self.mon.right - self.mon.left).max(320);
        let ew = (260.0 * self.scale).round() as i32;
        let ex = self.mon.left + (mw - ew) / 2;
        let ey = self.mon.top;
        if self.island_edge.is_invalid() {
            let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            let eh = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    w!("DangerOSIslandEdge"),
                    w!("Danger OS Island Edge"),
                    WS_POPUP,
                    ex,
                    ey,
                    ew,
                    4,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap_or_default()
            };
            if !eh.is_invalid() {
                unsafe { let _ = SetLayeredWindowAttributes(eh, COLORREF(0), 1, LWA_ALPHA); }
                self.island_edge = eh;
            }
        }
        if !self.island_edge.is_invalid() {
            unsafe {
                let _ = SetWindowPos(self.island_edge, HWND_TOPMOST, ex, ey, ew, 6, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
        if self.doc.get_bool("island_always_on", false) {
            self.ensure_island_win(HWND::default(), false);
        } else if let Some(isl) = &mut self.island {
            isl.st.always_on = false;
            if isl.st.target_open <= 0.01 && isl.st.notif.is_none() {
                self.close_island_now();
            }
        }
    }

    fn ensure_island_win(&mut self, fg: HWND, open_now: bool) {
        let app_name = self.active_app_title();
        let show_app = self.doc.get_bool("island_show_app", true);
        let always_on = self.doc.get_bool("island_always_on", false);
        let show_media = self.doc.get_bool("island_media", true);
        let (_, muted) = self.read_volume();
        let lt = unsafe { GetLocalTime() };
        let h12 = match lt.wHour % 12 { 0 => 12, x => x };
        let ampm = if lt.wHour >= 12 { "PM" } else { "AM" };
        let compact_label = format!("{h12}:{:02} {ampm}", lt.wMinute);

        if let Some(isl) = &mut self.island {
            if !fg.is_invalid() {
                isl.target_hwnd = fg;
                isl.st.app_name = app_name;
            }
            isl.st.show_app = show_app;
            isl.st.always_on = always_on;
            isl.st.show_media = show_media;
            isl.st.compact_label = compact_label;
            isl.st.focus_secs = self.focus_secs;
            isl.st.focus_running = self.focus_running;
            isl.st.muted = muted;
            let tb_visible = !self.fullscreen && self.doc.get_bool("topbar", true) && self.topbar_shown;
            let top_off = if tb_visible {
                (TOPBAR_H * self.scale).round() as i32
            } else {
                0
            };
            isl.y = self.mon.top + top_off;
            if open_now {
                isl.st.target_open = 1.0;
            }
            isl.last = Instant::now();
            unsafe {
                let tw = ((ISLAND_W + 2.0 * ISLAND_MARGIN) * self.scale).ceil() as i32;
                let th = ((ISLAND_H + 2.0 * ISLAND_MARGIN) * self.scale).ceil() as i32;
                let _ = SetWindowPos(isl.hwnd, HWND_TOPMOST, isl.x, isl.y, tw, th, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                SetTimer(self.hwnd, TIMER_ISLAND, 16, None);
            }
            return;
        }
        let tw = ((ISLAND_W + 2.0 * ISLAND_MARGIN) * self.scale).ceil() as i32;
        let th = ((ISLAND_H + 2.0 * ISLAND_MARGIN) * self.scale).ceil() as i32;
        let mw = (self.mon.right - self.mon.left).max(320);
        let x = self.mon.left + (mw - tw) / 2;
        let tb_visible = !self.fullscreen && self.doc.get_bool("topbar", true) && self.topbar_shown;
        let top_off = if tb_visible {
            (TOPBAR_H * self.scale).round() as i32
        } else {
            0
        };
        let y = self.mon.top + top_off;
        let Some(f) = load_fonts() else { return };
        let Some(cv) = Canvas::new(tw as u32, th as u32, self.scale, f) else { return };
        let Some(surf) = Surface::new(tw, th) else { return };
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("DangerOSIsland"),
                w!("Danger OS Island"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return;
        }
        let region = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let bd = wallpaper::backdrop(self.mon, region);
        let st = IslandState {
            open_t: if open_now { 0.05 } else { 0.0 },
            target_open: if open_now { 1.0 } else { 0.0 },
            always_on,
            show_media,
            show_app,
            app_name,
            compact_label,
            focus_secs: self.focus_secs,
            focus_running: self.focus_running,
            muted,
            is_maximized: true,
            ..Default::default()
        };
        self.island = Some(IslandWin {
            hwnd,
            st,
            cv,
            surf,
            backdrop: bd,
            x,
            y,
            target_hwnd: fg,
            tracking: false,
            last: Instant::now(),
        });
        self.paint_island();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            if open_now {
                SetTimer(self.hwnd, TIMER_ISLAND, 16, None);
            }
        }
    }

    fn push_island_notif(&mut self, title: &str, body: &str) {
        if !self.doc.get_bool("island_controls", true) || !self.doc.get_bool("island_notifs", true) {
            return;
        }
        self.ensure_island_win(HWND::default(), true);
        if let Some(isl) = &mut self.island {
            isl.st.notif = Some(IslandNotif {
                title: title.to_string(),
                body: body.to_string(),
                progress: 1.0,
            });
            isl.st.target_open = 0.0;
            isl.last = Instant::now();
            unsafe { SetTimer(self.hwnd, TIMER_ISLAND, 16, None); }
        }
        self.paint_island();
    }

    fn show_island(&mut self) {
        if !self.doc.get_bool("island_controls", true) {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        let own = fg.is_invalid()
            || fg == self.hwnd
            || self.topbar.as_ref().map(|t| t.hwnd == fg).unwrap_or(false)
            || self.island.as_ref().map(|i| i.hwnd == fg).unwrap_or(false)
            || self.cc.as_ref().map(|c| c.hwnd == fg).unwrap_or(false)
            || self.cal.as_ref().map(|c| c.hwnd == fg).unwrap_or(false);
        let is_max = !own && (self.fullscreen || unsafe { IsZoomed(fg).as_bool() });
        let all_win = self.doc.get_bool("island_all_windows", true);
        if (!is_max && !all_win) && self.island.is_none() {
            return;
        }
        unsafe { let _ = KillTimer(self.hwnd, TIMER_ISLAND_HIDE); }
        self.ensure_island_win(if own { HWND::default() } else { fg }, true);
    }

    fn paint_island(&mut self) {
        let style = self.dock.look.style;
        let accent = self.accent;
        if let Some(isl) = &mut self.island {
            isl.cv.clear();
            island::draw_island(&mut isl.cv, &isl.st, style, accent, isl.backdrop.as_ref());
            isl.surf.present(isl.hwnd, &isl.cv, isl.x, isl.y);
        }
    }

    fn close_island_now(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_ISLAND);
            let _ = KillTimer(self.hwnd, TIMER_ISLAND_HIDE);
        }
        if let Some(isl) = self.island.take() {
            unsafe { let _ = DestroyWindow(isl.hwnd); }
        }
    }

    fn island_click(&mut self, hit: IslandHit) {
        match hit {
            IslandHit::NotifDismiss => {
                if let Some(isl) = &mut self.island {
                    isl.st.notif = None;
                    isl.st.target_open = 0.0;
                    isl.last = Instant::now();
                    unsafe { SetTimer(self.hwnd, TIMER_ISLAND, 16, None); }
                }
                return;
            }
            IslandHit::MediaPrev => unsafe {
                keybd_event(VK_MEDIA_PREV_TRACK.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_PREV_TRACK.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                return;
            },
            IslandHit::MediaPlay => unsafe {
                keybd_event(VK_MEDIA_PLAY_PAUSE.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_PLAY_PAUSE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                return;
            },
            IslandHit::MediaNext => unsafe {
                keybd_event(VK_MEDIA_NEXT_TRACK.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_NEXT_TRACK.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                return;
            },
            IslandHit::FocusToggle => {
                self.focus_running = !self.focus_running;
                if self.focus_secs == 0 { self.focus_secs = self.focus_total.max(60); }
                unsafe {
                    if self.focus_running { SetTimer(self.hwnd, TIMER_FOCUS, 1000, None); }
                    else { let _ = KillTimer(self.hwnd, TIMER_FOCUS); }
                }
                if let Some(isl) = &mut self.island {
                    isl.st.focus_running = self.focus_running;
                    isl.st.focus_secs = self.focus_secs;
                }
                self.paint_island();
                self.refresh_topbar(false);
                return;
            }
            IslandHit::Snip => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_SHIFT.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_S.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_S.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_SHIFT.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                return;
            },
            IslandHit::Mute => {
                let m = self.toggle_mute();
                if let Some(isl) = &mut self.island {
                    isl.st.muted = m;
                }
                self.paint_island();
                return;
            }
            IslandHit::Spotlight => {
                self.toggle_spotlight();
                return;
            }
            IslandHit::Minimize | IslandHit::Close | IslandHit::Restore => {
                let target = self.island.as_ref().map(|i| i.target_hwnd).unwrap_or_default();
                if !target.is_invalid() {
                    unsafe {
                        match hit {
                            IslandHit::Minimize => { let _ = ShowWindow(target, SW_MINIMIZE); }
                            IslandHit::Close => { let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0)); }
                            IslandHit::Restore => {
                                if IsZoomed(target).as_bool() {
                                    let _ = ShowWindow(target, SW_RESTORE);
                                } else if self.fullscreen {
                                    let _ = SetForegroundWindow(target);
                                    keybd_event(0x7A, 0, Default::default(), 0);
                                    keybd_event(0x7A, 0, KEYEVENTF_KEYUP, 0);
                                } else {
                                    let _ = ShowWindow(target, SW_MAXIMIZE);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if let Some(isl) = &mut self.island {
            isl.st.target_open = 0.0;
            isl.st.hover = None;
            isl.last = Instant::now();
            unsafe { SetTimer(self.hwnd, TIMER_ISLAND, 16, None); }
        }
    }

    fn sync_topbar(&mut self) {
        let want = self.doc.get_bool("topbar", true) && self.doc.enabled() && !self.fullscreen;
        let auto = self.doc.get_bool("topbar_autohide", false);
        if !want {
            if let Some(tb) = self.topbar.take() {
                unsafe { let _ = DestroyWindow(tb.hwnd); }
            }
            if !self.top_edge.is_invalid() {
                unsafe { let _ = ShowWindow(self.top_edge, SW_HIDE); }
            }
            self.sync_island_edge();
            return;
        }
        if self.top_edge.is_invalid() {
            let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            let eh = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    w!("DangerOSTopEdge"),
                    w!("Danger OS Top Edge"),
                    WS_POPUP,
                    self.mon.left,
                    self.mon.top,
                    (self.mon.right - self.mon.left).max(320),
                    3,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap_or_default()
            };
            if !eh.is_invalid() {
                unsafe { let _ = SetLayeredWindowAttributes(eh, COLORREF(0), 1, LWA_ALPHA); }
                self.top_edge = eh;
            }
        }
        if !self.top_edge.is_invalid() {
            unsafe {
                if auto {
                    let _ = SetWindowPos(self.top_edge, HWND_TOPMOST, self.mon.left, self.mon.top, (self.mon.right - self.mon.left).max(320), 3, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                } else {
                    let _ = ShowWindow(self.top_edge, SW_HIDE);
                }
            }
        }
        let x = self.mon.left;
        let y = self.mon.top;
        let w = (self.mon.right - self.mon.left).max(320);
        let h = (TOPBAR_H * self.scale).round() as i32;
        let need_create = self.topbar.as_ref().map(|tb| tb.w != w || tb.h != h || tb.x != x || tb.y != y).unwrap_or(true);
        if need_create {
            if let Some(old) = self.topbar.take() {
                unsafe { let _ = DestroyWindow(old.hwnd); }
            }
            let Some(f) = load_fonts() else { return };
            let Some(cv) = Canvas::new(w as u32, h as u32, self.scale, f) else { return };
            let Some(surf) = Surface::new(w, h) else { return };
            let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    w!("DangerOSTopBar"),
                    w!("Danger OS Top Bar"),
                    WS_POPUP,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap_or_default()
            };
            if hwnd.is_invalid() {
                return;
            }
            let (bp, chg) = Self::read_battery();
            let region = RECT { left: x, top: y, right: x + w, bottom: y + h };
            let bd = wallpaper::backdrop(self.mon, region);
            let st = TopBarState {
                width: w as f32 / self.scale,
                active_app: self.active_app_title(),
                show_app: self.doc.get_bool("topbar_app", true),
                show_desktops: self.doc.get_bool("topbar_desktops", true),
                time_str: Self::format_now_topbar(self.doc.get_bool("topbar_24h", false), self.doc.get_bool("topbar_seconds", false)),
                cpu_pct: if self.doc.get_bool("topbar_cpu", true) { Some(0) } else { None },
                ram_pct: if self.doc.get_bool("topbar_ram", true) { Self::read_ram_pct() } else { None },
                focus_pill: None,
                show_media: self.doc.get_bool("topbar_media", true),
                show_snip: self.doc.get_bool("topbar_snip", true),
                battery_pct: bp,
                charging: chg,
                hover: None,
            };
            self.topbar = Some(TopBarWin { hwnd, st, cv, surf, backdrop: bd, x, y, w, h, tracking: false });
            self.topbar_shown = !auto;
            unsafe {
                let _ = ShowWindow(hwnd, if auto { SW_HIDE } else { SW_SHOWNOACTIVATE });
                SetTimer(self.hwnd, TIMER_TOPBAR, 10_000, None);
            }
        } else if let Some(tb) = &self.topbar {
            if !auto && !self.topbar_shown {
                self.topbar_shown = true;
                unsafe { let _ = ShowWindow(tb.hwnd, SW_SHOWNOACTIVATE); }
            } else if auto && self.topbar_shown && !tb.tracking && self.cc.is_none() && self.cal.is_none() {
                self.topbar_shown = false;
                unsafe { let _ = ShowWindow(tb.hwnd, SW_HIDE); }
            }
        }
        self.refresh_topbar(true);
        self.sync_island_edge();
    }

    fn refresh_topbar(&mut self, force: bool) {
        let app = self.active_app_title();
        let show_app = self.doc.get_bool("topbar_app", true);
        let show_desktops = self.doc.get_bool("topbar_desktops", true);
        let use_24h = self.doc.get_bool("topbar_24h", false);
        let show_secs = self.doc.get_bool("topbar_seconds", false);
        let now_s = Self::format_now_topbar(use_24h, show_secs);
        let cpu = if self.doc.get_bool("topbar_cpu", true) { self.read_cpu_pct() } else { None };
        let ram = if self.doc.get_bool("topbar_ram", true) { Self::read_ram_pct() } else { None };
        let show_media = self.doc.get_bool("topbar_media", true);
        let show_snip = self.doc.get_bool("topbar_snip", true);
        let (bp, chg) = if self.doc.get_bool("topbar_battery", true) { Self::read_battery() } else { (None, false) };
        let focus_pill = if self.focus_running && self.doc.get_bool("topbar_focus_pill", true) {
            Some(format!("{:02}:{:02}", self.focus_secs / 60, self.focus_secs % 60))
        } else {
            None
        };
        let style = self.dock.look.style;
        let accent = self.accent;
        if force {
            let interval = if show_secs { 1000 } else { 5000 };
            unsafe { SetTimer(self.hwnd, TIMER_TOPBAR, interval, None); }
        }
        if let Some(tb) = &mut self.topbar {
            let changed = force
                || tb.st.active_app != app
                || tb.st.show_app != show_app
                || tb.st.show_desktops != show_desktops
                || tb.st.time_str != now_s
                || tb.st.cpu_pct != cpu
                || tb.st.ram_pct != ram
                || tb.st.show_media != show_media
                || tb.st.show_snip != show_snip
                || tb.st.battery_pct != bp
                || tb.st.charging != chg
                || tb.st.focus_pill != focus_pill;
            if !changed {
                return;
            }
            tb.st.active_app = app;
            tb.st.show_app = show_app;
            tb.st.show_desktops = show_desktops;
            tb.st.time_str = now_s;
            tb.st.cpu_pct = cpu;
            tb.st.ram_pct = ram;
            tb.st.show_media = show_media;
            tb.st.show_snip = show_snip;
            tb.st.battery_pct = bp;
            tb.st.charging = chg;
            tb.st.focus_pill = focus_pill;
            tb.cv.clear();
            topbar::draw_topbar(&mut tb.cv, &tb.st, style, accent, tb.backdrop.as_ref());
            tb.surf.present(tb.hwnd, &tb.cv, tb.x, tb.y);
        }
    }

    // ---- v1.1 Real Interactive Glass Control Center (CoreAudio Volume, Dark Mode, Dock/Taskbar/Theme, Quit) ----
    fn ensure_audio(&mut self) {
        if self.audio.is_some() {
            return;
        }
        unsafe {
            let ep = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eMultimedia))
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
                .ok();
            self.audio = ep;
        }
    }

    fn read_volume(&mut self) -> (f32, bool) {
        self.ensure_audio();
        if let Some(ep) = &self.audio {
            unsafe {
                let v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                return (v, m);
            }
        }
        (0.5, false)
    }

    fn set_volume(&mut self, v: f32) {
        self.ensure_audio();
        if let Some(ep) = &self.audio {
            unsafe {
                let _ = ep.SetMute(FALSE, std::ptr::null());
                let _ = ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
            }
        }
    }

    fn toggle_mute(&mut self) -> bool {
        self.ensure_audio();
        if let Some(ep) = &self.audio {
            unsafe {
                let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let next = !cur;
                let _ = ep.SetMute(if next { TRUE } else { FALSE }, std::ptr::null());
                return next;
            }
        }
        false
    }

    fn is_dark_mode() -> bool {
        let mut v: u32 = 0;
        let mut sz: u32 = 4;
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut _ as *mut _),
                Some(&mut sz),
            )
            .is_ok()
        };
        if ok { v == 0 } else { true }
    }

    fn toggle_dark_mode() -> bool {
        let next_dark = !Self::is_dark_mode();
        let light_val: u32 = if next_dark { 0 } else { 1 };
        unsafe {
            let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, sub, w!("AppsUseLightTheme"), REG_DWORD.0, Some(&light_val as *const _ as *const _), 4);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, sub, w!("SystemUsesLightTheme"), REG_DWORD.0, Some(&light_val as *const _ as *const _), 4);
            let s = wide("ImmersiveColorSet");
            let mut res = 0usize;
            let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.as_ptr() as isize), SMTO_ABORTIFHUNG, 300, Some(&mut res));
        }
        next_dark
    }

    fn toggle_control_center(&mut self) {
        if self.cc.is_some() {
            self.close_control_center();
            return;
        }
        self.close_menu();
        self.close_preview();
        self.close_spotlight();
        let (vol, muted) = self.read_volume();
        let style_name = match self.dock.look.style {
            Style::Frost => "Frost",
            Style::Midnight => "Midnight",
            Style::Gallery => "Gallery",
        };
        let st = ControlCenterState {
            dark_mode: Self::is_dark_mode(),
            focus_running: self.focus_running,
            autohide: self.doc.get_bool("autohide", false),
            topbar_autohide: self.doc.get_bool("topbar_autohide", false),
            taskbar_mode: self.doc.taskbar(),
            theme_name: style_name.into(),
            volume: vol,
            muted,
            ram_pct: Self::read_ram_pct(),
            hover: None,
            dragging_vol: false,
        };
        let tw = ((CC_W + 2.0 * CC_MARGIN) * self.scale).ceil() as i32;
        let th = ((CC_H + 2.0 * CC_MARGIN) * self.scale).ceil() as i32;
        let x = (self.mon.right - tw - (4.0 * self.scale) as i32).max(self.mon.left + 8);
        let y = self.mon.top + (TOPBAR_H * self.scale).round() as i32;
        let Some(f) = load_fonts() else { return };
        let Some(cv) = Canvas::new(tw as u32, th as u32, self.scale, f) else { return };
        let Some(surf) = Surface::new(tw, th) else { return };
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("DangerOSControlCenter"),
                w!("Danger OS Control Center"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return;
        }
        let region = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let bd = wallpaper::backdrop(self.mon, region);
        self.cc = Some(CcWin { hwnd, st, cv, surf, backdrop: bd, x, y });
        self.paint_control_center();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn paint_control_center(&mut self) {
        let style = self.dock.look.style;
        let accent = self.accent;
        if let Some(cc) = &mut self.cc {
            cc.cv.clear();
            control_center::draw_control_center(&mut cc.cv, &cc.st, style, accent, cc.backdrop.as_ref());
            cc.surf.present(cc.hwnd, &cc.cv, cc.x, cc.y);
        }
    }

    fn close_control_center(&mut self) {
        if let Some(cc) = self.cc.take() {
            unsafe {
                let _ = DestroyWindow(cc.hwnd);
                    if self.doc.get_bool("topbar_autohide", false) && self.cal.is_none() {
            SetTimer(self.hwnd, TIMER_TOPBAR_HIDE, 450, None);
        }
    }
        }
    }

    fn cc_click(&mut self, hit: CcHit) {
        match hit {
            CcHit::DarkMode => {
                let dark = Self::toggle_dark_mode();
                if let Some(cc) = &mut self.cc {
                    cc.st.dark_mode = dark;
                }
                self.paint_control_center();
            }
            CcHit::FocusToggle => {
                self.focus_running = !self.focus_running;
                if self.focus_secs == 0 {
                    self.focus_secs = self.focus_total.max(60);
                }
                unsafe {
                    if self.focus_running {
                        SetTimer(self.hwnd, TIMER_FOCUS, 1000, None);
                    } else {
                        let _ = KillTimer(self.hwnd, TIMER_FOCUS);
                    }
                }
                if let Some(cc) = &mut self.cc {
                    cc.st.focus_running = self.focus_running;
                }
                self.paint_control_center();
                self.refresh_topbar(false);
            }
            CcHit::AutoHide => {
                let next = !self.doc.get_bool("autohide", false);
                let mut d = self.doc.clone();
                d.set_bool("autohide", next);
                self.save_doc(d);
                if let Some(cc) = &mut self.cc {
                    cc.st.autohide = next;
                }
                self.paint_control_center();
            }
            CcHit::TopBarAutoHide => {
                let next = !self.doc.get_bool("topbar_autohide", false);
                let mut d = self.doc.clone();
                d.set_bool("topbar_autohide", next);
                self.save_doc(d);
                if let Some(cc) = &mut self.cc {
                    cc.st.topbar_autohide = next;
                }
                self.paint_control_center();
            }
            CcHit::OpenSettings => {
                self.close_control_center();
                if let Ok(exe) = std::env::current_exe() {
                    if let Some(dir) = exe.parent() {
                        let ui_exe = dir.join("DangerOS.exe");
                        if ui_exe.exists() {
                            let _ = std::process::Command::new(ui_exe).spawn();
                        }
                    }
                }
            }
            CcHit::Taskbar => {
                let next = match self.doc.taskbar().as_str() {
                    "hide" => "keep",
                    "keep" => "glass",
                    _ => "hide",
                };
                let mut d = self.doc.clone();
                d.set_str("taskbar", next);
                self.save_doc(d);
                if let Some(cc) = &mut self.cc {
                    cc.st.taskbar_mode = next.into();
                }
                self.paint_control_center();
            }
            CcHit::Theme => {
                let (next_key, next_lbl) = match self.dock.look.style {
                    Style::Gallery => ("frost", "Frost"),
                    Style::Frost => ("midnight", "Midnight"),
                    Style::Midnight => ("gallery", "Gallery"),
                };
                let mut d = self.doc.clone();
                d.set_str("style", next_key);
                self.save_doc(d);
                if let Some(cc) = &mut self.cc {
                    cc.st.theme_name = next_lbl.into();
                }
                self.refresh_topbar(true);
                self.paint_control_center();
            }
            CcHit::Mute => {
                let muted = self.toggle_mute();
                if let Some(cc) = &mut self.cc {
                    cc.st.muted = muted;
                }
                self.paint_control_center();
            }
            CcHit::VolumeTrack(pct) => {
                let v = pct as f32 / 100.0;
                self.set_volume(v);
                if let Some(cc) = &mut self.cc {
                    cc.st.volume = v;
                    cc.st.muted = false;
                }
                self.paint_control_center();
            }
            CcHit::MediaPrev => self.topbar_click(TopHit::MediaPrev),
            CcHit::MediaPlay => self.topbar_click(TopHit::MediaPlay),
            CcHit::MediaNext => self.topbar_click(TopHit::MediaNext),
            CcHit::Lock => {
                self.close_control_center();
                shell_open("rundll32.exe", "user32.dll,LockWorkStation");
            }
            CcHit::Sleep => {
                self.close_control_center();
                shell_open("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0");
            }
            CcHit::Snip => {
                self.close_control_center();
                self.topbar_click(TopHit::Snip);
            }
            CcHit::QuitDangerOS => {
                // Cleanly close Dock, Top Bar, and restore Windows taskbar!
                self.close_control_center();
                self.shutdown("quit from control center");
                unsafe {
                    PostQuitMessage(0);
                }
            }
        }
    }

    // ---- v1.3 Interactive macOS Glass Calendar & Focus Timer ----
    fn toggle_calendar(&mut self) {
        if self.cal.is_some() {
            self.close_calendar();
            return;
        }
        self.close_menu();
        self.close_preview();
        self.close_spotlight();
        self.close_control_center();
        const WDS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let lt = unsafe { GetLocalTime() };
        let h24 = lt.wHour;
        let ampm = if h24 >= 12 { "PM" } else { "AM" };
        let h12 = match h24 % 12 { 0 => 12, x => x };
        let st = CalendarState {
            today_y: lt.wYear as i32,
            today_m: lt.wMonth as u32,
            today_d: lt.wDay as u32,
            view_y: lt.wYear as i32,
            view_m: lt.wMonth as u32,
            time_big: format!("{h12}:{:02} {ampm}", lt.wMinute),
            selected: None,
            date_sub: format!("{}, {} {}, {}", WDS[(lt.wDayOfWeek as usize) % 7], calendar_pop::month_name(lt.wMonth as u32), lt.wDay, lt.wYear),
            focus_secs: self.focus_secs,
            focus_total: self.focus_total,
            focus_running: self.focus_running,
            world_clocks: Self::format_world_clocks(self.doc.get_bool("topbar_24h", false), self.doc.get_bool("topbar_world_clock", true)),
            hover: None,
        };
        let tw = ((CAL_W + 2.0 * CAL_MARGIN) * self.scale).ceil() as i32;
        let th = ((CAL_H + 2.0 * CAL_MARGIN) * self.scale).ceil() as i32;
        let x = (self.mon.right - tw - (4.0 * self.scale) as i32).max(self.mon.left + 8);
        let y = self.mon.top + (TOPBAR_H * self.scale).round() as i32;
        let Some(f) = load_fonts() else { return };
        let Some(cv) = Canvas::new(tw as u32, th as u32, self.scale, f) else { return };
        let Some(surf) = Surface::new(tw, th) else { return };
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("DangerOSCalendar"),
                w!("Danger OS Calendar"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return;
        }
        let region = RECT { left: x, top: y, right: x + tw, bottom: y + th };
        let bd = wallpaper::backdrop(self.mon, region);
        self.cal = Some(CalWin { hwnd, st, cv, surf, backdrop: bd, x, y });
        self.paint_calendar();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn paint_calendar(&mut self) {
        let style = self.dock.look.style;
        let accent = self.accent;
        if let Some(cal) = &mut self.cal {
            let lt = unsafe { GetLocalTime() };
            if self.doc.get_bool("topbar_24h", false) {
                cal.st.time_big = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
            } else {
                let h12 = match lt.wHour % 12 { 0 => 12, x => x };
                let ampm = if lt.wHour >= 12 { "PM" } else { "AM" };
                cal.st.time_big = format!("{h12}:{:02} {ampm}", lt.wMinute);
            }
            cal.st.focus_secs = self.focus_secs;
            cal.st.focus_total = self.focus_total;
            cal.st.focus_running = self.focus_running;
            cal.st.world_clocks = Self::format_world_clocks(self.doc.get_bool("topbar_24h", false), self.doc.get_bool("topbar_world_clock", true));
            cal.cv.clear();
            calendar_pop::draw_calendar(&mut cal.cv, &cal.st, style, accent, cal.backdrop.as_ref());
            cal.surf.present(cal.hwnd, &cal.cv, cal.x, cal.y);
        }
    }

    fn close_calendar(&mut self) {
        if let Some(cal) = self.cal.take() {
            unsafe { let _ = DestroyWindow(cal.hwnd); }
            if self.doc.get_bool("topbar_autohide", false) && self.cc.is_none() {
                unsafe { SetTimer(self.hwnd, TIMER_TOPBAR_HIDE, 450, None); }
            }
        }
    }

    fn cal_click(&mut self, hit: CalHit) {
        match hit {
            CalHit::PrevMonth => if let Some(c) = &mut self.cal { c.st.prev_month(); },
            CalHit::NextMonth => if let Some(c) = &mut self.cal { c.st.next_month(); },
            CalHit::Today => if let Some(c) = &mut self.cal { c.st.go_today(); },
            CalHit::Day(d) => if let Some(c) = &mut self.cal {
                let target = (c.st.view_y, c.st.view_m, d);
                c.st.selected = if c.st.selected == Some(target) { None } else { Some(target) };
            },
            CalHit::Preset(mins) => {
                self.focus_running = false;
                self.focus_total = mins * 60;
                self.focus_secs = mins * 60;
                unsafe { let _ = KillTimer(self.hwnd, TIMER_FOCUS); }
            }
            CalHit::FocusToggle => {
                self.focus_running = !self.focus_running;
                if self.focus_secs == 0 {
                    self.focus_secs = self.focus_total.max(60);
                }
                unsafe {
                    if self.focus_running {
                        SetTimer(self.hwnd, TIMER_FOCUS, 1000, None);
                    } else {
                        let _ = KillTimer(self.hwnd, TIMER_FOCUS);
                    }
                }
            }
            CalHit::FocusReset => {
                self.focus_running = false;
                self.focus_secs = self.focus_total.max(60);
                unsafe { let _ = KillTimer(self.hwnd, TIMER_FOCUS); }
            }
        }
        self.paint_calendar();
    }

    fn topbar_click(&mut self, hit: TopHit) {
        match hit {
            TopHit::DangerOSMenu => {
                self.toggle_control_center();
            }
            TopHit::ActiveApp => {}
            TopHit::PrevDesktop => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_CONTROL.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_LEFT.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_LEFT.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::NextDesktop => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_CONTROL.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_RIGHT.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_RIGHT.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::TaskView => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_TAB.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_TAB.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::NewDesktop => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_CONTROL.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_D.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_D.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::MediaPrev => unsafe {
                keybd_event(VK_MEDIA_PREV_TRACK.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_PREV_TRACK.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::MediaPlay => unsafe {
                keybd_event(VK_MEDIA_PLAY_PAUSE.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_PLAY_PAUSE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::MediaNext => unsafe {
                keybd_event(VK_MEDIA_NEXT_TRACK.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_MEDIA_NEXT_TRACK.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::SysStats => { shell_open("taskmgr.exe", ""); }
            TopHit::Snip => unsafe {
                keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_SHIFT.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_S.0 as u8, 0, Default::default(), 0);
                keybd_event(VK_S.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_SHIFT.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            },
            TopHit::Settings => { self.toggle_control_center(); }
            TopHit::Spotlight => { self.toggle_spotlight(); }
            TopHit::ControlCenter | TopHit::Battery | TopHit::Wifi | TopHit::Sound => { self.toggle_control_center(); }
            TopHit::Clock | TopHit::FocusPill => { self.toggle_calendar(); }
        }
    }

    // ---- v1.0 Zero-CPU Clickable Hot Corners (BR = Home/Desktop, BL = Start, TL = Desktops, TR = Quick Settings) ----
    fn sync_corners(&mut self) {
        let m = self.mon;
        let sz = (12.0 * self.scale).round() as i32;
        let rects = [
            (m.left, m.bottom - sz),           // 0: Bottom-Left  -> Start
            (m.right - sz, m.bottom - sz),     // 1: Bottom-Right -> Go to Home / Show Desktop!
            (m.left, m.top),                   // 2: Top-Left     -> Task View / Desktops
            (m.right - sz, m.top),             // 3: Top-Right    -> Quick Settings / Control Center
        ];
        let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        for (i, &(x, y)) in rects.iter().enumerate() {
            if self.corners[i].is_invalid() {
                let h = unsafe {
                    CreateWindowExW(
                        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                        w!("DangerOSCorner"),
                        w!("Danger OS Corner"),
                        WS_POPUP,
                        x,
                        y,
                        sz,
                        sz,
                        None,
                        None,
                        inst,
                        None,
                    )
                    .unwrap_or_default()
                };
                if !h.is_invalid() {
                    unsafe {
                        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
                        SetWindowLongPtrW(h, GWLP_USERDATA, i as isize);
                    }
                    self.corners[i] = h;
                }
            }
            let h = self.corners[i];
            if !h.is_invalid() {
                unsafe {
                    if self.fullscreen || !self.doc.enabled() || !self.doc.get_bool("hot_corners", true) {
                        let _ = ShowWindow(h, SW_HIDE);
                    } else {
                        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, sz, sz, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    }
                }
            }
        }
    }

    fn shutdown(&mut self, why: &str) {
        self.close_preview();
        self.close_spotlight();
        self.close_control_center();
        self.close_calendar();
        self.close_island_now();
        if !self.island_edge.is_invalid() {
            unsafe { let _ = DestroyWindow(self.island_edge); }
            self.island_edge = HWND::default();
        }
        if !self.top_edge.is_invalid() {
            unsafe { let _ = DestroyWindow(self.top_edge); }
            self.top_edge = HWND::default();
        }
        if let Some(tb) = self.topbar.take() {
            unsafe { let _ = DestroyWindow(tb.hwnd); }
        }
        for c in &mut self.corners {
            if !c.is_invalid() {
                unsafe { let _ = DestroyWindow(*c); }
                *c = HWND::default();
            }
        }
        unsafe { let _ = UnregisterHotKey(self.hwnd, HOTKEY_SPOTLIGHT); }
        dlog!("quitting ({why})");
        self.close_menu();
        if self.tb_mode == "hide" || taskbar::marker().exists() {
            taskbar::restore(why);
        }
        if self.tb_mode == "glass" {
            taskbar::unglass();
        }
        self.tb_mode = "keep".into();
        self.appbar_remove();
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        unsafe {
            let _ = DeregisterShellHookWindow(self.hwnd);
        }
    }

    fn watchdog(&mut self) {
        let now = Instant::now();
        let mut c = FILETIME::default();
        let (mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let cpu = unsafe {
            if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_ok() {
                ((k.dwHighDateTime as u64) << 32 | k.dwLowDateTime as u64) + ((u.dwHighDateTime as u64) << 32 | u.dwLowDateTime as u64)
            } else {
                0
            }
        };
        let dt = now.duration_since(self.cpu_last.0).as_secs_f64().max(0.001);
        let ncpu = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let pct = (cpu.saturating_sub(self.cpu_last.1)) as f64 / 1e7 / dt / ncpu * 100.0;
        let fps = self.frames as f64 / dt;
        let sps = self.scans as f64 / dt;
        self.cpu_last = (now, cpu);
        self.frames = 0;
        self.scans = 0;
        let storm = fps > 75.0 || sps > 20.0;
        if pct > 15.0 || storm {
            dlog!("watchdog: dock cpu {pct:.1}% (machine) per second: frames={fps:.1} scans={sps:.1}{}", if storm { "  <- Danger OS hot path" } else { "" });
        }
        if pct > 15.0 && fps > 75.0 && !self.force_reduce {
            self.force_reduce = true;
            self.dock.look = self.look_from_doc();
            dlog!("backoff: dock animations turned off (frames {fps:.1}/s)");
        }
        if pct > 15.0 && sps > 20.0 && self.scan_delay < 500 {
            self.scan_delay = 500;
            dlog!("backoff: window rescans limited to 2/s (scans {sps:.1}/s)");
        }
    }
}

fn focus(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if !SetForegroundWindow(h).as_bool() {
            // the click gave us the right to set the foreground; a second try covers a race
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
        }
    }
}

fn lp_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

// ==============================================================================================
// Window procedures
// ==============================================================================================
unsafe extern "system" fn dock_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (shell, tbc) = with(|h| (h.shell_msg, h.taskbar_created)).unwrap_or((0, 0));
    if shell != 0 && msg == shell {
        let code = (wp.0 as u32) & 0x7FFF;
        if matches!(code, 1 | 2 | 4 | 13) {
            let d = with(|h| h.scan_delay).unwrap_or(60);
            SetTimer(hwnd, TIMER_SCAN, d, None);
        }
        return LRESULT(0);
    }
    if tbc != 0 && msg == tbc {
        // Explorer restarted: the appbar list, the taskbar state and the shell hook are new
        dlog!("Explorer restarted (TaskbarCreated)");
        with(|h| {
            h.appbar = false;
            let _ = DeregisterShellHookWindow(h.hwnd);
            let _ = RegisterShellHookWindow(h.hwnd);
            let mode = std::mem::take(&mut h.tb_mode);
            let d = h.doc.clone();
            h.tb_mode = if mode == "hide" { "keep-after-restart".into() } else { mode };
            h.apply_doc(d);
            h.rescan();
        });
        return LRESULT(0);
    }
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                if !h.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                    h.tracking = true;
                    let _ = KillTimer(hwnd, TIMER_HIDE);
                    let _ = KillTimer(hwnd, TIMER_PREVIEW_CLOSE);
                }
                if h.menu.is_none() {
                    let s = h.scale;
                    let (fx, fy) = (x as f32 / s, y as f32 / s);
                    if !h.dock.in_interactive_band(fx, fy) {
                        h.check_hover_leave();
                        return;
                    }
                    h.dock.set_pointer(Some((fx, fy)));
                    h.dock.hide_target = 0.0;
                    SetTimer(hwnd, TIMER_HOVER_GUARD, 80, None);
                    let hovered = h.dock.hit(fx, fy);
                    if let Some(idx) = hovered {
                        let _ = KillTimer(hwnd, TIMER_PREVIEW_CLOSE);
                        if h.preview_pending != Some(idx) {
                            h.preview_pending = Some(idx);
                            let _ = KillTimer(hwnd, TIMER_PREVIEW);
                            if h.dock.items.get(idx).map(|i| i.kind == Kind::App).unwrap_or(false) {
                                let delay = if h.preview.is_some() { 110 } else { 260 };
                                SetTimer(hwnd, TIMER_PREVIEW, delay, None);
                            } else {
                                h.close_preview();
                            }
                        }
                    }
                    h.kick();
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|h| {
                h.tracking = false;
                h.dock.pressed = None;
                let _ = KillTimer(hwnd, TIMER_PREVIEW);
                if h.preview.is_some() {
                    SetTimer(hwnd, TIMER_PREVIEW_CLOSE, 340, None);
                } else {
                    h.preview_pending = None;
                    h.dock.set_pointer(None);
                    if h.doc.get_bool("autohide", false) && h.menu.is_none() {
                        h.schedule_hide();
                    }
                    h.kick();
                }
            });
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut _);
            let mut pt = POINT::default();
            let _ = DragQueryPoint(hdrop, &mut pt);
            with(|h| h.handle_drop_files(hdrop, pt.x, pt.y));
            DragFinish(hdrop);
            LRESULT(0)
        }
        WM_HOTKEY if wp.0 as i32 == HOTKEY_SPOTLIGHT => {
            with(|h| h.toggle_spotlight());
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lp);
            if with(|h| {
                let open = h.menu.is_some();
                h.close_menu();
                open
            })
            .unwrap_or(false)
            {
                return LRESULT(0);
            }
            with(|h| {
                let s = h.scale;
                h.dock.pressed = h.dock.hit(x as f32 / s, y as f32 / s);
                h.pressed_at = Some((x, y));
                h.kick();
            });
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let hit = h.dock.hit(x as f32 / s, y as f32 / s);
                let pressed = h.dock.pressed.take();
                if msg == WM_MBUTTONUP {
                    if let Some(i) = hit {
                        h.activate(i, true);
                    }
                } else if let (Some(p), Some(t)) = (pressed, hit) {
                    if p == t {
                        h.activate(t, false);
                    } else {
                        h.reorder_pinned(p, t);
                    }
                }
                h.kick();
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            with(|h| {
                if let Some(idx) = h.dock.hover {
                    let ws = h.windows_of(idx);
                    if ws.len() >= 2 {
                        let fg = unsafe { GetForegroundWindow() };
                        let cur = ws.iter().position(|&w| w == fg).unwrap_or(0);
                        let next = if delta > 0 { (cur + 1) % ws.len() } else { (cur + ws.len() - 1) % ws.len() };
                        focus(ws[next]);
                    } else if let Some(&w) = ws.first() {
                        focus(w);
                    }
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let (fx, fy) = (x as f32 / s, y as f32 / s);
                let hit = h.dock.hit(fx, fy);
                if hit.is_some() || h.dock.on_panel(fx, fy) {
                    h.open_menu(hit);
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_FRAME => {
                    with(|h| h.frame());
                }
                TIMER_SCAN => {
                    let _ = KillTimer(hwnd, TIMER_SCAN);
                    with(|h| h.rescan());
                }
                TIMER_HIDE => {
                    let _ = KillTimer(hwnd, TIMER_HIDE);
                    with(|h| {
                        if h.dock.pointer.is_none() && h.menu.is_none() && h.doc.get_bool("autohide", false) {
                            h.dock.hide_target = 1.0;
                            h.kick();
                        }
                    });
                }
                TIMER_WATCHDOG => {
                    with(|h| h.watchdog());
                }
                TIMER_GLASS => {
                    let _ = KillTimer(hwnd, TIMER_GLASS);
                    with(|h| {
                        if h.tb_mode == "glass" {
                            h.apply_glass();
                        }
                    });
                }
                TIMER_PREVIEW => {
                    let _ = KillTimer(hwnd, TIMER_PREVIEW);
                    with(|h| {
                        if let Some(idx) = h.preview_pending {
                            h.open_preview(idx);
                        }
                    });
                }
                TIMER_PREVIEW_CLOSE => {
                    let _ = KillTimer(hwnd, TIMER_PREVIEW_CLOSE);
                    with(|h| h.check_hover_leave());
                }
                TIMER_HOVER_GUARD => {
                    with(|h| h.check_hover_leave());
                }
                TIMER_TOPBAR => {
                    with(|h| {
                        h.refresh_topbar(false);
                        if h.cal.is_some() {
                            h.paint_calendar();
                        }
                        // Check 1-click "Test Dynamic Island Notification" trigger file
                        let test_p = danger_ui::config::dir().join("island_test.txt");
                        if let Ok(raw) = std::fs::read_to_string(&test_p) {
                            let _ = std::fs::remove_file(&test_p);
                            let (t, b) = raw.split_once('|').unwrap_or(("Danger OS Dynamic Island", raw.trim()));
                            h.push_island_notif(t.trim(), b.trim());
                        }
                        // Detect active Windows 10/11 toast notification window ("New notification")
                        if h.doc.get_bool("island_notifs", true) {
                            let toast = FindWindowW(w!("Windows.UI.Core.CoreWindow"), w!("New notification")).unwrap_or_default();
                            if !toast.is_invalid() && IsWindowVisible(toast).as_bool() {
                                let already = h.island.as_ref().and_then(|i| i.st.notif.as_ref()).is_some();
                                if !already {
                                    h.push_island_notif("New Notification", "Windows notification arrived — tap × to dismiss");
                                }
                            }
                        }
                    });
                }
                TIMER_TOPBAR_HIDE => {
                    let _ = KillTimer(hwnd, TIMER_TOPBAR_HIDE);
                    with(|h| {
                        if !h.doc.get_bool("topbar_autohide", false) || h.cc.is_some() || h.cal.is_some() {
                            return;
                        }
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let band = (TOPBAR_H * h.scale).round() as i32 + 6;
                        if pt.y > h.mon.top + band {
                            h.topbar_shown = false;
                            if let Some(tb) = &h.topbar {
                                let _ = ShowWindow(tb.hwnd, SW_HIDE);
                            }
                        }
                    });
                }
                TIMER_ISLAND => {
                    with(|h| {
                        let mut keep = false;
                        let mut close_it = false;
                        if let Some(isl) = &mut h.island {
                            let now = Instant::now();
                            let dt = now.duration_since(isl.last).as_secs_f32().clamp(0.001, 0.05);
                            isl.last = now;
                            keep = isl.st.step(dt);
                            if !keep && isl.st.target_open <= 0.01 && isl.st.open_t <= 0.01 && !isl.st.always_on && isl.st.notif.is_none() {
                                close_it = true;
                            }
                        }
                        if close_it {
                            h.close_island_now();
                        } else {
                            h.paint_island();
                            if !keep {
                                let _ = KillTimer(hwnd, TIMER_ISLAND);
                            }
                        }
                    });
                }
                TIMER_ISLAND_HIDE => {
                    let _ = KillTimer(hwnd, TIMER_ISLAND_HIDE);
                    with(|h| {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let over = h.island.as_ref().map(|isl| {
                            let mut rc = RECT::default();
                            let _ = GetWindowRect(isl.hwnd, &mut rc);
                            pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top - 8 && pt.y <= rc.bottom
                        }).unwrap_or(false);
                        if !over {
                            if let Some(isl) = &mut h.island {
                                isl.st.target_open = 0.0;
                                isl.st.hover = None;
                                isl.last = Instant::now();
                                SetTimer(hwnd, TIMER_ISLAND, 16, None);
                            }
                        }
                    });
                }
                TIMER_FOCUS => {
                    with(|h| {
                        if h.focus_running {
                            if h.focus_secs > 0 {
                                h.focus_secs -= 1;
                            }
                            if h.focus_secs == 0 {
                                h.focus_running = false;
                                let _ = KillTimer(hwnd, TIMER_FOCUS);
                                h.push_island_notif("Focus Complete", "Great session! Take a 5-minute break.");
                            }
                            if let Some(isl) = &mut h.island {
                                isl.st.focus_secs = h.focus_secs;
                                isl.st.focus_running = h.focus_running;
                                h.paint_island();
                            }
                            if h.cal.is_some() {
                                h.paint_calendar();
                            }
                            h.refresh_topbar(false);
                        } else {
                            let _ = KillTimer(hwnd, TIMER_FOCUS);
                        }
                    });
                }
                TIMER_MENU => {
                    with(|h| {
                        let mut done = true;
                        if let Some(m) = &mut h.menu {
                            let now = Instant::now();
                            let dt = now.duration_since(m.last).as_secs_f32().clamp(0.001, 0.05);
                            m.last = now;
                            done = !m.appear.step(1.0, 6.0, 1.0, dt);
                        }
                        h.paint_menu();
                        if done {
                            let _ = KillTimer(hwnd, TIMER_MENU);
                        }
                    });
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APPBAR => {
            match wp.0 as u32 {
                ABN_POSCHANGED => {
                    with(|h| {
                        // another appbar (the taskbar) moved; at most 5 relayouts a second
                        if h.last_poschanged.elapsed() > Duration::from_millis(200) {
                            h.last_poschanged = Instant::now();
                            h.relayout(false);
                        }
                    });
                }
                ABN_FULLSCREENAPP => {
                    let full = lp.0 != 0;
                    with(|h| {
                        h.fullscreen = full;
                        let show = h.doc.enabled() && !full;
                        let _ = ShowWindow(h.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
                        if show {
                            h.redraw();
                        }
                    });
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // SPI_SETDESKWALLPAPER = 0x14, SPI_SETWORKAREA = 0x2F
            let spi = wp.0 as u32;
            if spi == 0x14 {
                with(|h| h.relayout(true));
            } else if spi == 0x2F {
                with(|h| h.relayout(false));
            }
            with(|h| {
                if h.tb_mode == "glass" {
                    SetTimer(hwnd, TIMER_GLASS, 120, None);
                }
            });
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with(|h| h.relayout(true));
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                with(|h| h.shutdown("session ending"));
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            with(|h| h.shutdown("WM_CLOSE"));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn edge_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with(|h| {
                if h.dock.hide_target > 0.5 {
                    h.dock.hide_target = 0.0;
                    h.kick();
                    // if the pointer does not move onto the dock, slide away again
                    h.schedule_hide();
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let changed = if let Some(m) = &mut h.menu {
                    let hv = menu_hit(&m.cv, &m.items, x as f32 / s, y as f32 / s);
                    let c = hv != m.hover;
                    m.hover = hv;
                    c
                } else {
                    false
                };
                if changed {
                    h.paint_menu();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let hit = h.menu.as_ref().and_then(|m| menu_hit(&m.cv, &m.items, x as f32 / s, y as f32 / s));
                match hit {
                    Some(i) => h.menu_command(i),
                    None => {
                        let inside = h.menu.as_ref().map(|m| {
                            let (w, hh) = (m.cv.pm.width() as i32, m.cv.pm.height() as i32);
                            let mg = (MENU_MARGIN * s) as i32;
                            x >= mg && y >= mg && x < w - mg && y < hh - mg
                        });
                        if inside == Some(false) {
                            h.close_menu();
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            with(|h| h.close_menu());
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                // closing destroys this window: do it after this message returns
                let _ = PostMessageW(hwnd, WM_APP + 9, WPARAM(0), LPARAM(0));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        m if m == WM_APP + 9 => {
            with(|h| {
                if h.menu.as_ref().map(|mm| mm.hwnd == hwnd).unwrap_or(false) {
                    h.close_menu();
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// WinEvent callbacks: taskbar re-hide / glass re-apply (Explorer resets them on some events).
unsafe extern "system" fn on_win_event(_h: HWINEVENTHOOK, ev: u32, hwnd: HWND, obj: i32, _c: i32, _t: u32, _ms: u32) {
    const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
    const EVENT_OBJECT_SHOW: u32 = 0x8002;
    if obj != 0 {
        return; // OBJID_WINDOW only
    }
    with(|h| {
        let tb = taskbar::windows();
        if ev == EVENT_OBJECT_SHOW && h.tb_mode == "hide" && tb.contains(&hwnd) {
            // rate limit: give up after 40 re-hides in 10 s (something fights us)
            let now = Instant::now();
            if now.duration_since(h.rehide_count.0) > Duration::from_secs(10) {
                h.rehide_count = (now, 0);
            }
            h.rehide_count.1 += 1;
            if h.rehide_count.1 <= 40 {
                taskbar::rehide(hwnd);
            } else if h.rehide_count.1 == 41 {
                dlog!("backoff: the taskbar keeps coming back; leaving it visible for now");
            }
        }
        if h.tb_mode == "glass" && (ev == EVENT_SYSTEM_FOREGROUND || tb.contains(&hwnd)) {
            SetTimer(h.hwnd, TIMER_GLASS, 60, None);
        }
        if ev == EVENT_SYSTEM_FOREGROUND && h.menu.as_ref().map(|m| m.hwnd != hwnd).unwrap_or(false) {
            h.close_menu();
        }
        if ev == EVENT_SYSTEM_FOREGROUND {
            // the active-app dot
            let d = h.scan_delay;
            SetTimer(h.hwnd, TIMER_SCAN, d, None);
        }
    });
}

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            with(|h| {
                if let Some(p) = &h.preview {
                    if p.hwnd == hwnd {
                        let _ = BitBlt(dc, 0, 0, p.w, p.h, p.surf.dc, 0, 0, SRCCOPY);
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let mut changed = false;
                if let Some(p) = &mut h.preview {
                    if !p.tracking {
                        let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut t);
                        p.tracking = true;
                        let _ = KillTimer(h.hwnd, TIMER_PREVIEW_CLOSE);
                    }
                    let hit = hover_preview_hit(&p.data, x as f32 / s, y as f32 / s, 0.0);
                    if hit != p.data.hover_hit {
                        p.data.hover_hit = hit;
                        changed = true;
                    }
                }
                if changed {
                    h.paint_preview();
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|h| {
                if let Some(p) = &mut h.preview {
                    p.tracking = false;
                    p.data.hover_hit = None;
                }
                h.paint_preview();
                SetTimer(h.hwnd, TIMER_PREVIEW_CLOSE, 260, None);
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let action = h.preview.as_ref().and_then(|p| {
                    let hit = hover_preview_hit(&p.data, x as f32 / s, y as f32 / s, 0.0)?;
                    Some((hit, p.item_idx, p.exe.clone(), p.wins.clone(), p.data.profiles.clone()))
                });
                if let Some((hit, item_idx, exe, wins, profs)) = action {
                    match hit {
                        PreviewHit::Window(wi) => {
                            if let Some(&wh) = wins.get(wi) {
                                focus(wh);
                            }
                            h.close_preview();
                            h.dock.set_pointer(None);
                            h.kick();
                        }
                        PreviewHit::CloseWindow(wi) => {
                            if let Some(&wh) = wins.get(wi) {
                                let _ = PostMessageW(wh, WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            h.close_preview();
                            SetTimer(h.hwnd, TIMER_SCAN, 180, None);
                        }
                        PreviewHit::Profile(pi) => {
                            if let Some(pr) = profs.get(pi) {
                                shell_open(&exe, &pr.launch_args);
                            }
                            h.close_preview();
                            h.dock.set_pointer(None);
                            h.kick();
                        }
                        PreviewHit::MinimizeWindow(wi) => {
                            if let Some(&wh) = wins.get(wi) {
                                unsafe {
                                    if IsIconic(wh).as_bool() {
                                        let _ = ShowWindow(wh, SW_RESTORE);
                                    } else {
                                        let _ = ShowWindow(wh, SW_MINIMIZE);
                                    }
                                }
                            }
                            h.close_preview();
                        }
                        PreviewHit::PinWindow(wi) => {
                            if let Some(&wh) = wins.get(wi) {
                                unsafe {
                                    let is_top = (GetWindowLongW(wh, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
                                    let after = if is_top { HWND_NOTOPMOST } else { HWND_TOPMOST };
                                    let _ = SetWindowPos(wh, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                                }
                            }
                            if let Some(p) = &mut h.preview {
                                if let Some(w) = p.data.windows.get_mut(wi) {
                                    w.topmost = !w.topmost;
                                }
                            }
                            h.paint_preview();
                        }
                        PreviewHit::NewWindow => {
                            h.activate(item_idx, true);
                            h.close_preview();
                            h.dock.set_pointer(None);
                            h.kick();
                        }
                        PreviewHit::NewPrivate => {
                            if let Some(flag) = profiles::incognito_args(&exe) {
                                shell_open(&exe, flag);
                            }
                            h.close_preview();
                            h.dock.set_pointer(None);
                            h.kick();
                        }
                        PreviewHit::CloseAll => {
                            for &wh in &wins {
                                let _ = PostMessageW(wh, WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            h.close_preview();
                            SetTimer(h.hwnd, TIMER_SCAN, 200, None);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn spotlight_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = PostMessageW(hwnd, WM_APP + 10, WPARAM(0), LPARAM(0));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        m if m == WM_APP + 10 => {
            with(|h| {
                if h.spot.as_ref().map(|s| s.hwnd == hwnd).unwrap_or(false) {
                    h.close_spotlight();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let mut changed = false;
                if let Some(sp) = &mut h.spot {
                    if let Some(spotlight::SpotHit::Row(r)) = spotlight::spotlight_hit(&sp.st, x as f32 / s, y as f32 / s) {
                        if sp.st.selected != r {
                            sp.st.selected = r;
                            sp.st.copied_flash = false;
                            changed = true;
                        }
                    }
                }
                if changed {
                    h.paint_spotlight();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let hit = h.spot.as_ref().and_then(|sp| spotlight::spotlight_hit(&sp.st, x as f32 / s, y as f32 / s));
                match hit {
                    Some(spotlight::SpotHit::AiToggle) => {
                        if let Some(sp) = &mut h.spot {
                            sp.st.ai_mode = !sp.st.ai_mode;
                        }
                        h.spot_refresh();
                        h.paint_spotlight();
                    }
                    Some(spotlight::SpotHit::Row(r)) => {
                        if let Some(sp) = &mut h.spot {
                            sp.st.selected = r;
                        }
                        h.spotlight_execute();
                    }
                    None => {}
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            with(|h| {
                if vk == VK_ESCAPE.0 {
                    h.close_spotlight();
                } else if ctrl && vk == VK_V.0 {
                    if let Some(clip) = Host::paste_from_clipboard() {
                        if let Some(sp) = &mut h.spot {
                            sp.st.query.push_str(&clip);
                        }
                        h.spot_refresh();
                        h.paint_spotlight();
                    }
                } else if ctrl && vk == VK_C.0 {
                    let to_copy = h.spot.as_ref().and_then(|sp| {
                        sp.st.results.get(sp.st.selected).map(|r| r.title.clone()).or_else(|| Some(sp.st.query.clone()))
                    });
                    if let Some(txt) = to_copy {
                        Host::copy_to_clipboard(&txt);
                        if let Some(sp) = &mut h.spot {
                            sp.st.copied_flash = true;
                        }
                        h.paint_spotlight();
                    }
                } else if ctrl && vk == VK_BACK.0 {
                    if let Some(sp) = &mut h.spot {
                        sp.st.query.clear();
                    }
                    h.spot_refresh();
                    h.paint_spotlight();
                } else if vk == VK_TAB.0 {
                    if let Some(sp) = &mut h.spot {
                        sp.st.ai_mode = !sp.st.ai_mode;
                    }
                    h.spot_refresh();
                    h.paint_spotlight();
                } else if vk == VK_UP.0 {
                    if let Some(sp) = &mut h.spot {
                        sp.st.selected = sp.st.selected.saturating_sub(1);
                        sp.st.copied_flash = false;
                    }
                    h.paint_spotlight();
                } else if vk == VK_DOWN.0 {
                    if let Some(sp) = &mut h.spot {
                        if !sp.st.results.is_empty() {
                            sp.st.selected = (sp.st.selected + 1).min(sp.st.results.len() - 1);
                            sp.st.copied_flash = false;
                        }
                    }
                    h.paint_spotlight();
                } else if vk == VK_RETURN.0 {
                    h.spotlight_execute();
                } else if vk == VK_BACK.0 {
                    if let Some(sp) = &mut h.spot {
                        sp.st.query.pop();
                    }
                    h.spot_refresh();
                    h.paint_spotlight();
                }
            });
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32) {
                if !ch.is_control() {
                    with(|h| {
                        if let Some(sp) = &mut h.spot {
                            sp.st.query.push(ch);
                        }
                        h.spot_refresh();
                        h.paint_spotlight();
                    });
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn topbar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let mut changed = false;
                if let Some(tb) = &mut h.topbar {
                    if !tb.tracking {
                        let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut t);
                        tb.tracking = true;
                    }
                    let hit = topbar::topbar_hit(&tb.cv, &tb.st, x as f32 / s, y as f32 / s);
                    if hit != tb.st.hover {
                        tb.st.hover = hit;
                        changed = true;
                    }
                }
                if changed {
                    h.refresh_topbar(true);
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|h| {
                let mut changed = false;
                if let Some(tb) = &mut h.topbar {
                    tb.tracking = false;
                    if tb.st.hover.take().is_some() {
                        changed = true;
                    }
                }
                if changed {
                    h.refresh_topbar(true);
                }
                if h.doc.get_bool("topbar_autohide", false) && h.cc.is_none() && h.cal.is_none() {
                    SetTimer(h.hwnd, TIMER_TOPBAR_HIDE, 450, None);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let hit = h.topbar.as_ref().and_then(|tb| topbar::topbar_hit(&tb.cv, &tb.st, x as f32 / s, y as f32 / s));
                if let Some(hit) = hit {
                    h.topbar_click(hit);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn corner_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => {
            let id = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            match id {
                0 => {
                    // Bottom-Left: Start Menu
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                1 => {
                    // Bottom-Right: Go to Home / Show Desktop (Win+D)
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_D.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_D.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                2 => {
                    // Top-Left: Task View / Virtual Desktops (Win+Tab)
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_TAB.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_TAB.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                3 => {
                    // Top-Right: Quick Settings / Control Center (Win+A)
                    keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_A.0 as u8, 0, Default::default(), 0);
                    keybd_event(VK_A.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn island_edge_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with(|h| h.show_island());
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn island_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let _ = KillTimer(h.hwnd, TIMER_ISLAND_HIDE);
                if let Some(isl) = &mut h.island {
                    if !isl.tracking {
                        let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut t);
                        isl.tracking = true;
                    }
                    if isl.st.target_open < 0.5 && isl.st.notif.is_none() {
                        isl.st.target_open = 1.0;
                        isl.last = Instant::now();
                        SetTimer(h.hwnd, TIMER_ISLAND, 16, None);
                    }
                    let hit = island::island_hit(&isl.st, x as f32 / s, y as f32 / s);
                    if hit != isl.st.hover {
                        isl.st.hover = hit;
                        isl.last = Instant::now();
                        SetTimer(h.hwnd, TIMER_ISLAND, 16, None);
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|h| {
                if let Some(isl) = &mut h.island {
                    isl.tracking = false;
                    if isl.st.hover.take().is_some() {
                        isl.last = Instant::now();
                        SetTimer(h.hwnd, TIMER_ISLAND, 16, None);
                    }
                }
                SetTimer(h.hwnd, TIMER_ISLAND_HIDE, 480, None);
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                if let Some(hit) = h.island.as_ref().and_then(|isl| island::island_hit(&isl.st, x as f32 / s, y as f32 / s)) {
                    h.island_click(hit);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn top_edge_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with(|h| {
                if h.doc.get_bool("island_controls", true) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let mid = (h.mon.left + h.mon.right) / 2;
                    let half = (130.0 * h.scale).round() as i32;
                    if (pt.x - mid).abs() <= half {
                        h.show_island();
                        return;
                    }
                }
                if h.doc.get_bool("topbar_autohide", false) && !h.topbar_shown {
                    h.topbar_shown = true;
                    let _ = KillTimer(h.hwnd, TIMER_TOPBAR_HIDE);
                    if let Some(tb) = &h.topbar {
                        let _ = ShowWindow(tb.hwnd, SW_SHOWNOACTIVATE);
                    }
                    h.refresh_topbar(true);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn cal_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = PostMessageW(hwnd, WM_APP + 12, WPARAM(0), LPARAM(0));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        m if m == WM_APP + 12 => {
            with(|h| {
                if h.cal.as_ref().map(|c| c.hwnd == hwnd).unwrap_or(false) {
                    h.close_calendar();
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            with(|h| h.close_calendar());
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let changed = h.cal.as_mut().map(|c| {
                    let hit = calendar_pop::cal_hit(&c.st, x as f32 / s, y as f32 / s);
                    let ch = c.st.hover != hit;
                    c.st.hover = hit;
                    ch
                }).unwrap_or(false);
                if changed {
                    h.paint_calendar();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let hit = h.cal.as_ref().and_then(|c| calendar_pop::cal_hit(&c.st, x as f32 / s, y as f32 / s));
                if let Some(hit) = hit {
                    h.cal_click(hit);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn cc_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = PostMessageW(hwnd, WM_APP + 11, WPARAM(0), LPARAM(0));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        m if m == WM_APP + 11 => {
            with(|h| {
                if h.cc.as_ref().map(|c| c.hwnd == hwnd).unwrap_or(false) {
                    h.close_control_center();
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            with(|h| h.close_control_center());
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                let (fx, fy) = (x as f32 / s, y as f32 / s);
                let dragging = h.cc.as_ref().map(|c| c.st.dragging_vol).unwrap_or(false);
                if dragging {
                    let (tx, _, tw, _) = control_center::volume_track_rect();
                    let pct = (((fx - CC_MARGIN - tx) / tw).clamp(0.0, 1.0) * 100.0).round() as u8;
                    h.cc_click(CcHit::VolumeTrack(pct));
                } else {
                    let hit = control_center::cc_hit(fx, fy);
                    let changed = h.cc.as_mut().map(|c| {
                        let ch = c.st.hover != hit;
                        c.st.hover = hit;
                        ch
                    }).unwrap_or(false);
                    if changed {
                        h.paint_control_center();
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lp);
            with(|h| {
                let s = h.scale;
                if let Some(CcHit::VolumeTrack(pct)) = control_center::cc_hit(x as f32 / s, y as f32 / s) {
                    if let Some(cc) = &mut h.cc {
                        cc.st.dragging_vol = true;
                    }
                    let _ = SetCapture(hwnd);
                    h.cc_click(CcHit::VolumeTrack(pct));
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = lp_xy(lp);
            with(|h| {
                let was_drag = h.cc.as_mut().map(|c| {
                    let d = c.st.dragging_vol;
                    c.st.dragging_vol = false;
                    d
                }).unwrap_or(false);
                if !was_drag {
                    let s = h.scale;
                    if let Some(hit) = control_center::cc_hit(x as f32 / s, y as f32 / s) {
                        h.cc_click(hit);
                    }
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn register_class(name: PCWSTR, proc_: WNDPROC) {
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: proc_, hInstance: inst.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
    }
}

// ==============================================================================================
// main
// ==============================================================================================
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("--restore-taskbar")) {
        restore_only();
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CreateMutexW(None, true, w!("Local\\DangerOSDock_v1"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SetUnhandledExceptionFilter(Some(on_crash));
    }
    std::panic::set_hook(Box::new(|info| {
        log(&format!("panic: {info}"));
        taskbar::restore("panic");
    }));
    dlog!("danger-dock {} starting", env!("CARGO_PKG_VERSION"));
    let (doc, exists) = DockDoc::load();
    if !exists {
        dlog!("no dock.toml; nothing to do");
        return;
    }
    if !doc.wants_process() {
        if taskbar::marker().exists() {
            taskbar::restore("dock is off");
        }
        return;
    }
    let (Some(f1), Some(f2)) = (load_fonts(), load_fonts()) else {
        dlog!("no UI font found");
        return;
    };
    register_class(w!("DangerOSDockWnd"), Some(dock_proc));
    register_class(w!("DangerOSDockEdge"), Some(edge_proc));
    register_class(w!("DangerOSDockMenu"), Some(menu_proc));
    register_class(w!("DangerOSDockPreview"), Some(preview_proc));
    register_class(w!("DangerOSSpotlight"), Some(spotlight_proc));
    register_class(w!("DangerOSTopBar"), Some(topbar_proc));
    register_class(w!("DangerOSCorner"), Some(corner_proc));
    register_class(w!("DangerOSControlCenter"), Some(cc_proc));
    register_class(w!("DangerOSTopEdge"), Some(top_edge_proc));
    register_class(w!("DangerOSCalendar"), Some(cal_proc));
    register_class(w!("DangerOSIslandEdge"), Some(island_edge_proc));
    register_class(w!("DangerOSIsland"), Some(island_proc));
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let hwnd = unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("DangerOSDockWnd"), w!("Danger OS Dock"), WS_POPUP, 0, 0, 1, 1, None, None, inst, None)
            .unwrap_or_default()
    };
    let edge = unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("DangerOSDockEdge"), w!("Danger OS Dock edge"), WS_POPUP, 0, 0, 1, 1, None, None, inst, None)
            .unwrap_or_default()
    };
    if hwnd.is_invalid() {
        dlog!("could not create the dock window");
        return;
    }
    unsafe {
        let _ = SetLayeredWindowAttributes(edge, COLORREF(0), 1, LWA_ALPHA);
    }
    let Some(cv) = Canvas::new(8, 8, 1.0, f1) else { return };
    let shell_msg = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    unsafe {
        let _ = RegisterShellHookWindow(hwnd);
        let _ = ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None);
        DragAcceptFiles(hwnd, true);
        let _ = RegisterHotKey(hwnd, HOTKEY_SPOTLIGHT, HOT_KEY_MODIFIERS(MOD_ALT.0), VK_SPACE.0 as u32);
    }
    let host = Host {
        hwnd,
        edge,
        doc: doc.clone(),
        dock: Dock::new(Look::default()),
        cv,
        surf: None,
        scale: 1.0,
        mon: RECT::default(),
        win_x: 0,
        win_y: 0,
        anim: false,
        last_frame: Instant::now(),
        anim_since: None,
        wins: vec![],
        pid_exe: HashMap::new(),
        targets: HashMap::new(),
        tracking: false,
        pressed_at: None,
        menu: None,
        appbar: false,
        shell_msg,
        taskbar_created,
        tb_mode: String::new(),
        hooks: vec![],
        accent: Col::rgb(0x5E5CE6),
        rehide_count: (Instant::now(), 0),
        frames: 0,
        scans: 0,
        cpu_last: (Instant::now(), 0),
        force_reduce: false,
        scan_delay: 60,
        fullscreen: false,
        backdrop_region: RECT::default(),
        menu_cv: Canvas::new(8, 8, 1.0, f2),
        preview: None,
        preview_pending: None,
        spot: None,
        spot_index: Vec::new(),
        spot_icons: HashMap::new(),
        topbar: None,
        top_edge: HWND::default(),
        topbar_shown: true,
        cc: None,
        cal: None,
        island: None,
        island_edge: HWND::default(),
        focus_secs: 25 * 60,
        focus_total: 25 * 60,
        focus_running: false,
        cpu_prev: (0, 0),
        audio: None,
        corners: [HWND::default(); 4],
        appbar_rc: RECT::default(),
        last_poschanged: Instant::now(),
    };
    HOST.with(|h| *h.borrow_mut() = Some(host));
    with(|h| unsafe {
        h.wins = scan_windows(h.hwnd, &mut h.pid_exe);
        h.apply_doc(doc);
        // events: foreground switches (active dot, glass re-apply) and Explorer's windows showing
        let tray = taskbar::windows().first().copied();
        let mut epid = 0u32;
        if let Some(t) = tray {
            GetWindowThreadProcessId(t, Some(&mut epid));
        }
        let fg = SetWinEventHook(0x0003, 0x0003, None, Some(on_win_event), 0, 0, 0x0000 | 0x0002);
        if !fg.is_invalid() {
            h.hooks.push(fg);
        }
        if epid != 0 {
            let sh = SetWinEventHook(0x8002, 0x8002, None, Some(on_win_event), epid, 0, 0x0000);
            if !sh.is_invalid() {
                h.hooks.push(sh);
            }
        }
        SetTimer(h.hwnd, TIMER_WATCHDOG, 10_000, None);
    });

    // message loop: also wakes on dock.toml changes and the quit event
    let quit_ev = unsafe { CreateEventW(None, true, false, w!("Local\\DangerOSDockQuit")).unwrap_or_default() };
    let d = wide(&dir().to_string_lossy());
    let mut watch = unsafe {
        FindFirstChangeNotificationW(PCWSTR(d.as_ptr()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME).unwrap_or_default()
    };
    let mtime = || std::fs::metadata(danger_ui::dock_cfg::path()).and_then(|m| m.modified()).ok();
    let accent_mtime = || std::fs::metadata(danger_ui::config::path()).and_then(|m| m.modified()).ok();
    let mut last = mtime();
    let mut last_acc = accent_mtime();
    let mut msg = MSG::default();
    'outer: loop {
        let mut hs: Vec<HANDLE> = vec![];
        if !quit_ev.is_invalid() {
            hs.push(quit_ev);
        }
        if !watch.is_invalid() {
            hs.push(watch);
        }
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&hs), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        let idx = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if idx < hs.len() {
            if hs[idx] == quit_ev {
                with(|h| h.shutdown("quit event"));
                break 'outer;
            }
            // directory change: dock.toml or config.toml (accent)?
            unsafe {
                if FindNextChangeNotification(watch).is_err() {
                    let _ = FindCloseChangeNotification(watch);
                    watch = HANDLE::default();
                }
            }
            let now = mtime();
            let acc = accent_mtime();
            if now != last || acc != last_acc {
                std::thread::sleep(Duration::from_millis(100));
                last = mtime();
                last_acc = accent_mtime();
                let (nd, ok) = DockDoc::load();
                if ok {
                    let same = with(|h| h.doc == nd).unwrap_or(true);
                    if !nd.wants_process() {
                        with(|h| h.shutdown("turned off in dock.toml"));
                        break 'outer;
                    }
                    if !same || acc != last_acc {
                        with(|h| h.apply_doc(nd));
                    } else {
                        with(|h| h.apply_doc(nd));
                    }
                }
            }
            continue;
        }
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                break 'outer;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    unsafe {
        if !watch.is_invalid() {
            let _ = FindCloseChangeNotification(watch);
        }
        let _ = DestroyWindow(edge);
        let _ = DestroyWindow(hwnd);
    }
    dlog!("stopped");
}
