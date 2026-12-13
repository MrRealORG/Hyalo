//! The Optimize page: a tab strip (Overview, Apps, Startup, Cleanup, Disk, Tweaks, Privacy, Tools) over the data the daemon
//! fills in. A tab asks for its data the first time it is shown (lazy), and the live numbers are only sampled while the page
//! is on screen.

use super::{Action, App, Out, H, TOP};
use crate::core::{hid, hidx, Ui};
use crate::gfx::{Col, Weight};
use crate::icons::Icon;
use crate::optimize::{self, bytes, health, impact_label, rate, uptime, Cmd, Tab, TABS};

fn cmd(app: &mut App, c: Cmd) {
    app.out.push(Out::Action(Action::Opt(c)));
}

/// True when a row at y..y+h is on screen (rows outside are laid out but not drawn).
fn visible(y: f32, h: f32) -> bool {
    y + h > TOP - 4.0 && y < H + 4.0
}

impl App {
    pub(super) fn page_optimize(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(
            ui,
            x,
            y,
            w,
            "Optimize",
            "Make Windows faster and lighter. Every change is recorded first, so Undo puts it back; nothing is deleted or ended without asking.",
        );

        // tab chips (two rows when narrow)
        let mut cx = x;
        let mut cy = y;
        for (i, (tab, label)) in TABS.iter().enumerate() {
            let tw = ui.cv.text_w(12.5, Weight::Semibold, label) + 26.0;
            if cx + tw > x + w {
                cx = x;
                cy += 38.0;
            }
            let (c, bw) = ui.chip(hidx("opt-tab", i), cx, cy, label, None, self.opt.tab == *tab);
            if c {
                self.opt.tab = *tab;
                self.set_scroll(0.0);
            }
            cx += bw + 8.0;
        }
        y = cy + 46.0;

        // lazy load: the first time a tab is shown it asks for its data
        let tab = self.opt.tab;
        if !self.opt.loaded.contains(&tab) {
            self.opt.loaded.push(tab);
            cmd(self, Cmd::Load(tab));
        }

        // status line (busy / last result)
        if !self.opt.busy.is_empty() || self.opt.note.is_some() {
            let (txt, col) = if let Some(b) = self.opt.busy.first() {
                (format!("{b}…"), th.accent.lerp(Col::white(1.0), 0.35))
            } else {
                let (t, err) = self.opt.note.clone().unwrap_or_default();
                (t, if err { th.danger } else { th.text2 })
            };
            ui.cv.fill_rrect(x, y, w, 34.0, 10.0, Col::white(0.04));
            ui.cv.fill_circle(x + 16.0, y + 17.0, 3.5, col);
            ui.cv.text_fit(x + 28.0, y + 8.0, 12.5, Weight::Regular, col, &txt, w - 44.0);
            y += 46.0;
        }

        match tab {
            Tab::Overview => self.opt_overview(ui, x, y, w),
            Tab::Apps => self.opt_apps(ui, x, y, w),
            Tab::Startup => self.opt_startup(ui, x, y, w),
            Tab::Cleanup => self.opt_cleanup(ui, x, y, w),
            Tab::Disk => self.opt_disk(ui, x, y, w),
            Tab::Tweaks => self.opt_tweaks(ui, x, y, w, "tweaks"),
            Tab::Privacy => self.opt_tweaks(ui, x, y, w, "privacy"),
            Tab::Tools => self.opt_tools(ui, x, y, w),
        }
    }

    fn opt_refresh(&mut self, ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, tab: Tab) {
        let bw = ui.cv.text_w(13.0, Weight::Semibold, "Refresh") + 34.0 + 22.0;
        let (c, _) = ui.button(hid(id), x + w - bw, y, "Refresh", Some(Icon::Refresh), false);
        if c {
            cmd(self, Cmd::Load(tab));
        }
    }

    // ------------------------------------------------------------------------------------------
    fn opt_overview(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        let (score, findings) = health(&self.opt);
        // hero: score ring + boost
        let hh = 150.0;
        ui.card(x, y, w, hh);
        let (rcx, rcy, rr) = (x + 78.0, y + hh / 2.0, 50.0);
        let t = ui.spring(hid("opt-score"), score as f32 / 100.0, 2.6, 1.0).clamp(0.0, 1.0);
        let col = if score >= 80 { th.accent.lerp(Col::white(1.0), 0.25) } else if score >= 60 { th.warn } else { th.danger };
        ui.cv.stroke_circle(rcx, rcy, rr, 9.0, Col::white(0.08));
        ui.cv.arc(rcx, rcy, rr, -90.0, -90.0 + 360.0 * t, 9.0, col);
        let s = format!("{score}");
        let sw = ui.cv.text_w(30.0, Weight::Semibold, &s);
        ui.cv.text(rcx - sw / 2.0, rcy - 22.0, 30.0, Weight::Semibold, th.text, &s);
        let lw = ui.cv.text_w(11.0, Weight::Regular, "health");
        ui.cv.text(rcx - lw / 2.0, rcy + 14.0, 11.0, Weight::Regular, th.text3, "health");
        let tx = x + 158.0;
        let headline = if self.opt.boost_active {
            "Boost is on"
        } else if score >= 85 {
            "This PC is in good shape"
        } else if score >= 60 {
            "A few things slow this PC down"
        } else {
            "This PC needs attention"
        };
        ui.cv.text(tx, y + 24.0, 18.0, Weight::Semibold, th.text, headline);
        let sub = if self.opt.boost_active {
            "High-performance power plan, lean visuals, Game Mode and lighter startup. Undo Boost puts every one back."
        } else {
            "Boost switches to a high-performance power plan, lean visuals and Game Mode, and turns off heavy startup apps. One click undoes it."
        };
        ui.cv.text_wrap(tx, y + 54.0, 12.5, Weight::Regular, th.text2, sub, w - 180.0, 18.0);
        let by = y + hh - 52.0;
        if self.opt.boost_active {
            let (c, bw) = ui.button_ex(hid("opt-unboost"), tx, by, "Undo Boost", Some(Icon::Refresh), 0);
            if c {
                cmd(self, Cmd::UndoBoost);
            }
            let _ = bw;
        } else {
            let (c, bw) = ui.button_ex(hid("opt-boost"), tx, by, "Boost", Some(Icon::Sparkle), 1);
            if c {
                cmd(self, Cmd::Boost);
            }
            let (c2, _) = ui.button(hid("opt-rp"), tx + bw + 10.0, by, "Create restore point", Some(Icon::Check), false);
            if c2 {
                cmd(self, Cmd::RestorePoint);
            }
        }
        y += hh + 16.0;

        // live tiles
        if let Some(s) = self.opt.sys.clone() {
            let tw = (w - 24.0) / 4.0;
            let ram_pct = if s.ram_total > 0 { s.ram_used as f32 / s.ram_total as f32 * 100.0 } else { 0.0 };
            let disk_pct = if s.disk_total > 0 { (s.disk_total - s.disk_free) as f32 / s.disk_total as f32 * 100.0 } else { 0.0 };
            let tiles: [(&str, String, String, f32, Option<Vec<f32>>); 4] = [
                ("CPU", format!("{:.0} %", s.cpu), format!("{} processes", s.processes), s.cpu, Some(self.opt.cpu_hist.clone())),
                ("Memory", format!("{:.0} %", ram_pct), format!("{} of {}", bytes(s.ram_used), bytes(s.ram_total)), ram_pct, Some(self.opt.ram_hist.clone())),
                ("System drive", format!("{:.0} %", disk_pct), format!("{} free", bytes(s.disk_free)), disk_pct, None),
                ("Network", rate(s.net_rx + s.net_tx), format!("↓ {}  ↑ {}", rate(s.net_rx), rate(s.net_tx)), 0.0, None),
            ];
            for (i, (label, big, small, pct, hist)) in tiles.iter().enumerate() {
                let tx = x + i as f32 * (tw + 8.0);
                ui.card(tx, y, tw, 104.0);
                ui.cv.text(tx + 14.0, y + 12.0, 11.5, Weight::Semibold, th.text3, label);
                ui.cv.text(tx + 14.0, y + 30.0, 20.0, Weight::Semibold, th.text, big);
                ui.cv.text_fit(tx + 14.0, y + 60.0, 11.0, Weight::Regular, th.text2, small, tw - 28.0);
                if let Some(h) = hist {
                    spark(ui, tx + 14.0, y + 80.0, tw - 28.0, 14.0, h, th.accent);
                } else if *pct > 0.0 {
                    ui.cv.fill_rrect(tx + 14.0, y + 86.0, tw - 28.0, 5.0, 2.5, Col::white(0.1));
                    let c = if *pct > 90.0 { th.danger } else if *pct > 80.0 { th.warn } else { th.accent };
                    ui.cv.fill_rrect(tx + 14.0, y + 86.0, ((tw - 28.0) * pct / 100.0).max(5.0), 5.0, 2.5, c);
                }
            }
            y += 116.0;
            let up = format!("Up for {}", uptime(s.uptime_s));
            let mem = match s.standby {
                Some(sb) => format!("{up} · {} cached (standby), Windows frees it when apps need it", bytes(sb)),
                None => up,
            };
            ui.cv.text_fit(x + 4.0, y, 12.0, Weight::Regular, th.text3, &mem, w - 8.0);
            y += 30.0;
        } else {
            ui.cv.text(x + 4.0, y, 13.0, Weight::Regular, th.text2, "Measuring…");
            y += 30.0;
        }

        // findings
        y = self.section(ui, x, y, "Suggestions");
        if findings.is_empty() {
            ui.card(x, y, w, 56.0);
            let t = if self.opt.startup.is_empty() || !self.opt.junk_scanned {
                "Open Startup and Cleanup once to include them in the score."
            } else {
                "Nothing to fix right now."
            };
            ui.cv.text(x + 20.0, y + 18.0, 13.0, Weight::Regular, th.text2, t);
            y += 72.0;
        } else {
            let ch = findings.len() as f32 * 52.0;
            ui.card(x, y, w, ch);
            for (i, f) in findings.iter().enumerate() {
                let ry = y + i as f32 * 52.0;
                if i > 0 {
                    ui.divider(x + 20.0, ry, w - 40.0);
                }
                let c = match f.severity {
                    2 => th.danger,
                    1 => th.warn,
                    _ => th.text3,
                };
                ui.cv.fill_circle(x + 24.0, ry + 26.0, 4.0, c);
                ui.cv.text_fit(x + 40.0, ry + 16.0, 13.0, Weight::Regular, th.text, &f.text, w - 170.0);
                let label = TABS.iter().find(|t| t.0 == f.tab).map(|t| t.1).unwrap_or("Open");
                let lbl = format!("Open {label}");
                let bw = ui.cv.text_w(13.0, Weight::Semibold, &lbl) + 34.0;
                let (c2, _) = ui.button(hidx("opt-fix", i), x + w - 16.0 - bw, ry + 9.0, &lbl, None, false);
                if c2 {
                    self.opt.tab = f.tab;
                    self.set_scroll(0.0);
                }
            }
            y += ch + 16.0;
        }

        // undo
        y = self.section(ui, x + 0.0, y + 4.0, "Undo");
        ui.card(x, y, w, 64.0);
        let n = self.opt.undo_count;
        let t = if n == 0 { "Nothing to undo. Changes made here are recorded so they can be put back.".to_string() } else { format!("{n} recorded change{} can be put back.", if n == 1 { "" } else { "s" }) };
        ui.cv.text_fit(x + 20.0, y + 22.0, 13.0, Weight::Regular, th.text2, &t, w - 200.0);
        let was = ui.enabled;
        ui.enabled = n > 0;
        let bw = ui.cv.text_w(13.0, Weight::Semibold, "Undo all") + 34.0 + 22.0;
        let (c, _) = ui.button_ex(hid("opt-undoall"), x + w - 16.0 - bw, y + 15.0, "Undo all", Some(Icon::Refresh), 2);
        ui.enabled = was;
        if c && n > 0 {
            cmd(self, Cmd::UndoAll);
        }
        y + 80.0
    }

    // ------------------------------------------------------------------------------------------
    fn opt_apps(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        // memory card
        if let Some(s) = self.opt.sys.clone() {
            ui.card(x, y, w, 96.0);
            ui.cv.text(x + 20.0, y + 16.0, 14.0, Weight::Semibold, th.text, "Memory");
            let line = format!(
                "In use {} of {} · committed {} of {}",
                bytes(s.ram_used),
                bytes(s.ram_total),
                bytes(s.commit_used),
                bytes(s.commit_total)
            );
            ui.cv.text_fit(x + 20.0, y + 40.0, 12.0, Weight::Regular, th.text2, &line, w - 210.0);
            let l2 = match (s.standby, s.modified, s.free_list) {
                (Some(sb), m, f) => format!(
                    "Standby (cache) {} · modified {} · free {}",
                    bytes(sb),
                    m.map(bytes).unwrap_or_else(|| "–".into()),
                    f.map(bytes).unwrap_or_else(|| "–".into())
                ),
                _ => "Standby list: not available".into(),
            };
            ui.cv.text_fit(x + 20.0, y + 60.0, 12.0, Weight::Regular, th.text3, &l2, w - 210.0);
            let bw = ui.cv.text_w(13.0, Weight::Semibold, "Trim idle apps") + 34.0 + 22.0;
            let (c, _) = ui.button_ex(hid("opt-trim"), x + w - 16.0 - bw, y + 16.0, "Trim idle apps", Some(Icon::Sparkle), 1);
            if c {
                cmd(self, Cmd::TrimRam);
            }
            if let Some(t) = self.opt.trimmed {
                let s = format!("Last trim freed {}", bytes(t));
                let sw = ui.cv.text_w(11.5, Weight::Regular, &s);
                ui.cv.text(x + w - 16.0 - sw, y + 60.0, 11.5, Weight::Regular, th.text3, &s);
            }
            y += 108.0;
        }
        let h = ui.cv.text_wrap(
            x + 4.0,
            y,
            12.0,
            Weight::Regular,
            th.text3,
            "Trim asks your own apps that are not in front to hand back memory they are not using. It is safe: they read it back if they need it.",
            w - 8.0,
            17.0,
        );
        y += h + 14.0;

        // process table
        let head_y = y;
        ui.cv.text(x + 4.0, head_y, 12.5, Weight::Semibold, th.text2, "Apps and processes (live)");
        y += 26.0;
        let n = self.opt.procs.len();
        let rh = 46.0;
        let ch = (n.max(1) as f32) * rh + 34.0;
        ui.card(x, y, w, ch);
        let cols = [("Name", 20.0), ("CPU", w - 330.0), ("Memory", w - 250.0), ("I/O", w - 160.0)];
        for (l, cx) in cols {
            ui.cv.text(x + cx, y + 10.0, 11.5, Weight::Semibold, th.text3, l);
        }
        let mut ry = y + 34.0;
        if n == 0 {
            ui.cv.text(x + 20.0, ry + 12.0, 13.0, Weight::Regular, th.text2, "Measuring…");
        }
        let rows = self.opt.procs.clone();
        for (i, p) in rows.iter().enumerate() {
            if visible(ry, rh) {
                ui.divider(x + 16.0, ry, w - 32.0);
                let label = if p.pids.len() > 1 { format!("{}  ×{}", p.name, p.pids.len()) } else { p.name.clone() };
                ui.cv.text_fit(x + 20.0, ry + 14.0, 13.0, Weight::Regular, th.text, &label, w - 370.0);
                let cc = if p.cpu >= 25.0 { th.danger } else if p.cpu >= 8.0 { th.warn } else { th.text2 };
                ui.cv.text(x + w - 330.0, ry + 14.0, 13.0, Weight::Semibold, cc, &format!("{:.1} %", p.cpu));
                ui.cv.text(x + w - 250.0, ry + 14.0, 13.0, Weight::Regular, th.text2, &bytes(p.ram));
                ui.cv.text(x + w - 160.0, ry + 14.0, 13.0, Weight::Regular, th.text2, &rate(p.io));
                if !p.critical {
                    if ui.icon_button(hidx("opt-kill", i), x + w - 52.0, ry + 8.0, 30.0, Icon::Close, true) {
                        cmd(self, Cmd::EndTask { name: p.name.clone(), pids: p.pids.clone() });
                    }
                }
            }
            ry += rh;
        }
        y + ch + 16.0
    }

    // ------------------------------------------------------------------------------------------
    fn opt_startup(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        let on = self.opt.startup.iter().filter(|s| s.enabled).count();
        let sum = format!("{on} of {} start with Windows. Turning one off only stops it starting by itself; it is not removed.", self.opt.startup.len());
        ui.cv.text_wrap(x + 4.0, y, 12.5, Weight::Regular, th.text2, &sum, w - 140.0, 18.0);
        self.opt_refresh(ui, "opt-st-ref", x, y - 4.0, w, Tab::Startup);
        y += 50.0;
        let rows = self.opt.startup.clone();
        if rows.is_empty() {
            ui.card(x, y, w, 56.0);
            ui.cv.text(x + 20.0, y + 18.0, 13.0, Weight::Regular, th.text2, if self.opt.is_busy("Reading startup apps") { "Reading…" } else { "No startup apps found." });
            return y + 72.0;
        }
        let rh = 64.0;
        let ch = rows.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (i, s) in rows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            if !visible(ry, rh) {
                continue;
            }
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            ui.cv.text_fit(x + 20.0, ry + 12.0, 13.5, Weight::Regular, th.text, &s.name, w - 260.0);
            let desc = format!("{} · {}", s.source, s.command);
            ui.cv.text_fit(x + 20.0, ry + 34.0, 11.5, Weight::Regular, th.text3, &desc, w - 260.0);
            // impact pill
            let lbl = impact_label(s.impact);
            let pc = match s.impact {
                3 => th.danger,
                2 => th.warn,
                1 => th.accent.lerp(Col::white(1.0), 0.3),
                _ => th.text3,
            };
            let pw = ui.cv.text_w(11.0, Weight::Semibold, lbl) + 18.0;
            let px = x + w - 96.0 - pw;
            ui.cv.fill_rrect(px, ry + 21.0, pw, 22.0, 11.0, pc.a(0.16));
            ui.cv.text(px + 9.0, ry + 24.5, 11.0, Weight::Semibold, pc, lbl);
            if s.admin {
                ui.cv.text(px - 46.0, ry + 25.0, 10.5, Weight::Regular, th.text3, "admin");
            }
            if let Some(v) = ui.toggle(hidx("opt-st", i), x + w - 20.0 - 44.0, ry + rh / 2.0, s.enabled) {
                cmd(self, Cmd::Startup { id: s.id.clone(), enable: v });
                if let Some(r) = self.opt.startup.get_mut(i) {
                    r.enabled = v;
                }
            }
        }
        let ny = y + ch + 16.0;
        self.opt_tasks(ui, x, ny, w)
    }

    fn opt_tasks(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        y = self.section(ui, x, y + 6.0, "Scheduled tasks");
        let (ny, r) = self.toggle_row(ui, "opt-ms-tasks", x, y, w, "Show Windows' own tasks", "They are listed for reference only and can't be changed here.", self.opt.show_ms_tasks);
        if let Some(v) = r {
            self.opt.show_ms_tasks = v;
        }
        y = ny + 8.0;
        let rows: Vec<(usize, optimize::TaskRow)> =
            self.opt.tasks.iter().cloned().enumerate().filter(|(_, t)| self.opt.show_ms_tasks || !t.microsoft).collect();
        if rows.is_empty() {
            ui.card(x, y, w, 56.0);
            let t = if self.opt.is_busy("Reading scheduled tasks") { "Reading…" } else { "No scheduled tasks from other apps." };
            ui.cv.text(x + 20.0, y + 18.0, 13.0, Weight::Regular, th.text2, t);
            return y + 72.0;
        }
        let rh = 58.0;
        let ch = rows.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (k, (i, t)) in rows.iter().enumerate() {
            let ry = y + k as f32 * rh;
            if !visible(ry, rh) {
                continue;
            }
            if k > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            ui.cv.text_fit(x + 20.0, ry + 10.0, 13.0, Weight::Regular, th.text, &t.name, w - 120.0);
            let d = if t.author.is_empty() { t.path.clone() } else { format!("{} · {}", t.author, t.path) };
            ui.cv.text_fit(x + 20.0, ry + 31.0, 11.5, Weight::Regular, th.text3, &d, w - 120.0);
            let was = ui.enabled;
            ui.enabled = !t.microsoft;
            let r = ui.toggle(hidx("opt-task", *i), x + w - 20.0 - 44.0, ry + rh / 2.0, t.enabled);
            ui.enabled = was;
            if let Some(v) = r {
                if !t.microsoft {
                    cmd(self, Cmd::Task { path: t.path.clone(), enable: v });
                    if let Some(row) = self.opt.tasks.get_mut(*i) {
                        row.enabled = v;
                    }
                }
            }
        }
        y + ch + 16.0
    }

    // ------------------------------------------------------------------------------------------
    fn opt_cleanup(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        let scanning = self.opt.is_busy("Scanning junk files");
        let total = self.opt.junk_total();
        ui.card(x, y, w, 96.0);
        let big = if self.opt.junk_scanned { bytes(total) } else { "–".into() };
        ui.cv.text(x + 20.0, y + 16.0, 26.0, Weight::Semibold, th.text, &big);
        let sub = if self.opt.junk_scanned { "can be cleaned. Choose what goes, then Clean." } else { "Scan first: nothing is deleted until you confirm." };
        ui.cv.text_fit(x + 20.0, y + 56.0, 12.5, Weight::Regular, th.text2, sub, w - 280.0);
        let sel = self.opt.junk_selected();
        let lbl = if self.opt.junk_scanned { format!("Clean {}", bytes(sel)) } else { "Scan".to_string() };
        let bw = ui.cv.text_w(13.0, Weight::Semibold, &lbl) + 34.0 + 22.0;
        let was = ui.enabled;
        ui.enabled = !scanning && (!self.opt.junk_scanned || sel > 0);
        let (c, _) = ui.button_ex(hid("opt-junk-go"), x + w - 16.0 - bw, y + 18.0, &lbl, Some(if self.opt.junk_scanned { Icon::Trash } else { Icon::Refresh }), 1);
        ui.enabled = was;
        if c {
            if self.opt.junk_scanned {
                let keys = self.opt.junk.iter().filter(|j| j.selected && j.blocked.is_none()).map(|j| j.key.clone()).collect();
                cmd(self, Cmd::JunkClean(keys));
            } else {
                cmd(self, Cmd::JunkScan);
            }
        }
        if self.opt.junk_scanned {
            let (c2, _) = ui.button(hid("opt-junk-rescan"), x + w - 16.0 - bw - 10.0 - 96.0, y + 18.0, "Rescan", None, false);
            if c2 && !scanning {
                cmd(self, Cmd::JunkScan);
            }
        }
        y += 112.0;
        let rows = self.opt.junk.clone();
        if rows.is_empty() {
            return y;
        }
        let rh = 62.0;
        let ch = rows.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (i, j) in rows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            let title = if j.admin { format!("{}  (admin)", j.label) } else { j.label.clone() };
            ui.cv.text_fit(x + 20.0, ry + 11.0, 13.5, Weight::Regular, th.text, &title, w - 240.0);
            let d = j.blocked.clone().unwrap_or_else(|| j.desc.clone());
            let dc = if j.blocked.is_some() { th.warn } else { th.text3 };
            ui.cv.text_fit(x + 20.0, ry + 33.0, 11.5, Weight::Regular, dc, &d, w - 240.0);
            let sz = match j.bytes {
                Some(b) => bytes(b),
                None if self.opt.junk_scanned => "–".into(),
                None => String::new(),
            };
            let sw = ui.cv.text_w(13.5, Weight::Semibold, &sz);
            ui.cv.text(x + w - 90.0 - sw, ry + 21.0, 13.5, Weight::Semibold, th.text, &sz);
            let was = ui.enabled;
            ui.enabled = j.blocked.is_none();
            if let Some(v) = ui.toggle(hidx("opt-junk", i), x + w - 20.0 - 44.0, ry + rh / 2.0, j.selected && j.blocked.is_none()) {
                if let Some(r) = self.opt.junk.get_mut(i) {
                    r.selected = v;
                }
            }
            ui.enabled = was;
        }
        y + ch + 16.0
    }

    // ------------------------------------------------------------------------------------------
    fn opt_disk(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        let busy = self.opt.is_busy("Measuring folders") || self.opt.is_busy("Looking for duplicates");
        ui.card(x, y, w, 74.0);
        ui.cv.text(x + 20.0, y + 14.0, 12.0, Weight::Semibold, th.text3, "Folder");
        let root = if self.opt.disk_root.is_empty() { "Your user folder".to_string() } else { self.opt.disk_root.clone() };
        ui.cv.text_fit(x + 20.0, y + 36.0, 13.5, Weight::Regular, th.text, &root, w - 330.0);
        let was = ui.enabled;
        ui.enabled = !busy;
        let (c, bw) = ui.button(hid("opt-disk-pick"), x + w - 300.0, y + 20.0, "Choose…", Some(Icon::Folder), false);
        if c {
            cmd(self, Cmd::DiskPick);
        }
        let (c2, bw2) = ui.button_ex(hid("opt-disk-scan"), x + w - 300.0 + bw + 8.0, y + 20.0, "Analyze", None, 1);
        if c2 {
            cmd(self, Cmd::DiskScan);
        }
        let (c3, _) = ui.button(hid("opt-dup-scan"), x + w - 300.0 + bw + bw2 + 16.0, y + 20.0, "Duplicates", None, false);
        if c3 {
            cmd(self, Cmd::DupScan);
        }
        ui.enabled = was;
        y += 90.0;

        if !self.opt.disk_dirs.is_empty() {
            y = self.section(ui, x, y, &format!("Largest folders ({} scanned)", bytes(self.opt.disk_total)));
            y = self.size_list(ui, "opt-dd", x, y, w, &self.opt.disk_dirs.clone(), self.opt.disk_total);
        }
        if !self.opt.disk_files.is_empty() {
            y = self.section(ui, x, y, "Largest files");
            let top = self.opt.disk_files.first().map(|f| f.1).unwrap_or(1);
            y = self.size_list(ui, "opt-df", x, y, w, &self.opt.disk_files.clone(), top);
        }
        if self.opt.dups_scanned {
            y = self.section(ui, x, y, "Duplicate files (1 MB and up)");
            let groups = self.opt.dups.clone();
            if groups.is_empty() {
                ui.card(x, y, w, 56.0);
                ui.cv.text(x + 20.0, y + 18.0, 13.0, Weight::Regular, th.text2, "No duplicates found.");
                y += 72.0;
            }
            for (i, g) in groups.iter().enumerate() {
                let h = 46.0 + g.files.len() as f32 * 22.0;
                if visible(y, h) {
                    ui.card(x, y, w, h);
                    let waste = g.size * (g.files.len() as u64 - 1);
                    let t = format!("{} copies of {} · {} can be freed", g.files.len(), bytes(g.size), bytes(waste));
                    ui.cv.text_fit(x + 20.0, y + 13.0, 13.0, Weight::Semibold, th.text, &t, w - 220.0);
                    for (k, f) in g.files.iter().enumerate() {
                        let c = if k == 0 { th.text2 } else { th.text3 };
                        let pre = if k == 0 { "keep  " } else { "        " };
                        ui.cv.text_fit(x + 20.0, y + 38.0 + k as f32 * 22.0, 11.5, Weight::Regular, c, &format!("{pre}{f}"), w - 60.0);
                    }
                    let lbl = "Recycle extra copies";
                    let bw = ui.cv.text_w(13.0, Weight::Semibold, lbl) + 34.0;
                    let (c, _) = ui.button(hidx("opt-dup", i), x + w - 16.0 - bw, y + 6.0, lbl, None, false);
                    if c {
                        cmd(self, Cmd::DupRecycle(i));
                    }
                }
                y += h + 10.0;
            }
        }
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn size_list(&mut self, ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, rows: &[(String, u64)], max: u64) -> f32 {
        let th = ui.th;
        let rh = 44.0;
        let ch = rows.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (i, (p, sz)) in rows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            if !visible(ry, rh) {
                continue;
            }
            let r = ui.interact(hidx(id, i), x, ry, w, rh);
            if r.hovered {
                ui.cv.fill_rrect(x + 4.0, ry + 2.0, w - 8.0, rh - 4.0, 10.0, th.hover);
            }
            let frac = (*sz as f32 / max.max(1) as f32).clamp(0.0, 1.0);
            ui.cv.fill_rrect(x + 16.0, ry + rh - 9.0, (w - 32.0) * frac, 3.0, 1.5, th.accent.a(0.55));
            ui.cv.text_fit(x + 20.0, ry + 11.0, 12.5, Weight::Regular, th.text, p, w - 150.0);
            let s = bytes(*sz);
            let sw = ui.cv.text_w(12.5, Weight::Semibold, &s);
            ui.cv.text(x + w - 20.0 - sw, ry + 11.0, 12.5, Weight::Semibold, th.text2, &s);
            if r.clicked {
                cmd(self, Cmd::OpenPath(p.clone()));
            }
        }
        y + ch + 16.0
    }

    // ------------------------------------------------------------------------------------------
    fn opt_tweaks(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32, group: &str) -> f32 {
        let th = ui.th;
        if group == "tweaks" {
            // visual effects
            y = self.section(ui, x, y, "Visual effects");
            ui.card(x, y, w, 64.0);
            let (ny, r) = self.toggle_row(
                ui,
                "opt-vfx",
                x,
                y,
                w,
                "Lean visuals",
                "No window, menu and taskbar animations or shadows. Fonts stay smooth.",
                self.opt.visual_perf.unwrap_or(false),
            );
            if let Some(v) = r {
                self.opt.visual_perf = Some(v);
                cmd(self, Cmd::VisualPerf(v));
            }
            y = ny + 18.0;
        } else {
            ui.cv.text_wrap(
                x + 4.0,
                y,
                12.5,
                Weight::Regular,
                th.text2,
                "These are the same switches as in Windows Settings > Privacy. Danger OS changes nothing else.",
                w - 8.0,
                18.0,
            );
            y += 34.0;
        }
        let rows: Vec<(usize, optimize::TweakRow)> = self.opt.tweaks.iter().cloned().enumerate().filter(|(_, t)| t.group == group).collect();
        y = self.section(ui, x, y, if group == "tweaks" { "Performance" } else { "Windows privacy settings" });
        if rows.is_empty() {
            ui.card(x, y, w, 56.0);
            ui.cv.text(x + 20.0, y + 18.0, 13.0, Weight::Regular, th.text2, "Reading…");
            return y + 72.0;
        }
        let rh = 68.0;
        let ch = rows.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (k, (i, t)) in rows.iter().enumerate() {
            let ry = y + k as f32 * rh;
            if k > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            let mut d = t.desc.clone();
            if t.restart {
                d.push_str(" Needs a restart.");
            }
            if t.admin {
                d.push_str(" Asks for admin rights.");
            }
            let was = ui.enabled;
            ui.enabled = t.on.is_some();
            let (_, r) = self.toggle_row(ui, &format!("opt-tw-{}", t.key), x, ry, w, &t.title, &d, t.on.unwrap_or(false));
            ui.enabled = was;
            if let Some(v) = r {
                cmd(self, Cmd::Tweak { key: t.key.clone(), on: v });
                if let Some(row) = self.opt.tweaks.get_mut(*i) {
                    row.on = Some(v);
                }
            }
        }
        y += ch + 16.0;
        if group == "privacy" {
            ui.card(x, y, w, 64.0);
            ui.cv.text_fit(x + 20.0, y + 13.0, 13.5, Weight::Regular, th.text, "Diagnostic data", w - 220.0);
            ui.cv.text_fit(x + 20.0, y + 34.0, 11.5, Weight::Regular, th.text3, "Set in Windows' own page (required or optional data).", w - 220.0);
            let lbl = "Open Settings";
            let bw = ui.cv.text_w(13.0, Weight::Semibold, lbl) + 34.0;
            let (c, _) = ui.button(hid("opt-diag"), x + w - 16.0 - bw, y + 15.0, lbl, None, false);
            if c {
                cmd(self, Cmd::OpenUri("ms-settings:privacy-feedback".into()));
            }
            y += 80.0;
        }
        y
    }

    // ------------------------------------------------------------------------------------------
    fn opt_tools(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
        let th = ui.th;
        // power plans
        y = self.section(ui, x, y, "Power plan");
        let plans = self.opt.plans.clone();
        let ch = 20.0 + 38.0 * ((plans.len().max(1) as f32 / 3.0).ceil()) + 52.0;
        ui.card(x, y, w, ch);
        let mut cx = x + 20.0;
        let mut cy = y + 18.0;
        for (i, p) in plans.iter().enumerate() {
            let tw = ui.cv.text_w(12.5, Weight::Semibold, &p.name) + 26.0;
            if cx + tw > x + w - 20.0 {
                cx = x + 20.0;
                cy += 38.0;
            }
            let (c, bw) = ui.chip(hidx("opt-plan", i), cx, cy, &p.name, Some(Icon::Power), p.active);
            if c && !p.active {
                cmd(self, Cmd::PowerPlan(p.guid.clone()));
            }
            cx += bw + 8.0;
        }
        let has_ultimate = plans.iter().any(|p| p.name.to_ascii_lowercase().contains("ultimate"));
        if !has_ultimate {
            let (c, _) = ui.button(hid("opt-ultimate"), x + 20.0, y + ch - 48.0, "Add Ultimate Performance", Some(Icon::Plus), false);
            if c {
                cmd(self, Cmd::UltimatePlan);
            }
        } else {
            ui.cv.text(x + 20.0, y + ch - 38.0, 12.0, Weight::Regular, th.text3, "Plans are Windows' own; switching back is one click.");
        }
        y += ch + 16.0;

        // hibernation
        y = self.section(ui, x, y, "Hibernation");
        ui.card(x, y, w, 68.0);
        let (on, size) = self.opt.hiber.unwrap_or((false, 0));
        let d = if on {
            format!("hiberfil.sys uses {}. Turning it off frees that space and also turns off Fast startup.", bytes(size))
        } else {
            "Off. Turning it on brings back Hibernate and Fast startup (hiberfil.sys).".to_string()
        };
        let was = ui.enabled;
        ui.enabled = self.opt.hiber.is_some();
        let (_, r) = self.toggle_row(ui, "opt-hiber", x, y, w, "Hibernation file", &d, on);
        ui.enabled = was;
        if let Some(v) = r {
            cmd(self, Cmd::Hibernate(v));
        }
        y += 84.0;

        // network + system
        y = self.section(ui, x, y, "Network and system");
        let items: [(&str, &str, &str, Cmd, u8); 5] = [
            ("Flush DNS cache", "Fixes sites that moved or won't resolve. Instant and harmless.", "Flush", Cmd::FlushDns, 0),
            ("Reset network", "Resets Winsock and TCP/IP to Windows' defaults (asks for admin, then restart).", "Reset…", Cmd::NetReset, 2),
            ("Restart Explorer", "Applies taskbar and context-menu changes without signing out.", "Restart", Cmd::RestartExplorer, 0),
            ("System protection", "Restore points and how much space they may use.", "Open", Cmd::OpenUri("SystemPropertiesProtection.exe".into()), 0),
            ("Storage Sense", "Windows' own automatic cleanup.", "Open", Cmd::OpenUri("ms-settings:storagesense".into()), 0),
        ];
        let rh = 64.0;
        let ch = items.len() as f32 * rh;
        ui.card(x, y, w, ch);
        for (i, (t, d, b, c, st)) in items.iter().enumerate() {
            let ry = y + i as f32 * rh;
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            ui.row_text(x + 20.0, ry, w - 180.0, rh, t, d);
            let bw = ui.cv.text_w(13.0, Weight::Semibold, b) + 34.0;
            let (clicked, _) = ui.button_ex(hidx("opt-tool", i), x + w - 16.0 - bw, ry + 15.0, b, None, *st);
            if clicked {
                cmd(self, c.clone());
            }
        }
        y + ch + 16.0
    }
}

/// Small line chart of the last values (0-100).
fn spark(ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, v: &[f32], c: Col) {
    if v.len() < 2 {
        ui.cv.fill_rrect(x, y + h - 2.0, w, 2.0, 1.0, Col::white(0.08));
        return;
    }
    let n = 60usize;
    let step = w / (n - 1) as f32;
    let start = n - v.len().min(n);
    let pts: Vec<(f32, f32)> = v.iter().rev().take(n).rev().enumerate().map(|(i, val)| (x + (start + i) as f32 * step, y + h - (val / 100.0).clamp(0.0, 1.0) * h)).collect();
    ui.cv.polyline(&pts, 1.6, c);
}
