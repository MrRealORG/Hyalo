//! Widget design and layout, written once against a small `Canvas` trait.
//! Windows draws it with Direct2D/DirectWrite (over the glass base from `glass.rs`); the Linux
//! preview draws it with tiny-skia, so the preview PNGs come from exactly this layout code.
//!
//! All coordinates are DIPs (= Apple points) inside the card (0,0 = card top-left); the canvas
//! applies DPI and widget scale. Sizes follow Apple's widgets: small 170x170, medium 364x170,
//! large 364x382, 16 DIP content margins.

pub mod anim;
pub mod chrome;
pub mod glyphs;
pub mod ios;
pub mod pixel;
pub mod quotes;
pub mod sample;
pub mod widgets;

use crate::glass::Material;
use crate::model::{Data, Kind, Size, WidgetCfg, CELL, GAP};

pub use ios::art_geom;
pub use widgets::{draw_widget, hit, targets, Action, Level};

pub type Color = [f32; 4]; // straight (non-premultiplied) RGBA, 0..1

pub fn rgb(hex: u32, a: f32) -> Color {
    [((hex >> 16) & 0xFF) as f32 / 255.0, ((hex >> 8) & 0xFF) as f32 / 255.0, (hex & 0xFF) as f32 / 255.0, a]
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

pub fn mul_alpha(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], c[3] * a]
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }
    pub fn inset(self, d: f32) -> R {
        R::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy)]
pub struct Text {
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    pub align: Align,
    pub valign: Align,
    pub wrap: bool,
}
impl Text {
    pub fn new(size: f32, weight: u16, color: Color) -> Text {
        Text { size, weight, color, align: Align::Start, valign: Align::Center, wrap: false }
    }
    pub fn align(mut self, a: Align) -> Text {
        self.align = a;
        self
    }
    pub fn valign(mut self, a: Align) -> Text {
        self.valign = a;
        self
    }
    pub fn center(self) -> Text {
        self.align(Align::Center)
    }
    pub fn end(self) -> Text {
        self.align(Align::End)
    }
    pub fn wrap(mut self) -> Text {
        self.wrap = true;
        self.valign = Align::Start;
        self
    }
}

/// Image slots a canvas can draw (pre-rounded premultiplied bitmaps owned by the engine).
pub const IMG_ART: usize = 0;
pub const IMG_ICON0: usize = 8;

pub trait Canvas {
    fn fill_rrect(&mut self, r: R, radius: f32, c: Color);
    /// Linear gradient from p0 (c0) to p1 (c1), filling a rounded rect.
    fn fill_rrect_grad(&mut self, r: R, radius: f32, p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color);
    fn stroke_rrect(&mut self, r: R, radius: f32, width: f32, c: Color);
    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color);
    /// Arc with round caps. Angles in degrees, 0 = 12 o'clock, clockwise.
    fn stroke_arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Color);
    fn fill_poly(&mut self, pts: &[(f32, f32)], c: Color);
    /// Polyline with round joins/caps.
    fn stroke_poly(&mut self, pts: &[(f32, f32)], width: f32, c: Color, closed: bool);
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color);
    /// Single-line text is trimmed with an ellipsis if it does not fit `r.w`.
    fn text(&mut self, s: &str, r: R, t: &Text);
    fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32;
    /// Image `slot` into `r`. Returns false when there is no such image.
    fn image(&mut self, slot: usize, r: R, alpha: f32) -> bool;
    /// Local transform for following calls: p' = p * s + (dx, dy) (in DIP, before DPI scale).
    fn set_local(&mut self, dx: f32, dy: f32, s: f32);
    /// The current local transform (what `set_local` last set).
    fn get_local(&self) -> (f32, f32, f32);
    /// Full transform from DIP to device pixels: device = (ox + x * s, oy + y * s). Used to
    /// snap pixel-art to the device grid.
    fn device(&self) -> (f32, f32, f32);
    /// Linear gradient filling a polygon.
    fn fill_poly_grad(&mut self, pts: &[(f32, f32)], p0: (f32, f32), p1: (f32, f32), c0: Color, c1: Color);

    fn fill_rrect_vgrad(&mut self, r: R, radius: f32, top: Color, bottom: Color) {
        self.fill_rrect_grad(r, radius, (r.x, r.y), (r.x, r.bottom()), top, bottom);
    }
    /// Continuous-corner ("squircle") rect, same outline as the glass base.
    fn fill_squircle(&mut self, r: R, radius: f32, c: Color) {
        let pts = squircle_pts(r, radius);
        self.fill_poly(&pts, c);
    }
    fn fill_squircle_vgrad(&mut self, r: R, radius: f32, top: Color, bottom: Color) {
        let pts = squircle_pts(r, radius);
        self.fill_poly_grad(&pts, (r.x, r.y), (r.x, r.bottom()), top, bottom);
    }
    fn stroke_squircle(&mut self, r: R, radius: f32, width: f32, c: Color) {
        let pts = squircle_pts(r, radius);
        self.stroke_poly(&pts, width, c, true);
    }
    /// Composes a local transform on top of the current one (for nested layouts); returns the
    /// previous one to restore with `set_local`.
    fn push_local(&mut self, dx: f32, dy: f32, s: f32) -> (f32, f32, f32) {
        let prev = self.get_local();
        self.set_local(prev.0 + dx * prev.2, prev.1 + dy * prev.2, prev.2 * s);
        prev
    }
}

#[cfg(test)]
mod squircle_pts_tests {
    use super::*;
    #[test]
    fn outline_is_finite_and_inside() {
        let r = R::new(10.0, 20.0, 100.0, 60.0);
        let p = squircle_pts(r, 14.0);
        assert!(p.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
        assert!(p.iter().all(|(x, y)| *x >= r.x - 0.01 && *x <= r.right() + 0.01 && *y >= r.y - 0.01 && *y <= r.bottom() + 0.01));
        let c = ios::clip_poly(&p, r.x, r.y, r.x + 30.0, r.bottom());
        assert!(c.len() >= 3 && c.iter().all(|(x, _)| *x <= r.x + 30.01));
    }
}

/// Outline of a continuous-corner rect (superellipse corners, see `glass::sdf_squircle`).
pub fn squircle_pts(r: R, radius: f32) -> Vec<(f32, f32)> {
    use crate::glass::{SQ_EXTENT, SQ_N};
    let e = (radius * SQ_EXTENT).min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let mut pts = Vec::with_capacity(4 * 17);
    if e < 0.25 {
        return vec![(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())];
    }
    // corner centres and quadrant signs, clockwise from top-right
    let corners = [(r.right() - e, r.y + e, 1.0f32, -1.0f32), (r.right() - e, r.bottom() - e, 1.0, 1.0), (r.x + e, r.bottom() - e, -1.0, 1.0), (r.x + e, r.y + e, -1.0, -1.0)];
    let steps = 16;
    for (ci, (cx, cy, sx, sy)) in corners.iter().enumerate() {
        for i in 0..=steps {
            // walk each corner from its first tangent point to the next, clockwise
            let t = i as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
            let (a, b) = if ci % 2 == 0 { (t.sin(), t.cos()) } else { (t.cos(), t.sin()) };
            // (cos(pi/2) is a tiny negative number; powf of a negative is NaN)
            let (a, b) = (a.max(0.0), b.max(0.0));
            let px = a.powf(2.0 / SQ_N) * e;
            let py = b.powf(2.0 / SQ_N) * e;
            pts.push((cx + sx * px, cy + sy * py));
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------------
// Themes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// Apple widget material, dark appearance (v0.6 default).
    Ios,
    /// Apple widget material, light appearance.
    IosLight,
    Liquid,
    Frost,
    Midnight,
    Accent,
    Custom,
}

impl Preset {
    /// `dark_mode` = Windows app mode is dark (used by "auto" and "ios").
    pub fn parse(s: &str, dark_mode: bool) -> Preset {
        let ios = if dark_mode { Preset::Ios } else { Preset::IosLight };
        match s.trim().to_ascii_lowercase().as_str() {
            "ios-dark" => Preset::Ios,
            "ios-light" => Preset::IosLight,
            "liquid" | "dark" => Preset::Liquid,
            "frost" | "light" => Preset::Frost,
            "midnight" => Preset::Midnight,
            "accent" => Preset::Accent,
            "custom" => Preset::Custom,
            _ => ios, // "auto", "ios", unknown
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Preset::Ios => "ios-dark",
            Preset::IosLight => "ios-light",
            Preset::Liquid => "liquid",
            Preset::Frost => "frost",
            Preset::Midnight => "midnight",
            Preset::Accent => "accent",
            Preset::Custom => "custom",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Preset::Ios => "iOS Dark",
            Preset::IosLight => "iOS Light",
            Preset::Liquid => "Liquid",
            Preset::Frost => "Frost",
            Preset::Midnight => "Midnight",
            Preset::Accent => "Accent",
            Preset::Custom => "Custom",
        }
    }
    pub const ALL: [Preset; 7] = [Preset::Ios, Preset::IosLight, Preset::Liquid, Preset::Frost, Preset::Midnight, Preset::Accent, Preset::Custom];
}

/// Apple system colours (dark / light appearance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sys {
    Blue,
    Green,
    Orange,
    Red,
    Yellow,
    Pink,
    Purple,
    Teal,
    Indigo,
    Cyan,
    Mint,
    Gray,
}

pub fn sys_hex(c: Sys, dark: bool) -> u32 {
    match (c, dark) {
        (Sys::Blue, true) => 0x0A84FF,
        (Sys::Blue, false) => 0x007AFF,
        (Sys::Green, true) => 0x30D158,
        (Sys::Green, false) => 0x34C759,
        (Sys::Orange, true) => 0xFF9F0A,
        (Sys::Orange, false) => 0xFF9500,
        (Sys::Red, true) => 0xFF453A,
        (Sys::Red, false) => 0xFF3B30,
        (Sys::Yellow, true) => 0xFFD60A,
        (Sys::Yellow, false) => 0xFFCC00,
        (Sys::Pink, true) => 0xFF375F,
        (Sys::Pink, false) => 0xFF2D55,
        (Sys::Purple, true) => 0xBF5AF2,
        (Sys::Purple, false) => 0xAF52DE,
        (Sys::Teal, true) => 0x40CBE0,
        (Sys::Teal, false) => 0x30B0C7,
        (Sys::Indigo, true) => 0x5E5CE6,
        (Sys::Indigo, false) => 0x5856D6,
        (Sys::Cyan, true) => 0x64D2FF,
        (Sys::Cyan, false) => 0x32ADE6,
        (Sys::Mint, true) => 0x66D4CF,
        (Sys::Mint, false) => 0x00C7BE,
        (Sys::Gray, true) => 0x8E8E93,
        (Sys::Gray, false) => 0x8E8E93,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub preset: Preset,
    /// Light text on a darker glass.
    pub dark: bool,
    pub accent: Color,
    pub accent_rgb: u32,
    pub fg: Color,
    pub fg2: Color,
    pub fg3: Color,
    /// Gauge tracks, separators, button fills.
    pub track: Color,
    pub sep: Color,
    pub fill: Color,
    pub radius: f32,
    pub material: Material,
    /// Live-blur mode: the platform blur supplies the backdrop; draw only the rim.
    pub live: bool,
}

fn c3(hex: u32) -> [f32; 3] {
    let c = rgb(hex, 1.0);
    [c[0], c[1], c[2]]
}

fn luma(hex: u32) -> f32 {
    let c = c3(hex);
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

impl Theme {
    pub fn new(preset: Preset, accent_rgb: u32, tint_rgb: u32, opacity: u32, radius: u32) -> Theme {
        let op = opacity.min(100) as f32 / 100.0;
        let n = Material::NEUTRAL;
        let (dark, m) = match preset {
            // Apple's widget material: the backdrop is blurred, saturated and its lightness
            // squeezed into a narrow band before a neutral tint, so the wallpaper's colour
            // shows through ("vibrancy") while contrast stays constant.
            Preset::Ios => (
                true,
                Material { tint_top: c3(0x1C202E), tint_bot: c3(0x10131C), tint_a_top: 0.14, tint_a_bot: 0.24, rim: 0.72, glow: 0.08, sheen: 0.10, refraction: 1.0, noise: 0.012, shadow: 0.32, vibrancy: 1.45, lum: [0.16, 0.54], ..n },
            ),
            Preset::IosLight => (
                false,
                Material { tint_top: c3(0xFFFFFF), tint_bot: c3(0xF9F9FB), tint_a_top: 0.62, tint_a_bot: 0.68, rim: 0.30, glow: 0.0, sheen: 0.0, refraction: 0.0, noise: 0.005, shadow: 0.16, vibrancy: 1.1, lum: [0.80, 0.97], ..n },
            ),
            Preset::Liquid => (
                true,
                Material { tint_top: c3(0x161C28), tint_bot: c3(0x0A0D16), tint_a_top: 0.10, tint_a_bot: 0.20, rim: 0.78, glow: 0.09, sheen: 0.11, refraction: 1.0, noise: 0.014, shadow: 0.36, vibrancy: 1.35, ..n },
            ),
            Preset::Frost => (
                false,
                Material { tint_top: c3(0xFAFBFD), tint_bot: c3(0xECF0F6), tint_a_top: 0.32, tint_a_bot: 0.26, rim: 0.95, glow: 0.14, sheen: 0.12, refraction: 1.0, noise: 0.012, shadow: 0.18, ..n },
            ),
            Preset::Midnight => (
                true,
                Material { tint_top: c3(0x12151B), tint_bot: c3(0x07080B), tint_a_top: 0.84, tint_a_bot: 0.90, rim: 0.34, glow: 0.035, sheen: 0.04, refraction: 0.6, noise: 0.02, shadow: 0.50, ..n },
            ),
            Preset::Accent => {
                let a = c3(accent_rgb);
                (
                    true,
                    Material { tint_top: mix3(a, c3(0x0A0D14), 0.30), tint_bot: mix3(a, c3(0x05070B), 0.58), tint_a_top: 0.48, tint_a_bot: 0.62, rim: 0.62, glow: 0.08, sheen: 0.08, refraction: 1.0, noise: 0.022, shadow: 0.40, ..n },
                )
            }
            Preset::Custom => {
                let light = luma(tint_rgb) > 0.6;
                let t = c3(tint_rgb);
                (
                    !light,
                    Material {
                        tint_top: t,
                        tint_bot: mix3(t, if light { [1.0; 3] } else { [0.0; 3] }, 0.25),
                        tint_a_top: (op * 0.85).clamp(0.0, 1.0),
                        tint_a_bot: op.clamp(0.0, 1.0),
                        rim: if light { 0.9 } else { 0.6 },
                        glow: 0.07,
                        sheen: 0.07,
                        refraction: 1.0,
                        noise: 0.022,
                        shadow: if light { 0.22 } else { 0.40 },
                        ..n
                    },
                )
            }
        };
        let ios = matches!(preset, Preset::Ios | Preset::IosLight);
        // v0.5's default accent and Apple's blue both mean "system blue" for the iOS look.
        let accent_rgb = if ios && (accent_rgb == 0x4C8DFF || accent_rgb == 0x0A84FF || accent_rgb == 0x007AFF) { sys_hex(Sys::Blue, dark) } else { accent_rgb };
        let (fg, fg2, fg3, track, sep, fill) = if dark {
            (rgb(0xFFFFFF, 1.0), rgb(0xEBEBF5, 0.62), rgb(0xEBEBF5, 0.34), rgb(0x787880, 0.36), rgb(0x545458, 0.55), rgb(0x767680, 0.26))
        } else {
            (rgb(0x000000, 0.94), rgb(0x3C3C43, 0.66), rgb(0x3C3C43, 0.36), rgb(0x787880, 0.22), rgb(0x3C3C43, 0.20), rgb(0x767680, 0.14))
        };
        Theme { preset, dark, accent: rgb(accent_rgb, 1.0), accent_rgb, fg, fg2, fg3, track, sep, fill, radius: radius.min(40) as f32, material: m, live: false }
    }

    pub fn sys(&self, c: Sys) -> Color {
        rgb(sys_hex(c, self.dark), 1.0)
    }

    /// Light text on an image or a coloured fill, whatever the preset.
    pub fn on_image(&self) -> Theme {
        let mut t = Theme::new(Preset::Ios, self.accent_rgb, 0, 0, self.radius as u32);
        t.material = Theme::new(Preset::Liquid, self.accent_rgb, 0, 0, self.radius as u32).material;
        t.material.tint_a_top = 0.18;
        t.material.tint_a_bot = 0.42;
        t.live = self.live;
        t
    }

    /// The same theme with the opposite appearance's text colours (for a light card on a dark
    /// theme, like the iOS Calendar and Notes widgets).
    pub fn with_dark(&self, dark: bool) -> Theme {
        if dark == self.dark {
            return *self;
        }
        let mut t = Theme::new(if dark { Preset::Ios } else { Preset::IosLight }, self.accent_rgb, 0, 0, self.radius as u32);
        t.material = self.material;
        t.live = self.live;
        t
    }
}

// ---------------------------------------------------------------------------------------------
// Sizes
// ---------------------------------------------------------------------------------------------

pub const PAD: f32 = 16.0;

/// Apple widget sizes in points (iPhone Pro Max class): 170 x 170, 364 x 170, 364 x 382.
pub fn dims(size: Size) -> (f32, f32) {
    let s = 2.0 * CELL + GAP; // 170
    let l = 4.0 * CELL + 3.0 * GAP; // 364
    match size {
        Size::Small => (s, s),
        Size::Medium => (l, s),
        Size::Large => (l, 382.0),
    }
}

pub fn size_for(cfg: &WidgetCfg) -> (f32, f32) {
    dims(cfg.size)
}

pub fn kind_of(cfg: &WidgetCfg) -> Kind {
    Kind::parse(&cfg.kind).unwrap_or(Kind::Clock)
}

pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    }
}

pub fn format_time(hour: u32, minute: u32, format24: bool) -> (String, &'static str) {
    if format24 {
        (format!("{:02}:{:02}", hour, minute), "")
    } else {
        let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        (format!("{}:{:02}", h12, minute), if hour < 12 { "AM" } else { "PM" })
    }
}

pub fn file_stem(p: &str) -> String {
    let f = p.rsplit(['\\', '/']).next().unwrap_or(p);
    f.rsplit_once('.').map(|(a, _)| a).unwrap_or(f).to_string()
}

/// Does this widget redraw every second (seconds hand / digits, blinking pixel colon)?
pub fn ticks_seconds(cfg: &WidgetCfg) -> bool {
    kind_of(cfg) == Kind::Clock && (cfg.seconds || (cfg.style == "pixel" && cfg.blink))
}

/// Everything that changes a widget's pixels, for render-on-change.
pub fn content_key(cfg: &WidgetCfg, d: &Data) -> String {
    let k = kind_of(cfg);
    let t = &d.now;
    let mut s = format!("{:?}|{}|{:?}|{:.2}|{}|", cfg.size, d.edit_mode, d.hover, d.lift, cfg.style);
    match k {
        Kind::Clock => {
            s += &format!("{}:{}:{}:{}|{}{}{}{}{}", t.hour, t.minute, t.day, t.weekday, cfg.format24, cfg.dot, cfg.glow, cfg.blink, cfg.frameless);
            if cfg.seconds || matches!(cfg.style.as_str(), "horizon" | "kinetic" | "stacked") {
                s += &format!(":{}", t.second);
            } else if cfg.style == "pixel" && cfg.blink {
                s += &format!(":{}", t.second % 2);
            }
            if cfg.size == Size::Large {
                s += &format!("{:?}", d.battery);
            }
        }
        Kind::Date => s += &format!("{}-{}-{}", t.year, t.month, t.day),
        Kind::Calendar => s += &format!("{}-{}-{} {}:{}|{:?}{}", t.year, t.month, t.day, t.hour, t.minute / 15, cfg.events, cfg.week_start),
        Kind::Weather => s += &format!("{:?}{}", d.weather, t.hour),
        Kind::SysStats | Kind::SysGraph => {
            let st = &d.stats;
            s += &format!("{}|{}|{}|{}|{}", (st.cpu * 100.0).round(), (st.ram * 100.0).round(), (st.disk * 100.0).round(), (st.ram_used_gb * 10.0).round(), st.disk_free_gb.round());
            if cfg.size != Size::Small || k == Kind::SysGraph {
                s += &format!("{:?}{:?}", st.cpu_hist, st.ram_hist);
            }
            if k == Kind::SysGraph {
                s += &format!("{:.0}{:?}", d.net.down_bps / 1e4, d.net.down_hist);
            }
        }
        Kind::Media => s += &format!("{:?}", d.media),
        Kind::Battery => s += &format!("{:?}", d.battery),
        Kind::Network => {
            s += &format!("{:.0}|{:.0}", d.net.down_bps / 1e4, d.net.up_bps / 1e4);
            if cfg.size != Size::Small {
                s += &format!("{:?}{:?}", d.net.down_hist, d.net.up_hist);
            }
            if cfg.size == Size::Large {
                s += &format!("{}{}", d.net.session_down >> 20, d.net.session_up >> 20);
            }
        }
        Kind::Todo => s += &format!("{:?}", cfg.todos),
        Kind::Countdown => s += &format!("{}{}{}:{}", cfg.text, cfg.target, t.day, t.minute),
        Kind::Timer => s += &format!("{:?}{}{}{}", d.timer, cfg.mode, cfg.minutes, cfg.break_minutes),
        Kind::WorldClock => s += &format!("{:?}", d.zones),
        Kind::Photo => s += &format!("{}{}", d.photo, d.photo_caption),
        Kind::Quote => s += &format!("{}", t.day_of_year()),
        Kind::Launcher => s += &format!("{:?}{:?}", cfg.items, d.icons),
        Kind::Disks => s += &format!("{:?}", d.disks.iter().map(|x| (x.letter.clone(), x.free_gb.round() as i64)).collect::<Vec<_>>()),
        Kind::Toggles => s += &format!("{:?}{}", d.volume, d.dark_mode),
        Kind::Notes => s += &format!("{}{}", cfg.text, cfg.color),
        Kind::ScreenTime => {
            // minute resolution is plenty for "3h 42m"
            let st = &d.screentime;
            s += &format!("{}|{:?}|{:?}", st.total_s / 60, st.apps.iter().take(6).map(|a| (a.name.as_str(), a.secs / 60)).collect::<Vec<_>>(), st.hours.iter().map(|h| h / 60).collect::<Vec<_>>());
        }
        Kind::Calculator => s += &format!("{}|{}", d.calc.display, d.calc.expr),
        Kind::Clipboard => s += &format!("{}{:?}", cfg.capture, d.clipboard),
        Kind::Moon => s += &format!("{}-{}-{} {}", t.year, t.month, t.day, t.hour),
        Kind::Sun => s += &format!("{}-{}-{} {}:{}|{:?}", t.year, t.month, t.day, t.hour, t.minute / 5, d.place),
        Kind::Uptime => s += &format!("{}", (d.stats.uptime_h * 60.0) as u32),
        Kind::Search => {}
        Kind::RecycleBin => s += &format!("{:?}", d.recycle),
        Kind::Sliders => s += &format!("{:?}{:?}", d.volume, d.brightness.map(|b| (b * 100.0).round())),
        Kind::Palette => s += &format!("{:?}", d.palette),
    }
    s
}

/// What a widget's glass shows through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Backdrop {
    /// The cached wallpaper blur under the widget.
    Wallpaper,
    /// The album art, blurred (media widget).
    Art,
    /// The current photo, sharp (photo frame).
    Photo,
    /// An opaque vertical gradient (Weather's sky, Notes' paper, Calculator), optionally with a
    /// header band (`band_h` DIP tall, 0 = none).
    Fill { top: u32, bot: u32, band: u32, band_h: u8 },
}

/// Blur sigma (screen px at 100 %) and saturation for an image backdrop.
pub const ART_BLUR: (f32, f32) = (40.0, 1.25);

/// Apple Weather-style sky for a condition and time of day: (top, bottom).
pub fn sky_colors(code: u32, day: bool) -> (u32, u32) {
    use crate::weather::Sky;
    match (crate::weather::sky(code), day) {
        (Sky::Clear, true) => (0x2F7FE0, 0x72B4F2),
        (Sky::Clear, false) => (0x0B1530, 0x2A3E6E),
        (Sky::PartlyCloudy, true) => (0x4A86C8, 0x8DB6DE),
        (Sky::PartlyCloudy, false) => (0x18223A, 0x3A4A68),
        (Sky::Cloudy | Sky::Fog, true) => (0x6C7D90, 0x9AA8B8),
        (Sky::Cloudy | Sky::Fog, false) => (0x252B35, 0x454D5A),
        (Sky::Drizzle | Sky::Rain, true) => (0x4F6072, 0x7A8A9B),
        (Sky::Drizzle | Sky::Rain, false) => (0x1D2530, 0x3B4655),
        (Sky::Snow, true) => (0x7F95AD, 0xB6C4D3),
        (Sky::Snow, false) => (0x2C3646, 0x56637A),
        (Sky::Storm, _) => (0x272C36, 0x4A5060),
    }
}

/// Sticky-note paper colours (Notes widget `color`).
pub fn sticky_color(name: &str) -> Option<(u32, u32)> {
    Some(match name {
        "yellow" => (0xFFF0A0, 0xFFE878),
        "green" => (0xD4F5C4, 0xBDEDA8),
        "blue" => (0xCFE6FF, 0xB5D7FB),
        "pink" => (0xFFD6E5, 0xFFC0D6),
        "purple" => (0xE6D8FF, 0xD7C2FB),
        "orange" => (0xFFDDBA, 0xFFCC9C),
        _ => return None,
    })
}

/// Notes header band height (DIP) per size.
pub fn notes_band(size: Size) -> f32 {
    match size {
        Size::Large => 44.0,
        _ => 38.0,
    }
}

pub fn backdrop_for(cfg: &WidgetCfg, d: &Data, th: &Theme) -> Backdrop {
    match kind_of(cfg) {
        Kind::Media if d.media.has_art => Backdrop::Art,
        Kind::Photo if d.photo => Backdrop::Photo,
        Kind::Weather if d.weather.ok => {
            let (top, bot) = sky_colors(d.weather.code, d.weather.is_day);
            Backdrop::Fill { top, bot, band: 0, band_h: 0 }
        }
        Kind::Notes => match sticky_color(&cfg.color) {
            Some((top, bot)) => Backdrop::Fill { top, bot, band: 0, band_h: 0 },
            None => {
                let (top, bot) = if th.dark { (0x1C1C1E, 0x1C1C1E) } else { (0xFFFFFF, 0xFFFFFF) };
                Backdrop::Fill { top, bot, band: sys_hex(Sys::Yellow, th.dark), band_h: notes_band(cfg.size) as u8 }
            }
        },
        Kind::Calculator => Backdrop::Fill { top: 0x1C1C1E, bot: 0x000000, band: 0, band_h: 0 },
        // Apple's Fitness widget sits on black in both appearances
        Kind::SysStats => Backdrop::Fill { top: 0x000000, bot: 0x0C0C0E, band: 0, band_h: 0 },
        _ => Backdrop::Wallpaper,
    }
}

/// The theme a widget's content is drawn with: light text on images and skies, dark text on
/// sticky paper, the opposite appearance where the card is opaque.
pub fn content_theme(cfg: &WidgetCfg, d: &Data, th: &Theme) -> Theme {
    match backdrop_for(cfg, d, th) {
        Backdrop::Art | Backdrop::Photo => th.on_image(),
        Backdrop::Fill { .. } => match kind_of(cfg) {
            Kind::Weather | Kind::Calculator | Kind::SysStats => th.with_dark(true),
            Kind::Notes if !cfg.color.is_empty() => th.with_dark(false),
            _ => *th,
        },
        Backdrop::Wallpaper => *th,
    }
}

/// The material actually used for a widget (shared by the engine and the previews).
pub fn material_for(th: &Theme, b: Backdrop) -> Material {
    match b {
        Backdrop::Wallpaper => th.material,
        Backdrop::Art => th.on_image().material,
        Backdrop::Photo => {
            let mut m = th.material;
            m.tint_a_top = 0.0;
            m.tint_a_bot = 0.0;
            m.sheen *= 0.5;
            m.glow = 0.0;
            m.refraction = 0.0;
            m.noise = 0.0;
            m.vibrancy = 1.0;
            m.lum = [0.0, 1.0];
            m
        }
        Backdrop::Fill { top, bot, band, band_h } => {
            let mut m = th.material;
            m.tint_top = c3(top);
            m.tint_bot = c3(bot);
            m.tint_a_top = 1.0;
            m.tint_a_bot = 1.0;
            m.refraction = 0.0;
            m.glow = 0.0;
            m.noise = 0.004;
            m.sheen = 0.03;
            m.rim = m.rim.min(0.15);
            m.vibrancy = 1.0;
            m.lum = [0.0, 1.0];
            if band_h > 0 {
                let b = c3(band);
                m.band = [b[0], b[1], b[2], 1.0];
                m.band_h = band_h as f32;
            }
            m
        }
    }
}
