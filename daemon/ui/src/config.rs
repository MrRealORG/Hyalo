//! User settings: %APPDATA%\DangerOS\config.toml (parsed only in DangerOS.exe, never inside Explorer).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Blur,
    Acrylic,
    Mica,
    MicaAlt,
}

impl Mode {
    pub fn as_u32(self) -> u32 {
        match self {
            Mode::Blur => 0,
            Mode::Acrylic => 1,
            Mode::Mica => 2,
            Mode::MicaAlt => 3,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    /// Master switch for the Explorer glass.
    pub enabled: bool,
    /// blur | acrylic | mica | mica_alt  (mica/mica_alt need Windows 11; Windows 10 falls back to blur)
    pub mode: Mode,
    /// Cheapest effect: plain transparency + tint, no blur. Overrides `mode`.
    pub lite: bool,
    /// "auto" (follows light/dark theme) or "#RRGGBB".
    pub tint: String,
    /// Tint strength 0..100.
    pub opacity: u8,
    /// Make Explorer's opaque content backgrounds see-through (needs `glass_text`).
    pub clear_backgrounds: bool,
    /// Redraw text with proper alpha on cleared backgrounds.
    pub glass_text: bool,
    /// Per-part see-through switches (only used while clear_backgrounds is on).
    pub clear_navpane: bool,
    pub clear_ribbon: bool,
    pub clear_statusbar: bool,
    pub clear_address: bool,
    /// Windows 10: shrink the solid caption band to the caption buttons so the ribbon tab strip is glass.
    pub glass_titlebar: bool,
    /// Soft shadow under text on glass, and a minimum tint for "auto", so text stays readable on bright wallpapers.
    pub readability: bool,
    /// Start Danger OS when you sign in (HKCU Run key).
    pub run_at_startup: bool,
    /// On battery power, use Lite mode (no blur).
    pub pause_on_battery: bool,
    /// Accent colour of the settings app and the widgets.
    pub accent: String,
    /// Widgets use the Explorer glass style, tint strength and accent.
    pub widgets_follow_glass: bool,
    /// Fewer animations in the settings window.
    pub reduce_motion: bool,
    /// v0.6 Explorer look preset: "gallery" (Gallery Dark, default), "clear" (v0.5 look),
    /// "frost", or "custom" once a single setting was changed by hand.
    pub explorer_style: String,
    /// v0.6: paint the title strip, ribbon and address row in the solid tint colour (one
    /// consistent toolbar band instead of black / grey / blur seams). Windows 10.
    pub band_solid: bool,
    /// v0.6: selection and hover rows drawn as rounded accent pills (file list and tree).
    pub pill_selection: bool,
    /// v0.6: darker shade over the navigation pane, 0..60 % (like the gallery sidebar).
    pub nav_shade: u8,
    /// v0.6: strength of the readability text shadow, 0..100 %.
    pub text_shadow: u8,
    /// v0.6: start File Explorer windows with the ribbon collapsed (Windows' own Ctrl+F1 setting).
    pub collapse_ribbon: bool,
    /// v0.6 global theme (Settings -> Themes): gallery | clear | frost | midnight | custom.
    pub theme: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            mode: Mode::Blur,
            lite: false,
            tint: "auto".into(),
            opacity: 35,
            clear_backgrounds: true,
            glass_text: true,
            clear_navpane: true,
            clear_ribbon: true,
            clear_statusbar: true,
            clear_address: true,
            glass_titlebar: false,
            readability: true,
            run_at_startup: false,
            pause_on_battery: false,
            accent: DEFAULT_ACCENT.into(),
            widgets_follow_glass: true,
            reduce_motion: false,
            explorer_style: "gallery".into(),
            band_solid: true,
            pill_selection: true,
            nav_shade: 14,
            text_shadow: 60,
            collapse_ribbon: true,
            theme: "gallery".into(),
        }
        .with_style("gallery")
    }
}

pub const DEFAULT_ACCENT: &str = "#5E5CE6";

/// v0.6 Explorer look presets: (key, label, description).
pub const EXPLORER_STYLES: [(&str, &str, &str); 3] = [
    ("gallery", "Gallery Dark", "Deep tinted glass like the widget gallery, one toolbar band."),
    ("clear", "Clear glass", "The v0.5 look: light tint, more wallpaper shows through."),
    ("frost", "Frost", "Brighter, cool frosted glass with a soft band."),
];

/// Tint presets shown in the settings app and the tray menu: (name, "#RRGGBB").
pub const TINTS: [(&str, &str); 8] = [
    ("Midnight", "#141B26"),
    ("Ocean", "#16304D"),
    ("Graphite", "#202020"),
    ("Violet", "#2E1A4F"),
    ("Rose", "#4D1A33"),
    ("Forest", "#183A2A"),
    ("Amber", "#4A3214"),
    ("Frost", "#E6EEF5"),
];

/// Accent presets for the settings app and widgets.
pub const ACCENTS: [&str; 8] = ["#5E5CE6", "#8E8CFF", "#4C8DFF", "#6CB8FF", "#B794F6", "#F48FB1", "#FF8A65", "#FFD166"];

pub fn parse_hex(s: &str) -> Option<u32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 6 {
        u32::from_str_radix(hex, 16).ok()
    } else {
        None
    }
}

pub fn hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0xFFFFFF)
}

impl Config {
    /// Applies one of the Explorer look presets (EXPLORER_STYLES). Unknown keys leave it as is.
    pub fn with_style(mut self, key: &str) -> Config {
        self.apply_style(key);
        self
    }

    pub fn apply_style(&mut self, key: &str) {
        match key {
            "gallery" => {
                self.mode = Mode::Blur;
                self.lite = false;
                self.tint = "#1A1826".into();
                self.opacity = 66;
                self.clear_backgrounds = true;
                self.glass_text = true;
                self.readability = true;
                self.band_solid = true;
                self.pill_selection = true;
                self.nav_shade = 14;
                self.text_shadow = 60;
                self.collapse_ribbon = true;
            }
            "clear" => {
                self.mode = Mode::Blur;
                self.lite = false;
                self.tint = "auto".into();
                self.opacity = 35;
                self.clear_backgrounds = true;
                self.glass_text = true;
                self.readability = true;
                self.band_solid = false;
                self.pill_selection = false;
                self.nav_shade = 0;
                self.text_shadow = 43;
                self.collapse_ribbon = false;
            }
            "frost" => {
                self.mode = Mode::Blur;
                self.lite = false;
                self.tint = "#39435A".into();
                self.opacity = 52;
                self.clear_backgrounds = true;
                self.glass_text = true;
                self.readability = true;
                self.band_solid = true;
                self.pill_selection = true;
                self.nav_shade = 0;
                self.text_shadow = 72;
                self.collapse_ribbon = true;
            }
            _ => return,
        }
        self.clear_navpane = true;
        self.clear_ribbon = true;
        self.clear_statusbar = true;
        self.clear_address = true;
        self.explorer_style = key.into();
    }

    /// The preset this config matches ("custom" when none does).
    pub fn matching_style(&self) -> &'static str {
        for (k, _, _) in EXPLORER_STYLES {
            let p = Config { accent: self.accent.clone(), ..Config::default() }.with_style(k);
            if p.mode == self.mode
                && p.lite == self.lite
                && p.tint.eq_ignore_ascii_case(&self.tint)
                && p.opacity == self.opacity
                && p.band_solid == self.band_solid
                && p.pill_selection == self.pill_selection
                && p.nav_shade == self.nav_shade
                && p.text_shadow == self.text_shadow
                && p.collapse_ribbon == self.collapse_ribbon
                && self.clear_backgrounds
                && self.glass_text
            {
                return k;
            }
        }
        "custom"
    }

    /// The band colour the DLL paints (title strip, ribbon, address row): the tint itself.
    pub fn band_rgb(&self, dark: bool) -> u32 {
        self.tint_display(dark)
    }

    /// Returns (tint_auto, 0x00RRGGBB). Invalid strings fall back to auto.
    pub fn tint_rgb(&self) -> (bool, u32) {
        let t = self.tint.trim();
        if t.eq_ignore_ascii_case("auto") {
            return (true, 0);
        }
        match parse_hex(t) {
            Some(v) => (false, v),
            None => (true, 0),
        }
    }

    /// The tint the user will actually see (auto resolved for the dark theme).
    pub fn tint_display(&self, dark: bool) -> u32 {
        let (auto, rgb) = self.tint_rgb();
        if auto {
            if dark {
                AUTO_DARK
            } else {
                AUTO_LIGHT
            }
        } else {
            rgb
        }
    }

    pub fn accent_rgb(&self) -> u32 {
        parse_hex(&self.accent).unwrap_or(0x6CB8FF)
    }

    pub fn sanitized(mut self) -> Self {
        self.opacity = self.opacity.min(100);
        if self.tint_rgb().0 {
            self.tint = "auto".into();
        }
        if parse_hex(&self.accent).is_none() {
            self.accent = DEFAULT_ACCENT.into();
        }
        self.nav_shade = self.nav_shade.min(60);
        self.text_shadow = self.text_shadow.min(100);
        if !matches!(self.explorer_style.as_str(), "gallery" | "clear" | "frost" | "custom") {
            self.explorer_style = "custom".into();
        }
        self
    }

    /// Bit mask of the see-through parts that are switched OFF (0 = all on), as the DLL reads it.
    pub fn parts_off(&self) -> u32 {
        let mut m = 0;
        if !self.clear_navpane {
            m |= 1;
        }
        if !self.clear_ribbon {
            m |= 2;
        }
        if !self.clear_statusbar {
            m |= 4;
        }
        if !self.clear_address {
            m |= 8;
        }
        m
    }

    pub fn effect_name(&self) -> &'static str {
        if self.lite {
            return "Lite";
        }
        match self.mode {
            Mode::Blur => "Blur",
            Mode::Acrylic => "Acrylic",
            Mode::Mica => "Mica",
            Mode::MicaAlt => "Mica Alt",
        }
    }
}

/// "auto" tint colours (keep in sync with RgbOf() in glass/src/danger_glass.cpp).
pub const AUTO_DARK: u32 = 0x161D29;
pub const AUTO_LIGHT: u32 = 0xF2F5F9;

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join(crate::brand::ID)
}

/// One-time move of the settings folder the suite used before its rename (%APPDATA%\Hyalo) to %APPDATA%\DangerOS. Runs at
/// start; does nothing once the new folder exists. Returns a line for the log when it moved something.
pub fn migrate_legacy() -> Option<String> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    migrate_legacy_in(&base)
}

pub fn migrate_legacy_in(base: &std::path::Path) -> Option<String> {
    let old = base.join(crate::brand::LEGACY_ID);
    let new = base.join(crate::brand::ID);
    if !old.is_dir() || new.exists() {
        return None;
    }
    if std::fs::rename(&old, &new).is_ok() {
        return Some(format!("settings moved from {} to {}", old.display(), new.display()));
    }
    // a file still open in the old folder (an old engine's log): copy what can be copied
    fn copy_dir(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<u32> {
        std::fs::create_dir_all(b)?;
        let mut n = 0;
        for e in std::fs::read_dir(a)?.flatten() {
            let p = e.path();
            let to = b.join(e.file_name());
            if p.is_dir() {
                n += copy_dir(&p, &to).unwrap_or(0);
            } else if std::fs::copy(&p, &to).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }
    let n = copy_dir(&old, &new).ok()?;
    Some(format!("settings copied from {} ({n} files)", old.display()))
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

const HEADER: &str = "# Danger OS settings. Edits are picked up automatically while Danger OS runs.\n\
# Easier: left-click the tray icon to open the Danger OS settings window.\n\
# mode: blur | acrylic | mica | mica_alt   tint: \"auto\" or \"#RRGGBB\"   opacity: 0-100\n\n";

/// Loads the config; a missing file is created with defaults. A broken file is kept aside
/// (config.toml.bad) and defaults are used, so a typo can never stop Danger OS from starting.
/// Returns (config, existed_before).
pub fn load() -> (Config, bool) {
    let p = path();
    match std::fs::read_to_string(&p) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(c) => {
                // v0.6 upgrade: a config written before Explorer looks existed gets Gallery Dark
                // once (the user asked for it as the new default). The accent is kept.
                if !text.contains("explorer_style") {
                    let mut c = c;
                    c.apply_style("gallery");
                    if c.accent.eq_ignore_ascii_case("#6CB8FF") {
                        c.accent = DEFAULT_ACCENT.into(); // the old default accent -> the gallery blue
                    }
                    let c = c.sanitized();
                    let _ = save(&c);
                    return (c, true);
                }
                (c.sanitized(), true)
            }
            Err(_) => {
                let _ = std::fs::copy(&p, p.with_extension("toml.bad"));
                (Config::default(), true)
            }
        },
        Err(_) => {
            let c = Config::default();
            let _ = save(&c);
            (c, false)
        }
    }
}

/// Parses the file without side effects (used by the change watcher).
pub fn try_load() -> Option<Config> {
    let text = std::fs::read_to_string(path()).ok()?;
    toml::from_str::<Config>(&text).ok().map(Config::sanitized)
}

/// The accent colour from config.toml (for the dock and widgets processes), or the default.
pub fn load_accent() -> String {
    try_load().map(|c| c.accent).unwrap_or_else(|| DEFAULT_ACCENT.into())
}

pub fn save(c: &Config) -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    let body = toml::to_string(c).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    let tmp = path().with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{HEADER}{body}"))?;
    std::fs::rename(&tmp, path())
}
