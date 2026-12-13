//! %APPDATA%\DangerOS\widgets.log. Rare events only, plus "first hit" diagnostics: each key is
//! logged once per run, so steady-state operation writes nothing.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

const MAX_BYTES: u64 = 512 * 1024;
static ONCE: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("DangerOS")
}

pub fn path() -> PathBuf {
    dir().join("widgets.log")
}

pub fn rotate() {
    let p = path();
    if let Ok(m) = std::fs::metadata(&p) {
        if m.len() > MAX_BYTES {
            let old = dir().join("widgets.old.log");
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
/// Lines a runaway caller tried to write beyond the rate limit (reported on the next line).
static DROPPED: AtomicU32 = AtomicU32::new(0);

pub fn write(msg: &str) {
    // v0.4.1: the log can never become a disk/CPU hog: max 20 lines/s and 2 MB per run.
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
    super::guard::count(super::guard::C::Log);
    let _ = std::fs::create_dir_all(dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        if f.metadata().map(|m| m.len() > 2 * MAX_BYTES * 2).unwrap_or(false) {
            FULL.store(true, Ordering::Relaxed);
            let _ = f.write_all(b"log size limit reached; further lines suppressed until restart\r\n");
            return;
        }
        let dropped = DROPPED.swap(0, Ordering::Relaxed);
        let extra = if dropped > 0 { format!(" ({dropped} earlier lines suppressed by the rate limit)") } else { String::new() };
        let line = format!("{} [widgets pid {}] {}{}\r\n", timestamp(), std::process::id(), msg, extra);
        let _ = f.write_all(line.as_bytes());
    }
}

/// Logs `msg` only the first time `key` is seen in this process.
pub fn once(key: &'static str, msg: &str) {
    let mut g = ONCE.lock().unwrap_or_else(|e| e.into_inner());
    let set = g.get_or_insert_with(HashSet::new);
    if set.insert(key) {
        drop(g);
        write(msg);
    }
}

#[macro_export]
macro_rules! wlog {
    ($($arg:tt)*) => { $crate::win::log::write(&format!($($arg)*)) };
}

#[macro_export]
macro_rules! wlog_once {
    ($key:expr, $($arg:tt)*) => { $crate::win::log::once($key, &format!($($arg)*)) };
}
