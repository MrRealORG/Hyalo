//! The settings window: a borderless Win32 popup with DWM glass behind it (Windows 10: blur
//! accent; Windows 11 22H2+: acrylic system backdrop). The UI itself (danger-ui) is drawn on the
//! CPU into a premultiplied 32-bit DIB and blitted with BitBlt, which keeps per-pixel alpha, so
//! translucent pixels show the glass.
//!
//! Cost: nothing runs while the window is closed. While open it repaints only on input,
//! during short animations (~16 ms timer that stops itself), and once a second on the
//! Performance page to refresh the live numbers.

use crate::shared::wide;
use danger_ui::app::{Action, Out, H, W};
use danger_ui::core::{Cursor, Input, Key, UiState};
use danger_ui::gfx::{Canvas, Fonts};
use danger_ui::{App, Page};
use std::cell::RefCell;
use std::time::Instant;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint, GetMonitorInfoW,
    InvalidateRect, MonitorFromPoint, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_APP_THUMBS: u32 = WM_APP + 40;
const WM_APP_CITY: u32 = WM_APP + 41;

// --- v0.5: gallery thumbnails, city search, photo folder picker, widgets perf readout --------

static THUMB_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CITY: std::sync::Mutex<Option<Vec<(String, String)>>> = std::sync::Mutex::new(None);

fn gallery_dir() -> std::path::PathBuf {
    crate::config::dir().join("gallery")
}

fn widgets_exe() -> Option<std::path::PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join("DangerOS-Widgets.exe");
    p.exists().then_some(p)
}

fn run_hidden(exe: &std::path::Path, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(exe).args(args).creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */).status().map(|s| s.success()).unwrap_or(false)
}

fn load_thumbs() -> std::collections::HashMap<String, tiny_skia::Pixmap> {
    let mut m = std::collections::HashMap::new();
    if let Ok(rd) = std::fs::read_dir(gallery_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("png") {
                continue;
            }
            if let (Some(stem), Ok(px)) = (p.file_stem().and_then(|s| s.to_str()), tiny_skia::Pixmap::load_png(&p)) {
                m.insert(stem.to_string(), px);
            }
        }
    }
    m
}

/// The look the thumbnails were rendered with must match widgets.toml (preset, accent, tint,
/// opacity, corners); the engine writes the same line to gallery\stamp.txt.
fn look_stamp(d: &danger_ui::widgets_cfg::WidgetsDoc) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        d.get_str("preset", "auto").to_ascii_lowercase(),
        d.get_str("accent", "#4C8DFF"),
        d.get_str("tint", "#1C2A3A"),
        d.get_int("opacity", 35),
        d.get_int("corner_radius", 22)
    )
}

fn thumbs_stale(d: &danger_ui::widgets_cfg::WidgetsDoc) -> bool {
    std::fs::read_to_string(gallery_dir().join("stamp.txt")).map(|s| s.trim() != look_stamp(d)).unwrap_or(true)
}

/// Renders the gallery thumbnails in the background (DangerOS-Widgets.exe --gallery).
static THUMBS_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn regen_thumbs(hwnd: HWND) {
    if THUMBS_BUSY.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let Some(exe) = widgets_exe() else {
        THUMBS_BUSY.store(false, std::sync::atomic::Ordering::Release);
        return;
    };
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let dir = gallery_dir();
        let ok = run_hidden(&exe, &["--gallery", &dir.to_string_lossy()]);
        THUMBS_BUSY.store(false, std::sync::atomic::Ordering::Release);
        hlog!("settings: gallery previews {}", if ok { "rendered" } else { "failed" });
        if ok {
            unsafe {
                let _ = PostMessageW(HWND(raw as *mut _), WM_APP_THUMBS, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn city_search(hwnd: HWND, q: String) {
    let Some(exe) = widgets_exe() else { return };
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        let out = std::env::temp_dir().join("danger-geocode.txt");
        let _ = std::fs::remove_file(&out);
        run_hidden(&exe, &["--geocode", &q, &out.to_string_lossy()]);
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        let mut res: Vec<(String, String)> = text.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).take(6).collect();
        if res.is_empty() {
            res.push(("No city found".into(), "auto".into()));
        }
        *CITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_APP_CITY, WPARAM(0), LPARAM(0));
        }
    });
}

fn pick_folder(owner: HWND) -> Option<String> {
    pick_folder_titled(owner, "Choose a folder of photos")
}

fn pick_folder_titled(owner: HWND, title: &str) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let t = wide(title);
        let _ = dlg.SetTitle(PCWSTR(t.as_ptr()));
        dlg.Show(owner).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// v0.6: app icons DangerOS-Dock.exe caches as PNGs (%APPDATA%\DangerOS\dock-icons\<key>.png).
fn dock_icons_dir() -> std::path::PathBuf {
    crate::config::dir().join("dock-icons")
}

fn load_dock_icons() -> std::collections::HashMap<String, tiny_skia::Pixmap> {
    let mut m = std::collections::HashMap::new();
    if let Ok(rd) = std::fs::read_dir(dock_icons_dir()) {
        for e in rd.flatten().take(256) {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("png") {
                continue;
            }
            if let (Some(stem), Ok(px)) = (p.file_stem().and_then(|s| s.to_str()), tiny_skia::Pixmap::load_png(&p)) {
                m.insert(stem.to_string(), px);
            }
        }
    }
    m
}

fn dock_icons_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(dock_icons_dir()).and_then(|m| m.modified()).ok()
}

/// Windows 10 cannot round a glass window: clip it to the UI's corner radius.
fn round_window(hwnd: HWND, pw: i32, ph: i32, scale: f32) {
    if crate::os_build() >= 22000 {
        return;
    }
    let d = (danger_ui::app::RADIUS * 2.0 * scale).round() as i32;
    unsafe {
        let rgn = windows::Win32::Graphics::Gdi::CreateRoundRectRgn(0, 0, pw + 1, ph + 1, d, d);
        if !rgn.is_invalid() {
            // the system owns the region afterwards
            let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(hwnd, rgn, true);
        }
    }
}

fn read_widgets_perf() -> Vec<(String, String)> {
    std::fs::read_to_string(crate::config::dir().join("widgets-perf.txt"))
        .map(|t| t.lines().filter_map(|l| l.split_once('=')).map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).collect())
        .unwrap_or_default()
}

const TIMER_ANIM: usize = 1;
const TIMER_STATUS: usize = 2;
const TIMER_APPLY: usize = 3;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DPICHANGED: u32 = 0x02E0;

struct Win {
    hwnd: HWND,
    app: App,
    cv: Canvas,
    inp: Input,
    st: UiState,
    memdc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    pw: i32,
    ph: i32,
    scale: f32,
    last_frame: Instant,
    tracking: bool,
    cursor: Cursor,
    anim_timer: bool,
    /// v0.4.1: start of the current uninterrupted animation (no input since). An animation that
    /// never settles would otherwise repaint the whole window at ~60 fps forever.
    anim_since: Option<Instant>,
    // live-apply throttling
    last_apply: Instant,
    apply_pending: bool,
    last_widgets: Instant,
    widgets_pending: bool,
    last_dock: Instant,
    dock_pending: bool,
    icons_mtime: Option<std::time::SystemTime>,
    stats: crate::stats::Sampler,
    /// Optimize page live numbers (dropped with the window: nothing is sampled while it is closed).
    opt_sampler: crate::optimize::sys::Sampler,
    status_tick: u32,
}

thread_local! {
    static WIN: RefCell<Option<Box<Win>>> = const { RefCell::new(None) };
}

fn with_win<R>(f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    WIN.with(|w| w.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|b| f(b))))
}

fn load_fonts() -> Option<Fonts> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let dir = format!("{windir}\\Fonts\\");
    let pairs = [("segoeui.ttf", "seguisb.ttf"), ("segoeui.ttf", "segoeuib.ttf"), ("SegUIVar.ttf", "SegUIVar.ttf"), ("arial.ttf", "arialbd.ttf"), ("tahoma.ttf", "tahomabd.ttf")];
    for (r, b) in pairs {
        if let (Ok(rb), Ok(bb)) = (std::fs::read(format!("{dir}{r}")), std::fs::read(format!("{dir}{b}"))) {
            if let Some(f) = Fonts::new(&rb, &bb) {
                return Some(f);
            }
        }
    }
    hlog!("settings: no usable UI font found in {dir}");
    None
}

/// Opens the settings window, or brings it to the front.
pub fn open() {
    open_page(None)
}

pub fn page_from_arg(s: &str) -> Option<Page> {
    match s.to_ascii_lowercase().as_str() {
        "home" => Some(Page::Home),
        "glass" | "explorer" => Some(Page::Glass),
        "widgets" => Some(Page::Widgets),
        "performance" | "perf" => Some(Page::Perf),
        "optimize" | "optimise" | "boost" => Some(Page::Optimize),
        "about" => Some(Page::About),
        "dock" => Some(Page::Dock),
        "themes" | "theme" => Some(Page::Themes),
        _ => None,
    }
}

pub fn page_index(p: Page) -> usize {
    danger_ui::app::PAGES.iter().position(|x| x.0 == p).unwrap_or(0)
}

pub fn page_at(i: usize) -> Option<Page> {
    danger_ui::app::PAGES.get(i).map(|x| x.0)
}

/// Opens the settings window (optionally on a page), or brings it to the front.
pub fn open_page(page: Option<Page>) {
    if let Some(p) = page {
        with_win(|w| w.app.set_page(p));
    }
    if let Some(h) = with_win(|w| w.hwnd) {
        invalidate(h);
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let Some(fonts) = load_fonts() else {
        crate::message_box("Danger OS could not load a font for its settings window.", MB_ICONERROR);
        return;
    };
    let (cfg, wdoc, status) = crate::ui_snapshot();
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = w!("DangerOSSettingsWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::icon::make_large(),
            hIconSm: crate::icon::make(true),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        // Place it on the monitor under the cursor.
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            w!("Danger OS"),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            wa.left + 40,
            wa.top + 40,
            200,
            200,
            None,
            None,
            inst,
            None,
        ) else {
            hlog!("settings: CreateWindowExW failed");
            return;
        };
        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        let (pw, ph) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let x = wa.left + ((wa.right - wa.left) - pw).max(0) / 2;
        let y = wa.top + ((wa.bottom - wa.top) - ph).max(0) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE);
        round_window(hwnd, pw, ph, scale);
        setup_glass(hwnd, crate::os_build());
        let Some(cv) = Canvas::new(pw as u32, ph as u32, scale, fonts) else { return };
        let mut st = UiState::default();
        st.dt = 0.016;
        let stale = thumbs_stale(&wdoc);
        let mut app = App::new(cfg, wdoc, status);
        app.page = page.unwrap_or(Page::Home);
        app.thumbs = load_thumbs();
        app.ddoc = crate::ui_dock_doc();
        app.dock_icons = load_dock_icons();
        let mut win = Box::new(Win {
            hwnd,
            app,
            cv,
            inp: Input { mx: -100.0, my: -100.0, ..Default::default() },
            st,
            memdc: HDC::default(),
            dib: HBITMAP::default(),
            old_bmp: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            pw,
            ph,
            scale,
            last_frame: Instant::now(),
            tracking: false,
            cursor: Cursor::Arrow,
            anim_timer: false,
            anim_since: None,
            last_apply: Instant::now(),
            apply_pending: false,
            last_widgets: Instant::now(),
            widgets_pending: false,
            last_dock: Instant::now(),
            dock_pending: false,
            icons_mtime: dock_icons_mtime(),
            stats: crate::stats::Sampler::default(),
            opt_sampler: crate::optimize::sys::Sampler::default(),
            status_tick: 0,
        });
        win.make_dib();
        WIN.with(|w| *w.borrow_mut() = Some(win));
        SetTimer(hwnd, TIMER_STATUS, 1000, None);
        if stale {
            regen_thumbs(hwnd);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        hlog!("settings window opened ({pw}x{ph} px, dpi {dpi})");
    }
}

pub fn close() {
    if let Some(h) = with_win(|w| w.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// The config changed outside the window (tray menu, file edit, battery): show it.
pub fn external_config(cfg: &danger_ui::config::Config) {
    with_win(|w| {
        if w.app.cfg != *cfg {
            w.app.cfg = cfg.clone();
            unsafe {
                let _ = InvalidateRect(w.hwnd, None, false);
            }
        }
    });
}

/// dock.toml changed outside the window (for example "Keep in Dock" in the dock's menu).
pub fn external_dock(doc: &danger_ui::dock_cfg::DockDoc) {
    with_win(|w| {
        if w.app.ddoc != *doc && !w.dock_pending {
            w.app.ddoc = doc.clone();
            unsafe {
                let _ = InvalidateRect(w.hwnd, None, false);
            }
        }
    });
}

/// widgets.toml changed outside the window (for example the widgets saved new positions).
pub fn external_widgets(doc: &danger_ui::widgets_cfg::WidgetsDoc) {
    with_win(|w| {
        if w.app.wdoc != *doc && !w.widgets_pending {
            w.app.wdoc = doc.clone();
            unsafe {
                let _ = InvalidateRect(w.hwnd, None, false);
            }
        }
    });
}

pub fn refresh_status() {
    if with_win(|_| ()).is_none() {
        return; // settings window closed: nothing to show, skip the process enumeration
    }
    crate::guard::count(crate::guard::C::Status);
    let s = crate::ui_status();
    with_win(|w| {
        w.app.status = s;
        unsafe {
            let _ = InvalidateRect(w.hwnd, None, false);
        }
    });
}

type SetWca = unsafe extern "system" fn(HWND, *mut WcaData) -> i32;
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

fn setup_glass(hwnd: HWND, build: u32) {
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &dark as *const _ as _, 4);
        if build >= 22000 {
            let round: i32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(33), &round as *const _ as _, 4);
        }
        if build >= 22621 {
            let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
            let acrylic: i32 = 3; // DWMSBT_TRANSIENTWINDOW
            if DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(38), &acrylic as *const _ as _, 4).is_ok() {
                hlog!("settings: Windows 11 acrylic backdrop");
                return;
            }
        }
        // Windows 10 / Windows 11 21H2: blur-behind accent (smooth while dragging, unlike acrylic on Win10).
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(p) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else { return };
        let f: SetWca = std::mem::transmute(p);
        let mut ap = AccentPolicy { state: 3, flags: 0, color: 0, anim: 0 };
        let mut d = WcaData { attrib: 19, data: &mut ap as *mut _ as _, size: std::mem::size_of::<AccentPolicy>() };
        let ok = f(hwnd, &mut d) != 0;
        hlog!("settings: blur accent {}", if ok { "ok" } else { "FAILED" });
    }
}

impl Win {
    fn make_dib(&mut self) {
        unsafe {
            self.free_dib();
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.pw,
                    biHeight: -self.ph,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                self.old_bmp = SelectObject(dc, bmp);
                self.dib = bmp;
                self.bits = bits as *mut u8;
                self.memdc = dc;
            } else {
                let _ = DeleteDC(dc);
            }
        }
    }

    fn free_dib(&mut self) {
        unsafe {
            if !self.memdc.is_invalid() {
                SelectObject(self.memdc, self.old_bmp);
                let _ = DeleteDC(self.memdc);
                self.memdc = HDC::default();
            }
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib);
                self.dib = HBITMAP::default();
            }
            self.bits = std::ptr::null_mut();
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        self.st.dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;
    }

    /// Input pass: handles the event, returns whether a repaint is needed.
    fn input_pass(&mut self) -> bool {
        let hot0 = self.st.hot;
        let active0 = self.st.active;
        let edges = self.inp.pressed || self.inp.released || self.inp.wheel != 0.0 || !self.inp.chars.is_empty() || !self.inp.keys.is_empty();
        self.tick();
        self.cursor = danger_ui::run_frame(&mut self.app, &mut self.cv, &self.inp, &mut self.st, false);
        self.inp.end_frame();
        let need = edges || self.st.dirty || hot0 != self.st.hot || active0.is_some() || self.st.active.is_some() || self.st.animating;
        self.st.dirty = false;
        need
    }

    fn paint(&mut self, hdc: HDC) {
        crate::guard::count(crate::guard::C::Paint);
        self.st.force_reduce_motion = crate::guard::NO_ANIM.load(std::sync::atomic::Ordering::Relaxed);
        self.tick();
        let cur = danger_ui::run_frame(&mut self.app, &mut self.cv, &self.inp, &mut self.st, true);
        self.cursor = cur;
        if !self.bits.is_null() {
            let len = (self.pw * self.ph * 4) as usize;
            let out = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
            self.cv.copy_bgra(out);
            unsafe {
                let _ = BitBlt(hdc, 0, 0, self.pw, self.ph, self.memdc, 0, 0, SRCCOPY);
            }
        }
        if !self.st.animating {
            self.anim_since = None;
        } else if !self.anim_timer {
            let since = *self.anim_since.get_or_insert_with(Instant::now);
            if since.elapsed().as_millis() > 3000 {
                // Safety net: no animation in this window lasts 3 s; stop the frame loop. The
                // next input event repaints (and restarts animations) normally.
                crate::hlog!("settings: animation did not settle within 3 s; frame timer stopped");
                self.anim_since = None;
            } else {
                self.anim_timer = true;
                unsafe {
                    SetTimer(self.hwnd, TIMER_ANIM, 15, None);
                }
            }
        }
    }
}

fn invalidate(h: HWND) {
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

/// Runs an input event through the UI and executes whatever it asked for.
fn on_input(hwnd: HWND, f: impl FnOnce(&mut Input)) {
    let res = with_win(|w| {
        f(&mut w.inp);
        crate::guard::count(crate::guard::C::Input);
        w.anim_since = None;
        let need = w.input_pass();
        (need, std::mem::take(&mut w.app.out))
    });
    if let Some((need, outs)) = res {
        if need {
            invalidate(hwnd);
        }
        run_outs(hwnd, outs);
    }
}

fn run_outs(hwnd: HWND, outs: Vec<Out>) {
    // Coalesce: one config apply and one widgets save per batch.
    let mut apply: Option<bool> = None;
    let mut widgets: Option<bool> = None;
    let mut dock: Option<bool> = None;
    let mut actions = vec![];
    for o in outs {
        match o {
            Out::Apply { final_ } => apply = Some(apply.unwrap_or(false) || final_),
            Out::Widgets { final_ } => widgets = Some(widgets.unwrap_or(false) || final_),
            Out::Dock { final_ } => dock = Some(dock.unwrap_or(false) || final_),
            Out::Action(a) => actions.push(a),
        }
    }
    if let Some(fin) = apply {
        let now = Instant::now();
        let go = with_win(|w| {
            if fin || now.duration_since(w.last_apply).as_millis() >= 50 {
                w.last_apply = now;
                w.apply_pending = false;
                Some(w.app.cfg.clone())
            } else {
                w.apply_pending = true;
                None
            }
        })
        .flatten();
        match go {
            Some(cfg) => crate::ui_apply(cfg, fin),
            None => unsafe {
                SetTimer(hwnd, TIMER_APPLY, 50, None);
            },
        }
    }
    if let Some(fin) = widgets {
        let now = Instant::now();
        let go = with_win(|w| {
            if fin || now.duration_since(w.last_widgets).as_millis() >= 150 {
                w.last_widgets = now;
                w.widgets_pending = false;
                Some(w.app.wdoc.clone())
            } else {
                w.widgets_pending = true;
                None
            }
        })
        .flatten();
        match go {
            Some(doc) => {
                crate::ui_widgets(&doc);
                if fin && thumbs_stale(&doc) {
                    regen_thumbs(hwnd);
                }
            }
            None => unsafe {
                SetTimer(hwnd, TIMER_APPLY, 50, None);
            },
        }
        refresh_status();
    }
    if let Some(fin) = dock {
        let now = Instant::now();
        let go = with_win(|w| {
            if fin || now.duration_since(w.last_dock).as_millis() >= 150 {
                w.last_dock = now;
                w.dock_pending = false;
                Some(w.app.ddoc.clone())
            } else {
                w.dock_pending = true;
                None
            }
        })
        .flatten();
        match go {
            Some(doc) => crate::ui_dock(&doc),
            None => unsafe {
                SetTimer(hwnd, TIMER_APPLY, 50, None);
            },
        }
        refresh_status();
    }
    for a in actions {
        run_action(hwnd, a);
    }
}

fn run_action(hwnd: HWND, a: Action) {
    match a {
        Action::Close => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        Action::Minimize => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        Action::PickApp(i) => {
            if let Some((name, path)) = pick_app(hwnd) {
                let doc = with_win(|w| {
                    let mut items = w.app.wdoc.launcher_items(i);
                    items.push((name, path));
                    w.app.wdoc.set_launcher_items(i, &items);
                    w.app.wdoc.clone()
                });
                if let Some(d) = doc {
                    crate::ui_widgets(&d);
                }
                invalidate(hwnd);
            }
        }
        Action::PickFolder(i) => {
            if let Some(path) = pick_folder(hwnd) {
                let doc = with_win(|w| {
                    w.app.wdoc.wset(i, "folder", toml::Value::String(path));
                    w.app.wdoc.clone()
                });
                if let Some(d) = doc {
                    crate::ui_widgets(&d);
                }
                invalidate(hwnd);
            }
        }
        Action::DockPickApp => {
            if let Some((name, path)) = pick_app(hwnd) {
                let doc = with_win(|w| {
                    w.app.ddoc.add_app(&name, &path);
                    w.app.ddoc.clone()
                });
                if let Some(d) = doc {
                    crate::ui_dock(&d);
                }
                invalidate(hwnd);
            }
        }
        Action::RestoreTaskbar => {
            crate::dock::restore_taskbar("settings: Show it now");
            refresh_status();
        }
        Action::Opt(danger_ui::optimize::Cmd::DiskPick) => {
            if let Some(p) = pick_folder_titled(hwnd, "Choose a folder to analyze") {
                with_win(|w| w.app.opt.disk_root = p);
                invalidate(hwnd);
            }
        }
        Action::Opt(c) => {
            let build = crate::os_build();
            with_win(|w| crate::optimize::run(c, &mut w.app.opt, hwnd, build));
            invalidate(hwnd);
        }
        Action::RefreshThumbs => regen_thumbs(hwnd),
        Action::CitySearch(q) => city_search(hwnd, q),
        other => {
            crate::ui_action(other);
            refresh_status();
        }
    }
}

fn pick_app(owner: HWND) -> Option<(String, String)> {
    let mut buf = [0u16; 1024];
    let filter = wide("Apps and shortcuts (*.exe;*.lnk)\0*.exe;*.lnk\0All files\0*.*\0\0");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..n]);
    let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
    Some((name, path))
}

fn lp_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let scale = with_win(|w| w.scale).unwrap_or(1.0);
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_win(|w| w.paint(hdc));
            let _ = EndPaint(hwnd, &ps);
            // A paint can also produce requests (rare: animations finishing don't).
            if let Some(outs) = with_win(|w| std::mem::take(&mut w.app.out)) {
                if !outs.is_empty() {
                    run_outs(hwnd, outs);
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            if r.0 as u32 != HTCLIENT {
                return r;
            }
            let (sx, sy) = lp_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            let cap = with_win(|w| w.app.is_caption(pt.x as f32 / w.scale, pt.y as f32 / w.scale)).unwrap_or(false);
            LRESULT(if cap { HTCAPTION as isize } else { HTCLIENT as isize })
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            let need_track = with_win(|w| !w.tracking).unwrap_or(false);
            if need_track {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                with_win(|w| w.tracking = true);
            }
            on_input(hwnd, |i| {
                i.mx = x as f32 / scale;
                i.my = y as f32 / scale;
                i.inside = true;
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE | WM_NCMOUSEMOVE => {
            with_win(|w| w.tracking = false);
            let down = with_win(|w| w.inp.down).unwrap_or(false);
            if !down {
                on_input(hwnd, |i| i.inside = false);
            }
            if msg == WM_NCMOUSEMOVE {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = lp_xy(lp);
            SetCapture(hwnd);
            let _ = SetFocus(hwnd);
            on_input(hwnd, |i| {
                i.mx = x as f32 / scale;
                i.my = y as f32 / scale;
                i.inside = true;
                i.down = true;
                i.pressed = true;
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            let _ = ReleaseCapture();
            on_input(hwnd, |i| {
                i.mx = x as f32 / scale;
                i.my = y as f32 / scale;
                i.down = false;
                i.released = true;
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let down = with_win(|w| w.inp.down).unwrap_or(false);
            if down {
                on_input(hwnd, |i| {
                    i.down = false;
                    i.released = true;
                });
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / 120.0;
            on_input(hwnd, |i| i.wheel += delta);
            LRESULT(0)
        }
        WM_CHAR => {
            let c = wp.0 as u32;
            if c >= 0x20 && c != 0x7F {
                if let Some(ch) = char::from_u32(c) {
                    on_input(hwnd, |i| i.chars.push(ch));
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let key = match vk {
                v if v == VK_BACK.0 => Some(Key::Back),
                v if v == VK_DELETE.0 => Some(Key::Delete),
                v if v == VK_RETURN.0 => Some(Key::Enter),
                v if v == VK_ESCAPE.0 => Some(Key::Esc),
                v if v == VK_LEFT.0 => Some(Key::Left),
                v if v == VK_RIGHT.0 => Some(Key::Right),
                v if v == VK_HOME.0 => Some(Key::Home),
                v if v == VK_END.0 => Some(Key::End),
                v if v == VK_TAB.0 => Some(Key::Tab),
                _ => None,
            };
            if key == Some(Key::Esc) && with_win(|w| w.st.focus.is_none()).unwrap_or(false) {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if let Some(k) = key {
                on_input(hwnd, |i| i.keys.push(k));
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let c = with_win(|w| w.cursor).unwrap_or(Cursor::Arrow);
                let id = match c {
                    Cursor::Arrow => IDC_ARROW,
                    Cursor::Hand => IDC_HAND,
                    Cursor::IBeam => IDC_IBEAM,
                };
                if let Ok(h) = LoadCursorW(None, id) {
                    SetCursor(h);
                }
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_ANIM => {
                    crate::guard::count(crate::guard::C::AnimFrame);
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    with_win(|w| w.anim_timer = false);
                    invalidate(hwnd);
                }
                TIMER_APPLY => {
                    let _ = KillTimer(hwnd, TIMER_APPLY);
                    let (cfg, doc, dd) = with_win(|w| {
                        let c = if w.apply_pending { w.apply_pending = false; w.last_apply = Instant::now(); Some(w.app.cfg.clone()) } else { None };
                        let d = if w.widgets_pending { w.widgets_pending = false; w.last_widgets = Instant::now(); Some(w.app.wdoc.clone()) } else { None };
                        let k = if w.dock_pending { w.dock_pending = false; w.last_dock = Instant::now(); Some(w.app.ddoc.clone()) } else { None };
                        (c, d, k)
                    })
                    .unwrap_or((None, None, None));
                    if let Some(c) = cfg {
                        crate::ui_apply(c, false);
                    }
                    if let Some(d) = doc {
                        crate::ui_widgets(&d);
                    }
                    if let Some(k) = dd {
                        crate::ui_dock(&k);
                    }
                }
                TIMER_STATUS => {
                    // Live numbers on the Performance page (1 s); status elsewhere every 3 s.
                    let (perf, tick, opt) = with_win(|w| {
                        w.status_tick = w.status_tick.wrapping_add(1);
                        (w.app.page == Page::Perf, w.status_tick, w.app.page == Page::Optimize)
                    })
                    .unwrap_or((false, 0, false));
                    let visible = IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool();
                    if visible && opt {
                        crate::guard::count(crate::guard::C::Stats);
                        with_win(|w| crate::optimize::sample(&mut w.opt_sampler, &mut w.app.opt, tick));
                        invalidate(hwnd);
                    }
                    if visible && perf {
                        crate::guard::count(crate::guard::C::Stats);
                        let s = with_win(|w| w.stats.sample()).unwrap_or_default();
                        // the engine writes widgets-perf.txt when asked; we show the last one
                        let wp = if crate::widgets::request_perf() { read_widgets_perf() } else { Vec::new() };
                        with_win(|w| {
                            w.app.stats = s;
                            w.app.widgets_perf = wp;
                        });
                        invalidate(hwnd);
                    }
                    if visible && tick % 3 == 0 {
                        // the dock caches new app icons as it meets them; show them here too
                        let m = dock_icons_mtime();
                        let changed = with_win(|w| w.icons_mtime != m).unwrap_or(false);
                        if changed {
                            let icons = load_dock_icons();
                            with_win(|w| {
                                w.icons_mtime = m;
                                w.app.dock_icons = icons;
                            });
                        }
                        refresh_status();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_THUMBS => {
            THUMB_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
            let t = load_thumbs();
            with_win(|w| w.app.thumbs = t);
            invalidate(hwnd);
            LRESULT(0)
        }
        crate::optimize::WM_APP_OPT => {
            with_win(|w| crate::optimize::drain(&mut w.app.opt));
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_APP_CITY => {
            if let Some(res) = CITY.lock().unwrap_or_else(|e| e.into_inner()).take() {
                with_win(|w| w.app.city_results.1 = res);
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let dpi = (wp.0 & 0xFFFF) as u32;
            let s = dpi.max(96) as f32 / 96.0;
            let (pw, ph) = ((W * s).round() as i32, (H * s).round() as i32);
            with_win(|w| {
                w.scale = s;
                w.pw = pw;
                w.ph = ph;
                w.cv.resize(pw as u32, ph as u32, s);
                w.make_dib();
            });
            let _ = SetWindowPos(hwnd, None, r.left, r.top, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE);
            round_window(hwnd, pw, ph, s);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_STATUS);
            let _ = KillTimer(hwnd, TIMER_ANIM);
            let _ = KillTimer(hwnd, TIMER_APPLY);
            // Flush a pending live change so it is saved.
            let pending = with_win(|w| (w.apply_pending || true).then(|| w.app.cfg.clone())).flatten();
            let wpend = with_win(|w| w.widgets_pending.then(|| w.app.wdoc.clone())).flatten();
            let dpend = with_win(|w| w.dock_pending.then(|| w.app.ddoc.clone())).flatten();
            let win = WIN.with(|w| w.borrow_mut().take());
            if let Some(mut w) = win {
                w.free_dib();
            }
            if let Some(c) = pending {
                crate::ui_apply(c, true);
            }
            if let Some(d) = wpend {
                crate::ui_widgets(&d);
            }
            if let Some(d) = dpend {
                crate::ui_dock(&d);
            }
            hlog!("settings window closed");
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
