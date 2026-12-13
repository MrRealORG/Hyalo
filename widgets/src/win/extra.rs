//! v0.6 data sources, each started only while a widget that shows it exists:
//!   * Screen Time: foreground-window changes only (the WinEvent hook the engine already has)
//!     plus the minute tick; idle (no input for 5 min), locked and display-off time is not
//!     counted. Today's totals are kept in %APPDATA%\DangerOS\screentime.txt.
//!   * Clipboard history: AddClipboardFormatListener, text only, last 5, memory only, opt-in.
//!     Content marked "exclude from monitoring" / "not for history" (password managers) is
//!     skipped.
//!   * Recycle bin: SHQueryRecycleBinW (cheap), polled with the slow timer.
//!   * Brightness: DDC/CI (external monitors) or WMI (laptop panels) on a worker thread.
//!   * Clipboard writes, Win+S, the local UTC offset.

use crate::model::{AppUse, Recycle, ScreenTime};
use crate::{wlog, wlog_once};
use std::collections::HashMap;
use std::time::Instant;
use windows::core::{w, BSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CF_UNICODETEXT: u32 = 13;

// ---------------------------------------------------------------------------------------------
// Screen Time
// ---------------------------------------------------------------------------------------------

pub struct ScreenTimer {
    day: (i32, u32, u32),
    apps: HashMap<String, u32>,
    hours: [u32; 24],
    cur: Option<String>,
    since: Option<Instant>,
    names: HashMap<u32, String>,
    paused: bool,
    dirty_since_save: u32,
}

fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..n as usize]);
        Some(full.rsplit('\\').next().unwrap_or(&full).to_string())
    }
}

fn idle_secs() -> u32 {
    unsafe {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut li).as_bool() {
            let now = windows::Win32::System::SystemInformation::GetTickCount();
            return now.wrapping_sub(li.dwTime) / 1000;
        }
    }
    0
}

impl ScreenTimer {
    pub fn new(today: (i32, u32, u32)) -> ScreenTimer {
        let mut s = ScreenTimer { day: today, apps: HashMap::new(), hours: [0; 24], cur: None, since: None, names: HashMap::new(), paused: false, dirty_since_save: 0 };
        s.load();
        s
    }

    fn path() -> std::path::PathBuf {
        super::log::dir().join("screentime.txt")
    }

    fn load(&mut self) {
        let Ok(t) = std::fs::read_to_string(Self::path()) else { return };
        let mut lines = t.lines();
        let Some(day) = lines.next() else { return };
        if day.trim() != format!("{:04}-{:02}-{:02}", self.day.0, self.day.1, self.day.2) {
            return; // another day
        }
        if let Some(h) = lines.next() {
            for (i, v) in h.split(',').take(24).enumerate() {
                self.hours[i] = v.trim().parse().unwrap_or(0);
            }
        }
        for l in lines {
            if let Some((name, secs)) = l.rsplit_once('\t') {
                if let Ok(s) = secs.trim().parse::<u32>() {
                    self.apps.insert(name.to_string(), s);
                }
            }
        }
    }

    pub fn save(&mut self) {
        let mut out = format!("{:04}-{:02}-{:02}\n", self.day.0, self.day.1, self.day.2);
        out += &self.hours.iter().map(|h| h.to_string()).collect::<Vec<_>>().join(",");
        out.push('\n');
        for (k, v) in &self.apps {
            out += &format!("{}\t{}\n", k.replace(['\t', '\n'], " "), v);
        }
        let _ = std::fs::write(Self::path(), out);
        self.dirty_since_save = 0;
    }

    /// Adds the time since the last accounting to the current app (and hour).
    fn account(&mut self, hour: u32) {
        let now = Instant::now();
        if let (Some(app), Some(t0)) = (self.cur.clone(), self.since) {
            if !self.paused {
                let mut secs = now.duration_since(t0).as_secs() as u32;
                // away from the keyboard: count at most the first 5 minutes of the idle period
                let idle = idle_secs();
                if idle > 300 {
                    secs = secs.saturating_sub(idle - 300);
                }
                if secs > 0 {
                    *self.apps.entry(app).or_insert(0) += secs;
                    self.hours[hour.min(23) as usize] += secs;
                    self.dirty_since_save += secs;
                }
            }
        }
        self.since = Some(now);
    }

    fn roll_day(&mut self, today: (i32, u32, u32)) {
        if today != self.day {
            self.day = today;
            self.apps.clear();
            self.hours = [0; 24];
        }
    }

    /// Foreground window changed.
    pub fn foreground(&mut self, hwnd: HWND, today: (i32, u32, u32), hour: u32) {
        self.account(hour);
        self.roll_day(today);
        let cls = super::class_name(hwnd);
        if hwnd.is_invalid() || matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "DangerOSWidget" | "DangerOSEditChrome") {
            self.cur = None;
            return;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 {
            self.cur = None;
            return;
        }
        if !self.names.contains_key(&pid) {
            if self.names.len() > 512 {
                self.names.clear();
            }
            let n = process_name(pid).unwrap_or_else(|| "Other".into());
            self.names.insert(pid, n);
        }
        self.cur = self.names.get(&pid).cloned();
    }

    /// The minute tick: keeps totals moving while one app stays in front.
    pub fn tick(&mut self, today: (i32, u32, u32), hour: u32) {
        self.account(hour);
        self.roll_day(today);
        if self.dirty_since_save >= 300 {
            self.save();
        }
    }

    pub fn set_paused(&mut self, paused: bool, hour: u32) {
        if paused != self.paused {
            self.account(hour);
            self.paused = paused;
        }
    }

    pub fn snapshot(&self) -> ScreenTime {
        let mut apps: Vec<AppUse> = self.apps.iter().filter(|(_, s)| **s >= 60).map(|(n, s)| AppUse { name: n.clone(), secs: *s }).collect();
        apps.sort_by(|a, b| b.secs.cmp(&a.secs).then(a.name.cmp(&b.name)));
        apps.truncate(8);
        ScreenTime { total_s: self.apps.values().sum(), apps, hours: self.hours.to_vec() }
    }
}

// ---------------------------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------------------------

pub struct ClipHistory {
    pub items: Vec<String>,
    listening: bool,
    /// Sequence number of a write we made ourselves (not added to the history).
    own_seq: u32,
}

impl Default for ClipHistory {
    fn default() -> Self {
        ClipHistory { items: Vec::new(), listening: false, own_seq: 0 }
    }
}

fn read_clip_text(hwnd: HWND) -> Option<String> {
    unsafe {
        // password managers mark secrets with these formats; respect them
        let ex = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let hist = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if ex != 0 && IsClipboardFormatAvailable(ex).is_ok() {
            return None;
        }
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return None;
        }
        // the clipboard can be briefly held by the app that just wrote it
        let mut opened = false;
        for _ in 0..4 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !opened {
            return None;
        }
        let mut out = None;
        let mut allowed = true;
        if hist != 0 && IsClipboardFormatAvailable(hist).is_ok() {
            if let Ok(h) = GetClipboardData(hist) {
                let p = GlobalLock(HGLOBAL(h.0 as _)) as *const u32;
                if !p.is_null() {
                    allowed = *p != 0;
                    let _ = GlobalUnlock(HGLOBAL(h.0 as _));
                }
            }
        }
        if allowed {
            if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                let g = HGLOBAL(h.0 as _);
                let p = GlobalLock(g) as *const u16;
                if !p.is_null() {
                    let max = (GlobalSize(g) / 2).min(4096);
                    let mut n = 0usize;
                    while n < max && *p.add(n) != 0 {
                        n += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                    let _ = GlobalUnlock(g);
                    out = Some(s);
                }
            }
        }
        let _ = CloseClipboard();
        out
    }
}

/// Puts text on the clipboard. Returns the new clipboard sequence number (0 on failure).
pub fn set_clipboard_text(hwnd: HWND, s: &str) -> u32 {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return 0;
        }
        let _ = EmptyClipboard();
        let wv: Vec<u16> = s.encode_utf16().chain([0]).collect();
        let mut ok = false;
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, wv.len() * 2) {
            let p = GlobalLock(g) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wv.as_ptr(), p, wv.len());
                let _ = GlobalUnlock(g);
                ok = SetClipboardData(CF_UNICODETEXT, HANDLE(g.0)).is_ok();
            }
        }
        let _ = CloseClipboard();
        if ok {
            GetClipboardSequenceNumber()
        } else {
            0
        }
    }
}

impl ClipHistory {
    /// Starts / stops listening (only while a clipboard widget has capture on).
    pub fn listen(&mut self, hwnd: HWND, on: bool) {
        unsafe {
            if on && !self.listening {
                self.listening = AddClipboardFormatListener(hwnd).is_ok();
                wlog!("clipboard history: {}", if self.listening { "listening" } else { "listener failed" });
            } else if !on && self.listening {
                let _ = RemoveClipboardFormatListener(hwnd);
                self.listening = false;
                self.items.clear();
                wlog!("clipboard history: off (history cleared)");
            }
        }
    }

    /// WM_CLIPBOARDUPDATE. Returns true when the history changed.
    pub fn update(&mut self, hwnd: HWND) -> bool {
        if !self.listening {
            return false;
        }
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq != 0 && seq == self.own_seq {
            return false;
        }
        let Some(t) = read_clip_text(hwnd) else { return false };
        let t = t.trim().to_string();
        if t.is_empty() || self.items.first() == Some(&t) {
            return false;
        }
        self.items.retain(|x| x != &t);
        self.items.insert(0, t);
        self.items.truncate(5);
        true
    }

    pub fn copy(&mut self, hwnd: HWND, n: usize) {
        if let Some(t) = self.items.get(n).cloned() {
            self.own_seq = set_clipboard_text(hwnd, &t);
            // move it to the top, like Win+V
            self.items.remove(n);
            self.items.insert(0, t);
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

// ---------------------------------------------------------------------------------------------
// Recycle bin
// ---------------------------------------------------------------------------------------------

pub fn recycle() -> Recycle {
    unsafe {
        let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        match SHQueryRecycleBinW(PCWSTR::null(), &mut q) {
            Ok(()) => Recycle { ok: true, items: q.i64NumItems.max(0) as u64, bytes: q.i64Size.max(0) as u64 },
            Err(e) => {
                wlog_once!("recycle", "recycle bin query failed: {e}");
                Recycle::default()
            }
        }
    }
}

/// Empties the bin. Windows shows its own "Are you sure?" confirmation.
pub fn empty_recycle(owner: HWND) {
    unsafe {
        let _ = SHEmptyRecycleBinW(owner, PCWSTR::null(), 0);
    }
}

// ---------------------------------------------------------------------------------------------
// Misc
// ---------------------------------------------------------------------------------------------

/// Opens Windows Search (the same as pressing Win+S).
pub fn open_search() {
    unsafe {
        let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
        };
        let s = VIRTUAL_KEY(b'S' as u16);
        let inputs = [key(VK_LWIN, false), key(s, false), key(s, true), key(VK_LWIN, true)];
        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        if sent != inputs.len() as u32 {
            // fall back to the search URI
            let _ = super::widget::shell_open("search-ms:", None);
        }
    }
}

/// Local time minus UTC, in minutes.
pub fn utc_offset_min() -> i32 {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let m = |t: &windows::Win32::Foundation::SYSTEMTIME| crate::cal::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32) * 1440 + t.wHour as i64 * 60 + t.wMinute as i64;
    let d = (m(&l) - m(&u)) as i32;
    // round to 15 minutes (the two reads can straddle a minute)
    ((d as f32 / 15.0).round() * 15.0) as i32
}

// ---------------------------------------------------------------------------------------------
// Brightness (worker thread)
// ---------------------------------------------------------------------------------------------

pub enum BrightCmd {
    Read,
    Set(f32),
}

pub struct Brightness {
    tx: std::sync::mpsc::Sender<BrightCmd>,
}

/// Last reading: None = not supported (or not read yet).
pub static BRIGHT: std::sync::Mutex<Option<f32>> = std::sync::Mutex::new(None);

mod imp {
    use super::*;
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::System::Com::*;
    use windows::core::VARIANT;
    use windows::Win32::System::Wmi::*;

    pub struct Backend {
        ddc: Vec<PHYSICAL_MONITOR>,
        wmi: Option<IWbemServices>,
        tried_wmi: bool,
    }

    impl Backend {
        pub fn new() -> Backend {
            let mut ddc = Vec::new();
            unsafe {
                let hm = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
                let mut n = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(hm, &mut n).is_ok() && n > 0 {
                    let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
                    if GetPhysicalMonitorsFromHMONITOR(hm, &mut v).is_ok() {
                        ddc = v;
                    }
                }
            }
            Backend { ddc, wmi: None, tried_wmi: false }
        }

        fn ddc_read(&self) -> Option<f32> {
            for m in &self.ddc {
                let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
                if unsafe { GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) } != 0 && hi > lo {
                    return Some((cur - lo) as f32 / (hi - lo) as f32);
                }
            }
            None
        }

        fn ddc_set(&self, v: f32) -> bool {
            let mut ok = false;
            for m in &self.ddc {
                let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
                unsafe {
                    if GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) != 0 && hi > lo {
                        let t = lo + ((hi - lo) as f32 * v.clamp(0.0, 1.0)).round() as u32;
                        ok |= SetMonitorBrightness(m.hPhysicalMonitor, t) != 0;
                    }
                }
            }
            ok
        }

        fn wmi(&mut self) -> Option<IWbemServices> {
            if !self.tried_wmi {
                self.tried_wmi = true;
                self.wmi = unsafe {
                    (|| -> windows::core::Result<IWbemServices> {
                        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
                        let svc = loc.ConnectServer(&BSTR::from("root\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
                        CoSetProxyBlanket(&svc, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
                        Ok(svc)
                    })()
                    .map_err(|e| wlog_once!("wmi", "brightness: WMI unavailable: {e}"))
                    .ok()
                };
            }
            self.wmi.clone()
        }

        fn first(&mut self, class: &str) -> Option<IWbemClassObject> {
            let svc = self.wmi()?;
            unsafe {
                let en = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(format!("SELECT * FROM {class}")), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None).ok()?;
                let mut objs = [None];
                let mut n = 0u32;
                let _ = en.Next(WBEM_INFINITE, &mut objs, &mut n);
                if n == 0 {
                    return None;
                }
                objs[0].take()
            }
        }

        fn wmi_read(&mut self) -> Option<f32> {
            let obj = self.first("WmiMonitorBrightness")?;
            unsafe {
                let mut v = VARIANT::default();
                obj.Get(w!("CurrentBrightness"), 0, &mut v, None, None).ok()?;
                // CurrentBrightness is a uint8 (VT_UI1); VARIANT converts it through i32/u32
                let b: i64 = i32::try_from(&v).map(|x| x as i64).or_else(|_| u32::try_from(&v).map(|x| x as i64)).ok()?;
                Some(b.clamp(0, 100) as f32 / 100.0)
            }
        }

        fn wmi_set(&mut self, val: f32) -> bool {
            let Some(svc) = self.wmi() else { return false };
            let Some(inst) = self.first("WmiMonitorBrightnessMethods") else { return false };
            unsafe {
                let r = (|| -> windows::core::Result<()> {
                    let mut path = VARIANT::default();
                    inst.Get(w!("__PATH"), 0, &mut path, None, None)?;
                    let path = BSTR::try_from(&path)?;
                    let mut class: Option<IWbemClassObject> = None;
                    svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)?;
                    let class = class.ok_or(windows::core::Error::from(E_FAIL))?;
                    let mut in_def: Option<IWbemClassObject> = None;
                    class.GetMethod(w!("WmiSetBrightness"), 0, &mut in_def, std::ptr::null_mut())?;
                    let in_def = in_def.ok_or(windows::core::Error::from(E_FAIL))?;
                    let args = in_def.SpawnInstance(0)?;
                    let timeout = VARIANT::from(1i32);
                    let level = VARIANT::from((val.clamp(0.0, 1.0) * 100.0).round() as i32);
                    args.Put(w!("Timeout"), 0, &timeout, 0)?;
                    args.Put(w!("Brightness"), 0, &level, 0)?;
                    svc.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), WBEM_GENERIC_FLAG_TYPE(0), None, &args, None, None)?;
                    Ok(())
                })();
                if let Err(e) = &r {
                    wlog_once!("wmi_set", "brightness: WMI set failed: {e}");
                }
                r.is_ok()
            }
        }

        pub fn read(&mut self) -> Option<f32> {
            self.ddc_read().or_else(|| self.wmi_read())
        }

        pub fn set(&mut self, v: f32) {
            if !self.ddc_set(v) {
                self.wmi_set(v);
            }
        }
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            if !self.ddc.is_empty() {
                unsafe {
                    let _ = DestroyPhysicalMonitors(&self.ddc);
                }
            }
        }
    }
}

impl Brightness {
    /// Starts the worker. It posts `msg` to `hwnd` after every reading.
    pub fn start(hwnd: isize, msg: u32) -> Brightness {
        let (tx, rx) = std::sync::mpsc::channel::<BrightCmd>();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let mut be = imp::Backend::new();
            while let Ok(first) = rx.recv() {
                // coalesce: only the last Set of a burst matters (slider drags)
                let mut last_set = None;
                let mut want_read = false;
                for c in std::iter::once(first).chain(rx.try_iter()) {
                    match c {
                        BrightCmd::Set(v) => last_set = Some(v),
                        BrightCmd::Read => want_read = true,
                    }
                }
                if let Some(v) = last_set {
                    be.set(v);
                    if let Ok(mut g) = BRIGHT.lock() {
                        *g = Some(v);
                    }
                }
                if want_read {
                    let r = be.read();
                    if let Ok(mut g) = BRIGHT.lock() {
                        *g = r;
                    }
                }
                unsafe {
                    let _ = PostMessageW(HWND(hwnd as *mut _), msg, WPARAM(0), LPARAM(0));
                }
                // at most ~15 brightness changes a second while dragging
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        });
        Brightness { tx }
    }
    pub fn read(&self) {
        let _ = self.tx.send(BrightCmd::Read);
    }
    pub fn set(&self, v: f32) {
        let _ = self.tx.send(BrightCmd::Set(v));
    }
}
