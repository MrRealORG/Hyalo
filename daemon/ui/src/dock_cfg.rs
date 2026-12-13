//! %APPDATA%\DangerOS\dock.toml, shared with DangerOS-Dock.exe (which watches and reloads it).
//!
//! Contract (version 1): top-level `version`, `enabled`, `style` (gallery|frost|midnight),
//! `icon_size` (DIP, 36..72), `magnify` (bool), `magnify_size` (DIP, the hovered icon's size),
//! `autohide`, `monitor` ("primary" or a 1-based display number), `show_running` (running
//! apps that are not pinned), `indicators`, `bounce`, `stacks` (Recycle Bin + Downloads),
//! `reserve_space` (maximised windows stop above the dock), `taskbar` (keep|glass|hide),
//! `taskbar_tint`, `taskbar_opacity`, and an `[[app]]` array of pinned apps
//! `{ name, path, args }` (path = exe, .lnk or any file/folder the shell can open).
//!
//! Like widgets.toml it is edited as a generic TOML table so unknown keys are kept.

use std::path::PathBuf;
use toml::{Table, Value};

pub fn path() -> PathBuf {
    crate::config::dir().join("dock.toml")
}

pub const STYLES: [(&str, &str); 3] = [("gallery", "Gallery Dark"), ("frost", "Frost"), ("midnight", "Midnight")];

#[derive(Clone, Debug, PartialEq)]
pub struct DockDoc {
    pub t: Table,
}

impl Default for DockDoc {
    fn default() -> Self {
        DockDoc::with_apps(&[])
    }
}

impl DockDoc {
    /// Defaults plus the given pinned apps (name, path). The hosts pass only apps that exist.
    pub fn with_apps(apps: &[(&str, &str)]) -> DockDoc {
        let mut d = DockDoc { t: Table::new() };
        d.set_int("version", 1);
        d.set_bool("enabled", true);
        d.set_str("style", "gallery");
        d.set_str("preset", "floating");
        d.set_int("icon_size", 48);
        d.set_bool("magnify", true);
        d.set_int("magnify_size", 76);
        d.set_bool("autohide", false);
        d.set_str("monitor", "primary");
        d.set_bool("show_running", true);
        d.set_bool("indicators", true);
        d.set_bool("bounce", true);
        d.set_bool("stacks", true);
        d.set_bool("reserve_space", true);
        d.set_str("taskbar", "keep");
        d.set_str("taskbar_tint", "#1A1826");
        d.set_int("taskbar_opacity", 60);
        d.set_str("icon_pack", "system");
        d.set_bool("show_start", true);
        d.set_bool("show_home", true);
        d.set_bool("show_spotlight", true);
        d.set_bool("hover_preview", true);
        d.set_bool("topbar", true);
        d.set_bool("topbar_autohide", false);
        d.set_bool("topbar_ram", true);
        d.set_bool("topbar_media", true);
        d.set_bool("topbar_snip", true);
        d.set_bool("topbar_cpu", true);
        d.set_bool("topbar_24h", false);
        d.set_bool("topbar_seconds", false);
        d.set_bool("topbar_app", true);
        d.set_bool("topbar_desktops", true);
        d.set_bool("topbar_battery", true);
        d.set_bool("topbar_focus_pill", true);
        d.set_bool("topbar_world_clock", true);
        d.set_bool("island_controls", true);
        d.set_bool("island_all_windows", true);
        d.set_bool("island_show_app", true);
        d.set_bool("island_always_on", false);
        d.set_bool("island_notifs", true);
        d.set_bool("island_media", true);
        d.set_bool("hot_corners", true);
        let list: Vec<Value> = apps
            .iter()
            .map(|(n, p)| {
                let mut t = Table::new();
                t.insert("name".into(), Value::String((*n).into()));
                t.insert("path".into(), Value::String((*p).into()));
                Value::Table(t)
            })
            .collect();
        d.t.insert("app".into(), Value::Array(list));
        d
    }

    pub fn load() -> (DockDoc, bool) {
        match std::fs::read_to_string(path()) {
            Ok(s) => match s.parse::<Table>() {
                Ok(t) => (DockDoc { t }, true),
                Err(_) => (DockDoc::default(), true),
            },
            Err(_) => (DockDoc::default(), false),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(crate::config::dir())?;
        let body = toml::to_string(&self.t).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = path().with_extension("toml.tmp");
        std::fs::write(&tmp, format!("# Danger OS Dock. Edited by the Danger OS settings app; read live by DangerOS-Dock.exe.\n\n{body}"))?;
        std::fs::rename(&tmp, path())
    }

    pub fn get_bool(&self, k: &str, def: bool) -> bool {
        self.t.get(k).and_then(Value::as_bool).unwrap_or(def)
    }
    pub fn get_str(&self, k: &str, def: &str) -> String {
        match self.t.get(k) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Integer(i)) => i.to_string(),
            _ => def.to_string(),
        }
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

    /// The dock preset (see `dock_look::PRESETS`); "floating" when unset or unknown.
    pub fn preset(&self) -> String {
        let p = self.get_str("preset", "floating").to_ascii_lowercase();
        if crate::dock_look::PRESETS.iter().any(|x| x.0 == p) {
            p
        } else {
            "floating".into()
        }
    }
    /// Picks a preset and applies its bundle (style, icon size, magnification).
    pub fn apply_preset(&mut self, key: &str) {
        self.set_str("preset", key);
        if key == "islands" {
            return;
        }
        let (style, icon, mag, mag_size) = crate::dock_look::preset_bundle(key);
        self.set_str("style", style);
        self.set_int("icon_size", icon);
        self.set_bool("magnify", mag);
        self.set_int("magnify_size", mag_size);
    }
    /// Which program draws the dock: "files" (Danger Files' dock, the Islands preset) or
    /// "danger" (DangerOS-Dock.exe). Only one of them ever runs.
    pub fn engine(&self) -> &'static str {
        if self.preset() == "islands" {
            "files"
        } else {
            "danger"
        }
    }
    /// Adds a pin at the end when no pin has that path yet; true when added.
    pub fn ensure_app(&mut self, name: &str, path: &str) -> bool {
        if self.apps().iter().any(|(_, p)| p.eq_ignore_ascii_case(path)) {
            return false;
        }
        self.add_app(name, path);
        true
    }

    pub fn enabled(&self) -> bool {
        self.get_bool("enabled", false)
    }
    /// "keep" | "glass" | "hide". Hiding is only honoured while the dock itself is on.
    pub fn taskbar(&self) -> String {
        let t = self.get_str("taskbar", "keep").to_ascii_lowercase();
        match t.as_str() {
            "glass" | "hide" => t,
            _ => "keep".into(),
        }
    }
    /// The dock process is needed for the dock itself or for the glass taskbar.
    pub fn wants_process(&self) -> bool {
        self.enabled() || self.taskbar() == "glass"
    }
    pub fn icon_size(&self) -> f32 {
        self.get_int("icon_size", 48).clamp(32, 80) as f32
    }
    pub fn magnify_size(&self) -> f32 {
        let s = self.icon_size();
        if !self.get_bool("magnify", true) {
            return s;
        }
        (self.get_int("magnify_size", 76) as f32).clamp(s, 128.0)
    }

    // ---- pinned apps ----
    fn list(&self) -> &[Value] {
        match self.t.get("app") {
            Some(Value::Array(a)) => a,
            _ => &[],
        }
    }
    pub fn apps(&self) -> Vec<(String, String)> {
        self.list()
            .iter()
            .filter_map(|v| {
                let t = v.as_table()?;
                let p = t.get("path").and_then(Value::as_str).unwrap_or("").to_string();
                if p.is_empty() {
                    return None;
                }
                let n = t.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| name_from_path(&p));
                Some((n, p))
            })
            .collect()
    }
    pub fn set_apps(&mut self, apps: &[(String, String)]) {
        let list: Vec<Value> = apps
            .iter()
            .map(|(n, p)| {
                let mut t = Table::new();
                t.insert("name".into(), Value::String(n.clone()));
                t.insert("path".into(), Value::String(p.clone()));
                Value::Table(t)
            })
            .collect();
        self.t.insert("app".into(), Value::Array(list));
    }
    pub fn add_app(&mut self, name: &str, path: &str) {
        let mut a = self.apps();
        if a.iter().any(|(_, p)| p.eq_ignore_ascii_case(path)) {
            return;
        }
        a.push((name.to_string(), path.to_string()));
        self.set_apps(&a);
    }
    pub fn remove_app(&mut self, i: usize) {
        let mut a = self.apps();
        if i < a.len() {
            a.remove(i);
            self.set_apps(&a);
        }
    }
    pub fn move_app(&mut self, i: usize, up: bool) {
        let mut a = self.apps();
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(j) = j {
            if i < a.len() && j < a.len() {
                a.swap(i, j);
                self.set_apps(&a);
            }
        }
    }
}

/// "C:\\Program Files\\Foo\\Foo Bar.exe" -> "Foo Bar"
pub fn name_from_path(p: &str) -> String {
    let base = p.rsplit(['\\', '/']).next().unwrap_or(p);
    let stem = base.rsplit_once('.').map(|(a, _)| a).unwrap_or(base);
    if stem.is_empty() {
        p.to_string()
    } else {
        stem.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_apply_their_bundle_and_pick_the_engine() {
        let mut d = DockDoc::default();
        assert_eq!(d.preset(), "floating");
        assert_eq!(d.engine(), "danger");
        d.apply_preset("compact");
        assert_eq!(d.icon_size(), 36.0);
        d.apply_preset("islands");
        assert_eq!(d.engine(), "files");
        d.set_str("preset", "nonsense");
        assert_eq!(d.preset(), "floating");
        assert!(d.ensure_app("Optimize", "danger:optimize"));
        assert!(!d.ensure_app("Optimize", "DANGER:optimize"));
    }
    #[test]
    fn roundtrip_and_edit() {
        let mut d = DockDoc::with_apps(&[("File Explorer", "C:\\Windows\\explorer.exe"), ("Notepad", "C:\\Windows\\notepad.exe")]);
        assert_eq!(d.apps().len(), 2);
        d.add_app("Notepad", "c:\\windows\\NOTEPAD.exe");
        assert_eq!(d.apps().len(), 2, "duplicate path ignored");
        d.move_app(1, true);
        assert_eq!(d.apps()[0].0, "Notepad");
        d.remove_app(0);
        assert_eq!(d.apps()[0].0, "File Explorer");
        let s = toml::to_string(&d.t).unwrap();
        let back = DockDoc { t: s.parse::<Table>().unwrap() };
        assert_eq!(back, d);
        assert_eq!(name_from_path("C:\\a\\Foo Bar.exe"), "Foo Bar");
        assert_eq!(d.taskbar(), "keep");
        d.set_str("taskbar", "HIDE");
        assert_eq!(d.taskbar(), "hide");
        d.set_bool("enabled", false);
        assert!(!d.wants_process());
        d.set_str("taskbar", "glass");
        assert!(d.wants_process());
    }
}
