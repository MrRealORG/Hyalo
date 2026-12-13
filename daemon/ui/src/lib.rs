//! danger-ui: the Danger OS settings window's look and logic, independent of the OS.
//! DangerOS.exe hosts it in a native Win32 window (DWM glass behind, GDI blit in front);
//! `cargo run -p danger-ui --example preview --features png` renders it to PNG on any OS.

pub mod app;
pub mod brand;
pub mod config;
pub mod core;
pub mod dock_cfg;
pub mod dock_look;
pub mod gfx;
pub mod icons;
pub mod optimize;
#[cfg(feature = "png")]
pub mod preview_kit;
pub mod widgets_cfg;

pub use app::{Action, App, Out, Page, ProcStat, Status};

/// Runs one frame: input handling and (when `draw`) painting. Returns the cursor to show.
pub fn run_frame(app: &mut App, cv: &mut gfx::Canvas, inp: &core::Input, st: &mut core::UiState, draw: bool) -> core::Cursor {
    cv.draw = draw;
    let th = core::Theme::dark(gfx::Col::rgb(app.cfg.accent_rgb()));
    let mut ui = core::Ui::new(cv, inp, st, th);
    app.frame(&mut ui);
    let cur = ui.st.cursor;
    ui.finish();
    cur
}
