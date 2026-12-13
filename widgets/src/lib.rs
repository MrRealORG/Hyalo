//! Danger OS desktop widgets. Platform-independent parts (config, glass material, layout/design,
//! weather parsing) live at the top level; the Windows engine is in `win`.
pub mod astro;
pub mod cal;
pub mod calc;
pub mod glass;
pub mod model;
pub mod ui;
pub mod weather;

#[cfg(windows)]
pub mod win;
