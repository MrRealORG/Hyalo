//! Loads danger_glass.dll into explorer.exe with a short-lived WH_GETMESSAGE hook
//! (documented SetWindowsHookEx mechanism; no CreateRemoteThread, no admin rights).
//! The DLL pins itself on load, so the hook is removed again right after.

use crate::shared::{dll_loaded_in, loaded_event_name, wide};
use std::path::Path;
use windows::core::{s, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HMODULE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, HOOKPROC, WH_GETMESSAGE, WM_NULL,
};

pub struct Injector {
    module: HMODULE,
    proc_: HOOKPROC,
}

impl Injector {
    /// Loads the DLL into DangerOS.exe (where it is inert) only to obtain the hook procedure.
    pub fn new(dll: &Path) -> Option<Injector> {
        let w = wide(&dll.to_string_lossy());
        unsafe {
            let module = match LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) {
                Ok(m) => m,
                Err(e) => {
                    hlog!("LoadLibrary({}) failed: {e}", dll.display());
                    return None;
                }
            };
            let Some(p) = GetProcAddress(module, s!("DangerOSGetMsgProc")) else {
                hlog!("DangerOSGetMsgProc export not found in {}", dll.display());
                return None;
            };
            Some(Injector { module, proc_: Some(std::mem::transmute(p)) })
        }
    }

    /// Injects into every explorer.exe of this session that does not have the DLL yet.
    pub fn inject_all(&self) -> usize {
        let pids = explorer_pids();
        hlog!("explorer.exe processes in this session: {:?}", pids);
        pids.into_iter().filter(|&pid| self.inject(pid)).count()
    }

    /// Returns true when the DLL is (now) loaded in `pid`.
    pub fn inject(&self, pid: u32) -> bool {
        if dll_loaded_in(pid) {
            return true;
        }
        // Try the taskbar thread first (main shell), then folder-window threads, then any window.
        let candidates = windows_of(pid);
        if candidates.is_empty() {
            hlog!("inject pid {pid}: no window found to hook (process has no visible windows yet)");
            return false;
        }
        for (hwnd, tid, cls) in candidates {
            if self.inject_thread(pid, hwnd, tid, &cls) {
                return true;
            }
        }
        false
    }

    fn inject_thread(&self, pid: u32, hwnd: HWND, tid: u32, cls: &str) -> bool {
        unsafe {
            let ev_name = loaded_event_name(pid);
            let ev = match CreateEventW(None, true, false, PCWSTR(ev_name.as_ptr())) {
                Ok(e) => e,
                Err(e) => {
                    hlog!("inject pid {pid}: CreateEvent failed: {e}");
                    return false;
                }
            };
            let hook = match SetWindowsHookExW(WH_GETMESSAGE, self.proc_, self.module, tid) {
                Ok(h) => h,
                Err(e) => {
                    hlog!("inject pid {pid}: SetWindowsHookEx(WH_GETMESSAGE, thread {tid} of {cls}) failed: {e}");
                    let _ = CloseHandle(ev);
                    return false;
                }
            };
            // Wake the thread so it processes a message and the system maps the DLL in.
            let posted = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0)).is_ok();
            let _ = PostThreadMessageW(tid, WM_NULL, WPARAM(0), LPARAM(0));
            let ok = WaitForSingleObject(ev, 4000) == WAIT_OBJECT_0;
            let _ = UnhookWindowsHookEx(hook);
            let _ = CloseHandle(ev);
            let loaded = ok || dll_loaded_in(pid);
            hlog!(
                "inject pid {pid}: hooked thread {tid} ({cls}), wake posted={posted}, DLL signalled={ok}, loaded={loaded}"
            );
            loaded
        }
    }
}

fn session_of(pid: u32) -> Option<u32> {
    let mut s = 0u32;
    unsafe { ProcessIdToSessionId(pid, &mut s).ok().map(|_| s) }
}

/// explorer.exe processes in the current session.
pub fn explorer_pids() -> Vec<u32> {
    let mut out = Vec::new();
    let my_session = session_of(unsafe { GetCurrentProcessId() });
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                if name.eq_ignore_ascii_case("explorer.exe") && session_of(e.th32ProcessID) == my_session {
                    out.push(e.th32ProcessID);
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

struct Find {
    pid: u32,
    found: Vec<(HWND, u32, String)>,
}

fn class_of(hwnd: HWND) -> String {
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut cls) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&cls[..n as usize])
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let f = &mut *(lp.0 as *mut Find);
    let mut pid = 0u32;
    let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == f.pid && tid != 0 && IsWindowVisible(hwnd).as_bool() && !f.found.iter().any(|x| x.1 == tid) {
        f.found.push((hwnd, tid, class_of(hwnd)));
    }
    BOOL(1)
}

/// UI threads of `pid` that pump messages: taskbar first, then folder windows, then the rest.
fn windows_of(pid: u32) -> Vec<(HWND, u32, String)> {
    let mut f = Find { pid, found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut f as *mut Find as isize));
    }
    let rank = |c: &str| match c {
        "Shell_TrayWnd" => 0,
        "CabinetWClass" => 1,
        _ => 2,
    };
    f.found.sort_by_key(|x| rank(&x.2));
    f.found.truncate(3);
    f.found
}
