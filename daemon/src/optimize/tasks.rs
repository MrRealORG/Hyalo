//! Scheduled tasks: every task in Task Scheduler with its author, marked as Windows' own when it lives under \Microsoft\ or
//! Microsoft wrote it. Only other apps' tasks can be switched off here (updaters, telemetry of third-party apps); Windows'
//! own are shown for reference and never changed.

use super::undo;
use danger_ui::optimize::TaskRow;
use windows::core::{BSTR, VARIANT};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::TaskScheduler::{IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_ENUM_HIDDEN};

pub fn is_microsoft(path: &str, author: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let a = author.to_ascii_lowercase();
    p.starts_with("\\microsoft\\") || a.contains("microsoft") || a.starts_with("$(@%systemroot%") || a.starts_with("$(@%windir%")
}

struct Com(bool);
impl Com {
    fn init() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn author_of(t: &IRegisteredTask) -> String {
    unsafe {
        let Ok(reg) = t.Definition().and_then(|d| d.RegistrationInfo()) else { return String::new() };
        let mut b = BSTR::new();
        if reg.Author(&mut b).is_ok() {
            b.to_string()
        } else {
            String::new()
        }
    }
}

fn service() -> Option<ITaskService> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).ok()?;
        s.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default()).ok()?;
        Some(s)
    }
}

fn walk(folder: &ITaskFolder, out: &mut Vec<TaskRow>, depth: u32) {
    if depth > 12 || out.len() > 2000 {
        return;
    }
    unsafe {
        if let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) {
            let n = tasks.Count().unwrap_or(0);
            for i in 1..=n {
                let Ok(t) = tasks.get_Item(&VARIANT::from(i)) else { continue };
                let path = t.Path().map(|b| b.to_string()).unwrap_or_default();
                let name = t.Name().map(|b| b.to_string()).unwrap_or_default();
                let enabled = t.Enabled().map(|v| v.as_bool()).unwrap_or(false);
                let author = author_of(&t);
                let microsoft = is_microsoft(&path, &author);
                out.push(TaskRow { path, name, author, enabled, microsoft });
            }
        }
        if let Ok(subs) = folder.GetFolders(0) {
            let n = subs.Count().unwrap_or(0);
            for i in 1..=n {
                if let Ok(f) = subs.get_Item(&VARIANT::from(i)) {
                    walk(&f, out, depth + 1);
                }
            }
        }
    }
}

/// All tasks, other apps' first.
pub fn list() -> Vec<TaskRow> {
    let _com = Com::init();
    let mut out = vec![];
    if let Some(s) = service() {
        if let Ok(root) = unsafe { s.GetFolder(&BSTR::from("\\")) } {
            walk(&root, &mut out, 0);
        }
    }
    out.sort_by(|a, b| a.microsoft.cmp(&b.microsoft).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Turns a non-Microsoft task on or off; asks for admin rights when the task belongs to the system.
pub fn set(path: &str, enable: bool) -> Result<(), String> {
    let _com = Com::init();
    let s = service().ok_or("Task Scheduler is not available")?;
    let task = unsafe {
        let (folder, name) = match path.rfind('\\') {
            Some(0) | None => ("\\".to_string(), path.trim_start_matches('\\').to_string()),
            Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
        };
        s.GetFolder(&BSTR::from(folder.as_str())).and_then(|f| f.GetTask(&BSTR::from(name.as_str()))).map_err(|e| e.message())?
    };
    let author = author_of(&task);
    if is_microsoft(path, &author) {
        return Err("Windows' own tasks are not changed.".into());
    }
    let was = unsafe { task.Enabled().map(|v| v.as_bool()).unwrap_or(true) };
    undo::record("tasks", undo::Change::Task { path: path.into(), old_enabled: was });
    let r = unsafe { task.SetEnabled(if enable { VARIANT_TRUE } else { VARIANT_FALSE }) };
    match r {
        Ok(()) => Ok(()),
        Err(_) => super::elevated::apply(&[super::elevated::Op::Task(path.into(), enable)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microsoft_tasks_are_recognised() {
        assert!(is_microsoft("\\Microsoft\\Windows\\Defrag\\ScheduledDefrag", ""));
        assert!(is_microsoft("\\OneDrive Standalone Update Task", "Microsoft Corporation"));
        assert!(is_microsoft("\\X", "$(@%SystemRoot%\\system32\\x.dll,-1)"));
        assert!(!is_microsoft("\\GoogleUpdateTaskMachineCore", "Google LLC"));
    }
}
