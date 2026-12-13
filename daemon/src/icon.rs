//! The Danger OS icon for the tray and the settings window: the app's own icon resource (id 1, `shared/res/logo-suite.ico`,
//! compiled in by build.rs) at the size Windows asks for. Falls back to the stock application icon when the exe has no
//! resources (a cross-compiled test build).

use windows::core::PCWSTR;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadIconW, LoadImageW, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXSMICON,
};

/// `enabled` is kept for the callers: the tray tooltip says when the glass is off, the icon stays the brand mark.
pub fn make(enabled: bool) -> HICON {
    let _ = enabled;
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
        if let Ok(inst) = GetModuleHandleW(None) {
            if let Ok(h) = LoadImageW(inst, PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                if !h.is_invalid() {
                    return HICON(h.0);
                }
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

/// The large icon (window icon in Alt+Tab).
pub fn make_large() -> HICON {
    unsafe {
        if let Ok(inst) = GetModuleHandleW(None) {
            if let Ok(h) = LoadImageW(inst, PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, windows::Win32::UI::WindowsAndMessaging::LR_DEFAULTSIZE) {
                if !h.is_invalid() {
                    return HICON(h.0);
                }
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}
