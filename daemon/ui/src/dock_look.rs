//! The ONE dock design shared by every Danger OS surface: DangerOS-Dock.exe draws its panel and
//! its section tiles with these functions, the settings window's previews draw the very same
//! shapes, and Danger Files (its own dock, the "Islands" preset) is started by the suite in
//! place of DangerOS-Dock.exe so there is only ever one dock process.
//!
//! Presets are bundles of a shape (how the panel is drawn) and settings (style, sizes, motion).
//! Section pins are `danger:<section>` paths in dock.toml's `[[app]]` list: they open a part of
//! Danger OS and carry a drawn, Lucide-style icon (ISC licence, see THIRD_PARTY_NOTICES.md).

use crate::gfx::{Canvas, Col};
use crate::icons::{self, Icon};

/// Danger OS indigo (the only accent: no neon, no green).
pub const ACCENT: u32 = 0x5E5CE6;
/// The running-indicator colour (indigo, a touch lighter so it reads on dark glass).
pub const INDICATOR: u32 = 0x7D7BFF;

/// The dock presets: (key, label, description).
pub const PRESETS: [(&str, &str, &str); 7] = [
    ("islands", "Islands", "Danger Files' dock: Start, search and weather, your apps, then status and the clock on three glass islands."),
    ("floating", "Floating", "The floating glass dock with magnification and a soft shadow."),
    ("pill", "Pill", "A fully rounded capsule that hugs the icons."),
    ("bar", "Bar", "Sits flush on the bottom edge like a classic taskbar."),
    ("minimal", "Minimal", "No panel at all: just icons with soft shadows and dots."),
    ("compact", "Compact", "Small icons, tight spacing and a gentle swell."),
    ("frost", "Frost", "Bright frosted glass with bigger icons."),
];

/// How a preset draws its panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Rounded rectangle floating above the bottom edge.
    Floating,
    /// Fully rounded (radius = half the height).
    Pill,
    /// Flush with the bottom edge: rounded top corners only, no gap below.
    Bar,
    /// No panel: icons only.
    Minimal,
}

impl Shape {
    pub fn of(preset: &str) -> Shape {
        match preset {
            "pill" | "compact" => Shape::Pill,
            "bar" => Shape::Bar,
            "minimal" => Shape::Minimal,
            _ => Shape::Floating,
        }
    }
    /// Corner radius for a panel of height `h`.
    pub fn radius(self, h: f32) -> f32 {
        match self {
            Shape::Pill => h / 2.0,
            Shape::Bar => (h * 0.22).min(12.0),
            Shape::Minimal => h * 0.3,
            Shape::Floating => (h * 0.34).min(22.0),
        }
    }
    /// Gap between the panel and the bottom of the screen (DIP).
    pub fn bottom_margin(self) -> f32 {
        match self {
            Shape::Bar => 0.0,
            Shape::Minimal => 4.0,
            _ => 8.0,
        }
    }
    pub fn has_panel(self) -> bool {
        self != Shape::Minimal
    }
}

/// The settings a preset applies when it is picked: (style, icon size, magnify, magnified size).
pub fn preset_bundle(key: &str) -> (&'static str, i64, bool, i64) {
    match key {
        "pill" => ("gallery", 46, true, 72),
        "bar" => ("midnight", 40, false, 40),
        "minimal" => ("gallery", 50, true, 78),
        "compact" => ("gallery", 36, true, 52),
        "frost" => ("frost", 52, true, 80),
        _ => ("gallery", 48, true, 76),
    }
}

pub fn preset_label(key: &str) -> &'static str {
    PRESETS.iter().find(|p| p.0 == key).map(|p| p.1).unwrap_or("Floating")
}

// ------------------------------------------------------------------------------------------
// Section pins
// ------------------------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Optimize,
    Cleanup,
    Widgets,
    Settings,
    Dock,
}

pub const SECTION_PREFIX: &str = "danger:";

impl Section {
    pub fn parse(path: &str) -> Option<Section> {
        let rest = path.trim();
        let rest = rest.get(..SECTION_PREFIX.len()).filter(|p| p.eq_ignore_ascii_case(SECTION_PREFIX)).map(|_| &rest[SECTION_PREFIX.len()..])?;
        Some(match rest.to_ascii_lowercase().as_str() {
            "optimize" | "optimise" => Section::Optimize,
            "cleanup" | "clean" | "disk" => Section::Cleanup,
            "widgets" => Section::Widgets,
            "dock" => Section::Dock,
            _ => Section::Settings,
        })
    }
    pub fn path(self) -> &'static str {
        match self {
            Section::Optimize => "danger:optimize",
            Section::Cleanup => "danger:cleanup",
            Section::Widgets => "danger:widgets",
            Section::Settings => "danger:settings",
            Section::Dock => "danger:dock",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Section::Optimize => "Optimize",
            Section::Cleanup => "Free up space",
            Section::Widgets => "Widgets",
            Section::Settings => "Danger OS Settings",
            Section::Dock => "Dock styles",
        }
    }
    /// The arguments for DangerOS.exe that open this section.
    pub fn args(self) -> &'static str {
        match self {
            Section::Optimize | Section::Cleanup => "--settings optimize",
            Section::Widgets => "--settings widgets",
            Section::Dock => "--settings dock",
            Section::Settings => "--settings",
        }
    }
    fn tile(self) -> (Col, Col) {
        match self {
            Section::Optimize | Section::Cleanup => (Col::rgb(0x7472F0), Col::rgb(0x4643C9)),
            Section::Widgets => (Col::rgb(0x4B4F6E), Col::rgb(0x2B2E45)),
            Section::Dock => (Col::rgb(0x5A5D7A), Col::rgb(0x34364D)),
            Section::Settings => (Col::rgb(0x55565F), Col::rgb(0x2C2D33)),
        }
    }
}

/// A section's app icon: a squircle tile with a crisp white glyph (drawn, so it is sharp at any size).
pub fn draw_section(cv: &mut Canvas, s: Section, x: f32, y: f32, size: f32) {
    let (top, bot) = s.tile();
    let r = size * 0.225;
    cv.fill_rrect_grad(x, y, size, size, r, &[(0.0, top), (1.0, bot)], false);
    cv.fill_rrect_grad(x + 1.0, y + 1.0, size - 2.0, size * 0.5, r - 1.0, &[(0.0, Col::white(0.16)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x, y, size, size, r, 1.0, Col::white(0.16));
    let g = size * 0.56;
    let (gx, gy) = (x + (size - g) / 2.0, y + (size - g) / 2.0);
    let white = Col::white(0.96);
    match s {
        Section::Optimize => icons::draw(cv, Icon::Gauge, gx, gy, g, white),
        Section::Cleanup => icons::draw(cv, Icon::Sparkle, gx, gy, g, white),
        Section::Widgets => icons::draw(cv, Icon::Widgets, gx, gy, g, white),
        Section::Dock => icons::draw(cv, Icon::Dock, gx, gy, g, white),
        Section::Settings => draw_gear(cv, x + size / 2.0, y + size / 2.0, g * 0.5, white),
    }
}

/// Lucide-style "settings" cog: a ring, a hub and eight teeth.
pub fn draw_gear(cv: &mut Canvas, cx: f32, cy: f32, r: f32, c: Col) {
    let w = (r * 0.16).max(1.2);
    cv.stroke_circle(cx, cy, r * 0.66, w, c);
    cv.stroke_circle(cx, cy, r * 0.26, w, c);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let (s, co) = a.sin_cos();
        cv.line(cx + co * r * 0.70, cy + s * r * 0.70, cx + co * r * 0.98, cy + s * r * 0.98, w * 1.5, c);
    }
}

/// The dock's panel at (x, y, w, h) for a preset, used by the settings previews; the real dock
/// draws the same shape with the blurred wallpaper inside.
pub fn draw_panel(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, preset: &str, style: &str) {
    let shape = Shape::of(preset);
    if !shape.has_panel() {
        return;
    }
    let r = shape.radius(h);
    let (top, bot, a0, a1) = match style {
        "frost" => (Col::rgb(0xF4F6FB), Col::rgb(0xE3E8F2), 0.62, 0.55),
        "midnight" => (Col::rgb(0x12141A), Col::rgb(0x07080B), 0.86, 0.92),
        _ => (Col::rgb(0x2A2540), Col::rgb(0x15131F), 0.62, 0.74),
    };
    let hh = if shape == Shape::Bar { h + r } else { h };
    cv.soft_shadow(x, y, w, hh, r, 10.0, 4.0, 0.45);
    cv.fill_rrect_grad(x, y, w, hh, r, &[(0.0, top.a(a0)), (1.0, bot.a(a1))], false);
    cv.fill_rrect_grad(x + 1.0, y + 1.0, w - 2.0, h * 0.5, (r - 1.0).max(0.0), &[(0.0, Col::white(0.10)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x, y, w, hh, r, 1.0, Col::white(if style == "frost" { 0.65 } else { 0.16 }));
}

/// A drive's fill colour for how full it is: indigo while there is room, amber when it is getting
/// full, a warm red when nearly full (never green).
pub fn usage_colour(frac: f32) -> Col {
    if frac >= 0.9 {
        Col::rgb(0xF0614A)
    } else if frac >= 0.75 {
        Col::rgb(0xF2A33A)
    } else {
        Col::rgb(ACCENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sections_round_trip() {
        for s in [Section::Optimize, Section::Cleanup, Section::Widgets, Section::Settings, Section::Dock] {
            assert_eq!(Section::parse(s.path()), Some(s));
        }
        assert_eq!(Section::parse("C:\\x.exe"), None);
        assert_eq!(Section::parse("DANGER:Optimize"), Some(Section::Optimize));
    }
    #[test]
    fn every_preset_has_a_shape_and_bundle() {
        for (k, _, _) in PRESETS {
            let _ = Shape::of(k).radius(60.0);
            let (st, i, _, m) = preset_bundle(k);
            assert!(!st.is_empty() && i >= 32 && m >= i);
        }
        assert_eq!(Shape::of("pill").radius(40.0), 20.0);
        assert_eq!(Shape::of("bar").bottom_margin(), 0.0);
    }
}
