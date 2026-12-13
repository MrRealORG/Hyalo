//! %APPDATA%\DangerOS\widgets.toml, shared with DangerOS-Widgets.exe (which watches and reloads it).
//!
//! Contract (format 5): top-level `version`, `enabled`, `preset` (auto|liquid|frost|midnight|
//! accent|custom), `renderer` (glass|live), `accent`, `tint`, `opacity`, `corner_radius`,
//! `snap`, `pause_when_covered`, and a `[[widget]]` array with `kind`, `size`
//! (small|medium|large), `x`, `y`, `visible`, `locked`, `theme` plus kind-specific keys (clock:
//! seconds, format24, style; weather: city ("auto" = by IP), units; notes: text; launcher:
//! items=[{name,path}]; todo: todos=[{text,done}]; countdown: text, target; timer: mode,
//! minutes, break_minutes; worldclock: zones=[{name,tz}]; photo: folder, interval).
//!
//! The document is edited as a generic TOML table so keys this app does not know about
//! (written by the widgets engine or by hand) are kept.

use std::path::PathBuf;
use toml::{Table, Value};

pub const KINDS: [(&str, &str); 18] = [
    ("clock", "Clock"),
    ("date", "Date"),
    ("calendar", "Calendar"),
    ("weather", "Weather"),
    ("sysstats", "System"),
    ("media", "Now Playing"),
    ("battery", "Battery"),
    ("network", "Network"),
    ("todo", "To-do"),
    ("countdown", "Countdown"),
    ("timer", "Timer"),
    ("worldclock", "World Clock"),
    ("photo", "Photos"),
    ("quote", "Quote"),
    ("launcher", "Apps"),
    ("disks", "Drives"),
    ("toggles", "Quick Toggles"),
    ("notes", "Notes"),
];

pub const SIZES: [&str; 3] = ["small", "medium", "large"];

pub fn kind_label(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map(|k| k.1).unwrap_or("Widget")
}

/// Default size per kind (matches the widgets engine).
pub fn default_size(kind: &str) -> &'static str {
    match kind {
        "calendar" | "photo" => "large",
        "media" | "weather" | "sysstats" | "worldclock" | "launcher" | "quote" | "notes" => "medium",
        _ => "small",
    }
}

pub fn path() -> PathBuf {
    crate::config::dir().join("widgets.toml")
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetsDoc {
    pub t: Table,
}

impl Default for WidgetsDoc {
    fn default() -> Self {
        WidgetsDoc::default_for(1920)
    }
}

impl WidgetsDoc {
    /// Starter set (clock, date, system stats) placed for a primary screen `screen_w` px wide.
    pub fn default_for(screen_w: i32) -> Self {
        let mut d = WidgetsDoc { t: Table::new() };
        d.set_int("version", 5);
        d.set_bool("enabled", false);
        d.set_str("preset", "auto");
        d.set_str("renderer", "glass");
        d.set_str("accent", crate::config::DEFAULT_ACCENT);
        d.set_str("tint", "#1C2A3A");
        d.set_int("opacity", 35);
        d.set_int("corner_radius", 22);
        d.set_bool("snap", true);
        d.set_bool("pause_when_covered", true);
        d.t.insert("widget".into(), Value::Array(vec![]));
        d.add("clock", "small", screen_w);
        d.add("weather", "medium", screen_w);
        d.add("sysstats", "medium", screen_w);
        d
    }

    pub fn load() -> (WidgetsDoc, bool) {
        match std::fs::read_to_string(path()) {
            Ok(s) => match s.parse::<Table>() {
                Ok(t) => (WidgetsDoc { t }, true),
                Err(_) => (WidgetsDoc::default(), true),
            },
            Err(_) => (WidgetsDoc::default(), false),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(crate::config::dir())?;
        let body = toml::to_string(&self.t).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = path().with_extension("toml.tmp");
        std::fs::write(
            &tmp,
            format!("# Danger OS desktop widgets. Edited by the Danger OS settings app; read live by DangerOS-Widgets.exe.\n\n{body}"),
        )?;
        std::fs::rename(&tmp, path())
    }

    // ---- top-level accessors ----
    pub fn get_bool(&self, k: &str, def: bool) -> bool {
        self.t.get(k).and_then(Value::as_bool).unwrap_or(def)
    }
    pub fn get_str(&self, k: &str, def: &str) -> String {
        self.t.get(k).and_then(Value::as_str).unwrap_or(def).to_string()
    }
    pub fn get_int(&self, k: &str, def: i64) -> i64 {
        match self.t.get(k) {
            Some(Value::Integer(i)) => *i,
            Some(Value::Float(f)) => *f as i64,
            _ => def,
        }
    }
    pub fn set_bool(&mut self, k: &str, v: bool) {
        self.t.insert(k.into(), Value::Boolean(v));
    }
    pub fn set_str(&mut self, k: &str, v: &str) {
        self.t.insert(k.into(), Value::String(v.into()));
    }
    pub fn set_int(&mut self, k: &str, v: i64) {
        self.t.insert(k.into(), Value::Integer(v));
    }

    pub fn enabled(&self) -> bool {
        self.get_bool("enabled", false)
    }

    // ---- widget list ----
    fn list(&self) -> &[Value] {
        match self.t.get("widget") {
            Some(Value::Array(a)) => a,
            _ => &[],
        }
    }
    fn list_mut(&mut self) -> &mut Vec<Value> {
        if !matches!(self.t.get("widget"), Some(Value::Array(_))) {
            self.t.insert("widget".into(), Value::Array(vec![]));
        }
        match self.t.get_mut("widget") {
            Some(Value::Array(a)) => a,
            _ => unreachable!(),
        }
    }
    pub fn count(&self) -> usize {
        self.list().len()
    }
    pub fn w(&self, i: usize) -> Option<&Table> {
        self.list().get(i).and_then(Value::as_table)
    }
    pub fn w_mut(&mut self, i: usize) -> Option<&mut Table> {
        self.list_mut().get_mut(i).and_then(Value::as_table_mut)
    }
    pub fn kind(&self, i: usize) -> String {
        self.w(i).and_then(|t| t.get("kind")).and_then(Value::as_str).unwrap_or("?").to_string()
    }
    pub fn wbool(&self, i: usize, k: &str, def: bool) -> bool {
        self.w(i).and_then(|t| t.get(k)).and_then(Value::as_bool).unwrap_or(def)
    }
    pub fn wnum(&self, i: usize, k: &str, def: f64) -> f64 {
        match self.w(i).and_then(|t| t.get(k)) {
            Some(Value::Float(f)) => *f,
            Some(Value::Integer(n)) => *n as f64,
            _ => def,
        }
    }
    pub fn wstr(&self, i: usize, k: &str, def: &str) -> String {
        self.w(i).and_then(|t| t.get(k)).and_then(Value::as_str).unwrap_or(def).to_string()
    }
    pub fn wset(&mut self, i: usize, k: &str, v: Value) {
        if let Some(t) = self.w_mut(i) {
            t.insert(k.into(), v);
        }
    }
    pub fn remove(&mut self, i: usize) {
        let l = self.list_mut();
        if i < l.len() {
            l.remove(i);
        }
    }

    /// Adds a widget of `kind` and `size` with sensible defaults, in the first free cell of a
    /// right-hand grid on a screen `screen_w` px wide (the widgets engine keeps it on screen).
    pub fn add(&mut self, kind: &str, size: &str, screen_w: i32) -> usize {
        let mut t = Table::new();
        t.insert("kind".into(), Value::String(kind.into()));
        t.insert("size".into(), Value::String(size.into()));
        let (cw, ch) = match size {
            "medium" => (4, 2),
            "large" => (4, 4),
            _ => (2, 2),
        };
        // occupied grid cells (90 px pitch from the top-right corner, 24 px margin)
        let pitch = 90i64;
        let right = screen_w as i64 - 24;
        let mut used: Vec<(i64, i64, i64, i64)> = vec![];
        for i in 0..self.count() {
            let x = self.wnum(i, "x", 0.0) as i64;
            let y = self.wnum(i, "y", 0.0) as i64;
            let s = self.wstr(i, "size", default_size(&self.kind(i)));
            let (w, h) = match s.as_str() {
                "medium" => (344, 164),
                "large" => (344, 344),
                _ => (164, 164),
            };
            if self.wbool(i, "visible", true) {
                used.push((x, y, x + w, y + h));
            }
        }
        let (w, h) = (cw * pitch - 16, ch * pitch - 16);
        let mut pos = (right - w, 24);
        'outer: for col in 0..16i64 {
            for row in 0..10i64 {
                let x = right - w - col * pitch;
                let y = 24 + row * pitch;
                if x < 24 {
                    break 'outer;
                }
                if !used.iter().any(|u| x < u.2 + 8 && x + w + 8 > u.0 && y < u.3 + 8 && y + h + 8 > u.1) {
                    pos = (x, y);
                    break 'outer;
                }
            }
        }
        t.insert("x".into(), Value::Integer(pos.0));
        t.insert("y".into(), Value::Integer(pos.1));
        t.insert("visible".into(), Value::Boolean(true));
        let s = |v: &str| Value::String(v.into());
        let zone = |n: &str, z: &str| {
            let mut t = Table::new();
            t.insert("name".into(), s(n));
            t.insert("tz".into(), s(z));
            Value::Table(t)
        };
        match kind {
            "clock" => {
                t.insert("seconds".into(), Value::Boolean(false));
                t.insert("format24".into(), Value::Boolean(true));
                t.insert("style".into(), s("digital"));
            }
            "weather" => {
                t.insert("city".into(), s("auto"));
                t.insert("units".into(), s("metric"));
            }
            "notes" => {
                t.insert("text".into(), s("Double-click to edit"));
            }
            "todo" => {
                t.insert("todos".into(), Value::Array(vec![]));
            }
            "countdown" => {
                t.insert("text".into(), s("New Year"));
                t.insert("target".into(), s("2027-01-01"));
            }
            "timer" => {
                t.insert("mode".into(), s("pomodoro"));
                t.insert("minutes".into(), Value::Integer(25));
                t.insert("break_minutes".into(), Value::Integer(5));
            }
            "worldclock" => {
                t.insert(
                    "zones".into(),
                    Value::Array(vec![zone("London", "GMT Standard Time"), zone("New York", "Eastern Standard Time"), zone("Tokyo", "Tokyo Standard Time"), zone("Sydney", "AUS Eastern Standard Time")]),
                );
            }
            "photo" => {
                t.insert("folder".into(), s("%USERPROFILE%\\Pictures"));
                t.insert("interval".into(), Value::Integer(10));
            }
            "launcher" => {
                let mut a = Table::new();
                a.insert("name".into(), s("Explorer"));
                a.insert("path".into(), s("explorer.exe"));
                t.insert("items".into(), Value::Array(vec![Value::Table(a)]));
            }
            _ => {}
        }
        self.list_mut().push(Value::Table(t));
        self.count() - 1
    }

    /// World clock zones as "Name = Windows zone id" lines joined by "; ".
    pub fn zones_text(&self, i: usize) -> String {
        let mut out = vec![];
        if let Some(Value::Array(a)) = self.w(i).and_then(|t| t.get("zones")) {
            for v in a {
                if let Some(t) = v.as_table() {
                    let n = t.get("name").and_then(Value::as_str).unwrap_or("");
                    let z = t.get("tz").and_then(Value::as_str).unwrap_or("");
                    out.push(if z.is_empty() { n.to_string() } else { format!("{n} = {z}") });
                }
            }
        }
        out.join("; ")
    }

    pub fn set_zones_text(&mut self, i: usize, text: &str) {
        let arr = text
            .split(';')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (n, z) = p.split_once('=').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((p, ""));
                let mut t = Table::new();
                t.insert("name".into(), Value::String(n.into()));
                t.insert("tz".into(), Value::String(z.into()));
                Value::Table(t)
            })
            .collect();
        self.wset(i, "zones", Value::Array(arr));
    }

    pub fn todo_count(&self, i: usize) -> (usize, usize) {
        match self.w(i).and_then(|t| t.get("todos")) {
            Some(Value::Array(a)) => {
                let done = a.iter().filter(|v| v.as_table().and_then(|t| t.get("done")).and_then(Value::as_bool).unwrap_or(false)).count();
                (a.len(), done)
            }
            _ => (0, 0),
        }
    }

    pub fn launcher_items(&self, i: usize) -> Vec<(String, String)> {
        let mut out = vec![];
        if let Some(Value::Array(a)) = self.w(i).and_then(|t| t.get("items")) {
            for v in a {
                if let Some(t) = v.as_table() {
                    let n = t.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    let p = t.get("path").and_then(Value::as_str).unwrap_or("").to_string();
                    out.push((n, p));
                }
            }
        }
        out
    }

    pub fn set_launcher_items(&mut self, i: usize, items: &[(String, String)]) {
        let arr = items
            .iter()
            .map(|(n, p)| {
                let mut t = Table::new();
                t.insert("name".into(), Value::String(n.clone()));
                t.insert("path".into(), Value::String(p.clone()));
                Value::Table(t)
            })
            .collect();
        self.wset(i, "items", Value::Array(arr));
    }
}
