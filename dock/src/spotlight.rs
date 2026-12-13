//! Authentic Apple macOS-style Glass Spotlight + AI for Windows (ultra-low-end, 0% idle CPU).
//!
//! * Real blurred-wallpaper glass capsule that auto-fits tightly to only the matching results.
//! * Real Windows app/file icons in both the left list (24px) and right preview pane (56px).
//! * Built-in math, percentages (`20% of 5000`), powers (`2^16`), unit/currency converter,
//!   color swatch preview (`#4C8DFF`), UUID & password generator, world time, real Start Menu
//!   apps & user files, web shortcuts (`g`, `yt`, `gh`, `gpt`, `r`, `w`), and AI mode (`Tab` / `? `).

use crate::core::{Backdrop, Style};
use danger_ui::gfx::{Canvas, Col, Weight};
use std::path::PathBuf;
use tiny_skia::Pixmap;

pub const SPOT_W: f32 = 680.0;
pub const SPOT_BAR_H: f32 = 60.0;
pub const SPOT_BODY_MAX_H: f32 = 330.0;
pub const SPOT_LEFT_W: f32 = 282.0;
pub const SPOT_ROW_H: f32 = 38.0;
pub const SPOT_MARGIN: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotKind {
    Calc,
    Color,
    Ai,
    App,
    File,
    Command,
    Web,
    Tool,
}

impl SpotKind {
    pub fn section(self) -> &'static str {
        match self {
            SpotKind::Calc => "CALCULATOR",
            SpotKind::Color => "COLOR",
            SpotKind::Ai => "DANGER AI",
            SpotKind::App => "APPLICATIONS",
            SpotKind::File => "FILES & FOLDERS",
            SpotKind::Command => "SYSTEM",
            SpotKind::Web => "WEB SEARCH",
            SpotKind::Tool => "UTILITY",
        }
    }
    pub fn tag(self) -> &'static str {
        match self {
            SpotKind::Calc => "=",
            SpotKind::Color => "#",
            SpotKind::Ai => "AI",
            SpotKind::App => "App",
            SpotKind::File => "Dir",
            SpotKind::Command => "Sys",
            SpotKind::Web => "Web",
            SpotKind::Tool => "✦",
        }
    }
}

#[derive(Clone)]
pub struct SpotResult {
    pub kind: SpotKind,
    pub title: String,
    pub subtitle: String,
    pub detail_lines: Vec<String>,
    /// Action payload (exe/.lnk/file path, "url:...", "cmd:...", "copy:...").
    pub payload: String,
    /// Real native Windows icon (cached in memory by path).
    pub icon: Option<Pixmap>,
    /// Optional RGB color for live color swatch preview.
    pub swatch_rgb: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct IndexedEntry {
    pub name: String,
    pub path: String,
    pub is_app: bool,
}

#[derive(Clone)]
pub struct SpotlightState {
    pub query: String,
    pub ai_mode: bool,
    pub results: Vec<SpotResult>,
    pub selected: usize,
    pub copied_flash: bool,
    pub index: Vec<IndexedEntry>,
}

impl Default for SpotlightState {
    fn default() -> Self {
        SpotlightState {
            query: String::new(),
            ai_mode: false,
            results: Vec::new(),
            selected: 0,
            copied_flash: false,
            index: Vec::new(),
        }
    }
}

/// Scans real Windows Start Menu apps (.lnk) and top-level user files (Desktop/Documents/Downloads).
pub fn build_local_index(dock_apps: &[(String, String)]) -> Vec<IndexedEntry> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (name, path) in dock_apps {
        let key = name.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(IndexedEntry { name: name.clone(), path: path.clone(), is_app: true });
        }
    }

    let mut start_dirs: Vec<PathBuf> = Vec::new();
    if let Some(pd) = std::env::var_os("ProgramData") {
        start_dirs.push(PathBuf::from(pd).join("Microsoft").join("Windows").join("Start Menu").join("Programs"));
    }
    if let Some(ad) = std::env::var_os("APPDATA") {
        start_dirs.push(PathBuf::from(ad).join("Microsoft").join("Windows").join("Start Menu").join("Programs"));
    }
    for dir in start_dirs {
        scan_dir_apps(&dir, 0, &mut seen, &mut out, 400);
    }

    if let Some(up) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(up);
        for sub in ["Desktop", "Downloads", "Documents"] {
            let d = home.join(sub);
            if let Ok(rd) = std::fs::read_dir(&d) {
                for entry in rd.flatten().take(120) {
                    let p = entry.path();
                    let Some(fname) = p.file_name().and_then(|n| n.to_str()) else { continue };
                    if fname.starts_with('.') || fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let is_lnk = fname.to_ascii_lowercase().ends_with(".lnk");
                    let clean_name = if is_lnk { fname[..fname.len() - 4].to_string() } else { fname.to_string() };
                    let key = format!("f:{}", p.to_string_lossy().to_ascii_lowercase());
                    if seen.insert(key) {
                        out.push(IndexedEntry {
                            name: clean_name,
                            path: p.to_string_lossy().to_string(),
                            is_app: is_lnk,
                        });
                    }
                }
            }
        }
    }
    out
}

fn scan_dir_apps(dir: &PathBuf, depth: usize, seen: &mut std::collections::HashSet<String>, out: &mut Vec<IndexedEntry>, cap: usize) {
    if depth > 3 || out.len() >= cap {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        if out.len() >= cap {
            break;
        }
        let p = entry.path();
        if p.is_dir() {
            scan_dir_apps(&p, depth + 1, seen, out, cap);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("exe") {
                let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
                let low = stem.to_ascii_lowercase();
                if low.contains("uninstall") || low.contains("readme") || low.contains("help") {
                    continue;
                }
                if seen.insert(low) {
                    out.push(IndexedEntry {
                        name: stem.to_string(),
                        path: p.to_string_lossy().to_string(),
                        is_app: true,
                    });
                }
            }
        }
    }
}

fn make_res(kind: SpotKind, title: String, subtitle: String, detail_lines: Vec<String>, payload: String) -> SpotResult {
    SpotResult { kind, title, subtitle, detail_lines, payload, icon: None, swatch_rgb: None }
}

/// Evaluates the query into tightly-ranked macOS-Spotlight-style results.
pub fn evaluate(query: &str, ai_mode: bool, index: &[IndexedEntry]) -> Vec<SpotResult> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let low = q.to_ascii_lowercase();

    // 1. Live Color Swatch (#RRGGBB)
    if let Some((rgb, hex_s, rgb_s)) = parse_hex_color(q) {
        let mut r = make_res(
            SpotKind::Color,
            hex_s.clone(),
            rgb_s.clone(),
            vec![format!("HEX: {hex_s}"), format!("RGB: {rgb_s}"), "Press Enter to copy HEX.".into()],
            format!("copy:{hex_s}"),
        );
        r.swatch_rgb = Some(rgb);
        out.push(r);
    }

    // 2. Live Calculator, Percentages, Powers & Unit Converter
    if let Some((val, expr_desc)) = eval_math_or_unit(q) {
        out.push(make_res(
            SpotKind::Calc,
            val.clone(),
            expr_desc.clone(),
            vec![format!("{expr_desc} = {val}"), "Press Enter to copy result.".into()],
            format!("copy:{val}"),
        ));
    }

    // 3. Built-in instant utilities (UUID, Password, World Time)
    if low == "uuid" || low == "guid" {
        let u = gen_uuid();
        out.push(make_res(
            SpotKind::Tool,
            u.clone(),
            "Random UUID v4".into(),
            vec!["Generated fresh UUID v4:".into(), u.clone(), "Press Enter to copy.".into()],
            format!("copy:{u}"),
        ));
    } else if low == "pass" || low == "password" || low == "genpass" {
        let pw = gen_password();
        out.push(make_res(
            SpotKind::Tool,
            pw.clone(),
            "Strong 16-char password".into(),
            vec!["Generated strong random password:".into(), pw.clone(), "Press Enter to copy.".into()],
            format!("copy:{pw}"),
        ));
    } else if low.starts_with("time") {
        if let Some((t_str, city_lbl)) = eval_world_time(&low) {
            out.push(make_res(
                SpotKind::Tool,
                t_str.clone(),
                city_lbl.clone(),
                vec![city_lbl, format!("Current time: {t_str}"), "Press Enter to copy.".into()],
                format!("copy:{t_str}"),
            ));
        }
    }

    // 4. Explicit AI mode or `? ` / `ai ` prefix
    if ai_mode || low.starts_with("? ") || low.starts_with("ai ") {
        let prompt = q
            .strip_prefix("? ")
            .or_else(|| q.strip_prefix("ai "))
            .or_else(|| q.strip_prefix("AI "))
            .unwrap_or(q)
            .trim();
        if !prompt.is_empty() {
            let (ans, lines) = local_ai_assist(prompt);
            out.push(make_res(SpotKind::Ai, ans.clone(), "Danger OS AI · Enter to copy".into(), lines, format!("copy:{ans}")));
        }
    }

    // 5. Direct URL (https://... or http://...)
    if low.starts_with("http://") || low.starts_with("https://") {
        out.push(make_res(
            SpotKind::Web,
            q.to_string(),
            "Open URL in browser".into(),
            vec![q.to_string(), "Press Enter to open in your default browser.".into()],
            format!("url:{q}"),
        ));
    }

    // 6. Web search shortcuts (g, yt, gh, gpt, r, w)
    let web_shortcuts: [(&str, &str, &str); 6] = [
        ("g ", "Google", "https://www.google.com/search?q="),
        ("yt ", "YouTube", "https://www.youtube.com/results?search_query="),
        ("gh ", "GitHub", "https://github.com/search?q="),
        ("gpt ", "ChatGPT", "https://chatgpt.com/?q="),
        ("r ", "Reddit", "https://www.reddit.com/search/?q="),
        ("w ", "Wikipedia", "https://en.wikipedia.org/wiki/Special:Search?search="),
    ];
    for (pref, site, base) in web_shortcuts {
        if low.starts_with(pref) && q.len() > pref.len() {
            let term = q[pref.len()..].trim();
            out.push(make_res(
                SpotKind::Web,
                format!("{site}: {term}"),
                format!("Search on {site}"),
                vec![format!("Opens {site} search for \"{term}\"."), "Press Enter to open.".into()],
                format!("url:{base}{}", url_encode(term)),
            ));
        }
    }

    // 7. Direct filesystem path
    if q.len() >= 3 && (q.as_bytes()[1] == b':' || q.starts_with("\\\\")) {
        out.push(make_res(
            SpotKind::File,
            q.to_string(),
            "Open path in Explorer".into(),
            vec![q.to_string(), "Press Enter to open.".into()],
            q.to_string(),
        ));
    }

    // 8. Smart-ranked real indexed Apps & Files (prefix & word-start strictly beat scattered fuzzy!)
    let mut app_hits: Vec<(i32, &IndexedEntry)> = Vec::new();
    let mut file_hits: Vec<(i32, &IndexedEntry)> = Vec::new();
    for entry in index {
        let Some(score) = match_score(&low, &entry.name.to_ascii_lowercase()) else { continue };
        if entry.is_app {
            app_hits.push((score, entry));
        } else {
            file_hits.push((score, entry));
        }
    }
    app_hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())));
    file_hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())));

    for (_, e) in app_hits.into_iter().take(4) {
        out.push(make_res(
            SpotKind::App,
            e.name.clone(),
            "Application".into(),
            vec![e.path.clone(), "Press Enter to launch.".into()],
            e.path.clone(),
        ));
    }
    for (_, e) in file_hits.into_iter().take(3) {
        out.push(make_res(
            SpotKind::File,
            e.name.clone(),
            short_folder(&e.path),
            vec![e.path.clone(), "Press Enter to open.".into()],
            e.path.clone(),
        ));
    }

    // 9. Built-in Windows System Commands
    const CMDS: [(&str, &str, &str); 10] = [
        ("Lock PC", "Lock your Windows session", "cmd:lock"),
        ("Sleep", "Put computer to sleep", "cmd:sleep"),
        ("Restart PC", "Reboot Windows", "cmd:restart"),
        ("Shutdown PC", "Power off computer", "cmd:shutdown"),
        ("Empty Recycle Bin", "Clear all deleted files", "cmd:empty_bin"),
        ("Task Manager", "Monitor processes & CPU", "taskmgr.exe"),
        ("Windows Settings", "Open system settings", "ms-settings:"),
        ("Terminal", "Open Windows Terminal / PowerShell", "wt.exe"),
        ("Screenshots", "Open Windows Snipping Tool", "ms-screenclip:"),
        ("Danger OS Settings", "Configure Dock, Widgets & Explorer", "cmd:danger_settings"),
    ];
    for (title, sub, payload) in CMDS {
        if match_score(&low, &title.to_ascii_lowercase()).is_some() {
            out.push(make_res(
                SpotKind::Command,
                title.into(),
                sub.into(),
                vec![sub.into(), "Press Enter to run.".into()],
                payload.into(),
            ));
        }
    }

    // Google fallback at the bottom when not already a web shortcut
    if !ai_mode && !low.starts_with("? ") && !low.starts_with("ai ") && !out.iter().any(|r| r.kind == SpotKind::Web) && out.len() < 7 {
        out.push(make_res(
            SpotKind::Web,
            format!("Search Google for \"{q}\""),
            "Web Search".into(),
            vec![format!("Search Google for \"{q}\"."), "Press Enter to open in browser.".into()],
            format!("url:https://www.google.com/search?q={}", url_encode(q)),
        ));
    }

    out.truncate(7);
    out
}

/// High-precision ranking: exact > prefix > word-start > substring > typo-prefix (`gooo` -> `google`).
/// No more scattered false positives like `gooo` matching `Memory Diagnostics Tool`!
fn match_score(q: &str, name: &str) -> Option<i32> {
    if name == q {
        return Some(200);
    }
    if name.starts_with(q) {
        return Some(160 - (name.len() as i32).min(40));
    }
    // Word-start prefix (e.g., "chrome" matches "Google Chrome")
    if name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        return Some(130 - (name.len() as i32).min(40));
    }
    if name.contains(q) {
        return Some(90 - (name.len() as i32).min(40));
    }
    // Deduplicated typo prefix (e.g., "gooo" -> "go" matches "google chrome", "braave" -> "brave")
    let dedup_q: String = dedup_chars(q);
    if dedup_q.len() >= 2 {
        let dedup_n = dedup_chars(name);
        if dedup_n.starts_with(&dedup_q) {
            return Some(75 - (name.len() as i32).min(30));
        }
        if dedup_n.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&dedup_q)) {
            return Some(65 - (name.len() as i32).min(30));
        }
    }
    // Tight subsequence only for short queries where total span is compact
    if q.len() >= 3 && q.len() <= 8 {
        let mut first = None;
        let mut last = 0usize;
        let mut qi = q.chars().peekable();
        for (i, ch) in name.char_indices() {
            if qi.peek() == Some(&ch) {
                if first.is_none() {
                    first = Some(i);
                }
                last = i;
                qi.next();
            }
        }
        if qi.peek().is_none() {
            let span = last - first.unwrap_or(0) + 1;
            if span <= q.len() * 2 + 2 {
                return Some(40 - (span as i32));
            }
        }
    }
    None
}

fn dedup_chars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev = None;
    for c in s.chars() {
        if prev != Some(c) {
            out.push(c);
            prev = Some(c);
        }
    }
    out
}

fn short_folder(p: &str) -> String {
    let parts: Vec<&str> = p.rsplit(['\\', '/']).collect();
    if parts.len() >= 2 { parts[1].to_string() } else { "File".into() }
}

fn parse_hex_color(q: &str) -> Option<(u32, String, String)> {
    let s = q.trim().strip_prefix('#')?;
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(s, 16).ok()?;
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    Some((rgb, format!("#{}", s.to_ascii_uppercase()), format!("rgb({r}, {g}, {b})")))
}

fn gen_uuid() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let a = (t as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let b = a.wrapping_mul(6364136223846793005).wrapping_add(1);
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        ((a >> 16) & 0xFFFF) as u16,
        (a & 0x0FFF) as u16,
        (((b >> 48) as u16) & 0x3FFF) | 0x8000,
        b & 0xFFFF_FFFF_FFFF
    )
}

fn gen_password() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*";
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(16);
    for _ in 0..16 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push(CHARS[((seed >> 32) as usize) % CHARS.len()] as char);
    }
    out
}

fn eval_world_time(low: &str) -> Option<(String, String)> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let (offset_h, label) = if low.contains("london") || low.contains("uk") || low.contains("utc") {
        (0, "London / UTC")
    } else if low.contains("dubai") || low.contains("uae") {
        (4, "Dubai (UTC+4)")
    } else if low.contains("pak") || low.contains("lahore") || low.contains("karachi") || low.contains("faisalabad") || low == "time" {
        (5, "Pakistan Standard Time (UTC+5)")
    } else if low.contains("tokyo") || low.contains("japan") {
        (9, "Tokyo (UTC+9)")
    } else if low.contains("ny") || low.contains("new york") || low.contains("est") {
        (-5, "New York (UTC-5)")
    } else {
        return None;
    };
    let s = (secs + offset_h * 3600).rem_euclid(86400);
    let hh = s / 3600;
    let mm = (s % 3600) / 60;
    let ampm = if hh >= 12 { "PM" } else { "AM" };
    let h12 = match hh % 12 { 0 => 12, x => x };
    Some((format!("{h12}:{mm:02} {ampm}  ({hh:02}:{mm:02})"), label.to_string()))
}

pub fn local_ai_assist(prompt: &str) -> (String, Vec<String>) {
    let low = prompt.to_ascii_lowercase();
    if low.contains("ip") && (low.contains("my") || low.contains("check") || low.contains("show")) {
        return ("ipconfig /all".into(), vec!["Run in Terminal to view your local IPv4, gateway, and DNS servers.".into(), "Press Enter to copy command.".into()]);
    }
    if low.contains("flush") && low.contains("dns") {
        return ("ipconfig /flushdns".into(), vec!["Clears the Windows DNS resolver cache immediately.".into(), "Press Enter to copy command.".into()]);
    }
    if low.contains("kill") || low.contains("stop process") {
        return ("taskkill /F /IM app.exe".into(), vec!["Force-closes a stuck Windows process by executable name.".into(), "Press Enter to copy command.".into()]);
    }
    if low.contains("port") && (low.contains("find") || low.contains("kill") || low.contains("used")) {
        return ("netstat -ano | findstr :3000".into(), vec!["Shows the PID listening on port 3000.".into(), "Stop it with: taskkill /PID <id> /F".into()]);
    }
    if low.contains("clean") || low.contains("temp") || low.contains("free space") {
        return ("cleanmgr /sagerun:1".into(), vec!["Runs Windows Disk Cleanup to reclaim temporary storage safely.".into(), "Press Enter to copy command.".into()]);
    }
    if low.contains("wifi") && low.contains("pass") {
        return ("netsh wlan show profile name=\"WiFi\" key=clear".into(), vec!["Displays the saved password for a Wi-Fi network in Terminal.".into(), "Press Enter to copy command.".into()]);
    }
    if let Some((val, desc)) = eval_math_or_unit(prompt) {
        return (val, vec![format!("Calculated: {desc}"), "Press Enter to copy result.".into()]);
    }
    (
        format!("AI: {prompt}"),
        vec![
            "Try: math (250 * 4), 20% of 5000, #4C8DFF, uuid, password, time london,".into(),
            "or Windows commands (flush dns, my ip, find port, wifi password).".into(),
        ],
    )
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn eval_math_or_unit(input: &str) -> Option<(String, String)> {
    let low = input.trim().to_ascii_lowercase();
    // Percentage: "20% of 4500"
    if let Some((pct_s, base_s)) = low.split_once("% of ") {
        if let (Ok(p), Ok(b)) = (pct_s.trim().parse::<f64>(), base_s.trim().parse::<f64>()) {
            let v = b * (p / 100.0);
            let fmt = fmt_num(v);
            return Some((fmt, format!("{p}% of {b}")));
        }
    }
    // Power: "2^16"
    if let Some((a, b)) = low.split_once('^') {
        if let (Ok(x), Ok(y)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
            let v = x.powf(y);
            if v.is_finite() {
                return Some((fmt_num(v), format!("{x}^{y}")));
            }
        }
    }
    // Unit / currency conversion
    if let Some((left, to)) = low.split_once(" to ") {
        let mut parts = left.split_whitespace();
        if let (Some(num_s), Some(from)) = (parts.next(), parts.next()) {
            if let Ok(v) = num_s.parse::<f64>() {
                let to = to.trim();
                let res = match (from, to) {
                    ("km", "mi") | ("km", "miles") => Some((v * 0.621371, "mi")),
                    ("mi", "km") | ("miles", "km") => Some((v / 0.621371, "km")),
                    ("kg", "lb") | ("kg", "lbs") => Some((v * 2.20462, "lb")),
                    ("lb", "kg") | ("lbs", "kg") => Some((v / 2.20462, "kg")),
                    ("c", "f") | ("celsius", "fahrenheit") => Some((v * 9.0 / 5.0 + 32.0, "°F")),
                    ("f", "c") | ("fahrenheit", "celsius") => Some(((v - 32.0) * 5.0 / 9.0, "°C")),
                    ("gb", "mb") => Some((v * 1024.0, "MB")),
                    ("mb", "gb") => Some((v / 1024.0, "GB")),
                    ("tb", "gb") => Some((v * 1024.0, "GB")),
                    ("cm", "in") => Some((v / 2.54, "in")),
                    ("in", "cm") => Some((v * 2.54, "cm")),
                    ("usd", "pkr") => Some((v * 278.0, "PKR (est.)")),
                    ("pkr", "usd") => Some((v / 278.0, "USD (est.)")),
                    _ => None,
                };
                if let Some((out_v, unit)) = res {
                    return Some((format!("{:.2} {unit}", out_v), format!("{v} {from} → {to}")));
                }
            }
        }
    }
    if !low.bytes().any(|b| matches!(b, b'+' | b'-' | b'*' | b'/')) {
        return None;
    }
    let val = parse_expr(input)?;
    if !val.is_finite() {
        return None;
    }
    Some((fmt_num(val), input.trim().to_string()))
}

fn fmt_num(val: f64) -> String {
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        format!("{:.4}", val).trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn parse_expr(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let v = parse_add(b, &mut i)?;
    while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
    if i == b.len() { Some(v) } else { None }
}

fn parse_add(b: &[u8], i: &mut usize) -> Option<f64> {
    let mut v = parse_mul(b, i)?;
    loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() { *i += 1; }
        if *i >= b.len() { break; }
        match b[*i] {
            b'+' => { *i += 1; v += parse_mul(b, i)?; }
            b'-' => { *i += 1; v -= parse_mul(b, i)?; }
            _ => break,
        }
    }
    Some(v)
}

fn parse_mul(b: &[u8], i: &mut usize) -> Option<f64> {
    let mut v = parse_atom(b, i)?;
    loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() { *i += 1; }
        if *i >= b.len() { break; }
        match b[*i] {
            b'*' => { *i += 1; v *= parse_atom(b, i)?; }
            b'/' => { *i += 1; let r = parse_atom(b, i)?; if r == 0.0 { return None; } v /= r; }
            _ => break,
        }
    }
    Some(v)
}

fn parse_atom(b: &[u8], i: &mut usize) -> Option<f64> {
    while *i < b.len() && b[*i].is_ascii_whitespace() { *i += 1; }
    if *i >= b.len() { return None; }
    if b[*i] == b'(' {
        *i += 1;
        let v = parse_add(b, i)?;
        while *i < b.len() && b[*i].is_ascii_whitespace() { *i += 1; }
        if *i < b.len() && b[*i] == b')' { *i += 1; Some(v) } else { None }
    } else if b[*i] == b'-' {
        *i += 1;
        Some(-parse_atom(b, i)?)
    } else {
        let start = *i;
        while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.') { *i += 1; }
        if *i == start { return None; }
        std::str::from_utf8(&b[start..*i]).ok()?.parse::<f64>().ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotHit {
    AiToggle,
    Row(usize),
}

pub fn body_height(st: &SpotlightState) -> f32 {
    if st.results.is_empty() {
        0.0
    } else {
        (st.results.len() as f32 * SPOT_ROW_H + 24.0).clamp(150.0, SPOT_BODY_MAX_H)
    }
}

pub fn spotlight_size(st: &SpotlightState) -> (f32, f32) {
    (SPOT_W, SPOT_BAR_H + body_height(st))
}

pub fn spotlight_hit(st: &SpotlightState, mx: f32, my: f32) -> Option<SpotHit> {
    let x = mx - SPOT_MARGIN;
    let y = my - SPOT_MARGIN;
    let (w, h) = spotlight_size(st);
    if x < 0.0 || y < 0.0 || x > w || y > h {
        return None;
    }
    let px = w - 76.0;
    let py = (SPOT_BAR_H - 28.0) * 0.5;
    if x >= px && x <= px + 60.0 && y >= py && y <= py + 28.0 {
        return Some(SpotHit::AiToggle);
    }
    if !st.results.is_empty() && x <= SPOT_LEFT_W && y > SPOT_BAR_H + 8.0 {
        let idx = ((y - SPOT_BAR_H - 12.0) / SPOT_ROW_H).floor() as isize;
        if idx >= 0 && (idx as usize) < st.results.len() {
            return Some(SpotHit::Row(idx as usize));
        }
    }
    None
}

fn spot_center(cv: &mut Canvas, x: f32, y: f32, w: f32, size: f32, wt: Weight, c: Col, s: &str) {
    let tw = cv.text_w(size, wt, s);
    let tx = x + ((w - tw) * 0.5).max(0.0);
    cv.text_fit(tx, y, size, wt, c, s, w);
}

/// Draws the glassy auto-fit macOS Apple-style Spotlight window with real app/file icons.
pub fn draw_spotlight(cv: &mut Canvas, st: &SpotlightState, style: Style, accent: Col, backdrop: Option<&Backdrop>) {
    let (w, h) = spotlight_size(st);
    let bh = body_height(st);
    let x = SPOT_MARGIN;
    let y = SPOT_MARGIN;
    let r = 18.0;
    let has_glass = backdrop.is_some();

    let (bg_top, bg_bot, rim, fg, fg2, sep) = match style {
        Style::Frost => (
            Col::rgb(0xF6F7FB).a(if has_glass { 0.58 } else { 0.90 }),
            Col::rgb(0xE8ECF4).a(if has_glass { 0.64 } else { 0.92 }),
            Col::white(0.45),
            Col::rgb(0x14161D),
            Col::rgb(0x4E5566),
            Col::black(0.10),
        ),
        Style::Midnight => (
            Col::rgb(0x14151D).a(if has_glass { 0.52 } else { 0.90 }),
            Col::rgb(0x0B0C12).a(if has_glass { 0.60 } else { 0.93 }),
            Col::white(0.22),
            Col::white(0.98),
            Col::white(0.62),
            Col::white(0.12),
        ),
        Style::Gallery => (
            Col::rgb(0x1E1B2E).a(if has_glass { 0.46 } else { 0.88 }),
            Col::rgb(0x131120).a(if has_glass { 0.56 } else { 0.92 }),
            Col::white(0.26),
            Col::white(0.98),
            Col::white(0.66),
            Col::white(0.12),
        ),
    };

    // Soft floating shadow + real frosted blurred-wallpaper glass capsule
    cv.fill_rrect(x - 3.0, y + 7.0, w + 6.0, h + 4.0, r + 3.0, Col::black(0.30));
    if let Some(bd) = backdrop {
        cv.fill_rrect_pattern(x, y, w, h, r, &bd.img, bd.to_dev);
    }
    cv.fill_rrect_grad(x, y, w, h, r, &[(0.0, bg_top), (1.0, bg_bot)], false);
    cv.fill_rrect_grad(x + 1.0, y + 1.0, w - 2.0, 26.0, r - 1.0, &[(0.0, Col::white(0.16)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, 1.0, rim);

    // Search magnifying glass
    let sx = x + 28.0;
    let sy = y + SPOT_BAR_H * 0.5;
    let icon_col = if st.ai_mode { accent } else { fg2 };
    cv.stroke_circle(sx - 2.0, sy - 2.0, 8.5, 2.1, icon_col);
    cv.line(sx + 4.2, sy + 4.2, sx + 9.5, sy + 9.5, 2.3, icon_col);

    // Crisp Apple Spotlight search input + caret
    let tx = x + 52.0;
    let tw = w - 144.0;
    if st.query.is_empty() {
        let ph = if st.ai_mode { "Ask Danger OS AI..." } else { "Spotlight Search" };
        cv.text_fit(tx, y + 17.0, 22.0, Weight::Regular, fg2.a(0.72), ph, tw);
    } else {
        let drawn_w = cv.text_fit(tx, y + 17.0, 22.0, Weight::Regular, fg, &st.query, tw);
        let cx = (tx + drawn_w + 2.0).min(tx + tw);
        cv.fill_rrect(cx, y + 15.0, 2.0, 28.0, 1.0, accent);
    }

    // Minimal AI pill on right
    let pill_w = 60.0;
    let pill_h = 28.0;
    let px = x + w - pill_w - 16.0;
    let py = y + (SPOT_BAR_H - pill_h) * 0.5;
    cv.fill_rrect(px, py, pill_w, pill_h, 14.0, if st.ai_mode { accent.a(0.95) } else { fg.a(0.10) });
    spot_center(cv, px, py + 7.5, pill_w, 11.5, Weight::Semibold, if st.ai_mode { Col::white(0.98) } else { fg2 }, if st.ai_mode { "AI On" } else { "AI" });

    if st.results.is_empty() {
        return;
    }

    let by = y + SPOT_BAR_H;
    cv.fill_rrect(x + 1.0, by, w - 2.0, 1.0, 0.0, sep);
    cv.fill_rrect(x + SPOT_LEFT_W, by + 1.0, 1.0, bh - 1.0, 0.0, sep);

    // Left Pane: Results with REAL 24x24 app/file icons!
    let list_y = by + 10.0;
    for (idx, item) in st.results.iter().enumerate() {
        let ry = list_y + idx as f32 * SPOT_ROW_H;
        let sel = idx == st.selected;
        if sel {
            cv.fill_rrect(x + 10.0, ry, SPOT_LEFT_W - 20.0, SPOT_ROW_H - 4.0, 9.0, accent.a(0.88));
        }
        let ix = x + 18.0;
        let iy = ry + 5.0;
        if let Some(pm) = &item.icon {
            cv.image(ix, iy, 24.0, 24.0, pm, 1.0);
        } else if let Some(rgb) = item.swatch_rgb {
            cv.fill_rrect(ix, iy + 1.0, 22.0, 22.0, 6.0, Col::rgb(rgb));
            cv.stroke_rrect(ix, iy + 1.0, 22.0, 22.0, 6.0, 1.0, Col::white(0.4));
        } else {
            let tag_col = match item.kind {
                SpotKind::Calc => Col::rgb(0x10B981),
                SpotKind::Color => Col::rgb(0xEC4899),
                SpotKind::Ai => Col::rgb(0x8B5CF6),
                SpotKind::App => Col::rgb(0x3B82F6),
                SpotKind::File => Col::rgb(0xF59E0B),
                SpotKind::Web => Col::rgb(0x0EA5E9),
                SpotKind::Command => Col::rgb(0x64748B),
                SpotKind::Tool => Col::rgb(0x6366F1),
            };
            cv.fill_rrect(ix, iy + 2.0, 24.0, 20.0, 6.0, if sel { Col::white(0.22) } else { tag_col.a(0.90) });
            spot_center(cv, ix, iy + 6.5, 24.0, 9.5, Weight::Semibold, Col::white(0.98), item.kind.tag());
        }

        let tcol = if sel { Col::white(0.99) } else { fg };
        cv.text_fit(ix + 32.0, ry + 10.0, 13.5, Weight::Semibold, tcol, &item.title, SPOT_LEFT_W - 72.0);
    }

    // Right Pane: Rich Preview with BIG 52x52 real icon (or live Color Swatch / giant Calc)
    if let Some(sel_item) = st.results.get(st.selected) {
        let rx = x + SPOT_LEFT_W + 22.0;
        let rw = w - SPOT_LEFT_W - 44.0;
        let ry = by + 18.0;

        cv.text_fit(rx, ry, 10.0, Weight::Semibold, fg2, sel_item.kind.section(), rw);

        if sel_item.kind == SpotKind::Calc {
            let cy = by + (bh - 74.0) * 0.44;
            spot_center(cv, rx, cy, rw, 40.0, Weight::Semibold, fg, &sel_item.title);
            spot_center(cv, rx, cy + 46.0, rw, 13.5, Weight::Regular, fg2, &sel_item.subtitle);
        } else if let Some(rgb) = sel_item.swatch_rgb {
            cv.fill_rrect(rx, ry + 20.0, 56.0, 56.0, 14.0, Col::rgb(rgb));
            cv.stroke_rrect(rx, ry + 20.0, 56.0, 56.0, 14.0, 1.0, Col::white(0.35));
            cv.text_fit(rx + 72.0, ry + 26.0, 22.0, Weight::Semibold, fg, &sel_item.title, rw - 72.0);
            cv.text_fit(rx + 72.0, ry + 54.0, 13.0, Weight::Regular, fg2, &sel_item.subtitle, rw - 72.0);
        } else {
            let mut text_x = rx;
            let mut text_w = rw;
            if let Some(pm) = &sel_item.icon {
                cv.image(rx, ry + 20.0, 48.0, 48.0, pm, 1.0);
                text_x = rx + 62.0;
                text_w = rw - 62.0;
            }
            cv.text_fit(text_x, ry + 22.0, 18.5, Weight::Semibold, fg, &sel_item.title, text_w);
            cv.text_fit(text_x, ry + 48.0, 12.0, Weight::Regular, fg2, &sel_item.subtitle, text_w);

            let mut ly = ry + 80.0;
            if bh >= 160.0 {
                cv.fill_rrect(rx, ly - 8.0, rw, 1.0, 0.0, sep);
                for line in &sel_item.detail_lines {
                    if ly + 18.0 > by + bh - 26.0 {
                        break;
                    }
                    let used = cv.text_wrap(rx, ly, 12.0, Weight::Regular, fg.a(0.88), line, rw, 17.5);
                    ly += used.max(18.0) + 4.0;
                }
            }
        }

        let foot = if st.copied_flash {
            "Copied to clipboard!"
        } else if sel_item.payload.starts_with("copy:") {
            "Enter to copy  ·  Ctrl+V paste  ·  Tab AI"
        } else {
            "Enter to open  ·  Ctrl+V paste  ·  Tab AI"
        };
        cv.text_fit(rx, by + bh - 22.0, 10.5, Weight::Regular, fg2.a(0.82), foot, rw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_google_chrome_above_scattered_fuzzy() {
        let idx = vec![
            IndexedEntry { name: "Memory Diagnostics Tool".into(), path: "C:\\mem.lnk".into(), is_app: true },
            IndexedEntry { name: "Google Chrome".into(), path: "C:\\chrome.lnk".into(), is_app: true },
        ];
        let res = evaluate("gooo", false, &idx);
        assert_eq!(res[0].title, "Google Chrome");
    }

    #[test]
    fn evaluates_math_percent_color_and_units() {
        assert_eq!(eval_math_or_unit("250 * 4").unwrap().0, "1000");
        assert_eq!(eval_math_or_unit("20% of 5000").unwrap().0, "1000");
        assert_eq!(eval_math_or_unit("2^10").unwrap().0, "1024");
        assert!(parse_hex_color("#4C8DFF").is_some());
    }
}
