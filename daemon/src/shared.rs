//! Rust mirror of shared/danger_shared.h. Keep both files in sync.

use crate::config::Config;
use std::sync::atomic::{fence, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{OpenEventW, SetEvent, SYNCHRONIZATION_ACCESS_RIGHTS};

pub const DANGER_MAGIC: u32 = 0x4F4C_4148;
pub const DANGER_ABI_VERSION: u32 = 1;
pub const DANGER_MAP_SIZE: u32 = 4096;
const EVENT_MODIFY_STATE: u32 = 0x0002;

#[repr(C, packed(4))]
#[derive(Clone, Copy, Default)]
pub struct DangerOSSharedConfig {
    pub magic: u32,
    pub abi_version: u32,
    pub size: u32,
    pub generation: u32,
    pub enabled: u32,
    pub mode: u32,
    pub lite: u32,
    pub tint_auto: u32,
    pub tint_rgb: u32,
    pub opacity: u32,
    pub clear_backgrounds: u32,
    pub glass_text: u32,
    /// v0.4: Windows 10 glass title strip (caption band shrunk to the caption buttons).
    pub glass_titlebar: u32,
    /// v0.4: see-through parts switched OFF (bit 0 nav pane, 1 ribbon, 2 status bar, 3 address/search).
    pub parts_off: u32,
    /// v0.4: text shadow + minimum auto tint for readability.
    pub readability: u32,
    /// v0.6: bit 0 solid toolbar band, bit 1 rounded selection pills.
    pub style_flags: u32,
    pub accent_rgb: u32,
    pub band_rgb: u32,
    /// 0..255 (0 = DLL default)
    pub shadow_alpha: u32,
    /// 0..255 black over the navigation pane
    pub nav_shade: u32,
}

const _: () = assert!(std::mem::size_of::<DangerOSSharedConfig>() == 80);

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn reload_event_name(pid: u32) -> Vec<u16> {
    wide(&format!("Local\\DangerOSReload_{pid}"))
}

pub fn loaded_event_name(pid: u32) -> Vec<u16> {
    wide(&format!("Local\\DangerOSLoaded_{pid}"))
}

pub struct SharedBlock {
    _map: HANDLE,
    view: *mut DangerOSSharedConfig,
}

impl SharedBlock {
    pub fn create() -> Option<SharedBlock> {
        unsafe {
            let map = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, DANGER_MAP_SIZE, w!("Local\\DangerOSConfig_v1")).ok()?;
            let view: MEMORY_MAPPED_VIEW_ADDRESS = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, DANGER_MAP_SIZE as usize);
            if view.Value.is_null() {
                let _ = CloseHandle(map);
                return None;
            }
            Some(SharedBlock { _map: map, view: view.Value as *mut DangerOSSharedConfig })
        }
    }

    /// Seqlock write: odd generation while writing, even when done.
    pub fn publish(&self, c: &Config, enabled_override: Option<bool>, force_lite: bool) {
        let (tint_auto, tint_rgb) = c.tint_rgb();
        let mut s = DangerOSSharedConfig {
            magic: DANGER_MAGIC,
            abi_version: DANGER_ABI_VERSION,
            size: std::mem::size_of::<DangerOSSharedConfig>() as u32,
            generation: 0,
            enabled: enabled_override.unwrap_or(c.enabled) as u32,
            mode: c.mode.as_u32(),
            lite: (c.lite || force_lite) as u32,
            tint_auto: tint_auto as u32,
            tint_rgb,
            opacity: c.opacity.min(100) as u32,
            clear_backgrounds: c.clear_backgrounds as u32,
            glass_text: c.glass_text as u32,
            glass_titlebar: c.glass_titlebar as u32,
            parts_off: c.parts_off(),
            readability: c.readability as u32,
            style_flags: (c.band_solid as u32) | ((c.pill_selection as u32) << 1),
            accent_rgb: c.accent_rgb(),
            band_rgb: c.band_rgb(crate::dark_mode()),
            // 0 % stays 0 (= off is expressed by readability); scale so 43 % ~ the v0.5 110
            shadow_alpha: if c.text_shadow == 0 { 1 } else { (c.text_shadow as u32 * 255 / 100).clamp(1, 255) },
            nav_shade: c.nav_shade as u32 * 255 / 100,
        };
        unsafe {
            let gen_ptr = std::ptr::addr_of_mut!((*self.view).generation);
            let mut gen = std::ptr::read_volatile(gen_ptr);
            if gen & 1 == 1 {
                gen = gen.wrapping_add(1);
            }
            std::ptr::write_volatile(gen_ptr, gen.wrapping_add(1)); // odd: writing
            fence(Ordering::SeqCst);
            s.generation = gen.wrapping_add(1);
            std::ptr::write_volatile(self.view, s);
            fence(Ordering::SeqCst);
            std::ptr::write_volatile(gen_ptr, gen.wrapping_add(2)); // even: done
            fence(Ordering::SeqCst);
        }
    }
}

/// True when danger_glass.dll is already loaded in `pid` (its reload event exists).
pub fn dll_loaded_in(pid: u32) -> bool {
    let name = reload_event_name(pid);
    unsafe {
        match OpenEventW(SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE), false, PCWSTR(name.as_ptr())) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// True when the engine loaded in `pid` is v0.6 or newer (it creates Local\\DangerOSEngine6_<pid>).
pub fn engine_v4_in(pid: u32) -> bool {
    let name = wide(&format!("Local\\DangerOSEngine6_{pid}"));
    unsafe {
        match OpenEventW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000 /* SYNCHRONIZE */), false, PCWSTR(name.as_ptr())) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Wakes the DLL in `pid` so it re-reads the shared block. Returns false if no DLL there.
pub fn signal_reload(pid: u32) -> bool {
    let name = reload_event_name(pid);
    unsafe {
        match OpenEventW(SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE), false, PCWSTR(name.as_ptr())) {
            Ok(h) => {
                let ok = SetEvent(h).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}
