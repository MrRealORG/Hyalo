//! Clean Explorer restart (used by Uninstall and "Restart Explorer"): the Restart Manager asks
//! Explorer to close gracefully and starts it again, which unloads danger_glass.dll.

use crate::inject::explorer_pids;
use crate::shared::wide;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::RestartManager::{
    RmEndSession, RmForceShutdown, RmRegisterResources, RmRestart, RmShutdown, RmStartSession,
    RM_UNIQUE_PROCESS, CCH_RM_SESSION_KEY,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetProcessTimes, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};

fn start_time(pid: u32) -> Option<FILETIME> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let r = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
        let _ = CloseHandle(h);
        r.ok().map(|_| c)
    }
}

/// Restarts every explorer.exe of this session. Falls back to launching explorer.exe if the
/// shell did not come back on its own.
pub fn restart() -> bool {
    let procs: Vec<RM_UNIQUE_PROCESS> = explorer_pids()
        .into_iter()
        .filter_map(|pid| start_time(pid).map(|t| RM_UNIQUE_PROCESS { dwProcessId: pid, ProcessStartTime: t }))
        .collect();
    let mut ok = false;
    unsafe {
        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        if RmStartSession(&mut session, 0, PWSTR(key.as_mut_ptr())).is_ok() {
            if !procs.is_empty() && RmRegisterResources(session, None, Some(&procs), None).is_ok() {
                let shut = RmShutdown(session, 0, None).is_ok()
                    || RmShutdown(session, RmForceShutdown.0 as u32, None).is_ok();
                if shut {
                    ok = RmRestart(session, 0, None).is_ok();
                }
            }
            let _ = RmEndSession(session);
        }
    }
    // Give the shell a moment, then make sure it is running.
    std::thread::sleep(std::time::Duration::from_millis(2500));
    if explorer_pids().is_empty() {
        ok = launch_explorer();
    }
    ok
}

pub fn launch_explorer() -> bool {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut cmd = wide(&format!("\"{windir}\\explorer.exe\""));
    unsafe {
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessW(
            PCWSTR::null(),
            PWSTR(cmd.as_mut_ptr()),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        if r.is_ok() {
            let _ = CloseHandle(pi.hProcess);
            let _ = CloseHandle(pi.hThread);
            true
        } else {
            false
        }
    }
}
