//! Danger Files inside the Danger OS suite (DangerOS.exe next to this folder): one accent, one
//! dock, and shortcuts into Danger OS (Optimize, Free up space, the dock's styles).
//!
//! THE DOCK. Danger OS owns the suite's single dock: its "Islands" style is this app's own dock
//! (`dangerfiles.exe --dock`, started and stopped by DangerOS.exe), every other style is
//! DangerOS-Dock.exe. While the suite owns it (%APPDATA%\DangerOS\dock.toml exists), this app's
//! "Show the dock" switch starts and stops nothing, so two docks never run at once.
//! `--dock-ping` / `--dock-stop` let Danger OS ask about and stop this app's dock.

use std::path::PathBuf;

/// Danger OS indigo, the suite's one accent.
pub const ACCENT: u32 = 0x5E5CE6;

/// DangerOS.exe: beside this exe or one folder up (the suite ships Danger Files in `files\`).
pub fn daemon_exe() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let dir = me.parent()?;
    [dir.join("DangerOS.exe"), dir.parent()?.join("DangerOS.exe")].into_iter().find(|p| p.exists())
}

/// Running as part of the Danger OS suite.
pub fn present() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| daemon_exe().is_some())
}

/// The suite's dock settings file.
fn dock_toml() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("DangerOS").join("dock.toml"))
}

/// Danger OS decides which dock runs (see the module note).
pub fn owns_dock() -> bool {
    present() && dock_toml().is_some_and(|p| p.exists())
}

/// Opens a part of Danger OS: `args` for DangerOS.exe, e.g. `["--settings", "optimize"]`.
pub fn open(args: &[&str]) -> bool {
    let Some(exe) = daemon_exe() else { return false };
    match std::process::Command::new(exe).args(args).spawn() {
        Ok(_) => true,
        Err(e) => {
            log::warn!("suite: could not start Danger OS: {e}");
            false
        }
    }
}

/// Optimize, on its cleanup part (the drive cards' "Free up space").
pub fn open_cleanup(drive: Option<&std::path::Path>) -> bool {
    match drive.map(|d| d.to_string_lossy().trim_end_matches('\\').to_string()) {
        Some(d) if !d.is_empty() => open(&["--settings", "optimize", "--drive", &d]),
        _ => open(&["--settings", "optimize"]),
    }
}

/// A drive bar's colour for how full it is: the accent while there is room, amber when it gets
/// full, a warm red when nearly full (never green).
pub fn usage_rgb(frac: f32, accent: u32) -> u32 {
    if frac >= 0.9 {
        0xF0614A
    } else if frac >= 0.75 {
        0xF2A33A
    } else {
        accent
    }
}

/// A drive this full gets the "Free up space" shortcut.
pub const FULL_ENOUGH: f32 = 0.85;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usage_is_never_green_and_warms_up() {
        assert_eq!(usage_rgb(0.5, ACCENT), ACCENT);
        assert_eq!(usage_rgb(0.8, ACCENT), 0xF2A33A);
        assert_eq!(usage_rgb(0.97, ACCENT), 0xF0614A);
    }
}
