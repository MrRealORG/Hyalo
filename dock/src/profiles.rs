//! Lightweight browser profile discovery (zero extra dependencies, zero background polling).
//! Reads Chromium `Local State` (Chrome, Brave, Edge, Vivaldi, Opera, Arc) and Firefox
//! `profiles.ini` on demand when hovering a browser icon on the dock.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProfile {
    /// Human-readable display name (e.g. "Personal", "Work", "Dev").
    pub name: String,
    /// Directory / profile key (e.g. "Default", "Profile 1").
    pub dir: String,
    /// Command-line arguments to launch this profile directly.
    pub launch_args: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserKind {
    Brave,
    Chrome,
    Edge,
    Vivaldi,
    Opera,
    Firefox,
}

/// Identifies if an executable path belongs to a known multi-profile browser.
pub fn detect_browser(exe_path: &str) -> Option<BrowserKind> {
    let low = exe_path.to_ascii_lowercase();
    let file = low.rsplit(['\\', '/']).next().unwrap_or(&low);
    match file {
        "brave.exe" => Some(BrowserKind::Brave),
        "chrome.exe" => Some(BrowserKind::Chrome),
        "msedge.exe" => Some(BrowserKind::Edge),
        "vivaldi.exe" => Some(BrowserKind::Vivaldi),
        "opera.exe" | "launcher.exe" if low.contains("opera") => Some(BrowserKind::Opera),
        "firefox.exe" => Some(BrowserKind::Firefox),
        _ => None,
    }
}

/// Returns the private/incognito launch flag for a known browser.
pub fn incognito_args(exe_path: &str) -> Option<&'static str> {
    match detect_browser(exe_path)? {
        BrowserKind::Brave | BrowserKind::Chrome | BrowserKind::Vivaldi => Some("--incognito"),
        BrowserKind::Edge => Some("--inprivate"),
        BrowserKind::Opera => Some("--private"),
        BrowserKind::Firefox => Some("-private-window"),
    }
}

/// Returns all detected profiles for the given browser executable on the current machine.
pub fn list_profiles(exe_path: &str) -> Vec<BrowserProfile> {
    let Some(kind) = detect_browser(exe_path) else {
        return Vec::new();
    };
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    match kind {
        BrowserKind::Brave => local
            .map(|p| p.join("BraveSoftware").join("Brave-Browser").join("User Data").join("Local State"))
            .map(|p| parse_chromium_local_state_file(&p))
            .unwrap_or_default(),
        BrowserKind::Chrome => local
            .map(|p| p.join("Google").join("Chrome").join("User Data").join("Local State"))
            .map(|p| parse_chromium_local_state_file(&p))
            .unwrap_or_default(),
        BrowserKind::Edge => local
            .map(|p| p.join("Microsoft").join("Edge").join("User Data").join("Local State"))
            .map(|p| parse_chromium_local_state_file(&p))
            .unwrap_or_default(),
        BrowserKind::Vivaldi => local
            .map(|p| p.join("Vivaldi").join("User Data").join("Local State"))
            .map(|p| parse_chromium_local_state_file(&p))
            .unwrap_or_default(),
        BrowserKind::Opera => roaming
            .map(|p| p.join("Opera Software").join("Opera Stable").join("Local State"))
            .map(|p| parse_chromium_local_state_file(&p))
            .unwrap_or_default(),
        BrowserKind::Firefox => roaming
            .map(|p| p.join("Mozilla").join("Firefox").join("profiles.ini"))
            .map(|p| parse_firefox_profiles_file(&p))
            .unwrap_or_default(),
    }
}

fn parse_chromium_local_state_file(path: &Path) -> Vec<BrowserProfile> {
    match std::fs::read_to_string(path) {
        Ok(s) => parse_chromium_local_state(&s),
        Err(_) => Vec::new(),
    }
}

/// Extracts `"info_cache": { "Default": { "name": "..." }, "Profile 1": { "name": "..." } }`
/// from Chromium's `Local State` JSON without pulling in serde_json.
pub fn parse_chromium_local_state(json: &str) -> Vec<BrowserProfile> {
    let Some(pos) = json.find("\"info_cache\"") else {
        return Vec::new();
    };
    let rest = &json[pos + "\"info_cache\"".len()..];
    let Some(open) = rest.find('{') else {
        return Vec::new();
    };
    let bytes = rest[open..].as_bytes();
    let mut i = 1usize; // right after '{' of info_cache
    let mut out = Vec::new();

    while i < bytes.len() {
        skip_ws(bytes, &mut i);
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        let Some(dir_key) = read_json_string(bytes, &mut i) else {
            break;
        };
        skip_ws(bytes, &mut i);
        if i >= bytes.len() || bytes[i] != b':' {
            break;
        }
        i += 1;
        skip_ws(bytes, &mut i);
        if i >= bytes.len() || bytes[i] != b'{' {
            break;
        }
        let obj_start = i;
        let obj_end = skip_braces(bytes, i);
        if obj_end <= obj_start {
            break;
        }
        let obj = &rest[open + obj_start..open + obj_end];
        let name = extract_string_field(obj, "shortcut_name")
            .filter(|s| !s.is_empty())
            .or_else(|| extract_string_field(obj, "name").filter(|s| !s.is_empty()))
            .unwrap_or_else(|| dir_key.clone());
        let launch_args = format!("--profile-directory=\"{}\"", dir_key);
        out.push(BrowserProfile { name, dir: dir_key, launch_args });
        i = obj_end;
    }

    // Keep "Default" first, then sort others naturally by dir
    out.sort_by(|a, b| match (a.dir == "Default", b.dir == "Default") {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.dir.cmp(&b.dir),
    });
    out
}

fn parse_firefox_profiles_file(path: &Path) -> Vec<BrowserProfile> {
    match std::fs::read_to_string(path) {
        Ok(s) => parse_firefox_profiles(&s),
        Err(_) => Vec::new(),
    }
}

pub fn parse_firefox_profiles(ini: &str) -> Vec<BrowserProfile> {
    let mut out = Vec::new();
    let mut in_prof = false;
    let mut name: Option<String> = None;
    let mut flush = |n: &mut Option<String>| {
        if let Some(nm) = n.take() {
            if !nm.is_empty() {
                let launch_args = format!("-P \"{}\"", nm);
                out.push(BrowserProfile { name: nm.clone(), dir: nm, launch_args });
            }
        }
    };
    for raw in ini.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut name);
            let sec = &line[1..line.len() - 1];
            in_prof = sec.starts_with("Profile");
        } else if in_prof {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim().eq_ignore_ascii_case("Name") {
                    name = Some(v.trim().to_string());
                }
            }
        }
    }
    flush(&mut name);
    out
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n') {
        *i += 1;
    }
}

fn read_json_string(b: &[u8], i: &mut usize) -> Option<String> {
    if *i >= b.len() || b[*i] != b'"' {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    while *i < b.len() {
        let c = b[*i];
        *i += 1;
        if c == b'"' {
            return Some(out);
        }
        if c == b'\\' && *i < b.len() {
            let esc = b[*i];
            *i += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                _ => out.push(esc as char),
            }
        } else {
            out.push(c as char);
        }
    }
    None
}

fn skip_braces(b: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut depth = 0i32;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    start
}

fn extract_string_field(obj: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let pos = obj.find(&needle)?;
    let bytes = obj.as_bytes();
    let mut i = pos + needle.len();
    skip_ws(bytes, &mut i);
    if i >= bytes.len() || bytes[i] != b':' {
        return None;
    }
    i += 1;
    skip_ws(bytes, &mut i);
    read_json_string(bytes, &mut i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chromium_profiles() {
        let sample = r#"{
            "profile": {
                "info_cache": {
                    "Profile 2": { "name": "Dev", "active_time": 123 },
                    "Default": { "name": "Personal", "shortcut_name": "Main" },
                    "Profile 1": { "name": "Work" }
                }
            }
        }"#;
        let ps = parse_chromium_local_state(sample);
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].dir, "Default");
        assert_eq!(ps[0].name, "Main");
        assert_eq!(ps[1].name, "Work");
        assert_eq!(ps[2].name, "Dev");
        assert!(ps[1].launch_args.contains("--profile-directory=\"Profile 1\""));
    }

    #[test]
    fn parses_firefox_ini() {
        let ini = "[General]\nStartWithLastProfile=1\n\n[Profile0]\nName=default-release\nIsRelative=1\n\n[Profile1]\nName=Work\n";
        let ps = parse_firefox_profiles(ini);
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].name, "default-release");
        assert_eq!(ps[1].name, "Work");
    }

    #[test]
    fn detects_browsers() {
        assert_eq!(detect_browser("C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe"), Some(BrowserKind::Brave));
        assert_eq!(detect_browser("C:\\Windows\\explorer.exe"), None);
    }
}
