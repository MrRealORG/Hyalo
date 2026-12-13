//! The product's names in one place. Everything the user reads (window titles, tray, settings, dialogs) takes them from here;
//! the file names must match what the build packages (see build.ps1 / .github/workflows/windows.yml).

/// The suite.
pub const NAME: &str = "Danger OS";
/// Short id: app-data folder (%APPDATA%\DangerOS), Run-key value, kernel object prefix.
pub const ID: &str = "DangerOS";
/// Shown next to the name.
pub const VERSION: &str = "1.0";

pub const EXE: &str = "DangerOS.exe";
pub const DOCK_EXE: &str = "DangerOS-Dock.exe";
pub const WIDGETS_EXE: &str = "DangerOS-Widgets.exe";
pub const GLASS_DLL: &str = "danger_glass.dll";

/// The file manager that ships with the suite (based on rustyfiles, MIT).
pub const FILES_NAME: &str = "Danger Files";
/// Its exe, in the `files` folder next to DangerOS.exe (or next to it).
pub const FILES_EXE: &str = "dangerfiles.exe";

/// The folder name the suite used before it was renamed (settings are moved from it once).
pub const LEGACY_ID: &str = "Hyalo";
