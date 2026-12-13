//! v0.6: "Collapse the ribbon". Sets File Explorer's own ribbon-minimized preference (the value
//! Explorer itself writes when you press Ctrl+F1) and keeps a backup of what it was, so turning
//! the option off, choosing another look, or uninstalling puts the user's choice back.
//!   HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Ribbon  MinimizedStateTabletModeOff (DWORD)
//! New folder windows pick it up; already open windows keep their ribbon until reopened (or
//! Explorer restarts). Windows 11's File Explorer has no ribbon, so this does nothing there.

use crate::shared::wide;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD};

const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Ribbon";
const VAL: &str = "MinimizedStateTabletModeOff";

fn backup_path() -> std::path::PathBuf {
    crate::config::dir().join("ribbon-backup.txt")
}

fn read() -> Option<u32> {
    let (k, v) = (wide(KEY), wide(VAL));
    let mut data = 0u32;
    let mut cb = 4u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut data as *mut u32 as *mut _), Some(&mut cb))
            .is_ok()
            .then_some(data)
    }
}

fn write(val: Option<u32>) -> bool {
    let (k, v) = (wide(KEY), wide(VAL));
    unsafe {
        match val {
            Some(d) => RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), REG_DWORD.0, Some(&d as *const u32 as *const _), 4).is_ok(),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr())).is_ok(),
        }
    }
}

/// Brings the registry in line with `collapse` (only touches it when something must change).
pub fn apply(collapse: bool) {
    if crate::os_build() >= 22000 {
        return;
    }
    let have_backup = backup_path().exists();
    if collapse {
        if !have_backup {
            let cur = read();
            let _ = std::fs::create_dir_all(crate::config::dir());
            let _ = std::fs::write(backup_path(), match cur {
                Some(v) => v.to_string(),
                None => "absent".into(),
            });
            if cur != Some(1) {
                let ok = write(Some(1));
                hlog!("ribbon: collapsed for new folder windows (was {:?}, set ok={ok})", cur);
            }
        }
    } else if have_backup {
        restore();
    }
}

/// Puts back the value saved before Danger OS collapsed the ribbon.
pub fn restore() {
    let Ok(t) = std::fs::read_to_string(backup_path()) else { return };
    let prev = t.trim().parse::<u32>().ok();
    // Only undo our own change: if the user toggled the ribbon by hand since, keep theirs.
    if read() == Some(1) {
        let ok = write(prev);
        hlog!("ribbon: restored to {:?} (ok={ok})", prev);
    }
    let _ = std::fs::remove_file(backup_path());
}
