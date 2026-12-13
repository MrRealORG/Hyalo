//! DangerOS-Dock.exe - started and stopped by DangerOS.exe to match %APPDATA%\DangerOS\dock.toml.
//!   DangerOS-Dock.exe                    run the dock (and/or the glass taskbar)
//!   DangerOS-Dock.exe --restore-taskbar  show a taskbar the dock hid, then exit (disable.cmd)
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    danger_dock::win::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("danger-dock runs on Windows. On Linux, build the preview: cargo run -p danger-dock --bin dock-preview --features png");
}
