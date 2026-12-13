//! Reading/writing widgets.toml and watching %APPDATA%\DangerOS with ReadDirectoryChangesW
//! (overlapped, signalled through an event the main loop waits on - no extra thread).

use crate::model::Config;
use crate::{wlog, wlog_once};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

pub fn config_path() -> PathBuf {
    super::log::dir().join("widgets.toml")
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_path(p: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

pub struct Loaded {
    pub cfg: Config,
    pub text: String,
}

/// Loads the config; writes the default layout first if the file does not exist.
/// On a parse error, returns None (the caller keeps the previous config).
pub fn load_or_create(work: (i32, i32, i32, i32), dpi_scale: f32) -> Option<Loaded> {
    let p = config_path();
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(_) => {
            let t = crate::model::default_config_text(work, dpi_scale);
            let _ = std::fs::create_dir_all(super::log::dir());
            match std::fs::write(&p, &t) {
                Ok(()) => wlog!("wrote default config {}", p.display()),
                Err(e) => wlog!("could not write default config {}: {e}", p.display()),
            }
            t
        }
    };
    let text = text.trim_start_matches('\u{feff}').to_string();
    match Config::parse(&text) {
        Ok(cfg) => Some(Loaded { cfg, text }),
        Err(e) => {
            wlog!("widgets.toml parse error (keeping previous settings): {}", e.replace('\n', " | "));
            None
        }
    }
}

/// Updates keys of widget `idx` in place (comments and unknown keys are kept). Returns the
/// new file text, or None on failure.
pub fn save_widget_keys(idx: usize, set: &[(&str, toml_edit::Value)]) -> Option<String> {
    let p = config_path();
    let text = std::fs::read_to_string(&p).ok()?;
    let mut doc: toml_edit::DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            wlog!("save: cannot parse widgets.toml: {e}");
            return None;
        }
    };
    {
        let item = doc.get_mut("widget")?;
        if let Some(arr) = item.as_array_of_tables_mut() {
            let t = arr.get_mut(idx)?;
            for (k, v) in set {
                t[*k] = toml_edit::Item::Value(v.clone());
            }
        } else {
            // `widget = [ { ... }, ... ]` inline form
            let arr = item.as_array_mut()?;
            let t = arr.get_mut(idx)?.as_inline_table_mut()?;
            for (k, v) in set {
                t.insert(*k, v.clone());
            }
        }
    }
    let out = doc.to_string();
    let tmp = p.with_extension("toml.tmp");
    if std::fs::write(&tmp, &out).is_err() || std::fs::rename(&tmp, &p).is_err() {
        // rename over an existing file fails on some setups; fall back to a direct write
        let _ = std::fs::remove_file(&tmp);
        if let Err(e) = std::fs::write(&p, &out) {
            wlog!("save: write failed: {e}");
            return None;
        }
    }
    Some(out)
}

fn read_doc() -> Option<toml_edit::DocumentMut> {
    let text = std::fs::read_to_string(config_path()).ok()?;
    match text.trim_start_matches('\u{feff}').parse() {
        Ok(d) => Some(d),
        Err(e) => {
            wlog!("save: cannot parse widgets.toml: {e}");
            None
        }
    }
}

fn write_doc(doc: &toml_edit::DocumentMut) -> Option<String> {
    let p = config_path();
    let out = doc.to_string();
    let tmp = p.with_extension("toml.tmp");
    if std::fs::write(&tmp, &out).is_err() || std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
        if let Err(e) = std::fs::write(&p, &out) {
            wlog!("save: write failed: {e}");
            return None;
        }
    }
    Some(out)
}

/// Sets top-level keys (comments and other keys are kept).
pub fn save_top_keys(set: &[(&str, toml_edit::Value)]) -> Option<String> {
    let mut doc = read_doc()?;
    for (k, v) in set {
        doc[*k] = toml_edit::Item::Value(v.clone());
    }
    write_doc(&doc)
}

/// Appends a `[[widget]]` with the given keys. Returns the new text.
pub fn add_widget(keys: &[(&str, toml_edit::Value)]) -> Option<String> {
    let mut doc = read_doc()?;
    let mut t = toml_edit::Table::new();
    for (k, v) in keys {
        t[*k] = toml_edit::Item::Value(v.clone());
    }
    match doc.get_mut("widget") {
        Some(item) if item.is_array_of_tables() => item.as_array_of_tables_mut()?.push(t),
        Some(item) if item.is_array() => item.as_array_mut()?.push(t.into_inline_table()),
        _ => {
            let mut arr = toml_edit::ArrayOfTables::new();
            arr.push(t);
            doc["widget"] = toml_edit::Item::ArrayOfTables(arr);
        }
    }
    write_doc(&doc)
}

/// Removes widget `idx`. Returns the new text.
pub fn remove_widget(idx: usize) -> Option<String> {
    let mut doc = read_doc()?;
    let item = doc.get_mut("widget")?;
    if let Some(arr) = item.as_array_of_tables_mut() {
        if idx < arr.len() {
            arr.remove(idx);
        }
    } else if let Some(arr) = item.as_array_mut() {
        if idx < arr.len() {
            arr.remove(idx);
        }
    }
    write_doc(&doc)
}

/// A TOML array of inline tables, e.g. todos = [{ text = "..", done = false }].
pub fn todo_value(items: &[crate::model::TodoItem]) -> toml_edit::Value {
    let mut a = toml_edit::Array::new();
    for it in items {
        let mut t = toml_edit::InlineTable::new();
        t.insert("text", it.text.as_str().into());
        t.insert("done", it.done.into());
        a.push(t);
    }
    a.into()
}

/// v0.4 -> v0.5: the widgets are a different size now, so a v0.4 layout would overlap. The
/// old file is kept as widgets.v4.toml; a fresh v0.5 layout is written for the primary
/// monitor, carrying over the old per-widget settings (city, units, clock format, note text,
/// launcher apps, accent) and enabling Date/Notes if they were shown.
pub fn migrate_v4(old_text: &str, old: &Config, work: (i32, i32, i32, i32), dpi_scale: f32) -> Option<(Config, String)> {
    let dir = super::log::dir();
    let _ = std::fs::write(dir.join("widgets.v4.toml"), old_text);
    let mut text = crate::model::default_config_text(work, dpi_scale);
    let mut doc: toml_edit::DocumentMut = text.parse().ok()?;
    doc["enabled"] = toml_edit::value(old.enabled);
    doc["accent"] = toml_edit::value(old.accent.clone());
    doc["preset"] = toml_edit::value(old.preset.clone());
    doc["live_material"] = toml_edit::value(old.live_material.clone());
    let find = |k: &str| old.widgets.iter().find(|w| w.kind == k);
    if let Some(arr) = doc.get_mut("widget").and_then(|i| i.as_array_of_tables_mut()) {
        for t in arr.iter_mut() {
            let kind = t.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let Some(w) = find(&kind) else { continue };
            match kind.as_str() {
                "clock" => {
                    t["seconds"] = toml_edit::value(w.seconds);
                    t["format24"] = toml_edit::value(w.format24);
                }
                "weather" => {
                    // v0.4 defaulted to London; keep a city the user actually chose
                    if !w.city.trim().eq_ignore_ascii_case("london") && !w.city.trim().is_empty() {
                        t["city"] = toml_edit::value(w.city.clone());
                    }
                    t["units"] = toml_edit::value(w.units.clone());
                }
                "launcher" if !w.items.is_empty() => {
                    let mut a = toml_edit::Array::new();
                    for it in &w.items {
                        let mut it_t = toml_edit::InlineTable::new();
                        it_t.insert("name", it.name.as_str().into());
                        it_t.insert("path", it.path.as_str().into());
                        a.push(it_t);
                    }
                    t["items"] = toml_edit::value(a);
                    t["visible"] = toml_edit::value(w.visible);
                }
                _ => {}
            }
        }
        let (l, top, _, _) = work;
        let m = (24.0 * dpi_scale) as i64;
        let mut y = top as i64 + m + (4.0 * crate::model::PITCH * dpi_scale) as i64;
        for kind in ["date", "notes"] {
            if let Some(w) = find(kind).filter(|w| w.visible) {
                let mut t = toml_edit::Table::new();
                t["kind"] = toml_edit::value(kind);
                t["size"] = toml_edit::value(if kind == "notes" { "medium" } else { "small" });
                t["x"] = toml_edit::value(l as i64 + m);
                t["y"] = toml_edit::value(y);
                t["visible"] = toml_edit::value(true);
                if kind == "notes" {
                    t["text"] = toml_edit::value(w.text.clone());
                }
                arr.push(t);
                y += (2.0 * crate::model::PITCH * dpi_scale) as i64;
            }
        }
    }
    text = doc.to_string();
    let p = config_path();
    if std::fs::write(&p, &text).is_err() {
        return None;
    }
    wlog!("migrated widgets.toml from v0.4 (old file kept as widgets.v4.toml)");
    Config::parse(&text).ok().map(|c| (c, text))
}

/// v0.5 -> v0.6: widgets grew to Apple's sizes on a 97-DIP grid. Positions are moved so each
/// widget keeps its place relative to the nearest monitor edge and nothing overlaps; sizes a
/// widget no longer offers are mapped to the nearest one. The old file is kept as
/// widgets.v5.toml. `mons` = (monitor rect, work area, device name, DPI scale).
pub fn migrate_v5(old_text: &str, mons: &[(RECT, RECT, String, f32)]) -> Option<(Config, String)> {
    use crate::model::{migrate_v5_position, Kind, Size};
    let dir = super::log::dir();
    let _ = std::fs::write(dir.join("widgets.v5.toml"), old_text);
    let mut doc: toml_edit::DocumentMut = old_text.parse().ok()?;
    doc["version"] = toml_edit::value(crate::model::CONFIG_VERSION);
    if doc.get("animations").is_none() {
        doc["animations"] = toml_edit::value(true);
    }
    let works: Vec<((i32, i32, i32, i32), f32)> = mons.iter().map(|(_, w, _, k)| ((w.left, w.top, w.right, w.bottom), *k)).collect();
    let v5_dims = crate::ui::widgets::dims_v5;
    if let Some(arr) = doc.get_mut("widget").and_then(|i| i.as_array_of_tables_mut()) {
        for t in arr.iter_mut() {
            let kind = t.get("kind").and_then(|v| v.as_str()).and_then(Kind::parse);
            let Some(kind) = kind else { continue };
            let size = t.get("size").and_then(|v| v.as_str()).and_then(Size::parse).unwrap_or(kind.default_size());
            let new_size = kind.fit_size(size);
            if new_size != size {
                t["size"] = toml_edit::value(new_size.name());
            }
            let num = |k: &str| t.get(k).and_then(|v| v.as_integer().or_else(|| v.as_float().map(|f| f as i64)));
            let (Some(x), Some(y)) = (num("x"), num("y")) else { continue };
            let (ow, oh) = v5_dims(size);
            let (nw, nh) = crate::ui::dims(new_size);
            let (nx, ny) = migrate_v5_position(x as i32, y as i32, ow, oh, nw, nh, &works);
            t["x"] = toml_edit::value(nx as i64);
            t["y"] = toml_edit::value(ny as i64);
            if let Some((r, _, name, _)) = mons.iter().find(|(r, _, _, _)| nx + 4 >= r.left && nx + 4 < r.right && ny + 4 >= r.top && ny + 4 < r.bottom) {
                t["monitor"] = toml_edit::value(name.clone());
                t["rx"] = toml_edit::value((nx - r.left) as i64);
                t["ry"] = toml_edit::value((ny - r.top) as i64);
            }
        }
    }
    let text = doc.to_string();
    if std::fs::write(config_path(), &text).is_err() {
        return None;
    }
    wlog!("migrated widgets.toml from v0.5 (old file kept as widgets.v5.toml)");
    Config::parse(&text).ok().map(|c| (c, text))
}

pub struct Watcher {
    dir: HANDLE,
    pub event: HANDLE,
    ov: Box<OVERLAPPED>,
    buf: Box<[u8; 4096]>,
    armed: bool,
}

impl Watcher {
    pub fn new() -> Option<Watcher> {
        unsafe {
            let d = super::log::dir();
            let _ = std::fs::create_dir_all(&d);
            let wd = wide_path(&d);
            let h = CreateFileW(
                PCWSTR(wd.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                HANDLE::default(),
            )
            .ok()?;
            let ev = CreateEventW(None, true, false, PCWSTR::null()).ok()?;
            let mut ov: Box<OVERLAPPED> = Box::new(std::mem::zeroed());
            ov.hEvent = ev;
            let mut w = Watcher { dir: h, event: ev, ov, buf: Box::new([0u8; 4096]), armed: false };
            w.arm();
            Some(w)
        }
    }

    fn arm(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ResetEvent(self.event);
            let r = ReadDirectoryChangesW(
                self.dir,
                self.buf.as_mut_ptr() as *mut _,
                self.buf.len() as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE,
                None,
                Some(&mut *self.ov),
                None,
            );
            self.armed = r.is_ok();
            if let Err(e) = r {
                wlog_once!("rdcw_fail", "ReadDirectoryChangesW failed: {e}");
            }
        }
    }

    /// Call when `event` is signalled. Returns true if widgets.toml was touched.
    pub fn take(&mut self) -> bool {
        let mut hit = false;
        unsafe {
            let mut n = 0u32;
            if GetOverlappedResult(self.dir, &*self.ov, &mut n, false).is_ok() {
                if n == 0 {
                    hit = true; // buffer overflow: re-check to be safe
                }
                let mut off = 0usize;
                while n > 0 && off + 12 <= n as usize {
                    let p = self.buf.as_ptr().add(off) as *const FILE_NOTIFY_INFORMATION;
                    let len = (*p).FileNameLength as usize / 2;
                    let name = std::slice::from_raw_parts((*p).FileName.as_ptr(), len);
                    let s = String::from_utf16_lossy(name).to_ascii_lowercase();
                    if s == "widgets.toml" {
                        hit = true;
                    }
                    if (*p).NextEntryOffset == 0 {
                        break;
                    }
                    off += (*p).NextEntryOffset as usize;
                }
            }
        }
        self.arm();
        hit
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe {
            if self.armed {
                let _ = CancelIo(self.dir);
            }
            let _ = CloseHandle(self.dir);
            let _ = CloseHandle(self.event);
        }
    }
}
