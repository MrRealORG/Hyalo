#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let code = danger_widgets::win::run();
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("danger-widgets runs on Windows only; use `widgets-preview` to render PNG previews.");
}
