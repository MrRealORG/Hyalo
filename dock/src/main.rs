//! hyalo-dock.exe - started and stopped by hyalo.exe to match %APPDATA%\Hyalo\dock.toml.
//!   hyalo-dock.exe                    run the dock (and/or the glass taskbar)
//!   hyalo-dock.exe --restore-taskbar  show a taskbar the dock hid, then exit (disable.cmd)
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    hyalo_dock::win::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hyalo-dock runs on Windows. On Linux, build the preview: cargo run -p hyalo-dock --bin dock-preview --features png");
}
