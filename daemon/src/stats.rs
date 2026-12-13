//! Live CPU / memory numbers for the Performance page. Sampled only while that page is visible.

use danger_ui::ProcStat;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

#[derive(Default)]
pub struct Sampler {
    prev: HashMap<u32, (Instant, u64)>,
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn cpus() -> f32 {
    let mut si = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut si) };
    si.dwNumberOfProcessors.max(1) as f32
}

/// (cpu time in 100 ns units, private bytes)
fn read(h: HANDLE) -> Option<(u64, u64)> {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).ok()?;
        let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        let mem = if GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb).is_ok() {
            m.PrivateUsage as u64
        } else {
            0
        };
        Some((ft(k) + ft(u), mem))
    }
}

impl Sampler {
    fn measure(&mut self, pid: u32, h: HANDLE) -> Option<(Option<f32>, f32)> {
        let (cpu, mem) = read(h)?;
        let now = Instant::now();
        let pct = self.prev.get(&pid).map(|(t, c0)| {
            let wall = now.duration_since(*t).as_secs_f32().max(0.001);
            ((cpu.saturating_sub(*c0)) as f32 / 1e7 / wall / cpus() * 100.0).max(0.0)
        });
        self.prev.insert(pid, (now, cpu));
        Some((pct, mem as f32 / (1024.0 * 1024.0)))
    }

    pub fn sample(&mut self) -> Vec<ProcStat> {
        let mut out = vec![];
        let me = std::process::id();
        let mine = unsafe { self.measure(me, GetCurrentProcess()) };
        out.push(ProcStat {
            name: "Danger OS (tray + settings)".into(),
            note: "DangerOS.exe. Sleeps when you're not changing anything.".into(),
            cpu: Some(mine.and_then(|m| m.0).unwrap_or(0.0)),
            ram_mb: mine.map(|m| m.1),
        });
        let wp = crate::widgets::pids();
        if wp.is_empty() {
            out.push(ProcStat { name: "Desktop widgets".into(), note: "Not running.".into(), cpu: None, ram_mb: None });
        } else {
            let (mut cpu, mut ram, mut any) = (0.0f32, 0.0f32, false);
            for pid in &wp {
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *pid) {
                        if let Some((c, r)) = self.measure(*pid, h) {
                            cpu += c.unwrap_or(0.0);
                            ram += r;
                            any = true;
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }
            out.push(ProcStat {
                name: "Desktop widgets".into(),
                note: "DangerOS-Widgets.exe".into(),
                cpu: any.then_some(cpu),
                ram_mb: any.then_some(ram),
            });
        }
        let dp = crate::dock::pids();
        if dp.is_empty() {
            out.push(ProcStat { name: "Dock".into(), note: "Not running.".into(), cpu: None, ram_mb: None });
        } else {
            let (mut cpu, mut ram, mut any) = (0.0f32, 0.0f32, false);
            for pid in &dp {
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *pid) {
                        if let Some((c, r)) = self.measure(*pid, h) {
                            cpu += c.unwrap_or(0.0);
                            ram += r;
                            any = true;
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }
            out.push(ProcStat {
                name: "Dock".into(),
                note: "DangerOS-Dock.exe. Wakes on hover and when apps open or close.".into(),
                cpu: any.then_some(cpu),
                ram_mb: any.then_some(ram),
            });
        }
        let n = crate::inject::explorer_pids().into_iter().filter(|p| crate::shared::dll_loaded_in(*p)).count();
        out.push(ProcStat {
            name: "Glass engine".into(),
            note: format!("Inside explorer.exe ({n} process{}). Works only while Explorer paints.", if n == 1 { "" } else { "es" }),
            cpu: None,
            ram_mb: None,
        });
        out
    }
}
