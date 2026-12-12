//! "Run at startup" via HKCU\Software\Microsoft\Windows\CurrentVersion\Run (no admin needed).

use crate::shared::wide;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Hyalo");

fn open() -> Option<HKEY> {
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(HKEY_CURRENT_USER, RUN, 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None)
            .ok()
            .ok()?;
    }
    Some(key)
}

pub fn set(enabled: bool) -> bool {
    let Some(key) = open() else { return false };
    let ok = unsafe {
        if enabled {
            let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let v = wide(&format!("\"{exe}\" --tray"));
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            RegSetValueExW(key, NAME, 0, REG_SZ, Some(bytes)).is_ok()
        } else {
            let r = RegDeleteValueW(key, NAME);
            r.is_ok() || r.0 == 2 /* ERROR_FILE_NOT_FOUND */
        }
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    ok
}
