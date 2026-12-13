//! Config contract (%APPDATA%\DangerOS\widgets.toml, format version 6) and the live data each
//! widget shows. Platform independent: the Windows engine and the Linux preview renderer both
//! use it. v0.4 files (no `version` key) are read too and migrated by the engine.

pub const CONFIG_VERSION: i64 = 6;
/// Apple systemBlue (dark appearance). v0.5 used #4C8DFF.
pub const DEFAULT_ACCENT: &str = "#0A84FF";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub version: i64,
    pub enabled: bool,
    /// "auto" (Liquid in dark mode, Frost in light mode) | "liquid" | "frost" | "midnight" |
    /// "accent" | "custom"
    pub preset: String,
    /// "glass" (cached wallpaper blur, per-pixel alpha, default) | "live" (DWM acrylic)
    pub renderer: String,
    /// "#RRGGBB"
    pub accent: String,
    /// Custom preset tint "#RRGGBB".
    pub tint: String,
    /// Custom preset tint strength 0-100.
    pub opacity: u32,
    pub corner_radius: u32,
    /// Snap to the 90-DIP widget grid while dragging (hold Alt to place freely).
    pub snap: bool,
    /// Stop all updates while the desktop is covered (maximised/full-screen window, locked,
    /// display off).
    pub pause_when_covered: bool,
    /// Live-blur mode only: "acrylic" | "blur" | "lite" (v0.4 key `glass`).
    pub live_material: String,
    /// Spring animations for hover, add/remove, resize and drag (off = instant, like Reduce
    /// motion).
    pub animations: bool,
    /// Edit mode: iOS-style jiggle (pre-rendered frames, only while editing). Off by default.
    pub jiggle: bool,
    pub widgets: Vec<WidgetCfg>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            enabled: true,
            preset: "auto".into(),
            renderer: "glass".into(),
            accent: DEFAULT_ACCENT.into(),
            tint: "#1C2A3A".into(),
            opacity: 35,
            corner_radius: 22,
            snap: true,
            pause_when_covered: true,
            live_material: "acrylic".into(),
            animations: true,
            jiggle: false,
            widgets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub fn parse(s: &str) -> Option<Size> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "small" | "s" | "2x2" => Size::Small,
            "medium" | "m" | "4x2" => Size::Medium,
            "large" | "l" | "4x4" => Size::Large,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Medium => "medium",
            Size::Large => "large",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Size::Small => "Small",
            Size::Medium => "Medium",
            Size::Large => "Large",
        }
    }
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaunchItem {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodoItem {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    /// Display name ("New York").
    pub name: String,
    /// Windows time zone id ("Eastern Standard Time"). Empty = local.
    pub tz: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// "YYYY-MM-DD" (all day) or "YYYY-MM-DD HH:MM".
    pub when: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WidgetCfg {
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub size: Size,
    /// Extra zoom on top of DPI (kept from v0.4; 1.0 = designed size).
    pub scale: f32,
    pub visible: bool,
    pub locked: bool,
    /// Per-widget preset override ("" = global).
    pub theme: String,
    /// Monitor device name the position belongs to ("\\.\DISPLAY2") and the offset from that
    /// monitor's top-left in physical px; used when the monitor layout changes.
    pub monitor: String,
    pub rx: i32,
    pub ry: i32,
    // clock / world clocks
    pub seconds: bool,
    pub format24: bool,
    /// Clock: "ios" | "pixel" | "flip" | "analog" | "minimal" | "kinetic" | "stacked" | "horizon"
    /// ("digital" from v0.5 reads as "ios"). System: "rings" | "graph".
    pub style: String,
    /// Clock: true = floating big text with no card background; false = glassy card background.
    pub frameless: bool,
    // weather: "auto" = locate by IP (falls back to London)
    pub city: String,
    pub units: String,
    // notes / countdown title
    pub text: String,
    // launcher
    pub items: Vec<LaunchItem>,
    // calendar: "monday" | "sunday"
    pub week_start: String,
    // to-do
    pub todos: Vec<TodoItem>,
    // countdown: "YYYY-MM-DD" or "YYYY-MM-DD HH:MM"
    pub target: String,
    // timer / pomodoro (minutes)
    pub minutes: u32,
    pub break_minutes: u32,
    /// "pomodoro" | "timer"
    pub mode: String,
    // world clocks
    pub zones: Vec<Zone>,
    // photo frame
    pub folder: String,
    pub interval: u32,
    /// Notes: "" = Apple Notes look, or a sticky colour (yellow, green, blue, pink, purple,
    /// orange).
    pub color: String,
    /// Calendar "Up Next" events (`events = [{ when = "2026-12-05 09:30", title = "Dentist" }]`).
    pub events: Vec<Event>,
    /// Pixel clock: "round" | "square" dots, soft glow, blinking colon (ticks every second).
    pub dot: String,
    pub glow: bool,
    pub blink: bool,
    /// Clipboard history: opt-in capture (text only, kept in memory, never written to disk).
    pub capture: bool,
}

impl Default for WidgetCfg {
    fn default() -> Self {
        WidgetCfg {
            kind: "clock".into(),
            x: 100,
            y: 100,
            size: Size::Small,
            scale: 1.0,
            visible: true,
            locked: false,
            theme: String::new(),
            monitor: String::new(),
            rx: 0,
            ry: 0,
            seconds: false,
            format24: true,
            style: "ios".into(),
            frameless: false,
            city: "auto".into(),
            units: "metric".into(),
            text: String::new(),
            items: Vec::new(),
            week_start: "monday".into(),
            todos: Vec::new(),
            target: String::new(),
            minutes: 25,
            break_minutes: 5,
            mode: "pomodoro".into(),
            zones: Vec::new(),
            folder: String::new(),
            interval: 10,
            color: String::new(),
            events: Vec::new(),
            dot: "round".into(),
            glow: true,
            blink: false,
            capture: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Clock,
    Date,
    Calendar,
    Weather,
    SysStats,
    SysGraph,
    Media,
    Battery,
    Network,
    Todo,
    Countdown,
    Timer,
    WorldClock,
    Photo,
    Quote,
    Launcher,
    Disks,
    Toggles,
    Notes,
    ScreenTime,
    Calculator,
    Clipboard,
    Moon,
    Sun,
    Uptime,
    Search,
    RecycleBin,
    Sliders,
    Palette,
}

impl Kind {
    /// Gallery order: Apple-style widgets first, then utilities.
    pub const ALL: [Kind; 29] = [
        Kind::Clock,
        Kind::Calendar,
        Kind::Weather,
        Kind::Battery,
        Kind::Media,
        Kind::Todo,
        Kind::Photo,
        Kind::SysStats,
        Kind::SysGraph,
        Kind::Notes,
        Kind::ScreenTime,
        Kind::Countdown,
        Kind::WorldClock,
        Kind::Calculator,
        Kind::Clipboard,
        Kind::Moon,
        Kind::Sun,
        Kind::Uptime,
        Kind::Search,
        Kind::RecycleBin,
        Kind::Sliders,
        Kind::Palette,
        Kind::Date,
        Kind::Network,
        Kind::Timer,
        Kind::Quote,
        Kind::Launcher,
        Kind::Disks,
        Kind::Toggles,
    ];
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "clock" => Kind::Clock,
            "date" => Kind::Date,
            "calendar" => Kind::Calendar,
            "weather" => Kind::Weather,
            "sysstats" | "stats" | "system" | "activity" => Kind::SysStats,
            "sysgraph" | "graph" | "stocks" => Kind::SysGraph,
            "media" | "nowplaying" | "music" => Kind::Media,
            "battery" | "batteries" => Kind::Battery,
            "network" | "net" => Kind::Network,
            "todo" | "todos" | "checklist" | "reminders" => Kind::Todo,
            "countdown" => Kind::Countdown,
            "timer" | "pomodoro" => Kind::Timer,
            "worldclock" | "worldclocks" | "world" => Kind::WorldClock,
            "photo" | "photos" | "slideshow" | "memories" => Kind::Photo,
            "quote" | "quotes" => Kind::Quote,
            "launcher" | "apps" => Kind::Launcher,
            "disks" | "drives" | "disk" => Kind::Disks,
            "toggles" | "quicktoggles" => Kind::Toggles,
            "notes" | "note" | "sticky" => Kind::Notes,
            "screentime" | "usage" => Kind::ScreenTime,
            "calculator" | "calc" => Kind::Calculator,
            "clipboard" => Kind::Clipboard,
            "moon" | "moonphase" => Kind::Moon,
            "sun" | "sunrise" | "sunset" => Kind::Sun,
            "uptime" => Kind::Uptime,
            "search" => Kind::Search,
            "recyclebin" | "recycle" | "trash" => Kind::RecycleBin,
            "sliders" | "volume" | "brightness" => Kind::Sliders,
            "palette" | "colors" | "colours" => Kind::Palette,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Clock => "clock",
            Kind::Date => "date",
            Kind::Calendar => "calendar",
            Kind::Weather => "weather",
            Kind::SysStats => "sysstats",
            Kind::SysGraph => "sysgraph",
            Kind::Media => "media",
            Kind::Battery => "battery",
            Kind::Network => "network",
            Kind::Todo => "todo",
            Kind::Countdown => "countdown",
            Kind::Timer => "timer",
            Kind::WorldClock => "worldclock",
            Kind::Photo => "photo",
            Kind::Quote => "quote",
            Kind::Launcher => "launcher",
            Kind::Disks => "disks",
            Kind::Toggles => "toggles",
            Kind::Notes => "notes",
            Kind::ScreenTime => "screentime",
            Kind::Calculator => "calculator",
            Kind::Clipboard => "clipboard",
            Kind::Moon => "moon",
            Kind::Sun => "sun",
            Kind::Uptime => "uptime",
            Kind::Search => "search",
            Kind::RecycleBin => "recyclebin",
            Kind::Sliders => "sliders",
            Kind::Palette => "palette",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Clock => "Clock",
            Kind::Date => "Date",
            Kind::Calendar => "Calendar",
            Kind::Weather => "Weather",
            Kind::SysStats => "Activity",
            Kind::SysGraph => "System Graph",
            Kind::Media => "Music",
            Kind::Battery => "Batteries",
            Kind::Network => "Network",
            Kind::Todo => "Reminders",
            Kind::Countdown => "Countdown",
            Kind::Timer => "Timer",
            Kind::WorldClock => "World Clock",
            Kind::Photo => "Photos",
            Kind::Quote => "Quote",
            Kind::Launcher => "Apps",
            Kind::Disks => "Drives",
            Kind::Toggles => "Quick Toggles",
            Kind::Notes => "Notes",
            Kind::ScreenTime => "Screen Time",
            Kind::Calculator => "Calculator",
            Kind::Clipboard => "Clipboard",
            Kind::Moon => "Moon Phase",
            Kind::Sun => "Sunrise & Sunset",
            Kind::Uptime => "Uptime",
            Kind::Search => "Search",
            Kind::RecycleBin => "Recycle Bin",
            Kind::Sliders => "Volume & Brightness",
            Kind::Palette => "Wallpaper Palette",
        }
    }
    /// Sizes this widget is designed for (Apple ships some widgets in fewer sizes too).
    pub fn sizes(self) -> &'static [Size] {
        const ALL: &[Size] = &[Size::Small, Size::Medium, Size::Large];
        const SM: &[Size] = &[Size::Small, Size::Medium];
        const ML: &[Size] = &[Size::Medium, Size::Large];
        const S: &[Size] = &[Size::Small];
        match self {
            Kind::Calculator | Kind::Clipboard => ML,
            Kind::Moon | Kind::Sun | Kind::Search | Kind::Sliders | Kind::Palette => SM,
            Kind::Uptime | Kind::RecycleBin => S,
            _ => ALL,
        }
    }
    /// The nearest supported size (a v0.5 config may ask for one this widget does not have).
    pub fn fit_size(self, s: Size) -> Size {
        let ok = self.sizes();
        if ok.contains(&s) {
            return s;
        }
        let order = match s {
            Size::Small => [Size::Small, Size::Medium, Size::Large],
            Size::Medium => [Size::Medium, Size::Small, Size::Large],
            Size::Large => [Size::Large, Size::Medium, Size::Small],
        };
        order.into_iter().find(|x| ok.contains(x)).unwrap_or(Size::Small)
    }
    pub fn default_size(self) -> Size {
        let s = match self {
            Kind::Calendar | Kind::Photo | Kind::Calculator => Size::Large,
            Kind::Media | Kind::Weather | Kind::SysStats | Kind::WorldClock | Kind::Launcher | Kind::Quote | Kind::Notes | Kind::ScreenTime | Kind::Clipboard | Kind::Search | Kind::Palette => Size::Medium,
            _ => Size::Small,
        };
        self.fit_size(s)
    }
}

pub fn parse_hex_rgb(s: &str) -> Option<u32> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return None;
    }
    u32::from_str_radix(t, 16).ok()
}

impl Config {
    /// Lenient parse: numbers may be integers or floats, unknown keys are ignored, and a
    /// malformed `[[widget]]` entry is skipped instead of failing the whole file.
    pub fn parse(text: &str) -> Result<Config, String> {
        use toml::Value;
        let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let d = Config::default();
        let num = |v: Option<&Value>| -> Option<f64> {
            match v {
                Some(Value::Integer(i)) => Some(*i as f64),
                Some(Value::Float(f)) => Some(*f),
                Some(Value::String(s)) => s.trim().parse().ok(),
                _ => None,
            }
        };
        let s_or = |v: Option<&Value>, def: &str| v.and_then(Value::as_str).unwrap_or(def).to_string();
        let b_or = |v: Option<&Value>, def: bool| v.and_then(Value::as_bool).unwrap_or(def);
        let version = num(t.get("version")).map(|n| n as i64).unwrap_or(4);
        let v4 = version < 5;
        // v0.4 used `theme = dark|light|auto`; v0.5 presets. Map the old values.
        let preset = match t.get("preset").and_then(Value::as_str) {
            Some(p) => p.trim().to_ascii_lowercase(),
            None => match t.get("theme").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase()) {
                Some(s) if s == "light" => "frost".into(),
                Some(s) if s == "dark" => "liquid".into(),
                _ => d.preset.clone(),
            },
        };
        let mut c = Config {
            version,
            enabled: b_or(t.get("enabled"), d.enabled),
            preset,
            renderer: s_or(t.get("renderer"), &d.renderer).to_ascii_lowercase(),
            accent: s_or(t.get("accent"), &d.accent),
            tint: s_or(t.get("tint"), &d.tint),
            opacity: num(t.get("opacity")).map(|n| n.clamp(0.0, 100.0) as u32).unwrap_or(d.opacity),
            // v0.4 files carry the old 12 px default; the new look is designed around 22.
            corner_radius: if v4 { d.corner_radius } else { num(t.get("corner_radius")).map(|n| n.clamp(0.0, 40.0) as u32).unwrap_or(d.corner_radius) },
            snap: b_or(t.get("snap"), d.snap),
            pause_when_covered: b_or(t.get("pause_when_covered"), d.pause_when_covered),
            live_material: s_or(t.get("live_material").or(t.get("glass")), &d.live_material),
            animations: b_or(t.get("animations"), d.animations),
            jiggle: b_or(t.get("jiggle"), d.jiggle),
            widgets: Vec::new(),
        };
        let wd = WidgetCfg::default();
        if let Some(Value::Array(list)) = t.get("widget") {
            for v in list {
                let Some(w) = v.as_table() else { continue };
                let Some(kind_s) = w.get("kind").and_then(Value::as_str) else { continue };
                let kind = Kind::parse(kind_s);
                let mut scale = num(w.get("scale")).unwrap_or(1.0) as f32;
                if !scale.is_finite() || scale <= 0.0 {
                    scale = 1.0;
                }
                let tables = |key: &str| -> Vec<&toml::Table> {
                    match w.get(key) {
                        Some(Value::Array(a)) => a.iter().filter_map(|it| it.as_table()).collect(),
                        _ => Vec::new(),
                    }
                };
                let items = tables("items")
                    .into_iter()
                    .filter_map(|it| {
                        let path = it.get("path").and_then(Value::as_str)?.to_string();
                        let name = it.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        Some(LaunchItem { name, path })
                    })
                    .collect();
                let todos = match w.get("todos") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|it| match it {
                            Value::String(s) => Some(TodoItem { text: s.clone(), done: false }),
                            Value::Table(t) => Some(TodoItem {
                                text: t.get("text").and_then(Value::as_str)?.to_string(),
                                done: t.get("done").and_then(Value::as_bool).unwrap_or(false),
                            }),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let zones = tables("zones")
                    .into_iter()
                    .filter_map(|it| {
                        let name = it.get("name").and_then(Value::as_str)?.to_string();
                        let tz = it.get("tz").and_then(Value::as_str).unwrap_or("").to_string();
                        Some(Zone { name, tz })
                    })
                    .collect();
                let events = tables("events")
                    .into_iter()
                    .filter_map(|it| {
                        let when = it.get("when").and_then(Value::as_str)?.trim().to_string();
                        let title = it.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                        Some(Event { when, title })
                    })
                    .collect();
                let size = w
                    .get("size")
                    .and_then(Value::as_str)
                    .and_then(Size::parse)
                    .unwrap_or(kind.map(Kind::default_size).unwrap_or(Size::Small));
                let size = kind.map(|k| k.fit_size(size)).unwrap_or(size);
                let mut style = s_or(w.get("style"), &wd.style).to_ascii_lowercase();
                if style == "digital" {
                    style = "ios".into(); // v0.5 name
                }
                c.widgets.push(WidgetCfg {
                    kind: kind_s.trim().to_ascii_lowercase(),
                    x: num(w.get("x")).unwrap_or(wd.x as f64).round() as i32,
                    y: num(w.get("y")).unwrap_or(wd.y as f64).round() as i32,
                    size,
                    // v0.4's scale meant something else (the widgets were much smaller).
                    scale: if v4 { 1.0 } else { scale.clamp(0.5, 3.0) },
                    visible: b_or(w.get("visible"), true),
                    locked: b_or(w.get("locked"), false),
                    theme: s_or(w.get("theme"), "").to_ascii_lowercase(),
                    monitor: s_or(w.get("monitor"), ""),
                    rx: num(w.get("rx")).unwrap_or(0.0).round() as i32,
                    ry: num(w.get("ry")).unwrap_or(0.0).round() as i32,
                    seconds: b_or(w.get("seconds"), wd.seconds),
                    format24: b_or(w.get("format24"), wd.format24),
                    frameless: b_or(w.get("frameless"), matches!(style.as_str(), "kinetic" | "stacked" | "horizon")),
                    style,
                    city: s_or(w.get("city"), &wd.city),
                    units: s_or(w.get("units"), &wd.units),
                    text: s_or(w.get("text"), ""),
                    items,
                    week_start: s_or(w.get("week_start"), &wd.week_start),
                    todos,
                    target: s_or(w.get("target"), ""),
                    minutes: num(w.get("minutes")).map(|n| n.clamp(1.0, 600.0) as u32).unwrap_or(wd.minutes),
                    break_minutes: num(w.get("break_minutes")).map(|n| n.clamp(1.0, 120.0) as u32).unwrap_or(wd.break_minutes),
                    mode: s_or(w.get("mode"), &wd.mode).to_ascii_lowercase(),
                    zones,
                    folder: s_or(w.get("folder"), ""),
                    interval: num(w.get("interval")).map(|n| n.clamp(1.0, 1440.0) as u32).unwrap_or(wd.interval),
                    color: s_or(w.get("color"), "").to_ascii_lowercase(),
                    events,
                    dot: s_or(w.get("dot"), &wd.dot).to_ascii_lowercase(),
                    glow: b_or(w.get("glow"), wd.glow),
                    blink: b_or(w.get("blink"), wd.blink),
                    capture: b_or(w.get("capture"), wd.capture),
                });
            }
        }
        Ok(c)
    }
    pub fn accent_rgb(&self) -> u32 {
        parse_hex_rgb(&self.accent).unwrap_or(0x0A84FF)
    }
    pub fn tint_rgb(&self) -> u32 {
        parse_hex_rgb(&self.tint).unwrap_or(0x1C2A3A)
    }
}

/// Grid (v0.6, Apple proportions): one cell is 73 DIP with 24 DIP gaps, so 2 cells = 170
/// (small), 4 cells = 364 (medium width). Large is Apple's 364 x 382, 18 DIP taller than four
/// cells; snapping to neighbours keeps rows aligned.
pub const CELL: f32 = 73.0;
pub const GAP: f32 = 24.0;
pub const PITCH: f32 = CELL + GAP; // 97
/// v0.5 grid pitch (74 + 16), used to migrate positions.
pub const PITCH_V5: f32 = 90.0;

/// Default widgets.toml, laid out on the primary monitor's work area (physical px) at
/// `dpi_scale`: a right-hand column of medium/small widgets, like a phone's Today view.
pub fn default_config_text(work: (i32, i32, i32, i32), dpi_scale: f32) -> String {
    let (l, t, r, _b) = work;
    let px = |dip: f32| (dip * dpi_scale).round() as i32;
    let m = px(24.0);
    let col_w = px(4.0 * CELL + 3.0 * GAP); // 364
    let x0 = r - m - col_w;
    let y0 = t + m;
    let cell = |c: f32, rr: f32| (x0 + px(c * PITCH), y0 + px(rr * PITCH));
    let mut out = String::new();
    out.push_str(DEFAULT_HEADER);
    let mut push = |kind: &str, size: &str, (x, y): (i32, i32), visible: bool, extra: &str| {
        out.push_str(&format!("\n[[widget]]\nkind = \"{kind}\"\nsize = \"{size}\"\nx = {x}\ny = {y}\nvisible = {visible}\n{extra}"));
    };
    push("clock", "small", cell(0.0, 0.0), true, "seconds = false\nformat24 = true\nstyle = \"analog\"\n");
    push("calendar", "small", cell(2.0, 0.0), true, "week_start = \"monday\"\n");
    push("weather", "medium", cell(0.0, 2.0), true, "city = \"auto\"\nunits = \"metric\"\n");
    push("sysstats", "medium", cell(0.0, 4.0), true, "");
    push("media", "medium", cell(0.0, 6.0), true, "");
    // Off by default; switch on in the gallery or set visible = true.
    let x2 = (x0 - px(2.0 * CELL + 2.0 * GAP)).max(l + m);
    push("todo", "small", (x2, y0), false, "todos = [\n  { text = \"Try Danger OS widgets\", done = true },\n  { text = \"Right-click a widget\", done = false },\n]\n");
    push("timer", "small", (x2, y0 + px(2.0 * PITCH)), false, "mode = \"pomodoro\"\nminutes = 25\nbreak_minutes = 5\n");
    push(
        "launcher",
        "medium",
        (l + m, y0),
        false,
        "items = [\n  { name = \"Explorer\", path = 'C:\\Windows\\explorer.exe' },\n  { name = \"Notepad\", path = 'C:\\Windows\\System32\\notepad.exe' },\n  { name = \"Terminal\", path = 'C:\\Windows\\System32\\cmd.exe' },\n  { name = \"Settings\", path = 'ms-settings:' },\n]\n",
    );
    out
}

const DEFAULT_HEADER: &str = r##"# Danger OS widgets (format 6). Edited by the Danger OS settings app and by the widgets themselves
# (right-click a widget); hand edits are picked up live.
# Positions (x, y) are physical screen pixels. size = "small" | "medium" | "large".
version = 6
enabled = true
preset = "auto"         # auto (iOS, follows light/dark) | ios | liquid | frost | midnight | accent | custom
renderer = "glass"      # glass (cached wallpaper blur, smooth corners) | live (DWM acrylic)
accent = "#0A84FF"
tint = "#1C2A3A"        # custom preset only
opacity = 35            # custom preset tint strength 0-100
corner_radius = 22
snap = true
pause_when_covered = true
animations = true       # spring animations (hover, add/remove, resize, drag)
jiggle = false          # iOS-style jiggle in edit mode
"##;

/// v0.5 -> v0.6: widgets grew to Apple's proportions (164 -> 170, 344 -> 364, large 382 tall)
/// on a 97-DIP grid instead of 90. Each widget keeps its distance to the nearest monitor edge
/// (scaled by the grid change), so a right-hand column stays right-aligned and nothing
/// overlaps. `mons` are work areas (l, t, r, b) and DPI scales; `dims` gives a widget's new
/// size in DIP.
pub fn migrate_v5_position(x: i32, y: i32, old_w: f32, old_h: f32, new_w: f32, new_h: f32, mons: &[((i32, i32, i32, i32), f32)]) -> (i32, i32) {
    let s = PITCH / PITCH_V5;
    let mon = mons
        .iter()
        .find(|((l, t, r, b), _)| x + 4 >= *l && x + 4 < *r && y + 4 >= *t && y + 4 < *b)
        .or_else(|| mons.first())
        .copied();
    let Some(((l, t, r, b), k)) = mon else { return (x, y) };
    let axis = |p: i32, lo: i32, hi: i32, ow: f32, nw: f32| -> i32 {
        let (ow, nw) = (ow * k, nw * k);
        let m = 24.0 * k; // the layout margin stays, the grid part scales
        let centre = p as f32 + ow / 2.0;
        let np = if centre < (lo + hi) as f32 / 2.0 {
            lo as f32 + m + (p as f32 - lo as f32 - m).max(0.0) * s
        } else {
            let gap = (hi as f32 - (p as f32 + ow) - m).max(0.0);
            hi as f32 - m - gap * s - nw
        };
        (np.round() as i32).clamp(lo, (hi - nw.round() as i32).max(lo))
    };
    (axis(x, l, r, old_w, new_w), axis(y, t, b, old_h, new_h))
}

// ---------------------------------------------------------------------------------------------
// Live data
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32, // 1-12
    pub day: u32,
    pub weekday: u32, // 0 = Sunday
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl LocalTime {
    pub fn day_of_year(&self) -> u32 {
        (1..self.month.max(1)).map(|m| crate::cal::days_in_month(self.year, m)).sum::<u32>() + self.day
    }
    /// Minutes since 1970-01-01 in this (local) clock, for differences between local times.
    pub fn abs_minutes(&self) -> i64 {
        crate::cal::days_from_civil(self.year, self.month.max(1), self.day.max(1)) * 1440 + self.hour as i64 * 60 + self.minute as i64
    }
}

pub const HIST: usize = 40;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub cpu: f32,  // 0..1
    pub ram: f32,  // 0..1
    pub disk: f32, // 0..1 used
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub disk_free_gb: f32,
    pub uptime_h: f32,
    /// Oldest first, up to HIST samples (2 s apart).
    pub cpu_hist: Vec<f32>,
    pub ram_hist: Vec<f32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    pub available: bool, // API present
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub app: String,
    /// Changes whenever new album art was decoded (the art itself lives in the engine).
    pub art_id: u32,
    pub has_art: bool,
    pub pos_s: f32,
    pub dur_s: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hour {
    pub hour: u32,
    pub temp: f32,
    pub code: u32,
    pub is_day: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    pub weekday: u32,
    pub hi: f32,
    pub lo: f32,
    pub code: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeatherInfo {
    pub ok: bool,
    pub city: String,
    pub temp: f32,
    pub feels: f32,
    pub high: f32,
    pub low: f32,
    pub code: u32,
    pub is_day: bool,
    pub unit: char, // 'C' | 'F'
    pub error: String,
    pub hourly: Vec<Hour>,
    pub daily: Vec<Day>,
    /// Located by IP (city = "auto").
    pub auto: bool,
    /// Where the forecast is for (sunrise / sunset widget).
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Battery {
    pub present: bool,
    pub pct: f32, // 0..1
    pub charging: bool,
    pub plugged: bool,
    /// Minutes left on battery, if Windows knows.
    pub mins_left: Option<u32>,
    pub saver: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetInfo {
    pub ok: bool,
    pub down_bps: f64,
    pub up_bps: f64,
    pub down_hist: Vec<f32>,
    pub up_hist: Vec<f32>,
    pub session_down: u64,
    pub session_up: u64,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Disk {
    pub letter: String,
    pub label: String,
    pub total_gb: f32,
    pub free_gb: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Volume {
    pub ok: bool,
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneTime {
    pub name: String,
    pub hour: u32,
    pub minute: u32,
    /// Offset from local time in minutes.
    pub diff_min: i32,
    /// -1 yesterday, 0 today, 1 tomorrow (relative to local).
    pub day_delta: i32,
    pub abbrev: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimerState {
    pub running: bool,
    /// Seconds left in the current phase.
    pub remaining_s: u32,
    pub total_s: u32,
    /// Pomodoro: true while on a break.
    pub on_break: bool,
    /// Completed focus sessions.
    pub done: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppUse {
    pub name: String,
    pub secs: u32,
}

/// Today's foreground time per app (Screen Time widget). Tracked from foreground-window
/// changes only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenTime {
    pub total_s: u32,
    /// Most used first.
    pub apps: Vec<AppUse>,
    /// Seconds per hour of the day (24 entries).
    pub hours: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recycle {
    pub ok: bool,
    pub items: u64,
    pub bytes: u64,
}

/// Everything a widget may need to draw itself.
#[derive(Debug, Clone, Default)]
pub struct Data {
    pub now: LocalTime,
    pub stats: Stats,
    pub media: MediaInfo,
    pub weather: WeatherInfo,
    pub battery: Battery,
    pub net: NetInfo,
    pub disks: Vec<Disk>,
    pub volume: Volume,
    pub dark_mode: bool,
    pub zones: Vec<ZoneTime>,
    pub timer: TimerState,
    /// Photo frame: a photo is loaded (drawn as the backdrop); caption is its file name.
    pub photo: bool,
    pub photo_caption: String,
    /// Launcher: which item icons are loaded (index = item).
    pub icons: Vec<bool>,
    pub edit_mode: bool,
    pub hover: Option<usize>,
    /// 0..1 hover lift animation.
    pub lift: f32,
    pub screentime: ScreenTime,
    /// Clipboard history, newest first (only while the widget's capture is on).
    pub clipboard: Vec<String>,
    pub recycle: Recycle,
    /// Display brightness 0..1, None when the display does not report it.
    pub brightness: Option<f32>,
    /// Dominant wallpaper colours (0xRRGGBB), most prominent first.
    pub palette: Vec<u32>,
    /// Calculator display and the pending expression line.
    pub calc: crate::calc::Calc,
    /// Location for sunrise / sunset (lat, lon, place name); from the weather lookup.
    pub place: Option<(f64, f64, String)>,
    /// Local UTC offset in minutes (sun times are computed in UTC).
    pub utc_offset_min: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_parses() {
        let t = default_config_text((0, 0, 1920, 1040), 1.0);
        let c = Config::parse(&t).unwrap();
        assert_eq!(c.version, 6);
        assert_eq!(c.widgets.len(), 8);
        assert_eq!(c.widgets.iter().filter(|w| w.visible).count(), 5);
        assert_eq!(c.widgets[0].size, Size::Small);
        assert_eq!(c.widgets[2].size, Size::Medium);
        assert_eq!(c.widgets[5].todos.len(), 2);
        assert!(c.widgets[5].todos[0].done);
        assert_eq!(c.widgets[7].items.len(), 4);
        assert_eq!(c.widgets[7].items[0].path, "C:\\Windows\\explorer.exe");
        // right column ends 24 px from the right edge
        assert_eq!(c.widgets[0].x + 364, 1920 - 24);
        assert_eq!(c.widgets[0].style, "analog");
        assert!(c.animations && !c.jiggle);
    }

    #[test]
    fn v6_keys_and_sizes() {
        let t = r##"
version = 6
[[widget]]
kind = "clock"
style = "digital"
dot = "square"
blink = true
[[widget]]
kind = "recyclebin"
size = "large"
[[widget]]
kind = "calendar"
events = [{ when = "2026-12-05 09:30", title = "Dentist" }, { title = "no date" }]
[[widget]]
kind = "notes"
color = "Pink"
"##;
        let c = Config::parse(t).unwrap();
        assert_eq!(c.widgets[0].style, "ios");
        assert_eq!(c.widgets[0].dot, "square");
        assert!(c.widgets[0].blink && c.widgets[0].glow);
        assert_eq!(c.widgets[1].size, Size::Small); // recycle bin is small only
        assert_eq!(c.widgets[2].events.len(), 1);
        assert_eq!(c.widgets[3].color, "pink");
        for k in Kind::ALL {
            assert!(k.sizes().contains(&k.default_size()), "{k:?}");
            assert_eq!(Kind::parse(k.name()), Some(k));
        }
    }

    #[test]
    fn v5_positions_migrate() {
        let mons = [((0, 0, 1920, 1040), 1.0)];
        // v0.5 default right column: medium at x = 1920 - 24 - 344
        let (x, y) = migrate_v5_position(1552, 24 + 180, 344.0, 164.0, 364.0, 170.0, &mons);
        assert_eq!(x + 364, 1920 - 24); // right edge keeps its 24 px margin
        assert_eq!(y, 24 + 194); // row 2 of the old grid -> row 2 of the new one
        // a left-column small widget keeps its left margin; column 2 -> column 2
        let (x, _) = migrate_v5_position(24, 24, 164.0, 164.0, 170.0, 170.0, &mons);
        assert_eq!(x, 24);
        let (x, _) = migrate_v5_position(24 + 180, 24, 164.0, 164.0, 170.0, 170.0, &mons);
        assert_eq!(x, 24 + 194);
    }

    #[test]
    fn v4_file_migrates() {
        let t = r##"
enabled = true
theme = "light"
accent = "#FF8800"
glass = "lite"
opacity = 35.0
corner_radius = 8

[[widget]]
kind = "Clock"
x = 1500.0
y = 72
scale = 1.4
visible = true
seconds = true

[[widget]]
x = 1
y = 2

[[widget]]
kind = "launcher"
x = 10
y = 10
items = [{ name = "Explorer", path = "explorer.exe" }, { name = "bad" }]
"##;
        let c = Config::parse(t).unwrap();
        assert_eq!(c.version, 4);
        assert_eq!(c.preset, "frost");
        assert_eq!(c.live_material, "lite");
        assert_eq!(c.corner_radius, 22);
        assert_eq!(c.widgets.len(), 2); // entry without kind skipped
        assert_eq!(c.widgets[0].kind, "clock");
        assert_eq!(c.widgets[0].x, 1500);
        assert_eq!(c.widgets[0].scale, 1.0);
        assert!(c.widgets[0].seconds);
        assert_eq!(c.widgets[1].size, Size::Medium);
        assert_eq!(c.widgets[1].items.len(), 1);
        assert_eq!(c.accent_rgb(), 0xFF8800);
    }

    #[test]
    fn v5_keys() {
        let t = r##"
version = 5
preset = "Midnight"
corner_radius = 18
[[widget]]
kind = "todo"
size = "large"
todos = ["a", { text = "b", done = true }]
[[widget]]
kind = "worldclock"
zones = [{ name = "Tokyo", tz = "Tokyo Standard Time" }, { name = "Local" }]
[[widget]]
kind = "photo"
folder = 'C:\Pics'
interval = 0
"##;
        let c = Config::parse(t).unwrap();
        assert_eq!(c.preset, "midnight");
        assert_eq!(c.corner_radius, 18);
        assert_eq!(c.widgets[0].size, Size::Large);
        assert_eq!(c.widgets[0].todos.len(), 2);
        assert!(c.widgets[0].todos[1].done);
        assert_eq!(c.widgets[1].zones.len(), 2);
        assert_eq!(c.widgets[1].zones[1].tz, "");
        assert_eq!(c.widgets[2].interval, 1);
        assert_eq!(c.widgets[2].size, Size::Large);
    }

    #[test]
    fn calendar_math() {
        assert_eq!(crate::cal::weekday(2026, 12, 2), 3); // Wednesday
        assert_eq!(crate::cal::iso_week(2026, 12, 2), 49);
        assert_eq!(crate::cal::iso_week(2027, 1, 1), 53);
        assert_eq!(crate::cal::days_in_month(2028, 2), 29);
        assert_eq!(crate::cal::days_from_civil(1970, 1, 1), 0);
        assert_eq!(crate::cal::days_from_civil(2026, 12, 25) - crate::cal::days_from_civil(2026, 12, 3), 22);
    }

    #[test]
    fn weather_parse() {
        let g = r#"{"results":[{"name":"London","latitude":51.5085,"longitude":-0.12574,"country_code":"GB"}]}"#;
        let p = crate::weather::parse_geocode(g, "London").unwrap();
        let f = r#"{"current":{"time":"2026-12-03T14:15","temperature_2m":8.4,"apparent_temperature":6.0,"weather_code":2,"is_day":0},
            "hourly":{"time":["2026-12-03T13:00","2026-12-03T14:00","2026-12-03T15:00"],"temperature_2m":[8,8.4,7.9],"weather_code":[3,2,61],"is_day":[1,1,0]},
            "daily":{"time":["2026-12-03","2026-12-04"],"weather_code":[2,61],"temperature_2m_max":[10.1,9],"temperature_2m_min":[4.0,3]}}"#;
        let w = crate::weather::parse_forecast(f, &p, false).unwrap();
        assert!(w.ok && w.code == 2 && !w.is_day && (w.high - 10.1).abs() < 0.01);
        assert_eq!(w.hourly.len(), 2);
        assert_eq!(w.hourly[0].hour, 14);
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[1].weekday, 5); // Friday
        let ip = r#"{"success":true,"city":"Croydon","latitude":51.37,"longitude":-0.1,"country_code":"GB"}"#;
        let p = crate::weather::parse_ipwho(ip).unwrap();
        assert_eq!(p.name, "Croydon");
        let ip2 = r#"{"status":"success","city":"Leeds","lat":53.8,"lon":-1.5}"#;
        assert_eq!(crate::weather::parse_ipapi(ip2).unwrap().name, "Leeds");
        assert!(crate::weather::parse_ipapi(r#"{"status":"fail"}"#).is_err());
    }
}
