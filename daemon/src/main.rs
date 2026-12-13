//! DangerOS.exe - tray daemon. Owns the settings, publishes them to Explorer, injects the glass DLL.
//!
//! Idle cost: the main thread sleeps in MsgWaitForMultipleObjectsEx. It wakes only for tray
//! clicks, a config-file change, Explorer restarting (TaskbarCreated) or a foreground switch.
//!
//! Command line:
//!   DangerOS.exe              start the tray daemon and open the settings window
//!                          (if Danger OS is already running: just open its settings window)
//!   DangerOS.exe --tray       start the tray daemon only (used by "Start with Windows")
//!   DangerOS.exe --enable     turn the effect on (saved)
//!   DangerOS.exe --disable    turn the effect off (saved) and restore open windows
//!   DangerOS.exe --uninstall  restore, remove autostart, stop the daemon, restart Explorer

#![windows_subsystem = "windows"]

#[macro_use]
mod log;
mod optimize;
mod guard;
mod config;
mod dock;
mod explorer;
mod icon;
mod inject;
mod ribbon;
mod settings;
mod shared;
mod startup;
mod stats;
mod widgets;

use config::{Config, Mode, TINTS};
use danger_ui::dock_cfg::DockDoc;
use danger_ui::widgets_cfg::WidgetsDoc;
use shared::{wide, SharedBlock};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
/// Posted by a second DangerOS.exe: open the settings window.
const WM_OPEN_SETTINGS: u32 = WM_APP + 2;
const WM_POWERBROADCAST_: u32 = 0x0218;
/// v0.4.1: CPU watchdog tick on the hidden daemon window (10 s).
const TIMER_WATCHDOG: usize = 0x4857;
const PBT_APMPOWERSTATUSCHANGE: usize = 0x000A;
const TRAY_ID: u32 = 1;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

// Menu command ids
const ID_ENABLED: u32 = 1;
const ID_SETTINGS: u32 = 2;
const ID_MODE_BASE: u32 = 10; // +0 blur, +1 acrylic, +2 mica, +3 mica_alt
const ID_LITE: u32 = 20;
const ID_TINT_AUTO: u32 = 30;
const ID_TINT_BASE: u32 = 31; // presets
const ID_TINT_CUSTOM: u32 = 39;
const ID_OPACITY_BASE: u32 = 40; // +n => n*10 %
const ID_CLEAR: u32 = 55;
const ID_STARTUP: u32 = 60;
const ID_OPEN_CONFIG: u32 = 70;
const ID_RESTART_EXPLORER: u32 = 71;
const ID_UNINSTALL: u32 = 72;
const ID_OPEN_LOG: u32 = 73;
const ID_DOCK: u32 = 80;
const ID_WIDGETS: u32 = 81;
const ID_FILES: u32 = 90;
const ID_OPTIMIZE: u32 = 91;
const ID_QUIT: u32 = 99;


struct App {
    cfg: Config,
    shared: SharedBlock,
    injector: Option<inject::Injector>,
    hwnd: HWND,
    taskbar_created: u32,
    shell_restarts: Vec<Instant>,
    custom_colors: [windows::Win32::Foundation::COLORREF; 16],
    widgets: widgets::Widgets,
    /// widgets.toml as last read or written by us (to tell our own writes from others').
    wdoc: WidgetsDoc,
    on_battery: bool,
    /// v0.6: the dock process and dock.toml as last read or written by us.
    dock: dock::Dock,
    ddoc: DockDoc,
    /// Live changes (slider drags) not yet written to config.toml.
    unsaved: bool,
    pid_cache: (Option<Instant>, Vec<u32>),
}

impl App {
    fn force_lite(&self) -> bool {
        self.cfg.pause_on_battery && self.on_battery
    }
    /// Explorer pids, cached for 2 s (live slider changes must not enumerate processes each time).
    fn pids(&mut self) -> Vec<u32> {
        let fresh = self.pid_cache.0.map(|t| t.elapsed() < Duration::from_secs(2)).unwrap_or(false);
        if !fresh {
            self.pid_cache = (Some(Instant::now()), inject::explorer_pids());
        }
        self.pid_cache.1.clone()
    }
    fn broadcast(&mut self, enabled_override: Option<bool>) {
        guard::count(guard::C::Broadcast);
        let fl = self.force_lite();
        self.shared.publish(&self.cfg, enabled_override, fl);
        for pid in self.pids() {
            shared::signal_reload(pid);
        }
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static WATCHDOG: RefCell<Option<guard::Watchdog>> = const { RefCell::new(None) };
}

/// Short, non-reentrant access to the app state. Never call modal UI inside `f`.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub(crate) fn message_box(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let t = wide(text);
    unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Danger OS"), flags) }
}

/// Windows "app mode" is dark (AppsUseLightTheme = 0).
pub(crate) fn dark_mode() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v = 1u32;
    let mut cb = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut cb),
        )
        .is_ok()
            && v == 0
    }
}

pub(crate) fn os_build() -> u32 {
    // RtlGetVersion is not affected by manifest-based version lies.
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    type RtlGetVersion = unsafe extern "system" fn(*mut OsVersionInfoW) -> i32;
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return 0 };
        let Some(p) = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("RtlGetVersion")) else {
            return 0;
        };
        let f: RtlGetVersion = std::mem::transmute(p);
        let mut v = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
        if f(&mut v) != 0 || v.major != 10 {
            return 0;
        }
        v.build
    }
}

fn dll_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("danger_glass.dll")))
        .unwrap_or_else(|| "danger_glass.dll".into())
}

/// Publishes `cfg` (optionally forcing enabled) and wakes every injected Explorer.
fn broadcast(shared: &SharedBlock, cfg: &Config, enabled_override: Option<bool>) {
    shared.publish(cfg, enabled_override, false);
    for pid in inject::explorer_pids() {
        shared::signal_reload(pid);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first().map(|s| s.to_ascii_lowercase());
    let mut tray_only = false;
    let mut page: Option<danger_ui::Page> = None;
    match arg.as_deref() {
        Some("--settings") | Some("/settings") => page = args.get(1).and_then(|p| settings::page_from_arg(p)),
        Some("--uninstall") | Some("/uninstall") => return uninstall(),
        Some("--disable") | Some("/disable") => return set_enabled_cli(false),
        Some("--enable") | Some("/enable") => return set_enabled_cli(true),
        Some("--tray") | Some("/tray") => tray_only = true,
        // Optimize: an action that needs administrator rights, run by an elevated copy of this exe (UAC prompt), then exit.
        Some("--elevated-op") => {
            std::process::exit(optimize::elevated::run(&args[1..]));
        }
        _ => {}
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Single instance per session.
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\DangerOSDaemon_v1")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // Already running: ask it to show its settings window (unless started for the tray only).
        if !tray_only {
            unsafe {
                if let Ok(h) = FindWindowW(w!("DangerOSDaemonWnd"), PCWSTR::null()) {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    let _ = AllowSetForegroundWindow(pid);
                    let wp = page.map(|p| settings::page_index(p) + 1).unwrap_or(0);
                    let _ = PostMessageW(h, WM_OPEN_SETTINGS, WPARAM(wp), LPARAM(0));
                }
            }
        }
        return;
    }

    // v1.0: Hyalo became Danger OS. Move %APPDATA%\Hyalo once and drop the old Run value.
    let migrated = danger_ui::config::migrate_legacy();
    startup::remove_legacy();
    if let Some(m) = migrated {
        hlog!("migration: {m}");
    }

    log::rotate();
    hlog!(
        "Danger OS {} starting: Windows build {}, exe {:?}, dll {:?} (exists={})",
        env!("CARGO_PKG_VERSION"),
        os_build(),
        std::env::current_exe().ok(),
        dll_path(),
        dll_path().exists()
    );
    if os_build() < 19041 {
        message_box("Danger OS needs Windows 10 (version 2004 or newer) or Windows 11.", MB_ICONERROR);
        return;
    }
    let dll = dll_path();
    if !dll.exists() {
        message_box("danger_glass.dll was not found next to DangerOS.exe.", MB_ICONERROR);
        return;
    }
    let Some(shared) = SharedBlock::create() else {
        message_box("Could not create Danger OS's shared settings block.", MB_ICONERROR);
        return;
    };
    let (cfg, existed) = config::load();
    hlog!("config: {:?}", cfg);
    let on_battery = on_battery_now();
    shared.publish(&cfg, None, cfg.pause_on_battery && on_battery);
    let (wdoc, wexists) = WidgetsDoc::load();
    // No widgets.toml yet: starter widgets placed for this screen (saved once the user turns widgets on).
    let wdoc = if wexists { wdoc } else { WidgetsDoc::default_for(unsafe { GetSystemMetrics(SM_CXSCREEN) }) };
    // v0.6 dock: a missing dock.toml gets the defaults with the apps that exist here.
    let (ddoc, dexists) = DockDoc::load();
    let mut ddoc = if dexists {
        ddoc
    } else {
        let apps = dock::default_apps();
        let refs: Vec<(&str, &str)> = apps.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        DockDoc::with_apps(&refs)
    };
    // v2: one dock for the suite (Danger Files' look by default) with the Danger OS pins.
    if dock::migrate_v2(&mut ddoc, !dexists) || !dexists {
        if let Err(e) = ddoc.save() {
            hlog!("could not write dock.toml: {e}");
        }
    }
    // A taskbar left hidden by a dock that died while Danger OS was not running.
    if dock::marker_path().exists() && dock::pids().is_empty() {
        dock::restore_taskbar("found hidden at startup");
    }
    ribbon::apply(cfg.enabled && cfg.collapse_ribbon);
    let injector = inject::Injector::new(&dll);
    if injector.is_none() {
        message_box("danger_glass.dll could not be loaded (is it the 64-bit build?).", MB_ICONERROR);
        return;
    }

    let hwnd = match create_window() {
        Some(h) => h,
        None => return,
    };
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    unsafe {
        // Allow the TaskbarCreated broadcast through UIPI if we ever run elevated.
        let _ = ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None);
    }

    APP.with(|a| {
        *a.borrow_mut() = Some(App {
            cfg: cfg.clone(),
            shared,
            injector,
            hwnd,
            taskbar_created,
            shell_restarts: Vec::new(),
            custom_colors: [windows::Win32::Foundation::COLORREF(0x00FFFFFF); 16],
            widgets: widgets::Widgets::default(),
            wdoc,
            on_battery,
            dock: dock::Dock::default(),
            ddoc,
            unsaved: false,
            pid_cache: (None, vec![]),
        })
    });

    tray_add(hwnd, &cfg);
    startup::set(cfg.run_at_startup);
    if cfg.enabled {
        with_app(|a| {
            if let Some(i) = &a.injector {
                let n = i.inject_all();
                hlog!("startup injection: DLL present in {n} explorer process(es)");
            }
            a.broadcast(None);
        });
    } else {
        hlog!("effect is disabled in settings; not injecting");
    }
    with_app(|a| {
        let want = a.wdoc.enabled();
        a.widgets.ensure(want);
        let dwant = a.ddoc.wants_process();
        a.dock.ensure(dwant);
    });
    if !tray_only || !existed {
        settings::open_page(page);
    }

    // Foreground switches tell us about Explorer processes started later
    // (e.g. "Launch folder windows in a separate process"). Cheap, out-of-context.
    let win_event: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };

    WATCHDOG.with(|w| *w.borrow_mut() = Some(guard::Watchdog::default()));
    unsafe {
        SetTimer(hwnd, TIMER_WATCHDOG, 10_000, None);
    }
    run_loop();

    unsafe {
        if !win_event.is_invalid() {
            let _ = UnhookWinEvent(win_event);
        }
    }
}

fn create_window() -> Option<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let class = w!("DangerOSDaemonWnd");
        let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        // A hidden top-level window (not HWND_MESSAGE) so it receives the TaskbarCreated broadcast.
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Danger OS"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            inst,
            None,
        )
        .ok()
    }
}

fn run_loop() {
    let dir = wide(&config::dir().to_string_lossy());
    let mut watch: HANDLE = unsafe {
        FindFirstChangeNotificationW(PCWSTR(dir.as_ptr()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME)
            .unwrap_or(HANDLE::default())
    };
    // DangerOS-Widgets.exe sets this to open the settings window on the Widgets page.
    let open_widgets_ev: HANDLE =
        unsafe { windows::Win32::System::Threading::CreateEventW(None, false, false, w!("Local\\DangerOSOpenWidgetSettings")).unwrap_or_default() };
    let mut msg = MSG::default();
    let cfg_mtime = || std::fs::metadata(config::path()).and_then(|m| m.modified()).ok();
    let wid_mtime = || std::fs::metadata(danger_ui::widgets_cfg::path()).and_then(|m| m.modified()).ok();
    let dock_mtime = || std::fs::metadata(danger_ui::dock_cfg::path()).and_then(|m| m.modified()).ok();
    let mut last_mtime = cfg_mtime();
    let mut last_wmtime = wid_mtime();
    let mut last_dmtime = dock_mtime();
    loop {
        let mut handles: Vec<HANDLE> = vec![];
        if !open_widgets_ev.is_invalid() && !open_widgets_ev.0.is_null() {
            handles.push(open_widgets_ev);
        }
        // v0.6: the dock process we started; its exit (also a crash) wakes us right away.
        let dock_h = with_app(|a| a.dock.handle()).flatten();
        let dock_idx = dock_h.map(|h| {
            handles.push(h);
            handles.len() - 1
        });
        let ev_count = handles.len();
        if !(watch.is_invalid() || watch.0.is_null()) {
            handles.push(watch);
        }
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if !open_widgets_ev.is_invalid() && !open_widgets_ev.0.is_null() && r == WAIT_OBJECT_0 {
            settings::open_page(Some(danger_ui::Page::Widgets));
            continue;
        }
        if let Some(i) = dock_idx {
            if r.0 == WAIT_OBJECT_0.0 + i as u32 {
                with_app(|a| {
                    let want = a.ddoc.wants_process();
                    a.dock.on_exit(want);
                });
                settings::refresh_status();
                continue;
            }
        }
        if handles.len() > ev_count && r.0 == WAIT_OBJECT_0.0 + ev_count as u32 {
            guard::count(guard::C::DirWake);
            // The folder also holds dangeros.log / widgets.log, so log writes from Explorer or the
            // widgets wake us too. Under backoff, changes are batched (they queue while we sleep).
            if guard::SLOW_WATCH.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
            }
            unsafe {
                if FindNextChangeNotification(watch).is_err() {
                    let _ = FindCloseChangeNotification(watch);
                    watch = HANDLE::default();
                }
            }
            // The log file lives in the same folder; ignore changes that are not ours to read.
            let cfg_changed = cfg_mtime() != last_mtime;
            let wid_changed = wid_mtime() != last_wmtime;
            let dock_changed = dock_mtime() != last_dmtime;
            if !cfg_changed && !wid_changed && !dock_changed {
                continue;
            }
            // Debounce editors that write in several steps.
            std::thread::sleep(Duration::from_millis(120));
            last_mtime = cfg_mtime();
            last_wmtime = wid_mtime();
            last_dmtime = dock_mtime();
            if dock_changed {
                let (doc, exists) = DockDoc::load();
                if exists {
                    let changed = with_app(|a| {
                        if a.ddoc != doc {
                            a.ddoc = doc.clone();
                            let want = doc.wants_process();
                            a.dock.ensure(want);
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                    if changed {
                        settings::external_dock(&doc);
                    }
                }
            }
            if cfg_changed {
                if let Some(newc) = config::try_load() {
                    let changed = with_app(|a| a.cfg != newc && !a.unsaved).unwrap_or(false);
                    if changed {
                        apply_config(newc.clone(), false);
                        settings::external_config(&newc);
                    }
                }
            }
            if wid_changed {
                let (doc, exists) = WidgetsDoc::load();
                if exists {
                    let changed = with_app(|a| {
                        if a.wdoc != doc {
                            a.wdoc = doc.clone();
                            let want = doc.enabled();
                            a.widgets.ensure(want);
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                    if changed {
                        settings::external_widgets(&doc);
                    }
                }
            }
            continue;
        }
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                unsafe {
                    if !watch.is_invalid() && !watch.0.is_null() {
                        let _ = FindCloseChangeNotification(watch);
                    }
                }
                return;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Applies a new config: save (optional), autostart, publish, inject, refresh tray.
fn apply_config(newc: Config, save: bool) {
    let newc = newc.sanitized();
    if save {
        let _ = config::save(&newc);
    }
    with_app(|a| {
        if a.cfg.run_at_startup != newc.run_at_startup {
            startup::set(newc.run_at_startup);
        }
        let want_rib = newc.enabled && newc.collapse_ribbon;
        if (a.cfg.enabled && a.cfg.collapse_ribbon) != want_rib {
            ribbon::apply(want_rib);
        }
        a.cfg = newc;
        if save {
            a.unsaved = false;
        }
        hlog!("settings changed: {:?}", a.cfg);
        if a.cfg.enabled {
            if let Some(i) = &a.injector {
                i.inject_all();
            }
            a.pid_cache.0 = None;
        }
        a.broadcast(None);
        tray_update(a.hwnd, &a.cfg);
    });
}

// ----------------------------------------------------------------------------------------------
// Settings window callbacks (same thread)
// ----------------------------------------------------------------------------------------------
pub(crate) fn ui_snapshot() -> (Config, WidgetsDoc, danger_ui::Status) {
    let (c, d) = with_app(|a| (a.cfg.clone(), a.wdoc.clone())).unwrap_or_default();
    (c, d, ui_status())
}

pub(crate) fn ui_status() -> danger_ui::Status {
    let pids = inject::explorer_pids();
    let loaded: Vec<u32> = pids.iter().copied().filter(|p| shared::dll_loaded_in(*p)).collect();
    let outdated = loaded.iter().any(|p| !shared::engine_v4_in(*p));
    let build = os_build();
    let (wr, ob) = with_app(|a| (a.widgets.running(), a.on_battery)).unwrap_or((false, false));
    danger_ui::Status {
        version: env!("CARGO_PKG_VERSION").into(),
        os_build: build,
        win11: build >= 22000,
        engine_procs: loaded.len() as u32,
        engine_outdated: outdated,
        widgets_running: wr,
        widgets_found: widgets::found(),
        on_battery: ob,
        screen_w: unsafe { GetSystemMetrics(SM_CXSCREEN) },
        dock_running: with_app(|a| a.dock.running()).unwrap_or(false),
        dock_found: dock::found() || files_exe().is_some(),
        monitors: unsafe { GetSystemMetrics(SM_CMONITORS) }.max(1) as u32,
    }
}

pub(crate) fn ui_dock_doc() -> DockDoc {
    with_app(|a| a.ddoc.clone()).unwrap_or_default()
}

pub(crate) fn ui_dock(doc: &DockDoc) {
    with_app(|a| {
        if a.ddoc != *doc {
            if let Err(e) = doc.save() {
                hlog!("could not save dock.toml: {e}");
            }
            a.ddoc = doc.clone();
        }
        let want = doc.wants_process();
        a.dock.ensure(want);
        if doc.taskbar() != "hide" && dock::marker_path().exists() && !a.dock.running() {
            dock::restore_taskbar("taskbar setting changed while the dock was not running");
        }
    });
}

/// From the settings window. `final_` = the user let go of a control: save and fully apply.
/// Otherwise a cheap live update (no file write, no process scan, no injection).
pub(crate) fn ui_apply(cfg: Config, final_: bool) {
    if final_ {
        let same = with_app(|a| a.cfg == cfg && !a.unsaved).unwrap_or(false);
        if !same {
            apply_config(cfg, true);
        }
        return;
    }
    with_app(|a| {
        let keep_startup = a.cfg.run_at_startup;
        a.cfg = cfg.sanitized();
        a.cfg.run_at_startup = keep_startup;
        a.unsaved = true;
        a.broadcast(None);
    });
}

pub(crate) fn ui_widgets(doc: &WidgetsDoc) {
    with_app(|a| {
        if a.wdoc != *doc {
            if let Err(e) = doc.save() {
                hlog!("could not save widgets.toml: {e}");
            }
            a.wdoc = doc.clone();
        }
        let want = doc.enabled();
        a.widgets.ensure(want);
    });
}

pub(crate) fn ui_action(act: danger_ui::Action) {
    use danger_ui::Action as A;
    match act {
        A::OpenLog => open_in_notepad(&log::path()),
        A::OpenFolder => {
            let p = wide(&config::dir().to_string_lossy());
            unsafe {
                ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
        A::RestartExplorer => {
            hlog!("Restart Explorer chosen in settings");
            explorer::restart();
        }
        A::RestoreDefaults => {
            let r = message_box("Restore Danger OS's default settings?\n\nYour widgets are kept.", MB_YESNO | MB_ICONQUESTION);
            if r == IDYES {
                let keep = with_app(|a| a.cfg.run_at_startup).unwrap_or(false);
                let mut c = Config::default();
                c.run_at_startup = keep;
                apply_config(c.clone(), true);
                settings::external_config(&c);
            }
        }
        A::Uninstall => confirm_uninstall(),
        A::OpenFiles => launch_files(),
        A::EditLayout => {
            with_app(|a| a.widgets.edit_layout());
        }
        A::OpenGallery => {
            with_app(|a| a.widgets.open_gallery());
        }
        _ => {}
    }
}

fn open_in_notepad(p: &std::path::Path) {
    if !p.exists() {
        hlog!("log opened");
    }
    let p = wide(&p.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), w!("notepad.exe"), PCWSTR(p.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn confirm_uninstall() {
    let r = message_box(
        "Uninstall Danger OS?\n\nThis restores Explorer's normal look, stops the widgets, removes Danger OS from startup and restarts Explorer \
         (open folder windows will close). You can then delete the Danger OS folder.",
        MB_YESNO | MB_ICONQUESTION,
    );
    if r == IDYES {
        quit();
        spawn_self("--uninstall");
    }
}

fn on_battery_now() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.ACLineStatus == 0 }
}

unsafe extern "system" fn on_foreground(_h: HWINEVENTHOOK, _ev: u32, hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
    if hwnd.0.is_null() {
        return;
    }
    let mut cls = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut cls);
    if n <= 0 || String::from_utf16_lossy(&cls[..n as usize]) != "CabinetWClass" {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || shared::dll_loaded_in(pid) {
        return;
    }
    with_app(|a| {
        if a.cfg.enabled {
            if let Some(i) = &a.injector {
                hlog!("folder window in explorer pid {pid} without Danger OS (separate process?): injecting");
                if i.inject(pid) {
                    shared::signal_reload(pid);
                }
            }
        }
    });
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let tb = with_app(|a| a.taskbar_created).unwrap_or(0);
    if tb != 0 && msg == tb {
        on_shell_restarted();
        return LRESULT(0);
    }
    match msg {
        WM_TRAY => {
            let ev = (lp.0 as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP {
                settings::open();
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_OPEN_SETTINGS => {
            settings::open_page(if wp.0 > 0 { settings::page_at(wp.0 - 1) } else { None });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_WATCHDOG => {
            WATCHDOG.with(|w| {
                if let Ok(mut g) = w.try_borrow_mut() {
                    if let Some(wd) = g.as_mut() {
                        wd.tick();
                    }
                }
            });
            LRESULT(0)
        }
        WM_POWERBROADCAST_ => {
            if wp.0 == PBT_APMPOWERSTATUSCHANGE {
                let now = on_battery_now();
                with_app(|a| {
                    if a.on_battery != now {
                        a.on_battery = now;
                        hlog!("power: {}", if now { "on battery" } else { "plugged in" });
                        if a.cfg.pause_on_battery {
                            a.broadcast(None);
                        }
                    }
                });
                settings::refresh_status();
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            quit();
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if wp.0 != 0 {
                tray_delete(hwnd);
                // The dock restores the taskbar on its own WM_ENDSESSION; this is the backstop.
                if dock::marker_path().exists() {
                    dock::restore_taskbar("session ending");
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Explorer (re)started. Re-add the tray icon and re-inject, unless Explorer keeps crashing.
fn on_shell_restarted() {
    let mut tripped = false;
    with_app(|a| {
        let now = Instant::now();
        a.shell_restarts.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
        a.shell_restarts.push(now);
        hlog!("Explorer (re)started (TaskbarCreated), {} restart(s) in the last 2 minutes", a.shell_restarts.len());
        tray_add(a.hwnd, &a.cfg);
        if a.cfg.enabled && a.shell_restarts.len() >= 3 {
            // Crash guard: three shell restarts in two minutes => turn ourselves off.
            a.cfg.enabled = false;
            let _ = config::save(&a.cfg);
            a.shared.publish(&a.cfg, None, false);
            tray_update(a.hwnd, &a.cfg);
            tripped = true;
            hlog!("crash guard: Explorer restarted 3 times in 2 minutes; effect turned off");
        } else if a.cfg.enabled {
            let fl = a.force_lite();
            a.shared.publish(&a.cfg, None, fl);
            a.pid_cache.0 = None;
            if let Some(i) = &a.injector {
                i.inject_all();
            }
        }
    });
    settings::refresh_status();
    if tripped {
        balloon("Explorer restarted several times, so Danger OS turned its effect off to be safe. Re-enable it from the tray menu.");
    }
}

fn quit() {
    settings::close();
    with_app(|a| {
        // Stop the effect but keep the saved preference for next launch.
        a.pid_cache.0 = None;
        a.broadcast(Some(false));
        a.widgets.stop();
        a.dock.stop_if_running();
        tray_delete(a.hwnd);
    });
    unsafe {
        let h = with_app(|a| a.hwnd).unwrap_or_default();
        let _ = DestroyWindow(h);
    }
}

// ----------------------------------------------------------------------------------------------
// Tray
// ----------------------------------------------------------------------------------------------
fn tip_text(cfg: &Config) -> String {
    if !cfg.enabled {
        return "Danger OS - off (click for settings)".into();
    }
    format!("Danger OS - {}, tint {}% (click for settings)", cfg.effect_name(), cfg.opacity)
}

fn fill_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    let v: Vec<u16> = s.encode_utf16().take(N - 1).collect();
    dst[..v.len()].copy_from_slice(&v);
    dst[v.len()] = 0;
}

fn nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() }
}

fn tray_add(hwnd: HWND, cfg: &Config) {
    let mut d = nid(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = icon::make(cfg.enabled);
    fill_wide(&mut d.szTip, &tip_text(cfg));
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid(hwnd));
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
        let _ = DestroyIcon(d.hIcon);
    }
}

fn tray_update(hwnd: HWND, cfg: &Config) {
    let mut d = nid(hwnd);
    d.uFlags = NIF_ICON | NIF_TIP;
    d.hIcon = icon::make(cfg.enabled);
    fill_wide(&mut d.szTip, &tip_text(cfg));
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        let _ = DestroyIcon(d.hIcon);
    }
}

fn tray_delete(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid(hwnd));
    }
}

fn balloon(text: &str) {
    with_app(|a| {
        let mut d = nid(a.hwnd);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO;
        fill_wide(&mut d.szInfoTitle, "Danger OS");
        fill_wide(&mut d.szInfo, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    });
}

// ----------------------------------------------------------------------------------------------
// Menu
// ----------------------------------------------------------------------------------------------
fn append(menu: HMENU, id: u32, text: &str, checked: bool, radio: bool, enabled: bool) {
    let t = wide(text);
    let mut flags = MF_STRING;
    if checked {
        flags |= MF_CHECKED;
    }
    if !enabled {
        flags |= MF_GRAYED;
    }
    unsafe {
        let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(t.as_ptr()));
        if radio && checked {
            let _ = CheckMenuRadioItem(menu, id, id, id, MF_BYCOMMAND.0);
        }
    }
}

fn separator(menu: HMENU) {
    unsafe {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

fn submenu(menu: HMENU, sub: HMENU, text: &str) {
    let t = wide(text);
    unsafe {
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, PCWSTR(t.as_ptr()));
    }
}

fn build_menu(cfg: &Config, win11: bool) -> Option<HMENU> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        append(m, ID_SETTINGS, "Settings...", false, false, true);
        let _ = SetMenuDefaultItem(m, ID_SETTINGS, 0);
        append(m, ID_OPTIMIZE, "Optimize...", false, false, true);
        append(m, ID_FILES, danger_ui::brand::FILES_NAME, false, false, true);
        separator(m);
        append(m, ID_ENABLED, "Enabled", cfg.enabled, false, true);
        separator(m);

        let modes = CreatePopupMenu().ok()?;
        let items = [
            (Mode::Blur, "Blur", true),
            (Mode::Acrylic, "Acrylic", true),
            (Mode::Mica, if win11 { "Mica" } else { "Mica (Windows 11)" }, win11),
            (Mode::MicaAlt, if win11 { "Mica Alt" } else { "Mica Alt (Windows 11)" }, win11),
        ];
        for (mode, label, en) in items {
            append(modes, ID_MODE_BASE + mode.as_u32(), label, !cfg.lite && cfg.mode == mode, true, en);
        }
        submenu(m, modes, "Effect");
        append(m, ID_LITE, "Lite mode (no blur, lowest cost)", cfg.lite, false, true);

        let tints = CreatePopupMenu().ok()?;
        let (auto, rgb) = cfg.tint_rgb();
        append(tints, ID_TINT_AUTO, "Auto (follows light/dark)", auto, true, true);
        let mut matched = auto;
        for (i, (name, hex)) in TINTS.iter().enumerate() {
            let is = !auto && u32::from_str_radix(&hex[1..], 16).ok() == Some(rgb);
            matched |= is;
            append(tints, ID_TINT_BASE + i as u32, name, is, true, true);
        }
        separator(tints);
        append(tints, ID_TINT_CUSTOM, &format!("Custom... {}", if matched { String::new() } else { cfg.tint.clone() }), !matched, true, true);
        submenu(m, tints, "Tint");

        let op = CreatePopupMenu().ok()?;
        for n in 0..=8u32 {
            let v = n * 10;
            append(op, ID_OPACITY_BASE + n, &format!("{v}%"), cfg.opacity as u32 == v, true, true);
        }
        submenu(m, op, "Tint opacity");
        append(m, ID_CLEAR, "See-through content area", cfg.clear_backgrounds && cfg.glass_text, false, true);
        separator(m);
        let (wen, den) = with_app(|a| (a.wdoc.enabled(), a.ddoc.enabled())).unwrap_or((false, false));
        append(m, ID_WIDGETS, "Desktop widgets", wen, false, widgets::found());
        append(m, ID_DOCK, "Danger OS Dock", den, false, dock::found());
        separator(m);
        append(m, ID_STARTUP, "Run at startup", cfg.run_at_startup, false, true);
        append(m, ID_OPEN_CONFIG, "Open settings file", false, false, true);
        append(m, ID_OPEN_LOG, "Open log", false, false, true);
        append(m, ID_RESTART_EXPLORER, "Restart Explorer", false, false, true);
        append(m, ID_UNINSTALL, "Uninstall...", false, false, true);
        separator(m);
        append(m, ID_QUIT, "Quit", false, false, true);
        Some(m)
    }
}

fn show_menu(hwnd: HWND) {
    let win11 = os_build() >= 22000;
    let Some(cfg) = with_app(|a| a.cfg.clone()) else { return };
    let Some(menu) = build_menu(&cfg, win11) else { return };
    let mut pt = POINT::default();
    let cmd = unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let c = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0, pt.x, pt.y, hwnd, None);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        c.0 as u32
    };
    if cmd != 0 {
        on_command(cmd, cfg);
    }
}

fn on_command(cmd: u32, mut c: Config) {
    match cmd {
        ID_SETTINGS => {
            settings::open();
            return;
        }
        ID_OPTIMIZE => {
            settings::open_page(Some(danger_ui::Page::Optimize));
            return;
        }
        ID_FILES => {
            launch_files();
            return;
        }
        ID_ENABLED => c.enabled = !c.enabled,
        x if (ID_MODE_BASE..ID_MODE_BASE + 4).contains(&x) => {
            c.lite = false;
            c.mode = match x - ID_MODE_BASE {
                0 => Mode::Blur,
                1 => Mode::Acrylic,
                2 => Mode::Mica,
                _ => Mode::MicaAlt,
            };
        }
        ID_LITE => c.lite = !c.lite,
        ID_TINT_AUTO => c.tint = "auto".into(),
        x if (ID_TINT_BASE..ID_TINT_BASE + TINTS.len() as u32).contains(&x) => {
            c.tint = TINTS[(x - ID_TINT_BASE) as usize].1.into();
        }
        ID_TINT_CUSTOM => match pick_color(&c) {
            Some(hex) => c.tint = hex,
            None => return,
        },
        x if (ID_OPACITY_BASE..=ID_OPACITY_BASE + 8).contains(&x) => c.opacity = ((x - ID_OPACITY_BASE) * 10) as u8,
        ID_CLEAR => {
            let on = !(c.clear_backgrounds && c.glass_text);
            c.clear_backgrounds = on;
            c.glass_text = on;
        }
        ID_STARTUP => c.run_at_startup = !c.run_at_startup,
        ID_OPEN_CONFIG => {
            let _ = config::save(&c);
            let p = wide(&config::path().to_string_lossy());
            unsafe {
                ShellExecuteW(None, w!("open"), w!("notepad.exe"), PCWSTR(p.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
            }
            return;
        }
        ID_OPEN_LOG => {
            open_in_notepad(&log::path());
            return;
        }
        ID_RESTART_EXPLORER => {
            hlog!("Restart Explorer chosen from tray");
            explorer::restart();
            return;
        }
        ID_UNINSTALL => {
            confirm_uninstall();
            return;
        }
        ID_QUIT => {
            quit();
            return;
        }
        ID_DOCK => {
            let doc = with_app(|a| {
                let mut d = a.ddoc.clone();
                let on = !d.enabled();
                d.set_bool("enabled", on);
                if !on && d.taskbar() == "hide" {
                    d.set_str("taskbar", "keep");
                }
                d
            });
            if let Some(d) = doc {
                ui_dock(&d);
                settings::external_dock(&d);
            }
            return;
        }
        ID_WIDGETS => {
            let doc = with_app(|a| {
                let mut d = a.wdoc.clone();
                let on = !d.enabled();
                d.set_bool("enabled", on);
                d
            });
            if let Some(d) = doc {
                ui_widgets(&d);
                settings::external_widgets(&d);
            }
            return;
        }
        _ => return,
    }
    apply_config(c.clone(), true);
    settings::external_config(&c);
}

fn spawn_self(arg: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg(arg).spawn();
    }
}

fn pick_color(c: &Config) -> Option<String> {
    let (_, rgb) = c.tint_rgb();
    let bgr = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF);
    let hwnd = with_app(|a| a.hwnd).unwrap_or_default();
    let mut custom = with_app(|a| a.custom_colors).unwrap_or([windows::Win32::Foundation::COLORREF(0x00FFFFFF); 16]);
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: windows::Win32::Foundation::COLORREF(bgr),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    let ok = unsafe { ChooseColorW(&mut cc) }.as_bool();
    with_app(|a| a.custom_colors = custom);
    if !ok {
        return None;
    }
    let v = cc.rgbResult.0;
    Some(format!("#{:02X}{:02X}{:02X}", v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF))
}

// ----------------------------------------------------------------------------------------------
// CLI paths
// ----------------------------------------------------------------------------------------------
fn set_enabled_cli(on: bool) {
    hlog!("command line: {}", if on { "--enable" } else { "--disable" });
    let (mut c, _) = config::load();
    c.enabled = on;
    let _ = config::save(&c);
    if !on {
        // Emergency off also gives back the taskbar and the ribbon (v0.6).
        let (mut d, exists) = DockDoc::load();
        if exists && d.taskbar() == "hide" {
            d.set_str("taskbar", "keep");
            let _ = d.save();
        }
        dock::restore_taskbar("--disable");
        ribbon::restore();
    }
    // A running daemon picks the file change up by itself; this also covers "no daemon running".
    if let Some(shared) = SharedBlock::create() {
        broadcast(&shared, &c, None);
    }
}

fn daemon_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\DangerOSDaemon_v1")) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

fn uninstall() {
    hlog!("command line: --uninstall");
    // 1. Restore every Explorer window right now (the DLL goes dormant).
    let (cfg, _) = config::load();
    if let Some(shared) = SharedBlock::create() {
        broadcast(&shared, &cfg, Some(false));
    }
    // 2. Stop a running daemon.
    unsafe {
        if let Ok(h) = FindWindowW(w!("DangerOSDaemonWnd"), PCWSTR::null()) {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    for _ in 0..30 {
        if !daemon_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // 3. Remove autostart and stop the widgets.
    startup::set(false);
    widgets::Widgets::default().stop_if_running();
    dock::Dock::default().stop_if_running();
    dock::restore_taskbar("uninstall");
    ribbon::restore();
    // 4. Restart Explorer so the dormant DLL is unloaded and its file unlocked.
    let restarted = explorer::restart();
    // 5. Optionally remove settings.
    let r = message_box(
        &format!(
            "Danger OS has been turned off and removed from startup.{}\n\nAlso delete your Danger OS settings ({})?",
            if restarted { " Explorer was restarted." } else { " Please sign out and back in to finish unloading it." },
            config::dir().display()
        ),
        MB_YESNO | MB_ICONINFORMATION,
    );
    if r == IDYES {
        let _ = std::fs::remove_dir_all(config::dir());
    }
}

/// Danger Files: next to DangerOS.exe or in its `files` folder.
pub(crate) fn files_exe() -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [dir.join(danger_ui::brand::FILES_EXE), dir.join("files").join(danger_ui::brand::FILES_EXE)].into_iter().find(|p| p.exists())
}

/// Opens Danger Files (or File Explorer when it is not installed next to Danger OS).
pub(crate) fn launch_files() {
    match files_exe() {
        Some(p) => {
            let w = wide(&p.to_string_lossy());
            unsafe {
                ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
        None => unsafe {
            ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        },
    }
}
