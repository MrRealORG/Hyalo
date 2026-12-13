//! v0.4.1 CPU guard for DangerOS.exe (tray + settings window): per-feature counters, a watchdog
//! ticked every 10 s by a timer on the hidden daemon window, and backoff flags. Logs only when
//! something is abnormal (at most every 30 s), naming the hot path.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

#[derive(Clone, Copy)]
pub enum C {
    DirWake = 0,  // config-folder change notifications (the log files live there too)
    Broadcast,    // settings published + Explorer reload events signalled
    Paint,        // settings window WM_PAINT
    AnimFrame,    // animation timer frames
    Input,        // input events run through the UI
    Status,       // status refreshes (process enumeration)
    Stats,        // Performance page samples
    Log,
}
pub const N: usize = 8;
const NAMES: [&str; N] = ["dirWake", "broadcast", "settingsPaint", "animFrame", "input", "status", "stats", "log"];
static CTR: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];

#[inline]
pub fn count(c: C) {
    CTR[c as usize].fetch_add(1, Ordering::Relaxed);
}

/// Backoff: settings window animations off (snap to their end state).
pub static NO_ANIM: AtomicBool = AtomicBool::new(false);
/// Backoff: the config-folder watcher is throttled to 2 wake-ups per second.
pub static SLOW_WATCH: AtomicBool = AtomicBool::new(false);

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn proc_cpu() -> u64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_ok() {
            ft(k) + ft(u)
        } else {
            0
        }
    }
}

pub struct Watchdog {
    t0: Instant,
    cpu0: u64,
    prev: [u32; N],
    last_log: Option<Instant>,
    ncpu: f64,
}

impl Default for Watchdog {
    fn default() -> Self {
        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        let mut prev = [0u32; N];
        for (i, p) in prev.iter_mut().enumerate() {
            *p = CTR[i].load(Ordering::Relaxed);
        }
        Watchdog { t0: Instant::now(), cpu0: proc_cpu(), prev, last_log: None, ncpu: si.dwNumberOfProcessors.max(1) as f64 }
    }
}

impl Watchdog {
    pub fn tick(&mut self) {
        let dt = self.t0.elapsed().as_secs_f64();
        if dt < 9.0 {
            return;
        }
        let cpu = proc_cpu();
        let pct = cpu.saturating_sub(self.cpu0) as f64 / 1e7 / dt / self.ncpu * 100.0;
        let mut rate = [0f64; N];
        for (i, r) in rate.iter_mut().enumerate() {
            let v = CTR[i].load(Ordering::Relaxed);
            *r = v.wrapping_sub(self.prev[i]) as f64 / dt;
            self.prev[i] = v;
        }
        self.t0 = Instant::now();
        self.cpu0 = cpu;
        let r = |c: C| rate[c as usize];
        let anim_storm = r(C::AnimFrame) > 30.0 || r(C::Paint) > 30.0;
        let watch_storm = r(C::DirWake) > 10.0;
        let other_storm = r(C::Broadcast) > 25.0 || r(C::Status) > 2.0 || r(C::Stats) > 2.0;
        let any = anim_storm || watch_storm || other_storm;
        let hot = pct > 15.0;
        if (any || hot) && self.last_log.map(|t| t.elapsed().as_secs() >= 30).unwrap_or(true) {
            self.last_log = Some(Instant::now());
            let mut s = format!("watchdog: DangerOS.exe cpu {:.1}% (machine, {} cpus) over {:.1}s; per second:", pct, self.ncpu as u32, dt);
            for (i, v) in rate.iter().enumerate() {
                if *v >= 0.05 {
                    s.push_str(&format!(" {}={:.1}", NAMES[i], v));
                }
            }
            s.push_str(if any { "  <- hot path" } else { "  (counters normal)" });
            crate::log::write(&s);
        }
        if !hot {
            return;
        }
        if anim_storm && !NO_ANIM.swap(true, Ordering::Relaxed) {
            crate::log::write(&format!("backoff: settings window animations disabled (paint {:.1}/s, anim {:.1}/s)", r(C::Paint), r(C::AnimFrame)));
        }
        if watch_storm && !SLOW_WATCH.swap(true, Ordering::Relaxed) {
            crate::log::write(&format!("backoff: config-folder watcher limited to 2 wake-ups/s (dirWake {:.1}/s)", r(C::DirWake)));
        }
    }
}
