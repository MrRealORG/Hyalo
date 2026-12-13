//! Live numbers for the Optimize page: CPU, memory (with the standby list from Windows' own counters), the system drive,
//! network throughput, uptime, and a per-app table (CPU, memory, I/O). Also the two process actions: trimming idle apps'
//! working sets and ending an app. Sampled only while the page is open on a tab that shows them.

use danger_ui::optimize::{ProcRow, Sys};
use std::collections::HashMap;
use std::time::Instant;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_LARGE,
};
use windows::Win32::System::ProcessStatus::{EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::{GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows::Win32::System::Threading::{
    GetProcessIoCounters, GetProcessTimes, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, IO_COUNTERS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Processes that are part of Windows: never ended, never trimmed.
pub const CRITICAL: &[&str] = &[
    "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "svchost.exe",
    "fontdrvhost.exe", "dwm.exe", "memory compression", "secure system", "sgrmbroker.exe", "msmpeng.exe", "nissrv.exe", "securityhealthservice.exe",
    "audiodg.exe", "spoolsv.exe", "wudfhost.exe", "conhost.exe", "ctfmon.exe", "sihost.exe", "taskhostw.exe", "runtimebroker.exe",
    "system idle process", "idle", "startmenuexperiencehost.exe", "shellexperiencehost.exe", "searchhost.exe", "textinputhost.exe",
];

pub fn is_critical(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    CRITICAL.contains(&n.as_str()) || n.starts_with("dangeros")
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn cpus() -> f32 {
    let mut si = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut si) };
    si.dwNumberOfProcessors.max(1) as f32
}

pub struct Pdh {
    query: isize,
    counters: Vec<isize>,
}

impl Pdh {
    fn open() -> Option<Pdh> {
        unsafe {
            let mut q = 0isize;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let mut counters = vec![];
            for name in [
                "\\Memory\\Standby Cache Core Bytes",
                "\\Memory\\Standby Cache Normal Priority Bytes",
                "\\Memory\\Standby Cache Reserve Bytes",
                "\\Memory\\Modified Page List Bytes",
                "\\Memory\\Free & Zero Page List Bytes",
            ] {
                let w = crate::shared::wide(name);
                let mut c = 0isize;
                if PdhAddEnglishCounterW(q, PCWSTR(w.as_ptr()), 0, &mut c) != 0 {
                    c = 0;
                }
                counters.push(c);
            }
            let _ = PdhCollectQueryData(q);
            Some(Pdh { query: q, counters })
        }
    }

    fn read(&self) -> Option<(u64, u64, u64)> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let mut v = [0u64; 5];
            for (i, c) in self.counters.iter().enumerate() {
                if *c == 0 {
                    return None;
                }
                let mut val = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(*c, PDH_FMT_LARGE, None, &mut val) != 0 {
                    return None;
                }
                v[i] = val.Anonymous.largeValue.max(0) as u64;
            }
            Some((v[0] + v[1] + v[2], v[3], v[4]))
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

#[derive(Default)]
pub struct Sampler {
    sys_prev: Option<(u64, u64)>,
    net_prev: Option<(Instant, u64, u64)>,
    proc_prev: HashMap<u32, (Instant, u64, u64)>,
    pdh: Option<Pdh>,
    pdh_tried: bool,
}

fn net_octets() -> Option<(u64, u64)> {
    unsafe {
        let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return None;
        }
        let tab = &*t;
        let rows = std::slice::from_raw_parts(tab.Table.as_ptr(), tab.NumEntries as usize);
        let (mut rx, mut tx) = (0u64, 0u64);
        for r in rows {
            // physical, up, not loopback (type 24)
            if r.Type == 24 || r.OperStatus.0 != 1 || r.InterfaceAndOperStatusFlags._bitfield & 1 == 0 {
                continue;
            }
            rx += r.InOctets;
            tx += r.OutOctets;
        }
        FreeMibTable(t as *const core::ffi::c_void);
        Some((rx, tx))
    }
}

fn disk_c() -> (u64, u64) {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    let w = crate::shared::wide(&drive);
    let (mut free, mut total) = (0u64, 0u64);
    unsafe {
        let _ = GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None);
    }
    (free, total)
}

pub fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// (pid, exe name) of every process.
pub fn processes() -> Vec<(u32, String)> {
    let mut out = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn session_of(pid: u32) -> Option<u32> {
    let mut s = 0u32;
    unsafe { ProcessIdToSessionId(pid, &mut s).ok().map(|_| s) }
}

fn working_set(h: HANDLE) -> Option<(u64, u64)> {
    unsafe {
        let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb).ok()?;
        Some((m.WorkingSetSize as u64, m.PrivateUsage as u64))
    }
}

impl Sampler {
    pub fn sys(&mut self) -> Sys {
        let mut s = Sys::default();
        unsafe {
            let (mut idle, mut kern, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)).is_ok() {
                let busy_total = ft(kern) + ft(user);
                let idle_t = ft(idle);
                if let Some((pi, pt)) = self.sys_prev {
                    let dt = busy_total.saturating_sub(pt) as f64;
                    let di = idle_t.saturating_sub(pi) as f64;
                    if dt > 0.0 {
                        s.cpu = ((1.0 - di / dt) * 100.0).clamp(0.0, 100.0) as f32;
                    }
                }
                self.sys_prev = Some((idle_t, busy_total));
            }
            let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                s.ram_total = m.ullTotalPhys;
                s.ram_used = m.ullTotalPhys - m.ullAvailPhys;
                s.commit_total = m.ullTotalPageFile;
                s.commit_used = m.ullTotalPageFile - m.ullAvailPageFile;
            }
            s.uptime_s = GetTickCount64() / 1000;
        }
        if !self.pdh_tried {
            self.pdh_tried = true;
            self.pdh = Pdh::open();
        }
        if let Some((sb, md, fr)) = self.pdh.as_ref().and_then(|p| p.read()) {
            s.standby = Some(sb);
            s.modified = Some(md);
            s.free_list = Some(fr);
        }
        let (free, total) = disk_c();
        s.disk_free = free;
        s.disk_total = total;
        if let Some((rx, tx)) = net_octets() {
            let now = Instant::now();
            if let Some((t0, r0, x0)) = self.net_prev {
                let dt = now.duration_since(t0).as_secs_f64().max(0.001);
                s.net_rx = rx.saturating_sub(r0) as f64 / dt;
                s.net_tx = tx.saturating_sub(x0) as f64 / dt;
            }
            self.net_prev = Some((now, rx, tx));
        }
        s.processes = processes().len() as u32;
        s
    }

    /// The per-app table: processes grouped by exe name, the 40 busiest (CPU, then memory).
    pub fn procs(&mut self) -> Vec<ProcRow> {
        let n = cpus();
        let now = Instant::now();
        let mut groups: HashMap<String, ProcRow> = HashMap::new();
        let mut seen = vec![];
        for (pid, name) in processes() {
            if pid == 0 || pid == 4 {
                continue;
            }
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
                let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                let cpu_t = if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() { ft(k) + ft(u) } else { 0 };
                let mut io = IO_COUNTERS::default();
                let io_b = if GetProcessIoCounters(h, &mut io).is_ok() { io.ReadTransferCount + io.WriteTransferCount + io.OtherTransferCount } else { 0 };
                let (ws, _) = working_set(h).unwrap_or((0, 0));
                let _ = CloseHandle(h);
                let (cpu, iorate) = match self.proc_prev.get(&pid) {
                    Some((t0, c0, i0)) => {
                        let dt = now.duration_since(*t0).as_secs_f64().max(0.001);
                        (
                            (cpu_t.saturating_sub(*c0) as f64 / 1e7 / dt / n as f64 * 100.0) as f32,
                            io_b.saturating_sub(*i0) as f64 / dt,
                        )
                    }
                    None => (0.0, 0.0),
                };
                self.proc_prev.insert(pid, (now, cpu_t, io_b));
                seen.push(pid);
                let key = name.to_ascii_lowercase();
                let g = groups.entry(key).or_insert_with(|| ProcRow { name: name.clone(), critical: is_critical(&name), ..Default::default() });
                g.pids.push(pid);
                g.cpu += cpu;
                g.ram += ws;
                g.io += iorate;
            }
        }
        self.proc_prev.retain(|p, _| seen.contains(p));
        let mut v: Vec<ProcRow> = groups.into_values().collect();
        v.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal).then(b.ram.cmp(&a.ram)));
        let mut top: Vec<ProcRow> = v.iter().take(12).cloned().collect();
        let mut rest: Vec<ProcRow> = v.into_iter().skip(12).collect();
        rest.sort_by(|a, b| b.ram.cmp(&a.ram));
        top.extend(rest.into_iter().take(28));
        top
    }
}

/// Trims the working sets of the user's own apps that are not in front (EmptyWorkingSet). Returns the bytes released.
pub fn trim_idle() -> u64 {
    let mine = session_of(std::process::id()).unwrap_or(1);
    let fg = unsafe {
        let mut p = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut p));
        p
    };
    let mut freed = 0u64;
    for (pid, name) in processes() {
        if pid == fg || pid == std::process::id() || is_critical(&name) || session_of(pid) != Some(mine) {
            continue;
        }
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) else { continue };
            let before = working_set(h).map(|w| w.0).unwrap_or(0);
            if EmptyWorkingSet(h).is_ok() {
                let after = working_set(h).map(|w| w.0).unwrap_or(before);
                freed += before.saturating_sub(after);
            }
            let _ = CloseHandle(h);
        }
    }
    freed
}

/// Ends the given processes (all copies of one app). Refuses Windows' own processes and other users' sessions.
pub fn end_task(name: &str, pids: &[u32]) -> Result<u32, String> {
    if is_critical(name) {
        return Err(format!("{name} is part of Windows and is not ended."));
    }
    let mine = session_of(std::process::id()).unwrap_or(1);
    let mut n = 0;
    for &pid in pids {
        if session_of(pid) != Some(mine) {
            continue;
        }
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                if TerminateProcess(h, 1).is_ok() {
                    n += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    if n == 0 {
        Err(format!("{name} could not be ended (it may need administrator rights)."))
    } else {
        Ok(n)
    }
}

/// Memory use per exe path (lower case), for the startup impact estimate.
pub fn memory_by_exe() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (pid, _) in processes() {
        let Some(p) = exe_path(pid) else { continue };
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                if let Some((ws, _)) = working_set(h) {
                    *m.entry(p.to_ascii_lowercase()).or_insert(0) += ws;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    m
}

