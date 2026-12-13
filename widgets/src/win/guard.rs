//! CPU guard (v0.4.1, kept in v0.5; "paint" now counts layered renders) for DangerOS-Widgets.exe: per-feature counters (relaxed atomics), a watchdog
//! ticked every 10 s by a timer on the controller window, and backoff flags. The watchdog logs
//! only when something is abnormal (at most every 30 s) and names the hot path, so the next
//! widgets.log pinpoints a runaway loop. When the process itself is above 15% CPU and a counter
//! is running away, the matching feature is throttled or switched off.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

#[derive(Clone, Copy)]
pub enum C {
    Paint = 0,
    PaintThrottled,
    Invalidate,
    RtRecreate,
    PosChanging,
    PosChanged,
    ShadowMove,
    ZOrder,
    Reload,
    WatcherWake,
    Media,
    Timer,
    ShowFix,
    Log,
    /// Animation frames (v0.6 springs).
    Anim,
}
pub const N: usize = 15;
const NAMES: [&str; N] = [
    "paint",
    "paintThrottled",
    "invalidate",
    "rtRecreate",
    "posChanging",
    "posChanged",
    "shadowMove",
    "zorder",
    "reload",
    "watcherWake",
    "media",
    "timer",
    "showDesktopFix",
    "log",
    "animFrame",
];

static CTR: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];

#[inline]
pub fn count(c: C) {
    CTR[c as usize].fetch_add(1, Ordering::Relaxed);
}

/// Backoff: paint each widget at most every 250 ms (excess paints are deferred to a timer).
pub static THROTTLE_PAINT: AtomicBool = AtomicBool::new(false);
/// Backoff: stop enforcing z-order / moving shadows from WM_WINDOWPOS* (a fight with the shell).
pub static NO_ZORDER: AtomicBool = AtomicBool::new(false);
/// Backoff: ignore media events beyond one refresh per second.
pub static SLOW_MEDIA: AtomicBool = AtomicBool::new(false);
/// Backoff: animations jump straight to their end (an animation that never settles).
pub static NO_ANIM: AtomicBool = AtomicBool::new(false);

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

pub fn proc_cpu_100ns() -> u64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_ok() {
            ft(k) + ft(u)
        } else {
            0
        }
    }
}

pub fn ncpu() -> f64 {
    let mut si = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut si) };
    si.dwNumberOfProcessors.max(1) as f64
}

pub struct Watchdog {
    t0: Instant,
    cpu0: u64,
    prev: [u32; N],
    last_log: Option<Instant>,
    ncpu: f64,
    hot: u32,
    /// Process CPU % (whole machine) over the last tick, for the Performance readout.
    pub last_pct: f64,
}

impl Watchdog {
    pub fn new() -> Watchdog {
        let mut prev = [0u32; N];
        for (i, p) in prev.iter_mut().enumerate() {
            *p = CTR[i].load(Ordering::Relaxed);
        }
        Watchdog { t0: Instant::now(), cpu0: proc_cpu_100ns(), prev, last_log: None, ncpu: ncpu(), hot: 0, last_pct: 0.0 }
    }

    /// Call every ~10 s. Returns true when a backoff was newly applied.
    pub fn tick(&mut self, allow_backoff: bool) -> bool {
        let dt = self.t0.elapsed().as_secs_f64();
        if dt < 9.0 {
            return false;
        }
        let cpu = proc_cpu_100ns();
        let pct = (cpu.saturating_sub(self.cpu0)) as f64 / 1e7 / dt / self.ncpu * 100.0;
        self.last_pct = pct;
        let mut rate = [0f64; N];
        for (i, r) in rate.iter_mut().enumerate() {
            let v = CTR[i].load(Ordering::Relaxed);
            *r = v.wrapping_sub(self.prev[i]) as f64 / dt;
            self.prev[i] = v;
        }
        self.t0 = Instant::now();
        self.cpu0 = cpu;
        let r = |c: C| rate[c as usize];

        let paint_storm = r(C::Paint) > 20.0 || r(C::Invalidate) > 20.0 || r(C::RtRecreate) > 0.5;
        let pos_storm = r(C::PosChanging) > 20.0 || r(C::PosChanged) > 20.0 || r(C::ZOrder) > 5.0 || r(C::ShadowMove) > 20.0;
        let media_storm = r(C::Media) > 5.0;
        // a hover / add / remove animation lasts < 0.6 s; 25+ frames/s averaged over 10 s means
        // one is not settling
        let anim_storm = r(C::Anim) > 25.0;
        let other_storm = r(C::Reload) > 2.0 || r(C::WatcherWake) > 20.0 || r(C::Timer) > 10.0 || r(C::ShowFix) > 1.0;
        let any = paint_storm || pos_storm || media_storm || other_storm || anim_storm;
        let cpu_hot = pct > 15.0;
        self.hot = if cpu_hot { self.hot + 1 } else { 0 };

        if (any || cpu_hot) && self.last_log.map(|t| t.elapsed().as_secs() >= 30).unwrap_or(true) {
            self.last_log = Some(Instant::now());
            let mut s = format!("watchdog: widgets cpu {:.1}% (machine, {} cpus) over {:.1}s; per second:", pct, self.ncpu as u32, dt);
            for (i, v) in rate.iter().enumerate() {
                if *v >= 0.05 {
                    s.push_str(&format!(" {}={:.1}", NAMES[i], v));
                }
            }
            s.push_str(if any { "  <- hot path" } else { "  (counters normal)" });
            crate::win::log::write(&s);
        }
        if !cpu_hot || !any || !allow_backoff {
            return false;
        }
        let mut changed = false;
        if paint_storm && !THROTTLE_PAINT.swap(true, Ordering::Relaxed) {
            crate::win::log::write(&format!(
                "backoff: widget paints limited to 4/s per widget (paint {:.1}/s, invalidate {:.1}/s, rtRecreate {:.1}/s)",
                r(C::Paint),
                r(C::Invalidate),
                r(C::RtRecreate)
            ));
            changed = true;
        }
        if pos_storm && !NO_ZORDER.swap(true, Ordering::Relaxed) {
            crate::win::log::write(&format!(
                "backoff: z-order pinning and shadow moves disabled (posChanging {:.1}/s, posChanged {:.1}/s, zorder {:.1}/s)",
                r(C::PosChanging),
                r(C::PosChanged),
                r(C::ZOrder)
            ));
            changed = true;
        }
        if anim_storm && !NO_ANIM.swap(true, Ordering::Relaxed) {
            crate::win::log::write(&format!("backoff: animations switched off (animFrame {:.1}/s)", r(C::Anim)));
            changed = true;
        }
        if media_storm && !SLOW_MEDIA.swap(true, Ordering::Relaxed) {
            crate::win::log::write(&format!("backoff: media updates limited to 1/s (media {:.1}/s)", r(C::Media)));
            changed = true;
        }
        changed
    }
}
