//! v0.6: starts and stops DangerOS-Dock.exe (same folder as DangerOS.exe) to match dock.toml, and
//! puts the Windows taskbar back if the dock ever dies while it had hidden it.
//!
//! Contract with DangerOS-Dock.exe:
//!   - it reads %APPDATA%\DangerOS\dock.toml and reloads it when the file changes;
//!   - it exits when the named event Local\DangerOSDockQuit is set;
//!   - before hiding the taskbar it writes %APPDATA%\DangerOS\taskbar-hidden.txt
//!     ("autohide_was=0|1"), and deletes it after restoring the taskbar. If that file exists
//!     while no dock runs, the taskbar must be restored (crash, kill, power loss).
//!   - `DangerOS-Dock.exe --restore-taskbar` restores and exits (used by disable.cmd).

use crate::shared::wide;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenEventW, OpenProcess, ResetEvent, SetEvent, TerminateProcess, PROCESS_TERMINATE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_SETSTATE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, IsWindowVisible, ShowWindow, SW_SHOWNA};

const EVENT_MODIFY_STATE: u32 = 0x0002;
pub const EXE: &str = "DangerOS-Dock.exe";
const QUIT_EVENT: &str = "Local\\DangerOSDockQuit";

pub fn exe_path() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(EXE))).unwrap_or_else(|| EXE.into())
}

pub fn found() -> bool {
    exe_path().exists()
}

pub fn marker_path() -> PathBuf {
    crate::config::dir().join("taskbar-hidden.txt")
}

/// Every DangerOS-Dock.exe in this session.
pub fn pids() -> Vec<u32> {
    let mut out = vec![];
    unsafe {
        let mut my_session = 0u32;
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut my_session);
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..n]);
                if name.eq_ignore_ascii_case(EXE) {
                    let mut s = 0u32;
                    if ProcessIdToSessionId(e.th32ProcessID, &mut s).is_ok() && s == my_session {
                        out.push(e.th32ProcessID);
                    }
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn signal(name: &str, reset: bool) -> bool {
    let n = wide(name);
    unsafe {
        match OpenEventW(SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE), false, PCWSTR(n.as_ptr())) {
            Ok(h) => {
                let ok = if reset { ResetEvent(h).is_ok() } else { SetEvent(h).is_ok() };
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// Shows the taskbar(s) again and puts back the auto-hide state the dock found. Safe to call any
/// time: without the marker file it only makes sure a hidden taskbar is visible.
pub fn restore_taskbar(why: &str) {
    let marker = marker_path();
    let text = std::fs::read_to_string(&marker).ok();
    unsafe {
        if let Some(t) = &text {
            let was = t.lines().find_map(|l| l.trim().strip_prefix("autohide_was=")).map(|v| v.trim() == "1").unwrap_or(false);
            let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default();
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: tray, ..Default::default() };
            abd.lParam = LPARAM(if was { 1 } else { 0 }); // ABS_AUTOHIDE
            SHAppBarMessage(ABM_SETSTATE, &mut abd);
        }
        let mut shown = 0;
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            if !IsWindowVisible(tray).as_bool() {
                let _ = ShowWindow(tray, SW_SHOWNA);
                shown += 1;
            }
        }
        let mut after = HWND::default();
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            if h.is_invalid() {
                break;
            }
            if !IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOWNA);
                shown += 1;
            }
            after = h;
        }
        if text.is_some() || shown > 0 {
            hlog!("dock: taskbar restored ({why}; marker {}, {shown} window(s) shown)", if text.is_some() { "found" } else { "absent" });
        }
    }
    let _ = std::fs::remove_file(marker);
}

// ------------------------------------------------------------------------------------------
// One dock for the whole suite. dock.toml's preset picks the program that draws it: "islands"
// is Danger Files' own dock (`files\dangerfiles.exe --dock`), every other preset is
// DangerOS-Dock.exe. Danger OS starts exactly one of them and stops the other, and Danger Files
// leaves its dock to Danger OS while it runs inside the suite (see apps/files rf-app suite.rs).
// ------------------------------------------------------------------------------------------

/// The engine dock.toml asks for, falling back to DangerOS-Dock.exe when Danger Files is missing.
pub fn wanted_engine() -> &'static str {
    let (doc, _) = danger_ui::dock_cfg::DockDoc::load();
    if doc.engine() == "files" && crate::files_exe().is_some() {
        "files"
    } else {
        "danger"
    }
}

/// Runs `dangerfiles.exe <arg>` and waits up to `ms` for its exit code.
fn files_cli(arg: &str, ms: u64) -> Option<i32> {
    use std::os::windows::process::CommandExt;
    let exe = crate::files_exe()?;
    let mut c = Command::new(exe).arg(arg).creation_flags(0x0800_0000).spawn().ok()?; // CREATE_NO_WINDOW
    let deadline = Instant::now() + Duration::from_millis(ms);
    loop {
        if let Ok(Some(st)) = c.try_wait() {
            return st.code();
        }
        if Instant::now() > deadline {
            let _ = c.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Is Danger Files' dock running (whoever started it)?
pub fn files_dock_running() -> bool {
    files_cli("--dock-ping", 3000) == Some(0)
}

/// Asks Danger Files' dock to quit.
pub fn stop_files_dock() {
    if files_cli("--dock-stop", 4000) == Some(0) {
        hlog!("dock: asked Danger Files' dock to stop");
    }
}

#[derive(Default)]
pub struct Dock {
    child: Option<Child>,
    starts: Vec<Instant>,
    gave_up: bool,
    /// Which engine `child` is ("danger" or "files").
    child_engine: &'static str,
}

impl Dock {
    pub fn running(&mut self) -> bool {
        if let Some(c) = &mut self.child {
            if let Ok(None) = c.try_wait() {
                return true;
            }
            self.child = None;
        }
        !pids().is_empty()
    }


    /// The process handle of the dock we started (the main loop waits on it, so a crash wakes
    /// the daemon at once - no polling).
    pub fn handle(&self) -> Option<HANDLE> {
        use std::os::windows::io::AsRawHandle;
        self.child.as_ref().map(|c| HANDLE(c.as_raw_handle()))
    }

    /// Called when the dock process we were waiting on has exited.
    pub fn on_exit(&mut self, want: bool) {
        let code = self.child.as_mut().and_then(|c| c.try_wait().ok().flatten()).map(|s| s.code().unwrap_or(-1));
        self.child = None;
        hlog!("dock: {} exited (code {:?})", if self.child_engine == "files" { "Danger Files' dock" } else { "DangerOS-Dock.exe" }, code);
        if marker_path().exists() {
            restore_taskbar("the dock exited without restoring it");
        }
        if want {
            self.ensure(true);
        }
    }

    pub fn ensure(&mut self, want: bool) {
        let engine = wanted_engine();
        if !want {
            self.gave_up = false;
            self.starts.clear();
            if self.running() {
                self.stop();
            }
            if self.child_engine == "files" || engine == "files" {
                self.stop_files();
            }
            return;
        }
        // the engine changed: stop the one that should no longer draw the dock
        if engine == "files" {
            if !pids().is_empty() {
                self.stop();
                self.gave_up = false;
                self.starts.clear();
            }
            if self.gave_up {
                return;
            }
            if self.child.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false) || files_dock_running() {
                return;
            }
            let now = Instant::now();
            self.starts.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
            if self.starts.len() >= 3 {
                self.gave_up = true;
                hlog!("dock: Danger Files' dock exited 3 times in 2 minutes; not restarting it until the dock is re-enabled");
                return;
            }
            if let Some(exe) = crate::files_exe() {
                match Command::new(&exe).arg("--dock").spawn() {
                    Ok(c) => {
                        hlog!("dock: started Danger Files' dock {} (pid {})", exe.display(), c.id());
                        self.child = Some(c);
                        self.child_engine = "files";
                        self.starts.push(now);
                    }
                    Err(e) => hlog!("dock: could not start Danger Files' dock: {e}"),
                }
            }
            return;
        }
        if self.child_engine == "files" {
            self.stop_files();
            self.gave_up = false;
            self.starts.clear();
        }
        if self.running() || self.gave_up {
            return;
        }
        let exe = exe_path();
        if !exe.exists() {
            hlog!("dock enabled but {} was not found", exe.display());
            return;
        }
        let now = Instant::now();
        self.starts.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
        if self.starts.len() >= 3 {
            self.gave_up = true;
            restore_taskbar("dock crash-loop guard");
            hlog!("dock: DangerOS-Dock.exe exited 3 times in 2 minutes; not restarting it until the dock is re-enabled");
            return;
        }
        signal(QUIT_EVENT, true);
        match Command::new(&exe).spawn() {
            Ok(c) => {
                hlog!("dock: started {} (pid {})", exe.display(), c.id());
                self.child = Some(c);
                self.child_engine = "danger";
                self.starts.push(now);
            }
            Err(e) => hlog!("dock: could not start {}: {e}", exe.display()),
        }
    }

    /// Stops Danger Files' dock (ours or not) and forgets our child.
    fn stop_files(&mut self) {
        stop_files_dock();
        if self.child_engine == "files" {
            if let Some(mut c) = self.child.take() {
                let deadline = Instant::now() + Duration::from_millis(1500);
                while matches!(c.try_wait(), Ok(None)) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = c.kill();
                let _ = c.try_wait();
            }
            self.child_engine = "";
        }
    }

    pub fn stop_if_running(&mut self) {
        if self.child_engine == "files" {
            self.stop_files();
        }
        if self.running() {
            self.stop();
        }
        if marker_path().exists() {
            restore_taskbar("dock stopped");
        }
    }

    pub fn stop(&mut self) {
        if self.child_engine == "files" {
            self.stop_files();
            return;
        }
        let asked = signal(QUIT_EVENT, false);
        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            let alive = self.child.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false) || !pids().is_empty();
            if !alive {
                break;
            }
            if Instant::now() > deadline {
                hlog!("dock: did not quit in time (quit event {}), terminating", if asked { "set" } else { "missing" });
                if let Some(c) = &mut self.child {
                    let _ = c.kill();
                }
                for pid in pids() {
                    unsafe {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            let _ = TerminateProcess(h, 0);
                            let _ = CloseHandle(h);
                        }
                    }
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.try_wait();
        }
        // The dock restores the taskbar itself on quit; this covers a forced stop.
        if marker_path().exists() {
            restore_taskbar("dock stopped");
        }
        hlog!("dock: stopped");
    }
}

/// Default pinned apps for a new dock.toml: the ones that exist on this PC.
pub fn default_apps() -> Vec<(String, String)> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
    let cands: Vec<(&str, String)> = vec![
        ("File Explorer", format!("{windir}\\explorer.exe")),
        ("Microsoft Edge", format!("{pf86}\\Microsoft\\Edge\\Application\\msedge.exe")),
        ("Microsoft Edge", format!("{pf}\\Microsoft\\Edge\\Application\\msedge.exe")),
        ("Notepad", format!("{windir}\\System32\\notepad.exe")),
        ("Paint", format!("{windir}\\System32\\mspaint.exe")),
        ("Task Manager", format!("{windir}\\System32\\Taskmgr.exe")),
    ];
    let mut out: Vec<(String, String)> = vec![];
    for (n, p) in cands {
        if std::path::Path::new(&p).exists() && !out.iter().any(|(m, _)| m == n) {
            out.push((n.to_string(), p));
        }
    }
    out.extend(suite_pins());
    out
}

/// The Danger OS pins every dock gets: Danger Files and the suite's own sections (drawn icons).
pub fn suite_pins() -> Vec<(String, String)> {
    use danger_ui::dock_look::Section;
    let mut out = vec![];
    if let Some(f) = crate::files_exe() {
        out.push((danger_ui::brand::FILES_NAME.to_string(), f.to_string_lossy().into_owned()));
    }
    for s in [Section::Optimize, Section::Widgets, Section::Settings] {
        out.push((s.label().to_string(), s.path().to_string()));
    }
    out
}

/// Once per dock.toml: adds the suite pins to an existing dock and switches it to the Danger Files
/// look (the Islands preset) when Danger Files is installed. Returns true when it changed the file.
pub fn migrate_v2(doc: &mut danger_ui::dock_cfg::DockDoc, fresh: bool) -> bool {
    if doc.get_bool("suite_v2", false) {
        return false;
    }
    doc.set_bool("suite_v2", true);
    // the old "Danger OS Settings" pin pointed at DangerOS.exe itself: the section pin replaces it
    if let Ok(me) = std::env::current_exe() {
        let me = me.to_string_lossy().to_ascii_lowercase();
        let apps: Vec<(String, String)> = doc.apps().into_iter().filter(|(_, p)| p.to_ascii_lowercase() != me).collect();
        doc.set_apps(&apps);
    }
    for (n, p) in suite_pins() {
        doc.ensure_app(&n, &p);
    }
    if crate::files_exe().is_some() && (fresh || doc.get_str("preset", "").is_empty()) {
        doc.apply_preset("islands");
    }
    true
}
