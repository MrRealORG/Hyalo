#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let code = hyalo_widgets::win::run();
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hyalo-widgets runs on Windows only; use `widgets-preview` to render PNG previews.");
}
