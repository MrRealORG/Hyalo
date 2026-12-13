//! Diagnostic log shared with danger_glass.dll: %APPDATA%\DangerOS\dangeros.log.
//! Only rare events are written (start, injection, settings changes). Each line is a single
//! append, so the daemon and the DLL inside Explorer can write to the same file.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

const MAX_BYTES: u64 = 1024 * 1024;

pub fn path() -> PathBuf {
    crate::config::dir().join("dangeros.log")
}

/// Called once at daemon start: keeps the log small by moving a big one to dangeros.old.log.
pub fn rotate() {
    let p = path();
    if let Ok(m) = std::fs::metadata(&p) {
        if m.len() > MAX_BYTES {
            let old = crate::config::dir().join("dangeros.old.log");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&p, &old);
        }
    }
}

fn timestamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

static FULL: AtomicBool = AtomicBool::new(false);
static SEC: AtomicU64 = AtomicU64::new(0);
static IN_SEC: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicU32 = AtomicU32::new(0);

pub fn write(msg: &str) {
    // v0.4.1: never a disk/CPU hog: max 20 lines/s; stop at 4 MB (the DLL stops there too).
    if FULL.load(Ordering::Relaxed) {
        return;
    }
    let sec = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    if SEC.swap(sec, Ordering::Relaxed) != sec {
        IN_SEC.store(0, Ordering::Relaxed);
    }
    if IN_SEC.fetch_add(1, Ordering::Relaxed) >= 20 {
        DROPPED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    crate::guard::count(crate::guard::C::Log);
    let _ = std::fs::create_dir_all(crate::config::dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        if f.metadata().map(|m| m.len() > 4 * MAX_BYTES).unwrap_or(false) {
            FULL.store(true, Ordering::Relaxed);
            return;
        }
        let dropped = DROPPED.swap(0, Ordering::Relaxed);
        let extra = if dropped > 0 { format!(" ({dropped} earlier lines suppressed by the rate limit)") } else { String::new() };
        let line = format!("{} [daemon pid {}] {}{}\r\n", timestamp(), std::process::id(), msg, extra);
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! hlog {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
