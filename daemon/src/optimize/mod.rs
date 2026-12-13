//! Optimize: the Windows side of the settings app's Optimize page. The page sends [`Cmd`]s; quick ones run here, anything
//! that reads a lot or may ask a question (a confirmation, a UAC prompt) runs on a worker thread that hands its result back
//! as a closure applied to the page's data on the UI thread (`WM_APP_OPT`). Nothing runs while the page is closed.

pub mod disk;
pub mod elevated;
pub mod junk;
pub mod reg;
pub mod startup;
pub mod sys;
pub mod tasks;
pub mod tweaks;
pub mod undo;

use crate::shared::wide;
use danger_ui::optimize::{bytes, Cmd, OptData, Tab};
use std::os::windows::process::CommandExt;
use std::sync::Mutex;
use undo::{Change, Entry};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, PostMessageW, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO, MESSAGEBOX_STYLE, SW_SHOWNORMAL, WM_APP,
};

/// Posted to the settings window when a background result is ready.
pub const WM_APP_OPT: u32 = WM_APP + 47;

type Update = Box<dyn FnOnce(&mut OptData) + Send>;
static RESULTS: Mutex<Vec<Update>> = Mutex::new(Vec::new());

/// Applies the background results that arrived (called on WM_APP_OPT).
pub fn drain(d: &mut OptData) {
    let list: Vec<Update> = std::mem::take(&mut *RESULTS.lock().unwrap_or_else(|e| e.into_inner()));
    for f in list {
        f(d);
    }
}

fn post(hwnd: isize, f: Update) {
    RESULTS.lock().unwrap_or_else(|e| e.into_inner()).push(f);
    unsafe {
        let _ = PostMessageW(HWND(hwnd as *mut core::ffi::c_void), WM_APP_OPT, WPARAM(0), LPARAM(0));
    }
}

/// Runs `work` on a worker thread with `label` shown as busy; its result closure is applied on the UI thread.
fn spawn(d: &mut OptData, hwnd: HWND, label: &str, work: impl FnOnce(isize) -> Update + Send + 'static) {
    if d.is_busy(label) {
        return;
    }
    d.busy.push(label.to_string());
    d.note = None;
    let h = hwnd.0 as isize;
    let lab = label.to_string();
    let _ = std::thread::Builder::new().name("dangeros-optimize".into()).spawn(move || {
        let f = work(h);
        post(
            h,
            Box::new(move |d: &mut OptData| {
                d.busy.retain(|b| b != &lab);
                f(d);
            }),
        );
    });
}

fn confirm(hwnd: isize, text: &str, warn: bool) -> bool {
    let t = wide(text);
    let flags: MESSAGEBOX_STYLE = MB_YESNO | MB_DEFBUTTON2 | if warn { MB_ICONWARNING } else { MB_ICONQUESTION };
    unsafe { MessageBoxW(HWND(hwnd as *mut core::ffi::c_void), PCWSTR(t.as_ptr()), w!("Danger OS Optimize"), flags) == IDYES }
}

fn note(text: impl Into<String>, err: bool) -> Update {
    let t = text.into();
    Box::new(move |d: &mut OptData| d.note = Some((t, err)))
}

fn result_note(r: Result<String, String>) -> Update {
    match r {
        Ok(t) => note(t, false),
        Err(e) => note(e, true),
    }
}

fn shell_open(target: &str, args: Option<&str>) {
    let t = wide(target);
    let a = args.map(wide);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(t.as_ptr()),
            a.as_ref().map(|a| PCWSTR(a.as_ptr())).unwrap_or(PCWSTR::null()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Puts recorded values back (newest first). HKLM values go to the elevated helper in one batch; entries that could not
/// be restored go back into the journal.
pub fn restore(entries: Vec<Entry>) -> Result<(), String> {
    let mut elevated = vec![];
    let mut elevated_entries = vec![];
    let mut failed = vec![];
    for e in entries {
        match &e.change {
            Change::Reg { root: reg::Root::Hklm, path, name, old } => {
                elevated.push(elevated::Op::Set(reg::Root::Hklm, path.clone(), name.clone(), old.clone()));
                elevated_entries.push(e);
            }
            Change::Reg { root, path, name, old } => {
                let r = match old {
                    Some(v) => reg::set(*root, path, name, v),
                    None if path.to_ascii_lowercase().ends_with("{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\inprocserver32") => {
                        reg::delete_tree(*root, &path[..path.len() - "\\InprocServer32".len()])
                    }
                    None => reg::delete(*root, path, name),
                };
                if r.is_err() {
                    failed.push(e);
                }
            }
            Change::Power { guid } => {
                if tweaks::set_plan(guid, None).is_err() {
                    failed.push(e);
                }
            }
            Change::Spi { action, old } => tweaks::spi_set_bool(*action, *old != 0),
            Change::Anim { old } => tweaks::set_min_animate(*old),
            Change::Task { path, old_enabled } => {
                if tasks::set(path, *old_enabled).is_err() {
                    failed.push(e);
                }
                // set() recorded the change it just made: drop that record again
                let _ = undo::take(Some("tasks"));
            }
        }
    }
    let mut err = None;
    if let Err(e) = elevated::apply(&elevated) {
        failed.extend(elevated_entries);
        err = Some(e);
    }
    let n = failed.len();
    undo::put_back(failed);
    match (err, n) {
        (Some(e), _) => Err(e),
        (None, 0) => Ok(()),
        (None, n) => Err(format!("{n} change{} could not be put back", if n == 1 { "" } else { "s" })),
    }
}

fn refresh_undo(d: &mut OptData) {
    d.undo_count = undo::count();
    d.boost_active = undo::has_group("boost");
    d.visual_perf = Some(tweaks::visual_lean());
}

fn load_startup(d: &mut OptData, hwnd: HWND) {
    spawn(d, hwnd, "Reading startup apps", |_| {
        let rows = startup::list();
        Box::new(move |d: &mut OptData| d.startup = rows)
    });
}

fn load_tasks(d: &mut OptData, hwnd: HWND) {
    spawn(d, hwnd, "Reading scheduled tasks", |_| {
        let rows = tasks::list();
        Box::new(move |d: &mut OptData| d.tasks = rows)
    });
}

fn load_junk(d: &mut OptData, hwnd: HWND) {
    spawn(d, hwnd, "Scanning junk files", |_| {
        let rows = junk::scan();
        Box::new(move |d: &mut OptData| {
            d.junk = rows;
            d.junk_scanned = true;
        })
    });
}

fn load_power(d: &mut OptData) {
    d.plans = tweaks::plans();
    d.hiber = tweaks::hibernation();
}

/// Names that Boost never turns off at startup (security, drivers' helpers, sync).
const KEEP_AT_STARTUP: [&str; 20] = [
    "security", "defender", "antivirus", "avast", "avg", "norton", "mcafee", "kaspersky", "eset", "bitdefender", "malwarebytes", "realtek",
    "nvidia", "amd", "intel", "synaptics", "elan", "audio", "onedrive", "dropbox",
];

fn boost_candidates(rows: &[danger_ui::optimize::StartupRow]) -> Vec<danger_ui::optimize::StartupRow> {
    rows.iter()
        .filter(|r| r.enabled && !r.ours && r.impact >= 3)
        .filter(|r| {
            let n = format!("{} {}", r.name, r.command).to_ascii_lowercase();
            !KEEP_AT_STARTUP.iter().any(|k| n.contains(k))
        })
        .cloned()
        .collect()
}

/// Runs one request from the Optimize page. `d` is the page's data (UI thread).
pub fn run(cmd: Cmd, d: &mut OptData, hwnd: HWND, build: u32) {
    d.win11 = build >= 22000;
    d.build = build;
    match cmd {
        Cmd::Load(tab) => {
            refresh_undo(d);
            match tab {
                Tab::Overview => {
                    if d.startup.is_empty() {
                        load_startup(d, hwnd);
                    }
                    if !d.junk_scanned {
                        load_junk(d, hwnd);
                    }
                    load_power(d);
                }
                Tab::Apps => {}
                Tab::Startup => {
                    load_startup(d, hwnd);
                    load_tasks(d, hwnd);
                }
                Tab::Cleanup => load_junk(d, hwnd),
                Tab::Disk => {
                    if d.disk_root.is_empty() {
                        d.disk_root = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into());
                    }
                }
                Tab::Tweaks | Tab::Privacy => d.tweaks = tweaks::list(build),
                Tab::Tools => load_power(d),
            }
        }
        Cmd::Boost => spawn(d, hwnd, "Boosting", move |h| {
            let rows = startup::list();
            let cands = boost_candidates(&rows);
            let plan = tweaks::fastest_plan();
            let mut lines = vec![];
            if let Some(p) = &plan {
                lines.push(format!("• Power plan: {}", p.name));
            }
            if !tweaks::visual_lean() {
                lines.push("• Lean visuals (no window, menu and taskbar animations)".into());
            }
            lines.push("• Game Mode on".into());
            if !cands.is_empty() {
                let names: Vec<String> = cands.iter().map(|c| c.name.clone()).collect();
                lines.push(format!("• Stop these from starting with Windows: {}", names.join(", ")));
            }
            let text = format!(
                "Boost will make these changes:\n\n{}\n\nEach one is recorded first; Undo Boost puts every one back. Continue?",
                lines.join("\n")
            );
            if !confirm(h, &text, false) {
                return note("Boost cancelled.", false);
            }
            let mut errs = vec![];
            if let Some(p) = plan {
                if !p.active {
                    if let Err(e) = tweaks::set_plan(&p.guid, Some("boost")) {
                        errs.push(e);
                    }
                }
            }
            if !tweaks::visual_lean() {
                tweaks::apply_lean("boost");
            }
            if let Err(e) = tweaks::set_in_group("game_mode", true, build, "boost") {
                errs.push(e);
            }
            for c in &cands {
                if let Err(e) = startup::set(&c.id, false, "boost") {
                    errs.push(format!("{}: {e}", c.name));
                }
            }
            let rows = startup::list();
            let plans = tweaks::plans();
            Box::new(move |d: &mut OptData| {
                d.startup = rows;
                d.plans = plans;
                refresh_undo(d);
                d.note = Some(if errs.is_empty() { ("Boost is on.".into(), false) } else { (format!("Boost is on, with problems: {}", errs.join("; ")), true) });
            })
        }),
        Cmd::UndoBoost => spawn(d, hwnd, "Undoing Boost", |_| {
            let r = restore(undo::take(Some("boost")));
            let rows = startup::list();
            let plans = tweaks::plans();
            Box::new(move |d: &mut OptData| {
                d.startup = rows;
                d.plans = plans;
                refresh_undo(d);
                d.note = Some(match r {
                    Ok(()) => ("Boost undone: everything is back as it was.".into(), false),
                    Err(e) => (e, true),
                });
            })
        }),
        Cmd::UndoAll => spawn(d, hwnd, "Undoing changes", move |h| {
            let n = undo::count();
            if !confirm(h, &format!("Put back all {n} recorded changes (Boost, tweaks, startup apps, power plan, visual effects)?"), false) {
                return note("Nothing changed.", false);
            }
            let r = restore(undo::take(None));
            let rows = startup::list();
            let plans = tweaks::plans();
            let tw = tweaks::list(build);
            Box::new(move |d: &mut OptData| {
                d.startup = rows;
                d.plans = plans;
                d.tweaks = tw;
                refresh_undo(d);
                d.note = Some(match r {
                    Ok(()) => ("All changes put back.".into(), false),
                    Err(e) => (e, true),
                });
            })
        }),
        Cmd::RestorePoint => spawn(d, hwnd, "Creating a restore point", |_| {
            result_note(
                elevated::apply(&[elevated::Op::RestorePoint])
                    .map(|_| "Restore point created.".to_string())
                    .map_err(|e| format!("No restore point: {e}. System protection may be off for the system drive (Tools > System protection).")),
            )
        }),
        Cmd::TrimRam => spawn(d, hwnd, "Trimming idle apps", |_| {
            let freed = sys::trim_idle();
            Box::new(move |d: &mut OptData| {
                d.trimmed = Some(freed);
                d.note = Some((format!("Idle apps handed back {}.", bytes(freed)), false));
            })
        }),
        Cmd::EndTask { name, pids } => spawn(d, hwnd, "Ending an app", move |h| {
            let n = pids.len();
            let text = format!("End {name}{}?\n\nAnything unsaved in it is lost.", if n > 1 { format!(" ({n} processes)") } else { String::new() });
            if !confirm(h, &text, true) {
                return note("Nothing ended.", false);
            }
            result_note(sys::end_task(&name, &pids).map(|k| format!("{name} ended ({k} process{}).", if k == 1 { "" } else { "es" })))
        }),
        Cmd::Startup { id, enable } => spawn(d, hwnd, "Changing a startup app", move |_| {
            let r = startup::set(&id, enable, "startup");
            let rows = startup::list();
            Box::new(move |d: &mut OptData| {
                d.startup = rows;
                refresh_undo(d);
                if let Err(e) = r {
                    d.note = Some((e, true));
                }
            })
        }),
        Cmd::JunkScan => load_junk(d, hwnd),
        Cmd::JunkClean(keys) => {
            let total: u64 = d.junk.iter().filter(|j| keys.contains(&j.key)).filter_map(|j| j.bytes).sum();
            let names: Vec<String> = d.junk.iter().filter(|j| keys.contains(&j.key)).map(|j| j.label.clone()).collect();
            spawn(d, hwnd, "Cleaning", move |h| {
                let text = format!(
                    "Delete {} of files?\n\n{}\n\nFiles in use are skipped. This can't be undone.",
                    bytes(total),
                    names.iter().map(|n| format!("• {n}")).collect::<Vec<_>>().join("\n")
                );
                if !confirm(h, &text, true) {
                    return note("Nothing deleted.", false);
                }
                let (freed, msgs) = junk::clean(&keys, HWND(h as *mut core::ffi::c_void));
                let rows = junk::scan();
                Box::new(move |d: &mut OptData| {
                    d.junk = rows;
                    d.junk_scanned = true;
                    let mut t = format!("Cleaned {}.", bytes(freed));
                    if !msgs.is_empty() {
                        t.push(' ');
                        t.push_str(&msgs.join(" "));
                    }
                    d.note = Some((t, !msgs.is_empty()));
                })
            })
        }
        Cmd::Task { path, enable } => spawn(d, hwnd, "Changing a scheduled task", move |_| {
            let r = tasks::set(&path, enable);
            let rows = tasks::list();
            Box::new(move |d: &mut OptData| {
                d.tasks = rows;
                refresh_undo(d);
                if let Err(e) = r {
                    d.note = Some((e, true));
                }
            })
        }),
        Cmd::Tweak { key, on } => spawn(d, hwnd, "Changing a setting", move |h| {
            let r = tweaks::set(&key, on, build);
            if r.is_ok() && key == "classic_menu" && confirm(h, "Restart Explorer now to switch the right-click menu? Open folder windows close.", false) {
                crate::explorer::restart();
            }
            let tw = tweaks::list(build);
            Box::new(move |d: &mut OptData| {
                d.tweaks = tw;
                refresh_undo(d);
                if let Err(e) = r {
                    d.note = Some((e, true));
                }
            })
        }),
        Cmd::PowerPlan(g) => spawn(d, hwnd, "Switching power plan", move |_| {
            let r = tweaks::set_plan(&g, Some("power"));
            let plans = tweaks::plans();
            Box::new(move |d: &mut OptData| {
                d.plans = plans;
                refresh_undo(d);
                if let Err(e) = r {
                    d.note = Some((e, true));
                }
            })
        }),
        Cmd::UltimatePlan => spawn(d, hwnd, "Adding Ultimate Performance", |_| {
            let r = tweaks::add_ultimate();
            let plans = tweaks::plans();
            Box::new(move |d: &mut OptData| {
                d.plans = plans;
                d.note = Some(match r {
                    Ok(()) => ("Ultimate Performance added. Pick it above.".into(), false),
                    Err(e) => (e, true),
                });
            })
        }),
        Cmd::VisualPerf(on) => spawn(d, hwnd, "Changing visual effects", move |_| {
            let r = if on {
                tweaks::apply_lean("visual");
                Ok(())
            } else {
                restore(undo::take(Some("visual")))
            };
            Box::new(move |d: &mut OptData| {
                refresh_undo(d);
                if let Err(e) = r {
                    d.note = Some((e, true));
                }
            })
        }),
        // handled by the settings window (needs the folder picker on the UI thread)
        Cmd::DiskPick => {}
        Cmd::DiskScan => {
            let root = d.disk_root.clone();
            spawn(d, hwnd, "Measuring folders", move |_| {
                let r = disk::analyze(std::path::Path::new(&root), 3_000_000);
                Box::new(move |d: &mut OptData| {
                    d.disk_dirs = r.dirs;
                    d.disk_files = r.files;
                    d.disk_total = r.total;
                })
            })
        }
        Cmd::DupScan => {
            let root = d.disk_root.clone();
            spawn(d, hwnd, "Looking for duplicates", move |_| {
                let g = disk::duplicates(std::path::Path::new(&root), 1024 * 1024, 3_000_000);
                Box::new(move |d: &mut OptData| {
                    d.dups = g;
                    d.dups_scanned = true;
                })
            })
        }
        Cmd::DupRecycle(i) => {
            let Some(g) = d.dups.get(i).cloned() else { return };
            spawn(d, hwnd, "Recycling duplicates", move |h| {
                let extra: Vec<String> = g.files.iter().skip(1).cloned().collect();
                let text = format!(
                    "Keep\n  {}\n\nand move these to the Recycle Bin?\n\n{}",
                    g.files[0],
                    extra.iter().map(|f| format!("  {f}")).collect::<Vec<_>>().join("\n")
                );
                if !confirm(h, &text, false) {
                    return note("Nothing moved.", false);
                }
                let r = disk::recycle(&extra);
                let ok = r.is_ok();
                let keep = g.files[0].clone();
                Box::new(move |d: &mut OptData| {
                    if ok {
                        d.dups.retain(|x| x.files.first() != Some(&keep));
                    }
                    d.note = Some(match r {
                        Ok(()) => ("Extra copies are in the Recycle Bin.".into(), false),
                        Err(e) => (e, true),
                    });
                })
            })
        }
        Cmd::OpenPath(p) => {
            if std::path::Path::new(&p).is_dir() {
                shell_open(&p, None);
            } else {
                shell_open("explorer.exe", Some(&format!("/select,\"{p}\"")));
            }
        }
        Cmd::FlushDns => spawn(d, hwnd, "Flushing DNS", |_| {
            let ok = std::process::Command::new("ipconfig.exe").arg("/flushdns").creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false);
            if ok {
                note("DNS cache flushed.", false)
            } else {
                note("The DNS cache could not be flushed.", true)
            }
        }),
        Cmd::NetReset => spawn(d, hwnd, "Resetting the network", |h| {
            if !confirm(h, "Reset Winsock and TCP/IP to Windows' defaults?\n\nVPN and proxy apps may need to be set up again. Restart the PC afterwards.", true) {
                return note("Network not changed.", false);
            }
            result_note(elevated::apply(&[elevated::Op::NetReset]).map(|_| "Network reset. Restart the PC to finish.".to_string()))
        }),
        Cmd::Hibernate(on) => {
            let size = d.hiber.map(|h| h.1).unwrap_or(0);
            spawn(d, hwnd, "Changing hibernation", move |h| {
                let text = if on {
                    "Turn hibernation back on? Windows creates hiberfil.sys again (about 40 % of your RAM) and Fast startup can be used.".to_string()
                } else {
                    format!("Turn hibernation off? This frees {} and also turns off Fast startup and Hibernate.", bytes(size))
                };
                if !confirm(h, &text, false) {
                    return Box::new(|d: &mut OptData| d.hiber = tweaks::hibernation());
                }
                let r = elevated::apply(&[elevated::Op::Hibernate(on)]);
                let hb = tweaks::hibernation();
                Box::new(move |d: &mut OptData| {
                    d.hiber = hb;
                    if let Err(e) = r {
                        d.note = Some((e, true));
                    }
                })
            })
        }
        Cmd::OpenUri(u) => shell_open(&u, None),
        Cmd::RestartExplorer => spawn(d, hwnd, "Restarting Explorer", |_| {
            crate::explorer::restart();
            note("Explorer restarted.", false)
        }),
    }
}

/// Live numbers, called every second by the settings window while the Optimize page is visible. The per-app table is only
/// read on the Apps tab (every 2 s).
pub fn sample(s: &mut sys::Sampler, d: &mut OptData, tick: u32) {
    match d.tab {
        Tab::Overview => {
            d.sys = Some(s.sys());
            d.push_hist();
        }
        Tab::Apps => {
            d.sys = Some(s.sys());
            d.push_hist();
            if tick % 2 == 0 || d.procs.is_empty() {
                d.procs = s.procs();
            }
        }
        _ => {}
    }
}
