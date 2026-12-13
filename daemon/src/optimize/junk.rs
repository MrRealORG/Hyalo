//! The junk cleaner: temporary files, the thumbnail cache, crash dumps, browser caches (only while that browser is closed),
//! the Recycle Bin, and, with administrator rights, Windows' Temp folder, the Windows Update download cache and the Delivery
//! Optimization cache. Scan shows the size of each first; only what the user leaves selected is cleaned, after a confirmation.
//! Files in use are skipped, never forced.

use danger_ui::optimize::JunkRow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO};

struct Cat {
    key: &'static str,
    label: &'static str,
    desc: &'static str,
    admin: bool,
    /// Exe names of a browser that must be closed first.
    browser: &'static [&'static str],
    selected: bool,
}

const CATS: [Cat; 11] = [
    Cat { key: "temp", label: "Your temporary files", desc: "%TEMP%, files older than a day", admin: false, browser: &[], selected: true },
    Cat { key: "thumbs", label: "Thumbnail cache", desc: "Windows makes the pictures again when needed", admin: false, browser: &[], selected: true },
    Cat { key: "dumps", label: "Crash dumps and error reports", desc: "Old crash dumps and Windows Error Reporting files", admin: false, browser: &[], selected: true },
    Cat { key: "chrome", label: "Chrome cache", desc: "Cached web files; history, passwords and sign-ins stay", admin: false, browser: &["chrome.exe"], selected: true },
    Cat { key: "edge", label: "Edge cache", desc: "Cached web files; history, passwords and sign-ins stay", admin: false, browser: &["msedge.exe"], selected: true },
    Cat { key: "firefox", label: "Firefox cache", desc: "Cached web files; history, passwords and sign-ins stay", admin: false, browser: &["firefox.exe"], selected: true },
    Cat { key: "recycle", label: "Recycle Bin", desc: "Emptied for good", admin: false, browser: &[], selected: false },
    Cat { key: "wintemp", label: "Windows temporary files", desc: "C:\\Windows\\Temp, files older than a day", admin: true, browser: &[], selected: false },
    Cat { key: "wu", label: "Windows Update downloads", desc: "Installed update files; Windows downloads again what it still needs", admin: true, browser: &[], selected: false },
    Cat { key: "do", label: "Delivery Optimization cache", desc: "Update pieces kept to share with other PCs", admin: true, browser: &[], selected: false },
    Cat { key: "dx", label: "DirectX shader cache", desc: "Games and apps rebuild it as they run", admin: false, browser: &[], selected: false },
];

fn env(p: &str) -> Option<PathBuf> {
    std::env::var_os(p).map(PathBuf::from)
}

fn windir() -> PathBuf {
    env("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// Chromium cache folders of every profile under `user_data`.
fn chromium_caches(user_data: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    let Ok(rd) = std::fs::read_dir(user_data) else { return v };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        for sub in [r"Cache\Cache_Data", "Code Cache", "GPUCache", r"Service Worker\CacheStorage"] {
            let c = p.join(sub);
            if c.is_dir() {
                v.push(c);
            }
        }
    }
    let g = user_data.join("ShaderCache");
    if g.is_dir() {
        v.push(g);
    }
    v
}

/// The folders (or files, for the thumbnail cache) a category covers, and the minimum age of a file to count.
fn targets(key: &str) -> (Vec<PathBuf>, u64, Option<&'static str>) {
    let local = env("LOCALAPPDATA");
    match key {
        "temp" => (env("TEMP").into_iter().collect(), 24 * 3600, None),
        "thumbs" => (local.map(|l| l.join(r"Microsoft\Windows\Explorer")).into_iter().collect(), 0, Some("thumbcache_")),
        "dumps" => {
            let mut v = vec![];
            if let Some(l) = &local {
                v.push(l.join("CrashDumps"));
                v.push(l.join(r"Microsoft\Windows\WER\ReportArchive"));
                v.push(l.join(r"Microsoft\Windows\WER\ReportQueue"));
            }
            (v, 0, None)
        }
        "chrome" => (local.map(|l| chromium_caches(&l.join(r"Google\Chrome\User Data"))).unwrap_or_default(), 0, None),
        "edge" => (local.map(|l| chromium_caches(&l.join(r"Microsoft\Edge\User Data"))).unwrap_or_default(), 0, None),
        "firefox" => {
            let mut v = vec![];
            if let Some(l) = &local {
                if let Ok(rd) = std::fs::read_dir(l.join(r"Mozilla\Firefox\Profiles")) {
                    for e in rd.flatten() {
                        let c = e.path().join("cache2");
                        if c.is_dir() {
                            v.push(c);
                        }
                    }
                }
            }
            (v, 0, None)
        }
        "dx" => (local.map(|l| l.join("D3DSCache")).into_iter().collect(), 0, None),
        "wintemp" => (vec![windir().join("Temp")], 24 * 3600, None),
        "wu" => (vec![windir().join(r"SoftwareDistribution\Download")], 0, None),
        "do" => (vec![windir().join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache")], 0, None),
        _ => (vec![], 0, None),
    }
}

fn old_enough(m: &std::fs::Metadata, min_age: u64) -> bool {
    if min_age == 0 {
        return true;
    }
    let t = m.modified().unwrap_or(SystemTime::now());
    SystemTime::now().duration_since(t).unwrap_or(Duration::ZERO).as_secs() >= min_age
}

/// (bytes, files) under `dir`; None when the folder can't be read (no rights).
fn measure(dir: &Path, min_age: u64, prefix: Option<&str>) -> Option<(u64, u64)> {
    let rd = std::fs::read_dir(dir).ok()?;
    let (mut b, mut n) = (0u64, 0u64);
    let mut stack: Vec<PathBuf> = vec![];
    let mut first = Some(rd);
    let mut budget = 500_000u32;
    loop {
        let rd = match first.take() {
            Some(r) => r,
            None => match stack.pop() {
                Some(d) => match std::fs::read_dir(&d) {
                    Ok(r) => r,
                    Err(_) => continue,
                },
                None => break,
            },
        };
        for e in rd.flatten() {
            budget = budget.saturating_sub(1);
            if budget == 0 {
                return Some((b, n));
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if prefix.is_none() {
                    stack.push(e.path());
                }
            } else if let Ok(m) = e.metadata() {
                if let Some(p) = prefix {
                    if !e.file_name().to_string_lossy().to_ascii_lowercase().starts_with(p) {
                        continue;
                    }
                }
                if old_enough(&m, min_age) {
                    b += m.len();
                    n += 1;
                }
            }
        }
    }
    Some((b, n))
}

/// Deletes what can be deleted under `dir` (files older than `min_age` seconds), then the folders left empty. Returns bytes freed.
pub fn empty_dir(dir: &Path, min_age: u64) -> u64 {
    empty_dir_prefix(dir, min_age, None)
}

fn empty_dir_prefix(dir: &Path, min_age: u64, prefix: Option<&str>) -> u64 {
    let mut freed = 0;
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_symlink() {
            // never follow a link out of the folder; remove the link itself
            if prefix.is_none() {
                let _ = std::fs::remove_dir(&p).or_else(|_| std::fs::remove_file(&p));
            }
            continue;
        }
        if ft.is_dir() {
            if prefix.is_none() {
                freed += empty_dir_prefix(&p, min_age, None);
                let _ = std::fs::remove_dir(&p);
            }
        } else if let Ok(m) = e.metadata() {
            if let Some(px) = prefix {
                if !e.file_name().to_string_lossy().to_ascii_lowercase().starts_with(px) {
                    continue;
                }
            }
            if old_enough(&m, min_age) && std::fs::remove_file(&p).is_ok() {
                freed += m.len();
            }
        }
    }
    freed
}

fn recycle_bin() -> (u64, u64) {
    let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe {
        if SHQueryRecycleBinW(PCWSTR::null(), &mut q).is_ok() {
            return (q.i64Size.max(0) as u64, q.i64NumItems.max(0) as u64);
        }
    }
    (0, 0)
}

fn running(exes: &[&str]) -> bool {
    if exes.is_empty() {
        return false;
    }
    super::sys::processes().iter().any(|(_, n)| exes.iter().any(|e| n.eq_ignore_ascii_case(e)))
}

/// Measures every category (sizes only; nothing is changed).
pub fn scan() -> Vec<JunkRow> {
    let mut out = vec![];
    for c in CATS.iter() {
        let blocked = if running(c.browser) {
            Some(format!("Close {} first", c.label.trim_end_matches(" cache")))
        } else {
            None
        };
        let (bytes, files) = if c.key == "recycle" {
            let (b, n) = recycle_bin();
            (Some(b), n)
        } else {
            let (dirs, min_age, prefix) = targets(c.key);
            if dirs.is_empty() && !matches!(c.key, "chrome" | "edge" | "firefox") {
                (None, 0)
            } else {
                let mut total: Option<(u64, u64)> = if dirs.is_empty() { Some((0, 0)) } else { None };
                for d in &dirs {
                    if let Some((b, n)) = measure(d, min_age, prefix) {
                        let t = total.get_or_insert((0, 0));
                        t.0 += b;
                        t.1 += n;
                    }
                }
                (total.map(|t| t.0), total.map(|t| t.1).unwrap_or(0))
            }
        };
        // a browser that is not installed is left out
        if matches!(c.key, "chrome" | "edge" | "firefox") && targets(c.key).0.is_empty() {
            continue;
        }
        out.push(JunkRow {
            key: c.key.into(),
            label: c.label.into(),
            desc: c.desc.into(),
            bytes,
            files,
            admin: c.admin,
            blocked,
            selected: c.selected && bytes.unwrap_or(0) > 0,
        });
    }
    out
}

/// Cleans the chosen categories. Admin ones go to the elevated helper in one batch. Returns (bytes freed by the
/// non-admin part, messages).
pub fn clean(keys: &[String], owner: HWND) -> (u64, Vec<String>) {
    let mut freed = 0;
    let mut msgs = vec![];
    let mut admin_ops = vec![];
    for k in keys {
        let Some(c) = CATS.iter().find(|c| c.key == k) else { continue };
        if running(c.browser) {
            msgs.push(format!("{} skipped: the browser is open", c.label));
            continue;
        }
        if c.admin {
            admin_ops.push(super::elevated::Op::Clean(c.key.to_string()));
            continue;
        }
        if c.key == "recycle" {
            let (b, _) = recycle_bin();
            unsafe {
                if SHEmptyRecycleBinW(owner, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND).is_ok() {
                    freed += b;
                }
            }
            continue;
        }
        let (dirs, min_age, prefix) = targets(c.key);
        for d in dirs {
            freed += empty_dir_prefix(&d, min_age, prefix);
        }
    }
    if !admin_ops.is_empty() {
        if let Err(e) = super::elevated::apply(&admin_ops) {
            msgs.push(e);
        }
    }
    (freed, msgs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empties_old_files_only() {
        let d = std::env::temp_dir().join(format!("dangeros-junk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a.tmp"), b"12345").unwrap();
        std::fs::write(d.join("sub/b.tmp"), b"123").unwrap();
        assert_eq!(measure(&d, 0, None), Some((8, 2)));
        assert_eq!(measure(&d, 3600, None), Some((0, 0)), "fresh files are not old enough");
        assert_eq!(empty_dir(&d, 3600), 0);
        assert_eq!(empty_dir(&d, 0), 8);
        assert!(d.exists() && std::fs::read_dir(&d).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
