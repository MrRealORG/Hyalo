//! Startup apps: the Run keys (you, all users, 32-bit) and the two Startup folders, switched on and off the way Task Manager
//! does it, through Windows' own `StartupApproved` values. Nothing is deleted: an app turned off stays listed and its entry
//! stays where its installer put it. The value that was there before is written to the undo journal first.

use super::reg::{self, Root, Val};
use super::undo;
use danger_ui::optimize::StartupRow;
use std::path::{Path, PathBuf};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

const SOURCES_REG: [(Root, &str, &str, &str); 3] = [
    (Root::Hkcu, RUN, "Run", "Registry (you)"),
    (Root::Hklm, RUN, "Run", "Registry (all users)"),
    (Root::Hklm, RUN32, "Run32", "Registry (all users, 32-bit)"),
];

fn user_startup_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

fn common_startup_dir() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\StartUp"))
}

/// Enabled per Task Manager's rule: no value, or an even first byte.
pub fn approved_enabled(v: Option<&Val>) -> bool {
    match v {
        Some(Val::Bin(b)) => b.first().map_or(true, |x| x % 2 == 0),
        _ => true,
    }
}

/// The value Task Manager writes: 02 00… (on) or 03 00 00 00 + the time it was turned off (off).
pub fn approved_value(enable: bool) -> Val {
    let mut b = vec![if enable { 2u8 } else { 3u8 }, 0, 0, 0];
    if enable {
        b.extend_from_slice(&[0u8; 8]);
    } else {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64 / 100).unwrap_or(0);
        let ft = now + 116_444_736_000_000_000;
        b.extend_from_slice(&ft.to_le_bytes());
    }
    Val::Bin(b)
}

/// The exe a Run command starts: `"C:\a b\x.exe" --flag` or `C:\x.exe /y` or `rundll32 …`.
pub fn exe_of(cmd: &str) -> Option<String> {
    let c = cmd.trim();
    let p = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?.to_string()
    } else {
        let lower = c.to_ascii_lowercase();
        match lower.find(".exe") {
            Some(i) => c[..i + 4].to_string(),
            None => c.split_whitespace().next()?.to_string(),
        }
    };
    Some(expand_env(&p))
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 1 low, 2 medium, 3 high: from the memory the app uses while it runs, else from the size of its exe.
pub fn impact(ram_running: Option<u64>, exe_size: Option<u64>) -> u8 {
    const MB: u64 = 1024 * 1024;
    if let Some(r) = ram_running {
        return if r > 200 * MB { 3 } else if r > 60 * MB { 2 } else { 1 };
    }
    match exe_size {
        Some(s) if s > 40 * MB => 3,
        Some(s) if s > 8 * MB => 2,
        Some(_) => 1,
        None => 0,
    }
}

fn row_id(root: Root, approved_key: &str, name: &str) -> String {
    format!("{}|{}|{}", root.name(), approved_key, name)
}

pub fn parse_id(id: &str) -> Option<(Root, String, String)> {
    let mut it = id.splitn(3, '|');
    Some((Root::parse(it.next()?)?, it.next()?.to_string(), it.next()?.to_string()))
}

pub fn list() -> Vec<StartupRow> {
    let mem = super::sys::memory_by_exe();
    let me = std::env::current_exe().ok().map(|p| p.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut out = vec![];
    let mut add = |root: Root, ak: &'static str, label: &str, name: String, cmd: String, display: String| {
        let approved = reg::get(root, &format!("{APPROVED}\\{ak}"), &name);
        let exe = exe_of(&cmd);
        let lower = exe.as_deref().unwrap_or("").to_ascii_lowercase();
        let ram = mem.get(&lower).copied();
        let size = exe.as_deref().and_then(|e| std::fs::metadata(e).ok()).map(|m| m.len());
        out.push(StartupRow {
            id: row_id(root, ak, &name),
            name: display,
            command: cmd,
            source: label.to_string(),
            enabled: approved_enabled(approved.as_ref()),
            impact: impact(ram, size),
            admin: root == Root::Hklm,
            ours: !me.is_empty() && lower == me,
        });
    };
    for (root, key, ak, label) in SOURCES_REG {
        for (name, v) in reg::values(root, key) {
            let cmd = match v {
                Val::Sz(s) | Val::ExpandSz(s) => s,
                _ => continue,
            };
            if name.is_empty() {
                continue;
            }
            add(root, ak, label, name.clone(), cmd, name);
        }
    }
    for (dir, root, label) in [(user_startup_dir(), Root::Hkcu, "Startup folder (you)"), (common_startup_dir(), Root::Hklm, "Startup folder (all users)")] {
        let Some(dir) = dir else { continue };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let display = Path::new(&file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| file.clone());
            add(root, "StartupFolder", label, file, e.path().to_string_lossy().into_owned(), display);
        }
    }
    out.sort_by(|a, b| b.enabled.cmp(&a.enabled).then(b.impact.cmp(&a.impact)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Turns an entry on or off. All-users entries are written by the elevated helper (one UAC prompt).
pub fn set(id: &str, enable: bool, group: &str) -> Result<(), String> {
    let (root, ak, name) = parse_id(id).ok_or("unknown startup entry")?;
    let path = format!("{APPROVED}\\{ak}");
    undo::record_reg(group, root, &path, &name);
    let v = approved_value(enable);
    match root {
        Root::Hkcu => reg::set(root, &path, &name, &v).map_err(|e| format!("could not change it (error {e})")),
        Root::Hklm => super::elevated::apply(&[super::elevated::Op::Set(root, path, name, Some(v))]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_bytes() {
        assert!(approved_enabled(None));
        assert!(approved_enabled(Some(&Val::Bin(vec![2, 0, 0]))));
        assert!(approved_enabled(Some(&Val::Bin(vec![6]))));
        assert!(!approved_enabled(Some(&Val::Bin(vec![3, 0, 0, 0, 1]))));
        assert!(!approved_enabled(Some(&approved_value(false))));
        assert!(approved_enabled(Some(&approved_value(true))));
        if let Val::Bin(b) = approved_value(false) {
            assert_eq!(b.len(), 12);
        }
    }

    #[test]
    fn exe_from_commands() {
        assert_eq!(exe_of(r#""C:\Program Files\A B\app.exe" --min"#).as_deref(), Some(r"C:\Program Files\A B\app.exe"));
        assert_eq!(exe_of(r"C:\Tools\x.exe /tray").as_deref(), Some(r"C:\Tools\x.exe"));
        assert_eq!(exe_of("rundll32 shell32.dll,Foo").as_deref(), Some("rundll32"));
    }

    #[test]
    fn impact_levels() {
        assert_eq!(impact(Some(300 << 20), None), 3);
        assert_eq!(impact(Some(10 << 20), Some(100 << 20)), 1);
        assert_eq!(impact(None, Some(20 << 20)), 2);
        assert_eq!(impact(None, None), 0);
    }

    #[test]
    fn ids_round_trip() {
        let id = row_id(Root::Hklm, "Run32", "A|B");
        assert_eq!(parse_id(&id), Some((Root::Hklm, "Run32".into(), "A|B".into())));
    }
}
