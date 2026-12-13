//! Optimize: the data the settings app's Optimize page shows and the requests it makes. Pure data and logic (health score,
//! formatting); the Windows side lives in the daemon (`daemon/src/optimize`), which fills [`OptData`] and runs [`Cmd`]s.
//!
//! Rules every tool here follows: nothing runs until the user asks, anything that changes Windows is recorded first so it can
//! be undone (the daemon's undo journal), destructive steps (deleting files, ending apps) are confirmed with their size or
//! names, and Defender, the firewall, UAC, Windows Update's service and other services are never touched.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Overview,
    Apps,
    Startup,
    Cleanup,
    Disk,
    Tweaks,
    Privacy,
    Tools,
}

pub const TABS: [(Tab, &str); 8] = [
    (Tab::Overview, "Overview"),
    (Tab::Apps, "Apps"),
    (Tab::Startup, "Startup"),
    (Tab::Cleanup, "Cleanup"),
    (Tab::Disk, "Disk"),
    (Tab::Tweaks, "Tweaks"),
    (Tab::Privacy, "Privacy"),
    (Tab::Tools, "Tools"),
];

/// A request from the page to the daemon.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// The tab was opened for the first time (lazy load) or Refresh was pressed.
    Load(Tab),
    Boost,
    UndoBoost,
    UndoAll,
    RestorePoint,
    TrimRam,
    EndTask { name: String, pids: Vec<u32> },
    Startup { id: String, enable: bool },
    JunkScan,
    JunkClean(Vec<String>),
    Task { path: String, enable: bool },
    Tweak { key: String, on: bool },
    PowerPlan(String),
    UltimatePlan,
    VisualPerf(bool),
    DiskPick,
    DiskScan,
    DupScan,
    DupRecycle(usize),
    OpenPath(String),
    FlushDns,
    NetReset,
    Hibernate(bool),
    OpenUri(String),
    RestartExplorer,
}

#[derive(Clone, Debug, Default)]
pub struct Sys {
    pub cpu: f32,
    pub ram_used: u64,
    pub ram_total: u64,
    pub commit_used: u64,
    pub commit_total: u64,
    /// Standby list (cached, freeable) bytes; None when the counters can't be read.
    pub standby: Option<u64>,
    pub modified: Option<u64>,
    pub free_list: Option<u64>,
    pub disk_free: u64,
    pub disk_total: u64,
    pub uptime_s: u64,
    /// Bytes per second over all network adapters.
    pub net_rx: f64,
    pub net_tx: f64,
    pub processes: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ProcRow {
    /// Exe name ("chrome.exe"); processes with the same exe are one row.
    pub name: String,
    pub pids: Vec<u32>,
    pub cpu: f32,
    pub ram: u64,
    /// Read + write bytes per second (disk, network and device I/O together, as Windows counts it per process).
    pub io: f64,
    /// Part of Windows; End task is refused.
    pub critical: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StartupRow {
    pub id: String,
    pub name: String,
    pub command: String,
    /// "Registry (you)", "Registry (all users)", "Startup folder", ...
    pub source: String,
    pub enabled: bool,
    /// 0 unknown, 1 low, 2 medium, 3 high (estimated from the app's size and the memory it uses when it runs).
    pub impact: u8,
    /// Changing it needs administrator rights (an all-users entry).
    pub admin: bool,
    /// Danger OS itself.
    pub ours: bool,
}

#[derive(Clone, Debug, Default)]
pub struct JunkRow {
    pub key: String,
    pub label: String,
    pub desc: String,
    pub bytes: Option<u64>,
    pub files: u64,
    pub admin: bool,
    /// Why it can't be cleaned right now ("Close Chrome first").
    pub blocked: Option<String>,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TaskRow {
    pub path: String,
    pub name: String,
    pub author: String,
    pub enabled: bool,
    pub microsoft: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TweakRow {
    pub key: String,
    /// "tweaks" or "privacy"
    pub group: String,
    pub title: String,
    pub desc: String,
    /// Current state; None when it can't be read.
    pub on: Option<bool>,
    pub admin: bool,
    /// Takes effect after a restart (or an Explorer restart for the context menu).
    pub restart: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DupGroup {
    pub size: u64,
    pub files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct OptData {
    pub tab: Tab,
    pub loaded: Vec<Tab>,
    /// Operations running in the background ("Scanning…").
    pub busy: Vec<String>,
    /// Last result line: (text, is_error).
    pub note: Option<(String, bool)>,
    pub win11: bool,
    pub build: u32,
    pub sys: Option<Sys>,
    pub cpu_hist: Vec<f32>,
    pub ram_hist: Vec<f32>,
    pub procs: Vec<ProcRow>,
    pub startup: Vec<StartupRow>,
    pub junk: Vec<JunkRow>,
    pub junk_scanned: bool,
    pub tasks: Vec<TaskRow>,
    pub show_ms_tasks: bool,
    pub disk_root: String,
    pub disk_dirs: Vec<(String, u64)>,
    pub disk_files: Vec<(String, u64)>,
    pub disk_total: u64,
    pub dups: Vec<DupGroup>,
    pub dups_scanned: bool,
    pub plans: Vec<Plan>,
    pub visual_perf: Option<bool>,
    /// (hibernation on, hiberfil.sys size)
    pub hiber: Option<(bool, u64)>,
    pub tweaks: Vec<TweakRow>,
    pub boost_active: bool,
    pub undo_count: usize,
    /// Last RAM trim result in bytes.
    pub trimmed: Option<u64>,
}

impl Default for OptData {
    fn default() -> Self {
        OptData {
            tab: Tab::Overview,
            loaded: vec![],
            busy: vec![],
            note: None,
            win11: false,
            build: 0,
            sys: None,
            cpu_hist: vec![],
            ram_hist: vec![],
            procs: vec![],
            startup: vec![],
            junk: vec![],
            junk_scanned: false,
            tasks: vec![],
            show_ms_tasks: false,
            disk_root: String::new(),
            disk_dirs: vec![],
            disk_files: vec![],
            disk_total: 0,
            dups: vec![],
            dups_scanned: false,
            plans: vec![],
            visual_perf: None,
            hiber: None,
            tweaks: vec![],
            boost_active: false,
            undo_count: 0,
            trimmed: None,
        }
    }
}

impl OptData {
    pub fn push_hist(&mut self) {
        if let Some(s) = &self.sys {
            let ram = if s.ram_total > 0 { s.ram_used as f32 / s.ram_total as f32 * 100.0 } else { 0.0 };
            self.cpu_hist.push(s.cpu);
            self.ram_hist.push(ram);
            for h in [&mut self.cpu_hist, &mut self.ram_hist] {
                if h.len() > 60 {
                    let n = h.len() - 60;
                    h.drain(..n);
                }
            }
        }
    }

    pub fn is_busy(&self, what: &str) -> bool {
        self.busy.iter().any(|b| b == what)
    }

    pub fn junk_total(&self) -> u64 {
        self.junk.iter().filter_map(|j| j.bytes).sum()
    }

    pub fn junk_selected(&self) -> u64 {
        self.junk.iter().filter(|j| j.selected && j.blocked.is_none()).filter_map(|j| j.bytes).sum()
    }
}

/// One suggestion on the Overview: what, how bad (0 info, 1 worth doing, 2 important) and the tab that fixes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub text: String,
    pub severity: u8,
    pub tab: Tab,
}

/// The health score (0-100) from what has been measured so far, with the findings behind it. Pure.
pub fn health(d: &OptData) -> (u32, Vec<Finding>) {
    let mut score: i32 = 100;
    let mut out = vec![];
    if let Some(s) = &d.sys {
        if s.disk_total > 0 {
            let free = s.disk_free as f64 / s.disk_total as f64 * 100.0;
            let (pen, sev) = if free < 5.0 { (30, 2) } else if free < 10.0 { (18, 2) } else if free < 20.0 { (8, 1) } else { (0, 0) };
            if pen > 0 {
                score -= pen;
                out.push(Finding { text: format!("Only {} free on the system drive ({free:.0} %)", bytes(s.disk_free)), severity: sev, tab: Tab::Cleanup });
            }
        }
        if s.ram_total > 0 {
            let used = s.ram_used as f64 / s.ram_total as f64 * 100.0;
            if used > 90.0 {
                score -= 15;
                out.push(Finding { text: format!("Memory is {used:.0} % full"), severity: 2, tab: Tab::Apps });
            } else if used > 80.0 {
                score -= 7;
                out.push(Finding { text: format!("Memory is {used:.0} % full"), severity: 1, tab: Tab::Apps });
            }
        }
        let days = s.uptime_s / 86_400;
        if days >= 7 {
            score -= 6;
            out.push(Finding { text: format!("Not restarted for {days} days"), severity: 1, tab: Tab::Overview });
        }
    }
    if !d.startup.is_empty() {
        let on: Vec<&StartupRow> = d.startup.iter().filter(|s| s.enabled && !s.ours).collect();
        let heavy = on.iter().filter(|s| s.impact >= 3).count();
        if on.len() > 15 {
            score -= 12;
        } else if on.len() > 8 {
            score -= 6;
        }
        score -= (heavy as i32 * 3).min(12);
        if on.len() > 8 || heavy > 0 {
            let sev = if on.len() > 15 || heavy >= 3 { 2 } else { 1 };
            out.push(Finding { text: format!("{} apps start with Windows ({heavy} heavy)", on.len()), severity: sev, tab: Tab::Startup });
        }
    }
    if d.junk_scanned {
        let j = d.junk_total();
        if j > 5 << 30 {
            score -= 10;
            out.push(Finding { text: format!("{} of junk files can go", bytes(j)), severity: 2, tab: Tab::Cleanup });
        } else if j > 1 << 30 {
            score -= 5;
            out.push(Finding { text: format!("{} of junk files can go", bytes(j)), severity: 1, tab: Tab::Cleanup });
        }
    }
    if let Some(p) = d.plans.iter().find(|p| p.active) {
        if p.name.to_ascii_lowercase().contains("saver") {
            score -= 5;
            out.push(Finding { text: format!("Power plan is {}", p.name), severity: 1, tab: Tab::Tools });
        }
    }
    out.sort_by(|a, b| b.severity.cmp(&a.severity));
    (score.clamp(0, 100) as u32, out)
}

/// "1.4 GB", "820 MB", "12 KB".
pub fn bytes(n: u64) -> String {
    let f = n as f64;
    if f >= 1024.0 * 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} TB", f / (1024.0 * 1024.0 * 1024.0 * 1024.0))
    } else if f >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", f / (1024.0 * 1024.0 * 1024.0))
    } else if f >= 1024.0 * 1024.0 {
        format!("{:.0} MB", f / (1024.0 * 1024.0))
    } else if f >= 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else {
        format!("{n} B")
    }
}

/// "3.2 MB/s", "120 KB/s".
pub fn rate(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{bps:.0} B/s")
    }
}

/// "3 d 4 h", "5 h 12 min".
pub fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86_400, (s / 3600) % 24, (s / 60) % 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

pub fn impact_label(i: u8) -> &'static str {
    match i {
        3 => "High",
        2 => "Medium",
        1 => "Low",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(2048), "2 KB");
        assert_eq!(bytes(5 * 1024 * 1024), "5 MB");
        assert_eq!(bytes(3 * 1024 * 1024 * 1024 / 2), "1.5 GB");
        assert_eq!(rate(2.5 * 1024.0 * 1024.0), "2.5 MB/s");
        assert_eq!(uptime(90_061), "1 d 1 h");
        assert_eq!(uptime(3_720), "1 h 2 min");
    }

    #[test]
    fn health_starts_full_and_drops_for_findings() {
        let mut d = OptData::default();
        assert_eq!(health(&d).0, 100);
        d.sys = Some(Sys { disk_free: 3, disk_total: 100, ram_used: 95, ram_total: 100, uptime_s: 10 * 86_400, ..Default::default() });
        let (s, f) = health(&d);
        assert!(s <= 100 - 30 - 15 - 6, "{s}");
        assert_eq!(f[0].severity, 2);
        assert!(f.iter().any(|x| x.tab == Tab::Cleanup));
    }

    #[test]
    fn startup_load_counts_only_enabled_and_not_ours() {
        let mut d = OptData::default();
        for i in 0..10 {
            d.startup.push(StartupRow { id: i.to_string(), enabled: i < 9, impact: if i < 2 { 3 } else { 1 }, ..Default::default() });
        }
        d.startup.push(StartupRow { id: "us".into(), enabled: true, ours: true, impact: 3, ..Default::default() });
        let (s, f) = health(&d);
        assert_eq!(s, 100 - 6 - 6);
        assert!(f[0].text.starts_with("9 apps"));
    }

    #[test]
    fn history_is_capped() {
        let mut d = OptData { sys: Some(Sys { cpu: 5.0, ram_used: 1, ram_total: 2, ..Default::default() }), ..Default::default() };
        for _ in 0..100 {
            d.push_hist();
        }
        assert_eq!(d.cpu_hist.len(), 60);
        assert_eq!(d.ram_hist[0], 50.0);
    }
}
