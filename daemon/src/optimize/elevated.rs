//! Steps that need administrator rights run in a second copy of DangerOS.exe started with "Run as administrator" (one UAC
//! prompt for a whole batch): `DangerOS.exe --elevated-op file <list>`. The list is a small text file of fixed operations;
//! the elevated copy accepts only those, and registry writes only under the few keys the optimizer manages.

use super::reg::{self, Root, Val};
use crate::shared::wide;
use std::os::windows::process::CommandExt;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const NO_WINDOW: u32 = 0x0800_0000;

/// HKLM keys the elevated copy may write (prefix match, case-insensitive).
const HKLM_ALLOWED: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\",
    r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Write (Some) or delete (None) one HKLM value.
    Set(Root, String, String, Option<Val>),
    Hibernate(bool),
    NetReset,
    Clean(String),
    Task(String, bool),
    RestorePoint,
    UltimatePlan,
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unesc(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Op {
    pub fn to_line(&self) -> String {
        match self {
            Op::Set(r, p, n, Some(v)) => format!("set\t{}\t{}\t{}\t{}", r.name(), esc(p), esc(n), esc(&v.encode())),
            Op::Set(r, p, n, None) => format!("del\t{}\t{}\t{}", r.name(), esc(p), esc(n)),
            Op::Hibernate(on) => format!("hiber\t{}", if *on { "on" } else { "off" }),
            Op::NetReset => "netreset".into(),
            Op::Clean(k) => format!("clean\t{}", esc(k)),
            Op::Task(p, on) => format!("task\t{}\t{}", esc(p), u8::from(*on)),
            Op::RestorePoint => "restorepoint".into(),
            Op::UltimatePlan => "ultimate".into(),
        }
    }

    pub fn parse(l: &str) -> Option<Op> {
        let f: Vec<&str> = l.split('\t').collect();
        Some(match *f.first()? {
            "set" => Op::Set(Root::parse(f.get(1)?)?, unesc(f.get(2)?), unesc(f.get(3)?), Some(Val::decode(&unesc(f.get(4)?))?)),
            "del" => Op::Set(Root::parse(f.get(1)?)?, unesc(f.get(2)?), unesc(f.get(3)?), None),
            "hiber" => Op::Hibernate(*f.get(1)? == "on"),
            "netreset" => Op::NetReset,
            "clean" => Op::Clean(unesc(f.get(1)?)),
            "task" => Op::Task(unesc(f.get(1)?), *f.get(2)? == "1"),
            "restorepoint" => Op::RestorePoint,
            "ultimate" => Op::UltimatePlan,
            _ => return None,
        })
    }
}

pub fn allowed_hklm(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    HKLM_ALLOWED.iter().any(|a| p.starts_with(&a.to_ascii_lowercase()))
}

/// Runs `ops` in an elevated copy of this exe and waits for it. Err("Cancelled") when the UAC prompt was declined.
pub fn apply(ops: &[Op]) -> Result<(), String> {
    if ops.is_empty() {
        return Ok(());
    }
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let list = std::env::temp_dir().join(format!("dangeros-op-{}-{n}.txt", std::process::id()));
    let text: String = ops.iter().map(|o| o.to_line() + "\n").collect();
    std::fs::write(&list, text).map_err(|e| e.to_string())?;
    let out = list.with_extension("out");
    let _ = std::fs::remove_file(&out);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_w = wide(&exe.to_string_lossy());
    let args = wide(&format!("--elevated-op file \"{}\"", list.display()));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_w.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let started = unsafe { ShellExecuteExW(&mut sei) };
    if started.is_err() || sei.hProcess.is_invalid() {
        let _ = std::fs::remove_file(&list);
        return Err("Cancelled (administrator permission was not given)".into());
    }
    let mut code = 1u32;
    unsafe {
        if WaitForSingleObject(sei.hProcess, INFINITE) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(sei.hProcess, &mut code);
        }
        let _ = CloseHandle(sei.hProcess);
    }
    let msg = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&list);
    let _ = std::fs::remove_file(&out);
    if code == 0 {
        Ok(())
    } else if msg.trim().is_empty() {
        Err(format!("the administrator step failed (code {code})"))
    } else {
        Err(msg.trim().to_string())
    }
}

fn run_hidden(exe: &str, args: &[&str]) -> Result<(), String> {
    let st = std::process::Command::new(exe).args(args).creation_flags(NO_WINDOW).status().map_err(|e| format!("{exe}: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("{exe} {} ended with {}", args.join(" "), st.code().unwrap_or(-1)))
    }
}

fn windir() -> String {
    std::env::var("SystemRoot").or_else(|_| std::env::var("WINDIR")).unwrap_or_else(|_| r"C:\Windows".into())
}

/// Folders the elevated cleaner may empty, by key.
pub fn clean_dir(key: &str) -> Option<std::path::PathBuf> {
    let w = std::path::PathBuf::from(windir());
    match key {
        "wintemp" => Some(w.join("Temp")),
        "wu" => Some(w.join(r"SoftwareDistribution\Download")),
        _ => None,
    }
}

fn run_op(op: &Op) -> Result<(), String> {
    match op {
        Op::Set(root, path, name, v) => {
            if *root != Root::Hklm || !allowed_hklm(path) {
                return Err(format!("not allowed: {}\\{path}", root.name()));
            }
            match v {
                Some(v) => reg::set(*root, path, name, v).map_err(|e| format!("{path}\\{name}: error {e}")),
                None => reg::delete(*root, path, name).map_err(|e| format!("{path}\\{name}: error {e}")),
            }
        }
        Op::Hibernate(on) => run_hidden("powercfg.exe", &["/hibernate", if *on { "on" } else { "off" }]),
        Op::NetReset => {
            run_hidden("netsh.exe", &["winsock", "reset"])?;
            run_hidden("netsh.exe", &["int", "ip", "reset"])
        }
        Op::Clean(k) if k == "do" => run_hidden(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", "Delete-DeliveryOptimizationCache -Force"],
        ),
        Op::Clean(k) => {
            let dir = clean_dir(k).ok_or_else(|| format!("unknown cleanup {k}"))?;
            // Windows Temp: only files untouched for a day (an installer may be using fresh ones)
            let min_age = if k == "wintemp" { 24 * 3600 } else { 0 };
            super::junk::empty_dir(&dir, min_age);
            Ok(())
        }
        Op::Task(path, on) => run_hidden("schtasks.exe", &["/Change", "/TN", path, if *on { "/ENABLE" } else { "/DISABLE" }]),
        Op::RestorePoint => run_hidden(
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "Checkpoint-Computer -Description 'Danger OS Optimize' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop",
            ],
        ),
        Op::UltimatePlan => run_hidden("powercfg.exe", &["-duplicatescheme", super::tweaks::ULTIMATE_TEMPLATE]),
    }
}

/// Entry point of the elevated copy: `--elevated-op file <list>`. Exit code 0 when every step worked.
pub fn run(args: &[String]) -> i32 {
    let (Some(kind), Some(list)) = (args.first(), args.get(1)) else { return 2 };
    if kind != "file" {
        return 2;
    }
    let path = std::path::PathBuf::from(list.trim_matches('"'));
    // only lists this program writes: in the temp folder, with our name
    let name_ok = path.file_name().map(|n| n.to_string_lossy().starts_with("dangeros-op-")).unwrap_or(false);
    if !name_ok {
        return 2;
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return 2 };
    let mut errors = vec![];
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        match Op::parse(l) {
            Some(op) => {
                if let Err(e) = run_op(&op) {
                    errors.push(e);
                }
            }
            None => errors.push(format!("unknown step: {l}")),
        }
    }
    if !errors.is_empty() {
        let _ = std::fs::write(path.with_extension("out"), errors.join("\n"));
    }
    errors.len().min(100) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_round_trip() {
        for op in [
            Op::Set(Root::Hklm, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers".into(), "HwSchMode".into(), Some(Val::Dword(2))),
            Op::Set(Root::Hklm, "A\tB".into(), "N".into(), None),
            Op::Hibernate(false),
            Op::NetReset,
            Op::Clean("wu".into()),
            Op::Task(r"\Vendor\Update Task".into(), true),
            Op::RestorePoint,
            Op::UltimatePlan,
        ] {
            assert_eq!(Op::parse(&op.to_line()), Some(op));
        }
    }

    #[test]
    fn only_managed_hklm_keys() {
        assert!(allowed_hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"));
        assert!(allowed_hklm(r"system\currentcontrolset\control\graphicsdrivers"));
        assert!(!allowed_hklm(r"SOFTWARE\Policies\Microsoft\Windows Defender"));
        assert!(!allowed_hklm(r"SYSTEM\CurrentControlSet\Services\wuauserv"));
    }
}
