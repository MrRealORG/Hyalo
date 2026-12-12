//! System data: CPU/RAM/disk (every 2 s, only while a System widget is visible), battery,
//! network throughput, drives, volume, dark mode and time zones. Each source is polled only
//! while a widget that shows it is visible and its monitor is not covered.

use crate::model::{Battery, Disk, NetInfo, Stats, Volume, ZoneTime, HIST};
use crate::wlog_once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

#[derive(Default)]
pub struct Sampler {
    last: Option<(u64, u64, u64)>,
    disk_tick: u32,
    disk: (f32, f32),
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn push_hist(h: &mut Vec<f32>, v: f32) {
    h.push(v);
    if h.len() > HIST {
        let n = h.len() - HIST;
        h.drain(..n);
    }
}

impl Sampler {
    pub fn sample(&mut self, prev: &Stats) -> Stats {
        let mut s = prev.clone();
        unsafe {
            let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let cur = (ft(i), ft(k), ft(u));
                if let Some(l) = self.last {
                    let di = cur.0.saturating_sub(l.0) as f64;
                    let dk = cur.1.saturating_sub(l.1) as f64; // kernel includes idle
                    let du = cur.2.saturating_sub(l.2) as f64;
                    let total = dk + du;
                    if total > 0.0 {
                        s.cpu = (1.0 - di / total).clamp(0.0, 1.0) as f32;
                    }
                }
                self.last = Some(cur);
            }
            let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() && m.ullTotalPhys > 0 {
                let used = m.ullTotalPhys - m.ullAvailPhys;
                s.ram = used as f32 / m.ullTotalPhys as f32;
                s.ram_used_gb = used as f32 / 1073741824.0;
                s.ram_total_gb = m.ullTotalPhys as f32 / 1073741824.0;
            }
            // Disk usage changes slowly: every 15th sample (30 s).
            if self.disk_tick % 15 == 0 {
                let (mut free, mut total, mut tfree) = (0u64, 0u64, 0u64);
                if GetDiskFreeSpaceExW(w!("C:\\"), Some(&mut free), Some(&mut total), Some(&mut tfree)).is_ok() && total > 0 {
                    self.disk = (1.0 - tfree as f32 / total as f32, free as f32 / 1e9);
                }
            }
            self.disk_tick = self.disk_tick.wrapping_add(1);
            s.disk = self.disk.0;
            s.disk_free_gb = self.disk.1;
            s.uptime_h = GetTickCount64() as f32 / 3.6e6;
        }
        push_hist(&mut s.cpu_hist, s.cpu);
        push_hist(&mut s.ram_hist, s.ram);
        s
    }
}

pub fn battery() -> Battery {
    unsafe {
        let mut p = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut p).is_err() {
            return Battery::default();
        }
        // BatteryFlag 128 = no system battery, 255 = unknown
        let present = p.BatteryFlag != 128 && p.BatteryFlag != 255 && p.BatteryLifePercent <= 100;
        Battery {
            present,
            pct: if present { p.BatteryLifePercent as f32 / 100.0 } else { 1.0 },
            charging: present && (p.BatteryFlag & 8) != 0,
            plugged: p.ACLineStatus == 1,
            mins_left: if present && p.BatteryLifeTime != u32::MAX && p.ACLineStatus != 1 { Some(p.BatteryLifeTime / 60) } else { None },
            saver: p.SystemStatusFlag == 1,
        }
    }
}

#[derive(Default)]
pub struct NetSampler {
    last: Option<(std::time::Instant, u64, u64)>,
    start: Option<(u64, u64)>,
}

impl NetSampler {
    pub fn sample(&mut self, prev: &NetInfo) -> NetInfo {
        let mut n = prev.clone();
        let (mut rx, mut tx) = (0u64, 0u64);
        let mut best: (u64, String) = (0, String::new());
        unsafe {
            let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_err() || t.is_null() {
                wlog_once!("iftable", "network: GetIfTable2 failed");
                return n;
            }
            let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                let hardware = flags & 1 != 0;
                let filter = flags & 2 != 0;
                let up = r.OperStatus.0 == 1;
                if !hardware || filter || !up || r.Type == 24 {
                    continue;
                }
                rx += r.InOctets;
                tx += r.OutOctets;
                let traffic = r.InOctets + r.OutOctets;
                if traffic >= best.0 {
                    let alias = &r.Alias;
                    let len = alias.iter().position(|&c| c == 0).unwrap_or(alias.len());
                    best = (traffic, String::from_utf16_lossy(&alias[..len]));
                }
            }
            FreeMibTable(t as *const _);
        }
        let now = std::time::Instant::now();
        if let Some((t0, r0, x0)) = self.last {
            let dt = now.duration_since(t0).as_secs_f64().max(0.2);
            n.down_bps = rx.saturating_sub(r0) as f64 / dt;
            n.up_bps = tx.saturating_sub(x0) as f64 / dt;
            push_hist(&mut n.down_hist, n.down_bps as f32);
            push_hist(&mut n.up_hist, n.up_bps as f32);
        }
        let start = *self.start.get_or_insert((rx, tx));
        n.session_down = rx.saturating_sub(start.0);
        n.session_up = tx.saturating_sub(start.1);
        n.name = best.1;
        n.ok = true;
        self.last = Some((now, rx, tx));
        n
    }
}

pub fn disks() -> Vec<Disk> {
    let mut v = Vec::new();
    unsafe {
        let mask = GetLogicalDrives();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = format!("{}:", (b'A' + i as u8) as char);
            let root: Vec<u16> = format!("{letter}\\").encode_utf16().chain([0]).collect();
            if GetDriveTypeW(PCWSTR(root.as_ptr())) != 3 {
                continue; // DRIVE_FIXED only
            }
            let (mut free, mut total, mut tfree) = (0u64, 0u64, 0u64);
            if GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), Some(&mut tfree)).is_err() || total == 0 {
                continue;
            }
            let mut name = [0u16; 64];
            let _ = GetVolumeInformationW(PCWSTR(root.as_ptr()), Some(&mut name), None, None, None, None);
            let n = name.iter().position(|&c| c == 0).unwrap_or(0);
            v.push(Disk { letter, label: String::from_utf16_lossy(&name[..n]), total_gb: total as f32 / 1e9, free_gb: free as f32 / 1e9 });
        }
    }
    v
}

// --- volume (Core Audio), created lazily when a Quick Toggles widget exists ------------------

pub struct Audio {
    ep: Option<IAudioEndpointVolume>,
}

impl Audio {
    pub fn new() -> Audio {
        let ep = unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eMultimedia))
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
                .map_err(|e| wlog_once!("audio", "volume: Core Audio unavailable: {e}"))
                .ok()
        };
        Audio { ep }
    }
    pub fn read(&self) -> Volume {
        let Some(ep) = &self.ep else { return Volume::default() };
        unsafe {
            Volume { ok: true, level: ep.GetMasterVolumeLevelScalar().unwrap_or(0.0), muted: ep.GetMute().map(|b| b.as_bool()).unwrap_or(false) }
        }
    }
    pub fn set_level(&self, v: f32) {
        if let Some(ep) = &self.ep {
            unsafe {
                let _ = ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
                if v > 0.0 {
                    let _ = ep.SetMute(false, std::ptr::null());
                }
            }
        }
    }
    pub fn toggle_mute(&self) {
        if let Some(ep) = &self.ep {
            unsafe {
                let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = ep.SetMute(!m, std::ptr::null());
            }
        }
    }
}

// --- dark mode -------------------------------------------------------------------------------

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub fn apps_light_theme() -> bool {
    unsafe {
        let mut v: u32 = 0;
        let mut sz = 4u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, PERSONALIZE, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz));
        r.is_ok() && v != 0
    }
}

/// Switches Windows between dark and light mode (apps and system), like Settings does.
pub fn set_dark_mode(dark: bool) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PERSONALIZE, 0, KEY_SET_VALUE, &mut key).is_ok() {
            let v: u32 = if dark { 0 } else { 1 };
            let bytes = v.to_le_bytes();
            let _ = RegSetValueExW(key, w!("AppsUseLightTheme"), 0, REG_DWORD, Some(&bytes));
            let _ = RegSetValueExW(key, w!("SystemUsesLightTheme"), 0, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(key);
        }
        let s: Vec<u16> = "ImmersiveColorSet".encode_utf16().chain([0]).collect();
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
    }
}

// --- time zones ------------------------------------------------------------------------------

pub struct Zones {
    list: Vec<DYNAMIC_TIME_ZONE_INFORMATION>,
}

fn wstr(a: &[u16]) -> String {
    let n = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    String::from_utf16_lossy(&a[..n])
}

impl Zones {
    pub fn load() -> Zones {
        let mut list = Vec::new();
        unsafe {
            for i in 0..400u32 {
                let mut d = DYNAMIC_TIME_ZONE_INFORMATION::default();
                if EnumDynamicTimeZoneInformation(i, &mut d) != 0 {
                    break;
                }
                list.push(d);
            }
        }
        Zones { list }
    }

    fn find(&self, id: &str) -> Option<&DYNAMIC_TIME_ZONE_INFORMATION> {
        let id = id.trim().to_ascii_lowercase();
        self.list.iter().find(|d| wstr(&d.TimeZoneKeyName).to_ascii_lowercase() == id).or_else(|| self.list.iter().find(|d| wstr(&d.StandardName).to_ascii_lowercase() == id))
    }

    /// Local wall-clock times for each (name, tz id) now. An empty or unknown id = local.
    pub fn times(&self, zones: &[crate::model::Zone]) -> Vec<ZoneTime> {
        use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
        let utc = unsafe { GetSystemTime() };
        let local = unsafe { GetLocalTime() };
        let lmin = crate::cal::days_from_civil(local.wYear as i32, local.wMonth as u32, local.wDay as u32) * 1440 + local.wHour as i64 * 60 + local.wMinute as i64;
        zones
            .iter()
            .map(|z| {
                let t = match self.find(&z.tz).filter(|_| !z.tz.trim().is_empty()) {
                    Some(d) => {
                        let mut out = Default::default();
                        if unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(d), &utc, &mut out) }.is_ok() {
                            out
                        } else {
                            local
                        }
                    }
                    None => local,
                };
                let zmin = crate::cal::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32) * 1440 + t.wHour as i64 * 60 + t.wMinute as i64;
                let diff = (zmin - lmin) as i32;
                let day_delta = crate::cal::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32) - crate::cal::days_from_civil(local.wYear as i32, local.wMonth as u32, local.wDay as u32);
                ZoneTime { name: z.name.clone(), hour: t.wHour as u32, minute: t.wMinute as u32, diff_min: diff, day_delta: day_delta as i32, abbrev: String::new() }
            })
            .collect()
    }
}
