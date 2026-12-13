//! Starts and stops DangerOS-Widgets.exe (same folder as DangerOS.exe) to match widgets.toml's
//! `enabled`, and pokes it into layout-edit mode.
//!
//! Contract with DangerOS-Widgets.exe:
//!   - it reads %APPDATA%\DangerOS\widgets.toml and reloads it when the file changes;
//!   - it exits when the named event Local\DangerOSWidgetsQuit is set;
//!   - it enters drag/edit mode when Local\DangerOSWidgetsEdit is set.

use crate::shared::wide;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenEventW, OpenProcess, ResetEvent, SetEvent, TerminateProcess, PROCESS_TERMINATE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};

const EVENT_MODIFY_STATE: u32 = 0x0002;
pub const EXE: &str = "DangerOS-Widgets.exe";

pub fn exe_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(EXE)))
        .unwrap_or_else(|| EXE.into())
}

pub fn found() -> bool {
    exe_path().exists()
}

/// Every DangerOS-Widgets.exe in this session (by image name).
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

#[derive(Default)]
pub struct Widgets {
    child: Option<Child>,
    starts: Vec<Instant>,
    gave_up: bool,
}

impl Widgets {
    pub fn running(&mut self) -> bool {
        if let Some(c) = &mut self.child {
            if let Ok(None) = c.try_wait() {
                return true;
            }
            self.child = None;
        }
        !pids().is_empty()
    }

    /// Starts or stops the widgets process so that it matches `want`.
    pub fn ensure(&mut self, want: bool) {
        if !want {
            self.gave_up = false;
            self.starts.clear();
            if self.running() {
                self.stop();
            }
            return;
        }
        if self.running() || self.gave_up {
            return;
        }
        let exe = exe_path();
        if !exe.exists() {
            hlog!("widgets enabled but {} was not found", exe.display());
            return;
        }
        // Crash-loop guard: three starts within two minutes and we stop trying until re-enabled.
        let now = Instant::now();
        self.starts.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
        if self.starts.len() >= 3 {
            self.gave_up = true;
            hlog!("widgets: DangerOS-Widgets.exe exited 3 times in 2 minutes; not restarting it until widgets are re-enabled");
            return;
        }
        // A quit event left signalled by an earlier run would make the new process exit at once.
        signal("Local\\DangerOSWidgetsQuit", true);
        match Command::new(&exe).spawn() {
            Ok(c) => {
                hlog!("widgets: started {} (pid {})", exe.display(), c.id());
                self.child = Some(c);
                self.starts.push(now);
            }
            Err(e) => hlog!("widgets: could not start {}: {e}", exe.display()),
        }
    }

    pub fn stop_if_running(&mut self) {
        if self.running() {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        let asked = signal("Local\\DangerOSWidgetsQuit", false);
        let deadline = Instant::now() + Duration::from_millis(1200);
        loop {
            let alive = self.child.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false) || !pids().is_empty();
            if !alive {
                break;
            }
            if Instant::now() > deadline {
                hlog!("widgets: did not quit in time (quit event {}), terminating", if asked { "set" } else { "missing" });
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
            std::thread::sleep(Duration::from_millis(60));
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.try_wait();
        }
        hlog!("widgets: stopped");
    }

    /// Asks the widgets to enter layout-edit (drag) mode, starting them first if needed.
    pub fn edit_layout(&mut self) {
        if !self.running() {
            self.gave_up = false;
            self.ensure(true);
        }
        // A freshly started engine needs a moment to create its events.
        let mut ok = false;
        for _ in 0..25 {
            ok = signal("Local\\DangerOSWidgetsEdit", false);
            if ok {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        hlog!("widgets: edit layout requested (event {})", if ok { "set" } else { "not found" });
    }

    /// Opens the widget gallery on the desktop (v0.5), starting the widgets first if needed.
    pub fn open_gallery(&mut self) {
        if !self.running() {
            self.gave_up = false;
            self.ensure(true);
        }
        let mut ok = false;
        for _ in 0..25 {
            ok = signal("Local\\DangerOSWidgetsGallery", false);
            if ok {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        hlog!("widgets: desktop gallery requested (event {})", if ok { "set" } else { "not found" });
    }
}

/// Asks DangerOS-Widgets.exe to write its performance readout (widgets-perf.txt).
pub fn request_perf() -> bool {
    signal("Local\\DangerOSWidgetsPerf", false)
}
