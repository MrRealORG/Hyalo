//! Windows engine for DangerOS-Widgets.exe (v0.5).
//!
//! One process, one UI thread, one message loop for every widget. Nothing runs per frame:
//! a widget is re-rendered only when its content key changes (clock minute, new stats sample,
//! media change, hover...), and only if its monitor is not covered by a maximised/full-screen
//! window (and the session is unlocked with the display on).
//!
//! Renderers:
//!   * "glass" (default): layered windows with per-pixel alpha. The wallpaper of each monitor is
//!     blurred once into a cache (`wallpaper.rs` + `glass.rs`); each widget composes its glass
//!     base from that cache on the CPU when it moves/resizes/changes theme, then Direct2D draws
//!     the content in software, and UpdateLayeredWindow presents it. Smooth corners and the
//!     shadow live in the same bitmap.
//!   * "live": the v0.4 path - DWM accent (acrylic/blur) + window region + shadow window.

pub mod cfgio;
pub mod d2d;
pub mod edit;
pub mod extra;
pub mod guard;
pub mod log;
pub mod media;
pub mod net;
pub mod surface;
pub mod sys;
pub mod wallpaper;
pub mod widget;

use crate::model::{Config, Data, Kind, LocalTime, WeatherInfo};
use crate::ui::{Preset, Theme};
use crate::{wlog, wlog_once};
use std::collections::HashMap;
use widget::Widget;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemInformation::{GetLocalTime, OSVERSIONINFOW};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub use cfgio::wide;

pub const WM_APP_MEDIA: u32 = WM_APP + 1;
pub const WM_APP_WEATHER: u32 = WM_APP + 2;
pub const WM_APP_BRIGHT: u32 = WM_APP + 3;
const WM_CLIPBOARDUPDATE_: u32 = 0x031D;

pub const T_CLOCK: usize = 1;
pub const T_STATS: usize = 2;
pub const T_WEATHER: usize = 3;
pub const T_RELOAD: usize = 4;
pub const T_REBUILD: usize = 5;
pub const T_WEATHER_RETRY: usize = 6;
pub const T_REPAINT: usize = 7;
pub const T_WATCHDOG: usize = 8;
pub const T_MEDIA: usize = 9;
pub const T_SLOW: usize = 10; // battery / drives / volume
pub const T_TIMER: usize = 11; // a running countdown timer / pomodoro (1 s)
pub const T_PHOTO: usize = 12;
pub const T_MEDIA_PROG: usize = 13; // progress bar while playing (2 s)
pub const T_ANIM: usize = 14; // hover lift (16 ms, <= 200 ms)
pub const T_DRAG: usize = 15; // glass refresh while dragging (100 ms)
pub const T_COVER: usize = 16; // coverage poll while something covers a monitor (3 s)
pub const T_COVER_CHECK: usize = 17; // debounced coverage check after a window event
pub const T_WALLPAPER: usize = 18; // debounced wallpaper/display rebuild

const WEATHER_MS: u32 = 30 * 60 * 1000;
const WEATHER_RETRY_MS: u32 = 5 * 60 * 1000;

// --- undocumented accent API (Live-blur mode; same values as danger_glass.dll) ----------------
#[repr(C)]
pub struct AccentPolicy {
    pub state: i32,
    pub flags: i32,
    pub color: u32, // 0xAABBGGRR
    pub anim: i32,
}
#[repr(C)]
pub struct WcaData {
    pub attrib: i32,
    pub data: *mut core::ffi::c_void,
    pub size: usize,
}
pub type SwcaFn = unsafe extern "system" fn(HWND, *mut WcaData) -> BOOL;

#[derive(Default, Clone)]
pub struct Perf {
    pub renders: u64,
    pub render_ms_total: f64,
    pub render_ms_max: f64,
    pub render_ms_last: f64,
    pub bases: u64,
    pub base_ms_total: f64,
    pub wallpaper_ms: f64,
    pub skipped_covered: u64,
}

#[derive(Default, Clone, Copy)]
pub struct TimerRt {
    pub running: bool,
    pub end: Option<std::time::Instant>,
    pub remaining_s: u32,
    pub total_s: u32,
    pub on_break: bool,
    pub done: u32,
}

pub struct App {
    pub cfg: Config,
    pub cfg_text: String,
    pub theme: Theme,
    pub theme_epoch: u64,
    pub widgets: Vec<Widget>,
    pub ctl: HWND,
    pub shared: d2d::Shared,
    pub data: Data,
    pub sampler: sys::Sampler,
    pub net: sys::NetSampler,
    pub audio: Option<sys::Audio>,
    pub zones_db: Option<sys::Zones>,
    pub edit: bool,
    pub locked: bool,
    pub display_off: bool,
    pub media_started: bool,
    pub media_ok: bool,
    pub weather: HashMap<String, WeatherInfo>,
    pub owner: HWND,
    pub owner_mode: bool,
    pub win11: bool,
    pub build: u32,
    pub quitting: bool,
    pub rebuilding: bool,
    pub taskbar_created: u32,
    pub swca: Option<SwcaFn>,
    pub pin_bottom: bool,
    pub watchdog: guard::Watchdog,
    pub media_last: Option<std::time::Instant>,
    /// Blur cache per monitor and a generation counter (bumped on rebuild).
    pub mons: Vec<wallpaper::MonMap>,
    pub wp_epoch: u64,
    /// Monitors (by index into `mons`) covered by a maximised / full-screen window.
    pub covered: Vec<bool>,
    pub art: Option<(u32, crate::glass::Image)>,
    pub timers: HashMap<usize, TimerRt>,
    pub slow_tick: u32,
    pub perf: Perf,
    pub ed: edit::EditState,
    pub glass_mode: bool,
    /// v0.6 sources (lazy).
    pub screentime: Option<extra::ScreenTimer>,
    pub clip: extra::ClipHistory,
    pub bright: Option<extra::Brightness>,
    pub calcs: HashMap<usize, crate::calc::Calc>,
    /// Dominant wallpaper colours per monitor.
    pub palettes: Vec<Vec<u32>>,
    /// A widget just added from the gallery (kind, x, y): it springs in when created.
    pub appear: Option<(Kind, i32, i32)>,
    pub anim_last: Option<std::time::Instant>,
    pub jiggle_t: f32,
}

static mut APP: Option<Box<App>> = None;

#[allow(static_mut_refs)]
pub fn app() -> Option<&'static mut App> {
    unsafe { APP.as_deref_mut() }
}

// ---------------------------------------------------------------------------------------------

fn os_build() -> (u32, u32) {
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return (10, 0) };
        let Some(f) = GetProcAddress(ntdll, windows::core::s!("RtlGetVersion")) else { return (10, 0) };
        let f: unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32 = std::mem::transmute(f);
        let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        f(&mut v);
        (v.dwMajorVersion, v.dwBuildNumber)
    }
}

pub fn now() -> LocalTime {
    let t = unsafe { GetLocalTime() };
    LocalTime { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32, weekday: t.wDayOfWeek as u32, hour: t.wHour as u32, minute: t.wMinute as u32, second: t.wSecond as u32 }
}

pub fn theme_for(cfg: &Config, preset_override: &str, live: bool) -> Theme {
    let dark_mode = !sys::apps_light_theme();
    let p = if preset_override.trim().is_empty() { cfg.preset.as_str() } else { preset_override };
    let preset = Preset::parse(p, dark_mode);
    let accent = if preset == Preset::Accent { wallpaper::system_accent().unwrap_or(cfg.accent_rgb()) } else { cfg.accent_rgb() };
    let mut t = Theme::new(preset, accent, cfg.tint_rgb(), cfg.opacity, cfg.corner_radius);
    t.live = live;
    t
}

pub fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The window that hosts the desktop icons: Progman normally, or a WorkerW when a wallpaper
/// engine (or Windows' slideshow) has split it off.
pub fn find_desktop_owner() -> HWND {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
        if !progman.is_invalid() && FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null()).map(|h| !h.is_invalid()).unwrap_or(false) {
            return progman;
        }
        let mut found = HWND::default();
        unsafe extern "system" fn enum_cb(h: HWND, lp: LPARAM) -> BOOL {
            let out = lp.0 as *mut HWND;
            if FindWindowExW(h, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null()).map(|d| !d.is_invalid()).unwrap_or(false) {
                *out = h;
                return FALSE;
            }
            TRUE
        }
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut found as *mut HWND as isize));
        if !found.is_invalid() {
            found
        } else {
            progman
        }
    }
}

pub fn hinst() -> HINSTANCE {
    unsafe { GetModuleHandleW(PCWSTR::null()).map(|m| HINSTANCE(m.0)).unwrap_or_default() }
}

fn register_classes() {
    unsafe {
        let hi = hinst();
        let cursor = LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default();
        for (name, proc_, style) in [
            (w!("DangerOSWidget"), Some(widget::widget_wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), CS_DBLCLKS),
            (w!("DangerOSWidgetShadow"), Some(widget::shadow_wndproc as _), WNDCLASS_STYLES(0)),
            (w!("DangerOSWidgetsCtl"), Some(ctl_wndproc as _), WNDCLASS_STYLES(0)),
            (w!("DangerOSNoteEdit"), Some(edit::note_wndproc as _), WNDCLASS_STYLES(0)),
            (w!("DangerOSEditChrome"), Some(edit::chrome_wndproc as _), WNDCLASS_STYLES(0)),
        ] {
            let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, style, lpfnWndProc: proc_, hInstance: hi, hCursor: cursor, lpszClassName: name, ..Default::default() };
            if RegisterClassExW(&wc) == 0 {
                wlog!("RegisterClassExW failed for a window class: {:?}", GetLastError());
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Coverage (pause while the desktop is hidden)
// ---------------------------------------------------------------------------------------------

/// Which monitors are fully covered by a visible, non-minimised, non-cloaked window (a
/// maximised or full-screen app). Cheap: one EnumWindows pass.
pub fn compute_covered(a: &App) -> Vec<bool> {
    let n = a.mons.len();
    if a.locked || a.display_off {
        return vec![true; n];
    }
    if !a.cfg.pause_when_covered {
        return vec![false; n];
    }
    struct Ctx {
        mons: Vec<RECT>,
        cov: Vec<bool>,
        pid: u32,
    }
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let c = &mut *(lp.0 as *mut Ctx);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return TRUE;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return TRUE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == c.pid {
            return TRUE;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok() && cloaked != 0 {
            return TRUE;
        }
        let cls = class_name(h);
        if cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd" {
            return TRUE;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return TRUE;
        }
        let zoomed = IsZoomed(h).as_bool();
        for (i, m) in c.mons.iter().enumerate() {
            let covers = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
            if covers || (zoomed && r.left < m.right && r.right > m.left && r.top < m.bottom && r.bottom > m.top && (r.right - r.left) >= (m.right - m.left)) {
                c.cov[i] = true;
            }
        }
        TRUE
    }
    let mut ctx = Ctx { mons: a.mons.iter().map(|m| m.work).collect(), cov: vec![false; n], pid: unsafe { GetCurrentProcessId() } };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.cov
}

/// Re-evaluates coverage; repaints widgets on monitors that were just uncovered.
pub fn update_covered(a: &mut App) {
    let cov = compute_covered(a);
    if cov == a.covered {
        return;
    }
    let was = std::mem::replace(&mut a.covered, cov);
    let any = a.covered.iter().any(|c| *c);
    wlog_once!("cover_first", "coverage: first change, covered monitors {:?}", a.covered);
    unsafe {
        if any {
            SetTimer(a.ctl, T_COVER, 3000, None);
        } else {
            let _ = KillTimer(a.ctl, T_COVER);
        }
    }
    let uncovered: Vec<usize> = (0..a.covered.len()).filter(|i| was.get(*i).copied().unwrap_or(false) && !a.covered[*i]).collect();
    if !uncovered.is_empty() {
        // catch up: fresh data, then render anything that went stale
        a.data.now = now();
        refresh_zones(a);
        schedule_timers(a);
        widget::refresh_all(a);
    } else {
        schedule_timers(a);
    }
}

pub fn mon_covered(a: &App, mon: usize) -> bool {
    a.locked || a.display_off || a.covered.get(mon).copied().unwrap_or(false)
}

fn any_visible(a: &App, f: impl Fn(&Widget) -> bool) -> bool {
    a.widgets.iter().any(|w| f(w) && !mon_covered(a, w.mon))
}

// ---------------------------------------------------------------------------------------------
// Data refresh
// ---------------------------------------------------------------------------------------------

pub fn refresh_zones(a: &mut App) {
    if !a.widgets.iter().any(|w| w.kind == Kind::WorldClock) {
        return;
    }
    if a.zones_db.is_none() {
        a.zones_db = Some(sys::Zones::load());
    }
}

pub fn rebuild_wallpaper(a: &mut App) {
    if !a.glass_mode {
        a.mons = wallpaper::monitors()
            .into_iter()
            .map(|m| wallpaper::MonMap { rect: m.rect, work: m.work, name: m.name, map: crate::glass::BlurMap::solid([0.0; 3], (0.0, 0.0, 8.0, 8.0)), dpi: m.dpi })
            .collect();
    } else {
        let (maps, ms) = wallpaper::build(a.shared.wic.as_ref());
        a.mons = maps;
        a.perf.wallpaper_ms = ms;
        wlog!("wallpaper blur cache built for {} monitor(s) in {:.1} ms", a.mons.len(), ms);
    }
    a.wp_epoch += 1;
    a.palettes = if a.widgets.iter().any(|w| w.kind == Kind::Palette) || a.cfg.widgets.iter().any(|w| w.kind == "palette") { a.mons.iter().map(|m| crate::glass::palette(&m.map, 5)).collect() } else { Vec::new() };
    a.covered = vec![false; a.mons.len()];
    a.covered = compute_covered(a);
    if a.covered.iter().any(|c| *c) {
        unsafe { SetTimer(a.ctl, T_COVER, 3000, None) };
    }
}

pub fn any(a: &App, f: impl Fn(&Widget) -> bool) -> bool {
    a.widgets.iter().any(f)
}

fn arm_clock(a: &App) {
    unsafe {
        let need = any_visible(a, |w| matches!(w.kind, Kind::Clock | Kind::Date | Kind::Calendar | Kind::Countdown | Kind::WorldClock | Kind::Quote | Kind::Weather | Kind::Moon | Kind::Sun | Kind::Uptime)) || a.screentime.is_some();
        if !need {
            let _ = KillTimer(a.ctl, T_CLOCK);
            return;
        }
        let secs = any_visible(a, |w| crate::ui::ticks_seconds(&w.cfg));
        let t = GetLocalTime();
        let ms = t.wMilliseconds as u32;
        let delay = if secs { 1000 - ms } else { (59 - t.wSecond.min(59) as u32) * 1000 + (1000 - ms) };
        SetTimer(a.ctl, T_CLOCK, delay + 15, None);
    }
}

pub fn schedule_timers(a: &mut App) {
    a.data.now = now();
    arm_clock(a);
    unsafe {
        let fast = any_visible(a, |w| matches!(w.kind, Kind::SysStats | Kind::SysGraph | Kind::Network));
        if fast {
            if a.data.stats.ram_total_gb == 0.0 && any(a, |w| matches!(w.kind, Kind::SysStats | Kind::SysGraph)) {
                a.data.stats = a.sampler.sample(&a.data.stats);
            }
            SetTimer(a.ctl, T_STATS, 2000, None);
        } else {
            let _ = KillTimer(a.ctl, T_STATS);
        }
        if any(a, |w| w.kind == Kind::Weather || w.kind == Kind::Sun) {
            SetTimer(a.ctl, T_WEATHER, WEATHER_MS, None);
        } else {
            let _ = KillTimer(a.ctl, T_WEATHER);
        }
        if any_visible(a, |w| matches!(w.kind, Kind::Battery | Kind::Disks | Kind::Toggles | Kind::RecycleBin | Kind::Sliders) || (w.kind == Kind::Clock && w.cfg.size == crate::model::Size::Large)) {
            SetTimer(a.ctl, T_SLOW, 10_000, None);
        } else {
            let _ = KillTimer(a.ctl, T_SLOW);
        }
        if a.timers.values().any(|t| t.running) {
            SetTimer(a.ctl, T_TIMER, 1000, None);
        } else {
            let _ = KillTimer(a.ctl, T_TIMER);
        }
        let photo_min = a.widgets.iter().filter(|w| w.kind == Kind::Photo).map(|w| w.cfg.interval).min();
        match photo_min {
            Some(m) => {
                SetTimer(a.ctl, T_PHOTO, m.max(1) * 60_000, None);
            }
            None => {
                let _ = KillTimer(a.ctl, T_PHOTO);
            }
        }
        if a.data.media.playing && a.data.media.dur_s > 0.0 && any_visible(a, |w| w.kind == Kind::Media) {
            SetTimer(a.ctl, T_MEDIA_PROG, 2000, None);
        } else {
            let _ = KillTimer(a.ctl, T_MEDIA_PROG);
        }
    }
}

/// One-off reads for sources that only some widgets need (lazy).
pub fn prime_sources(a: &mut App) {
    a.data.utc_offset_min = extra::utc_offset_min();
    a.data.stats.uptime_h = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } as f32 / 3.6e6;
    if any(a, |w| w.kind == Kind::RecycleBin) {
        a.data.recycle = extra::recycle();
    }
    if any(a, |w| w.kind == Kind::Sliders) {
        if a.audio.is_none() {
            a.audio = Some(sys::Audio::new());
        }
        a.data.volume = a.audio.as_ref().map(|x| x.read()).unwrap_or_default();
        if a.bright.is_none() {
            a.bright = Some(extra::Brightness::start(a.ctl.0 as isize, WM_APP_BRIGHT));
        }
        if let Some(b) = a.bright.as_ref() {
            b.read();
        }
    }
    if any(a, |w| w.kind == Kind::ScreenTime) {
        if a.screentime.is_none() {
            let n = now();
            let mut st = extra::ScreenTimer::new((n.year, n.month, n.day));
            st.foreground(unsafe { GetForegroundWindow() }, (n.year, n.month, n.day), n.hour);
            a.screentime = Some(st);
            wlog!("screen time: tracking foreground apps");
        }
    } else if let Some(mut st) = a.screentime.take() {
        st.save();
    }
    widget::update_clip_listener(a);
    if any(a, |w| w.kind == Kind::Palette) && a.palettes.is_empty() {
        a.palettes = a.mons.iter().map(|m| crate::glass::palette(&m.map, 5)).collect();
    }
    if any(a, |w| w.kind == Kind::Battery || (w.kind == Kind::Clock && w.cfg.size == crate::model::Size::Large)) {
        a.data.battery = sys::battery();
    }
    if any(a, |w| w.kind == Kind::Disks) && a.data.disks.is_empty() {
        a.data.disks = sys::disks();
    }
    if any(a, |w| w.kind == Kind::Network) && !a.data.net.ok {
        a.data.net = a.net.sample(&a.data.net);
    }
    if any(a, |w| w.kind == Kind::Toggles) {
        if a.audio.is_none() {
            a.audio = Some(sys::Audio::new());
        }
        a.data.volume = a.audio.as_ref().map(|x| x.read()).unwrap_or_default();
    }
    a.data.dark_mode = !sys::apps_light_theme();
    refresh_zones(a);
    // Media: WinRT is only loaded when a Now Playing widget exists.
    if !a.media_started && any(a, |w| w.kind == Kind::Media) {
        a.media_started = true;
        a.media_ok = media::start(a.ctl.0 as isize, WM_APP_MEDIA);
        a.data.media.available = a.media_ok;
        wlog!("media: session manager {}", if a.media_ok { "requested" } else { "unavailable" });
    }
}

pub fn fetch_weather(a: &mut App, force: bool) {
    let mut keys: Vec<(String, String)> = Vec::new();
    for w in a.widgets.iter().filter(|w| w.kind == Kind::Weather || w.kind == Kind::Sun) {
        let k = (w.cfg.city.clone(), w.cfg.units.clone());
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    for (city, units) in keys {
        let key = net::key(&city, &units);
        if force || !a.weather.contains_key(&key) {
            a.weather.entry(key).or_insert_with(|| WeatherInfo { city: if crate::weather::is_auto(&city) { String::new() } else { city.clone() }, ..Default::default() });
            net::spawn(city, units, a.ctl.0 as isize, WM_APP_WEATHER);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------------------------

pub fn apply_config(a: &mut App, cfg: Config, text: String) {
    let glass_mode = cfg.renderer != "live";
    let mode_changed = glass_mode != a.glass_mode;
    let theme_changed = mode_changed || cfg.preset != a.cfg.preset || cfg.accent != a.cfg.accent || cfg.tint != a.cfg.tint || cfg.opacity != a.cfg.opacity || cfg.corner_radius != a.cfg.corner_radius || cfg.live_material != a.cfg.live_material;
    a.cfg = cfg;
    a.cfg_text = text;
    a.glass_mode = glass_mode;
    a.theme = theme_for(&a.cfg, "", !glass_mode);
    if theme_changed {
        a.theme_epoch += 1;
    }
    if mode_changed || a.mons.is_empty() {
        rebuild_wallpaper(a);
    }
    let mut old: Vec<Option<Widget>> = std::mem::take(&mut a.widgets).into_iter().map(Some).collect();
    let mut next: Vec<Widget> = Vec::new();
    if a.cfg.enabled {
        for (i, wc) in a.cfg.widgets.clone().into_iter().enumerate() {
            let Some(kind) = Kind::parse(&wc.kind) else { continue };
            if !wc.visible || (kind == Kind::Media && a.media_started && !a.media_ok) {
                continue;
            }
            // reuse the window that showed this widget: same index and kind, or (after an add /
            // remove shifted the indices) same kind at the same place
            let reuse = if mode_changed {
                None
            } else {
                let pos = old
                    .iter()
                    .position(|o| o.as_ref().map(|w| w.idx == i && w.kind == kind).unwrap_or(false))
                    .or_else(|| old.iter().position(|o| o.as_ref().map(|w| w.kind == kind && w.cfg.size == wc.size && (w.cfg.x - wc.x).abs() <= 2 && (w.cfg.y - wc.y).abs() <= 2).unwrap_or(false)));
                pos.and_then(|p| old[p].take()).map(|mut w| {
                    w.idx = i;
                    w
                })
            };
            match reuse {
                Some(mut wd) => {
                    widget::update_cfg(a, &mut wd, wc, theme_changed);
                    next.push(wd);
                }
                None => {
                    if let Some(wd) = widget::create(a, i, wc, kind) {
                        next.push(wd);
                    }
                }
            }
        }
    }
    // Release any active mouse capture / drag state so changing settings never leaves a widget stuck
    unsafe {
        let _ = ReleaseCapture();
    }
    for w in &mut next {
        w.drag = None;
        w.slider_drag = None;
    }
    a.rebuilding = true;
    for o in old.into_iter().flatten() {
        widget::destroy(a, o);
    }
    a.rebuilding = false;
    a.widgets = next;
    prime_sources(a);
    schedule_timers(a);
    fetch_weather(a, false);
    // Force-repaint updated widgets even when the Settings window covers the desktop
    for i in 0..a.widgets.len() {
        widget::render(a, i, true);
    }
    if a.edit {
        edit::update_chrome(a);
    }
    wlog!("config applied: enabled={} renderer={} preset={} widgets shown={}", a.cfg.enabled, a.cfg.renderer, a.cfg.preset, a.widgets.len());
}

pub fn rebuild_all(a: &mut App) {
    a.owner = find_desktop_owner();
    a.owner_mode = !a.pin_bottom && !a.owner.is_invalid();
    let old = std::mem::take(&mut a.widgets);
    a.rebuilding = true;
    for w in old {
        widget::destroy(a, w);
    }
    a.rebuilding = false;
    rebuild_wallpaper(a);
    let (c, t) = (a.cfg.clone(), a.cfg_text.clone());
    apply_config(a, c, t);
}

pub fn reload(a: &mut App) {
    let text = std::fs::read_to_string(cfgio::config_path()).unwrap_or_default();
    let text = text.trim_start_matches('\u{feff}').to_string();
    if text == a.cfg_text {
        return;
    }
    match Config::parse(&text) {
        Ok(c) => {
            wlog!("widgets.toml changed, reloading");
            apply_config(a, c, text);
        }
        Err(e) => wlog!("widgets.toml parse error (keeping previous settings): {}", e.replace('\n', " | ")),
    }
}

/// Writes keys of widget `idx` and keeps the in-memory copy in sync (no full reload).
pub fn save_keys(a: &mut App, idx: usize, set: &[(&str, toml_edit::Value)]) {
    if let Some(text) = cfgio::save_widget_keys(idx, set) {
        if let Ok(c) = Config::parse(&text) {
            a.cfg = c;
        }
        a.cfg_text = text;
    }
}

/// Applies a new file text immediately (after add/remove from the desktop).
pub fn apply_text(a: &mut App, text: Option<String>) {
    if let Some(text) = text {
        if let Ok(c) = Config::parse(&text) {
            apply_config(a, c, text);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Perf readout for the settings app
// ---------------------------------------------------------------------------------------------

fn write_perf(a: &App) {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
    }
    let p = &a.perf;
    let avg = if p.renders > 0 { p.render_ms_total / p.renders as f64 } else { 0.0 };
    let bavg = if p.bases > 0 { p.base_ms_total / p.bases as f64 } else { 0.0 };
    let s = format!(
        "renderer={}\nwidgets={}\nrenders={}\navg_render_ms={:.2}\nmax_render_ms={:.2}\nlast_render_ms={:.2}\nglass_bases={}\navg_base_ms={:.2}\nwallpaper_ms={:.1}\nskipped_covered={}\ncovered_monitors={}\ncpu_pct={:.2}\nworking_set_mb={:.1}\nprivate_mb={:.1}\n",
        if a.glass_mode { "glass" } else { "live" },
        a.widgets.len(),
        p.renders,
        avg,
        p.render_ms_max,
        p.render_ms_last,
        p.bases,
        bavg,
        p.wallpaper_ms,
        p.skipped_covered,
        a.covered.iter().filter(|c| **c).count(),
        a.watchdog.last_pct,
        pmc.WorkingSetSize as f64 / 1048576.0,
        pmc.PagefileUsage as f64 / 1048576.0
    );
    let _ = std::fs::write(log::dir().join("widgets-perf.txt"), s);
}

// ---------------------------------------------------------------------------------------------
// Controller window
// ---------------------------------------------------------------------------------------------

unsafe extern "system" fn ctl_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    if msg == a.taskbar_created && msg != 0 {
        wlog!("Explorer restarted (TaskbarCreated); re-pinning widgets");
        SetTimer(hwnd, T_REBUILD, 1500, None);
        return LRESULT(0);
    }
    match msg {
        WM_TIMER => {
            guard::count(if wp.0 == T_ANIM { guard::C::Anim } else { guard::C::Timer });
            match wp.0 {
                T_REPAINT => {
                    let _ = KillTimer(hwnd, T_REPAINT);
                    widget::refresh_all(a);
                }
                T_WATCHDOG => {
                    let edit = a.edit;
                    a.watchdog.tick(!edit);
                }
                T_MEDIA => {
                    let _ = KillTimer(hwnd, T_MEDIA);
                    media_changed(a);
                }
                T_CLOCK => {
                    update_covered(a);
                    a.data.now = now();
                    if a.data.now.second < 2 || !any_visible(a, |w| crate::ui::ticks_seconds(&w.cfg)) {
                        // once a minute
                        a.data.stats.uptime_h = windows::Win32::System::SystemInformation::GetTickCount64() as f32 / 3.6e6;
                        a.data.utc_offset_min = extra::utc_offset_min();
                        let n = a.data.now;
                        if let Some(st) = a.screentime.as_mut() {
                            st.tick((n.year, n.month, n.day), n.hour);
                        }
                    }
                    widget::refresh_all(a);
                    arm_clock(a);
                }
                T_STATS => {
                    update_covered(a);
                    if any_visible(a, |w| w.kind == Kind::SysStats) {
                        a.data.stats = a.sampler.sample(&a.data.stats);
                    }
                    if any_visible(a, |w| w.kind == Kind::Network || w.kind == Kind::SysGraph) {
                        a.data.net = a.net.sample(&a.data.net);
                    }
                    if any_visible(a, |w| w.kind == Kind::SysGraph) && !any_visible(a, |w| w.kind == Kind::SysStats) {
                        a.data.stats = a.sampler.sample(&a.data.stats);
                    }
                    widget::refresh_all(a);
                }
                T_SLOW => {
                    a.slow_tick = a.slow_tick.wrapping_add(1);
                    if any_visible(a, |w| w.kind == Kind::Battery) && a.slow_tick % 3 == 0 {
                        a.data.battery = sys::battery();
                    }
                    if any_visible(a, |w| w.kind == Kind::Disks) && a.slow_tick % 6 == 0 {
                        a.data.disks = sys::disks();
                    }
                    if any_visible(a, |w| w.kind == Kind::Toggles || w.kind == Kind::Sliders) {
                        a.data.volume = a.audio.as_ref().map(|x| x.read()).unwrap_or_default();
                    }
                    if any_visible(a, |w| w.kind == Kind::Battery || (w.kind == Kind::Clock && w.cfg.size == crate::model::Size::Large)) && a.slow_tick % 3 == 1 {
                        a.data.battery = sys::battery();
                    }
                    if any_visible(a, |w| w.kind == Kind::RecycleBin) && a.slow_tick % 3 == 2 {
                        a.data.recycle = extra::recycle();
                    }
                    if any_visible(a, |w| w.kind == Kind::Sliders) && a.slow_tick % 3 == 0 {
                        if let Some(b) = a.bright.as_ref() {
                            b.read();
                        }
                    }
                    widget::refresh_all(a);
                }
                T_TIMER => {
                    widget::tick_timers(a);
                    widget::refresh_all(a);
                }
                T_PHOTO => {
                    for i in 0..a.widgets.len() {
                        if a.widgets[i].kind == Kind::Photo && !mon_covered(a, a.widgets[i].mon) {
                            widget::photo_next(a, i);
                        }
                    }
                }
                T_MEDIA_PROG => widget::refresh_all(a),
                T_ANIM => widget::anim_tick(a),
                T_DRAG => widget::drag_tick(a),
                T_COVER => update_covered(a),
                T_COVER_CHECK => {
                    let _ = KillTimer(hwnd, T_COVER_CHECK);
                    update_covered(a);
                }
                T_WALLPAPER => {
                    let _ = KillTimer(hwnd, T_WALLPAPER);
                    rebuild_wallpaper(a);
                    for i in 0..a.widgets.len() {
                        widget::relayout(a, i);
                    }
                    widget::refresh_all(a);
                }
                T_WEATHER => fetch_weather(a, true),
                T_WEATHER_RETRY => {
                    let _ = KillTimer(hwnd, T_WEATHER_RETRY);
                    fetch_weather(a, true);
                }
                T_RELOAD => {
                    let _ = KillTimer(hwnd, T_RELOAD);
                    guard::count(guard::C::Reload);
                    reload(a);
                }
                T_REBUILD => {
                    let _ = KillTimer(hwnd, T_REBUILD);
                    rebuild_all(a);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_MEDIA => {
            guard::count(guard::C::Media);
            if guard::SLOW_MEDIA.load(std::sync::atomic::Ordering::Relaxed) && a.media_last.map(|t| t.elapsed().as_millis() < 1000).unwrap_or(false) {
                SetTimer(hwnd, T_MEDIA, 1000, None);
                return LRESULT(0);
            }
            media_changed(a);
            LRESULT(0)
        }
        WM_APP_BRIGHT => {
            let b = extra::BRIGHT.lock().ok().and_then(|g| *g);
            if b.map(|v| (v * 100.0).round()) != a.data.brightness.map(|v| (v * 100.0).round()) || b.is_none() != a.data.brightness.is_none() {
                a.data.brightness = b;
                widget::refresh_kind(a, Kind::Sliders);
            }
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE_ => {
            let ctl = a.ctl;
            if a.clip.update(ctl) {
                widget::refresh_kind(a, Kind::Clipboard);
            }
            LRESULT(0)
        }
        WM_APP_WEATHER => {
            let res: Vec<_> = net::RESULTS.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
            let mut failed = false;
            for (k, w) in res {
                if !w.ok {
                    failed = true;
                    if a.weather.get(&k).map(|o| o.ok).unwrap_or(false) {
                        continue; // keep the last good reading
                    }
                }
                a.weather.insert(k, w);
            }
            if failed {
                SetTimer(hwnd, T_WEATHER_RETRY, WEATHER_RETRY_MS, None);
            }
            widget::refresh_all(a);
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            match wp.0 as u32 {
                0x7 /* WTS_SESSION_LOCK */ => {
                    a.locked = true;
                    let h = a.data.now.hour;
                    if let Some(st) = a.screentime.as_mut() {
                        st.set_paused(true, h);
                    }
                    update_covered(a);
                }
                0x8 /* WTS_SESSION_UNLOCK */ => {
                    a.locked = false;
                    let h = now().hour;
                    if let Some(st) = a.screentime.as_mut() {
                        st.set_paused(false, h);
                    }
                    update_covered(a);
                    widget::refresh_all(a);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            match wp.0 as u32 {
                PBT_APMRESUMEAUTOMATIC => {
                    schedule_timers(a);
                    widget::refresh_all(a);
                    SetTimer(hwnd, T_WEATHER_RETRY, 15000, None);
                }
                PBT_APMPOWERSTATUSCHANGE => {
                    if any(a, |w| w.kind == Kind::Battery) {
                        a.data.battery = sys::battery();
                        widget::refresh_all(a);
                    }
                }
                PBT_POWERSETTINGCHANGE => {
                    let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                    if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE && s.DataLength >= 1 {
                        let state = s.Data[0];
                        let off = state == 0;
                        if off != a.display_off {
                            a.display_off = off;
                            let h = now().hour;
                            if let Some(st) = a.screentime.as_mut() {
                                st.set_paused(off || a.locked, h);
                            }
                            update_covered(a);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE => {
            if wp.0 as u32 == SPI_SETDESKWALLPAPER.0 && a.glass_mode {
                SetTimer(hwnd, T_WALLPAPER, 800, None);
            }
            // Light/dark switch, accent change
            let dark = !sys::apps_light_theme();
            if dark != a.data.dark_mode {
                a.data.dark_mode = dark;
                let t = theme_for(&a.cfg, "", !a.glass_mode);
                a.theme = t;
                a.theme_epoch += 1;
                widget::refresh_all(a);
            } else if a.cfg.preset == "accent" {
                a.theme = theme_for(&a.cfg, "", !a.glass_mode);
                a.theme_epoch += 1;
                widget::refresh_all(a);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DISPLAYCHANGE => {
            SetTimer(hwnd, T_REBUILD, 1000, None);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn media_changed(a: &mut App) {
    a.media_last = Some(std::time::Instant::now());
    let info = media::INFO.lock().map(|g| g.clone()).unwrap_or_default();
    if info.art_id != a.art.as_ref().map(|x| x.0).unwrap_or(0) {
        a.art = media::ART.lock().ok().and_then(|g| g.clone());
    }
    let was_playing = a.data.media.playing;
    a.data.media = info;
    if was_playing != a.data.media.playing {
        schedule_timers(a);
    }
    widget::refresh_all(a);
}

unsafe extern "system" fn win_event(_h: HWINEVENTHOOK, ev: u32, hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
    let Some(a) = app() else { return };
    // Safety net for "show desktop": if the shell hid or minimised our windows, bring them back.
    if ev == EVENT_SYSTEM_FOREGROUND {
        if let Some(st) = a.screentime.as_mut() {
            let n = now();
            st.foreground(hwnd, (n.year, n.month, n.day), n.hour);
        }
        let cls = class_name(hwnd);
        if cls == "WorkerW" || cls == "Progman" {
            let mut fixed = false;
            for w in &a.widgets {
                if !IsWindowVisible(w.hwnd).as_bool() || IsIconic(w.hwnd).as_bool() {
                    let _ = ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
                    if !w.shadow.is_invalid() {
                        let _ = ShowWindow(w.shadow, SW_SHOWNOACTIVATE);
                    }
                    fixed = true;
                }
            }
            if fixed {
                guard::count(guard::C::ShowFix);
                wlog_once!("showdesktop_fix", "show-desktop: widgets were hidden by the shell; re-shown");
            }
        }
    }
    if matches!(ev, EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND) && a.cfg.pause_when_covered {
        SetTimer(a.ctl, T_COVER_CHECK, 300, None);
    }
}

// ---------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------

fn signal(name: PCWSTR) -> bool {
    unsafe {
        if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, name) {
            let _ = SetEvent(ev);
            let _ = CloseHandle(ev);
            return true;
        }
        false
    }
}

pub fn run() -> i32 {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<String> = raw.iter().map(|s| s.to_ascii_lowercase()).collect();
    let quit_name = w!("Local\\DangerOSWidgetsQuit");
    let edit_name = w!("Local\\DangerOSWidgetsEdit");
    let perf_name = w!("Local\\DangerOSWidgetsPerf");
    let gallery_name = w!("Local\\DangerOSWidgetsGallery");
    if args.iter().any(|a| a == "--quit") {
        signal(quit_name);
        return 0;
    }
    if args.iter().any(|a| a == "--edit") {
        signal(edit_name);
        return 0;
    }
    if let Some(i) = args.iter().position(|a| a == "--geocode") {
        // --geocode <query> <outfile>: city search for the settings app (label TAB value lines)
        let q = raw.get(i + 1).cloned().unwrap_or_default();
        let out = raw.get(i + 2).cloned().unwrap_or_else(|| log::dir().join("geocode.txt").to_string_lossy().to_string());
        let name = q.split(',').next().unwrap_or(&q).to_string();
        let res = net::https_get(crate::weather::GEO_HOST, &crate::weather::geocode_path(&name)).map(|j| crate::weather::parse_geocode_list(&j)).unwrap_or_default();
        let text: String = res.iter().map(|(l, v)| format!("{l}\t{v}\n")).collect();
        let _ = std::fs::write(out, text);
        return 0;
    }
    if let Some(i) = args.iter().position(|a| a == "--gallery") {
        let dir = raw.get(i + 1).cloned().unwrap_or_else(|| log::dir().join("gallery").to_string_lossy().to_string());
        return edit::export_gallery(std::path::Path::new(&dir));
    }
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Local\\DangerOSWidgetsSingleton"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return 0;
        }
        let _mutex = mutex;
        log::rotate();
        let (major, build) = os_build();
        wlog!("danger-widgets {} starting (Windows {} build {})", env!("CARGO_PKG_VERSION"), major, build);
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
            wlog_once!("dpi", "per-monitor v2 DPI awareness unavailable; using v1");
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let quit_ev = CreateEventW(None, false, false, quit_name).unwrap_or_default();
        let edit_ev = CreateEventW(None, false, false, edit_name).unwrap_or_default();
        let perf_ev = CreateEventW(None, false, false, perf_name).unwrap_or_default();
        let gallery_ev = CreateEventW(None, false, false, gallery_name).unwrap_or_default();
        let _ = ResetEvent(quit_ev);
        let _ = ResetEvent(edit_ev);
        register_classes();
        let shared = match d2d::Shared::new() {
            Ok(s) => s,
            Err(e) => {
                wlog!("fatal: Direct2D/DirectWrite unavailable: {e}");
                return 1;
            }
        };
        let swca: Option<SwcaFn> = GetModuleHandleW(w!("user32.dll")).ok().and_then(|u| GetProcAddress(u, windows::core::s!("SetWindowCompositionAttribute"))).map(|f| std::mem::transmute(f));
        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, w!("DangerOSWidgetsCtl"), w!("Danger OS Widgets"), WS_POPUP, 0, 0, 0, 0, HWND::default(), HMENU::default(), hinst(), None).unwrap_or_default();
        if ctl.is_invalid() {
            wlog!("fatal: could not create the controller window");
            return 1;
        }
        let _ = WTSRegisterSessionNotification(ctl, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(HANDLE(ctl.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = ChangeWindowMessageFilterEx(ctl, taskbar_created, MSGFLT_ALLOW, None);

        let mut work = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let sys_dpi = GetDpiForSystem().max(96) as f32 / 96.0;
        let wk = (work.left, work.top, work.right, work.bottom);
        let loaded = cfgio::load_or_create(wk, sys_dpi);
        let (cfg, text) = match loaded {
            Some(l) if l.cfg.version < 5 => match cfgio::migrate_v4(&l.text, &l.cfg, wk, sys_dpi) {
                Some((c, t)) => (c, t),
                None => (l.cfg, l.text),
            },
            Some(l) if l.cfg.version < crate::model::CONFIG_VERSION => {
                let mons: Vec<(RECT, RECT, String, f32)> = wallpaper::monitors().into_iter().map(|m| (m.rect, m.work, m.name, m.dpi as f32 / 96.0)).collect();
                match cfgio::migrate_v5(&l.text, &mons) {
                    Some((c, t)) => (c, t),
                    None => (l.cfg, l.text),
                }
            }
            Some(l) => (l.cfg, l.text),
            None => (Config { widgets: Vec::new(), ..Config::default() }, String::new()),
        };
        let pin_bottom = std::fs::read_to_string(cfgio::config_path()).map(|t| t.contains("desktop_pin = \"bottom\"")).unwrap_or(false);

        let owner = find_desktop_owner();
        wlog!("desktop owner: {:?} class={}", owner.0, class_name(owner));
        let glass_mode = cfg.renderer != "live";
        let a = Box::new(App {
            cfg: Config { widgets: Vec::new(), ..cfg.clone() },
            cfg_text: String::new(),
            theme: theme_for(&cfg, "", !glass_mode),
            theme_epoch: 1,
            widgets: Vec::new(),
            ctl,
            shared,
            data: Data { now: now(), ..Default::default() },
            sampler: sys::Sampler::default(),
            net: sys::NetSampler::default(),
            audio: None,
            zones_db: None,
            edit: false,
            locked: false,
            display_off: false,
            media_started: false,
            media_ok: false,
            weather: HashMap::new(),
            owner,
            owner_mode: !pin_bottom && !owner.is_invalid(),
            win11: build >= 22000,
            build,
            quitting: false,
            rebuilding: false,
            taskbar_created,
            swca,
            pin_bottom,
            watchdog: guard::Watchdog::new(),
            media_last: None,
            mons: Vec::new(),
            wp_epoch: 0,
            covered: Vec::new(),
            art: None,
            timers: HashMap::new(),
            slow_tick: 0,
            perf: Perf::default(),
            ed: edit::EditState::default(),
            glass_mode,
            screentime: None,
            clip: extra::ClipHistory::default(),
            bright: None,
            calcs: HashMap::new(),
            palettes: Vec::new(),
            appear: None,
            anim_last: None,
            jiggle_t: 0.0,
        });
        APP = Some(a);
        let a = app().unwrap();
        rebuild_wallpaper(a);
        let t0 = std::time::Instant::now();
        apply_config(a, cfg, text);
        wlog!("first full render: {} widget(s) in {:.1} ms (renderer {})", a.widgets.len(), t0.elapsed().as_secs_f64() * 1000.0, if a.glass_mode { "glass" } else { "live" });

        SetTimer(a.ctl, T_WATCHDOG, 10_000, None);
        let _hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, HMODULE::default(), Some(win_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);

        let mut watcher = cfgio::Watcher::new();
        if watcher.is_none() {
            wlog!("config watcher unavailable; live reload disabled");
        }
        let mut code = 0;
        'outer: loop {
            let mut handles = vec![quit_ev, edit_ev, perf_ev, gallery_ev];
            if let Some(w) = &watcher {
                handles.push(w.event);
            }
            let r = MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if i == 0 {
                wlog!("quit event received");
                break 'outer;
            } else if i == 1 {
                if let Some(a) = app() {
                    edit::toggle_edit(a);
                }
            } else if i == 2 {
                if let Some(a) = app() {
                    write_perf(a);
                }
            } else if i == 3 {
                if let Some(a) = app() {
                    edit::open_gallery(a);
                }
            } else if i == 4 && i < handles.len() {
                guard::count(guard::C::WatcherWake);
                if let Some(w) = watcher.as_mut() {
                    if w.take() {
                        if let Some(a) = app() {
                            SetTimer(a.ctl, T_RELOAD, 200, None);
                        }
                    }
                }
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    code = msg.wParam.0 as i32;
                    break 'outer;
                }
                if msg.message == WM_KEYDOWN {
                    if let Some(a) = app() {
                        if edit::editor_key(a, &msg) {
                            continue;
                        }
                        if msg.wParam.0 as u16 == VK_ESCAPE.0 && a.edit {
                            edit::set_edit(a, false);
                            continue;
                        }
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(a) = app() {
            a.quitting = true;
            if let Some(st) = a.screentime.as_mut() {
                st.save();
            }
            edit::close_editor(a, true);
            edit::set_edit(a, false);
            for w in std::mem::take(&mut a.widgets) {
                widget::destroy(a, w);
            }
            let _ = DestroyWindow(a.ctl);
        }
        drop(watcher.take());
        wlog!("danger-widgets exiting");
        code
    }
}
