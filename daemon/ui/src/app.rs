//! The Danger OS settings app: a sidebar and seven pages in the v0.6 "Gallery Dark" look (the
//! widget gallery's dark tinted glass, rounded rows, blue accent pills). Pure UI logic; the host
//! (DangerOS.exe on Windows, the preview tool on Linux) feeds it input and status and executes the
//! `Out` requests.

use crate::config::{self, Config, Mode, ACCENTS, EXPLORER_STYLES, TINTS};
use crate::core::{ease_out, hid, hidx, Cursor, Ui};
use crate::dock_cfg::DockDoc;
use crate::gfx::{hsv_to_rgb, rgb_to_hsv, Canvas, Col, Weight};
use crate::icons::{self, Icon};
use crate::widgets_cfg::{kind_label, WidgetsDoc, KINDS};
use toml::Value;

mod opt_page;

pub const W: f32 = 860.0;
pub const H: f32 = 580.0;
pub const SIDE: f32 = 208.0;
pub const TOP: f32 = 44.0;
/// Corner radius of the window (Windows 11 rounds it itself; on Windows 10 the host clips the
/// window to this radius and the base layer is drawn anti-aliased inside it).
pub const RADIUS: f32 = 14.0;
const PAD: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Themes,
    Glass,
    Widgets,
    Dock,
    TopBar,
    Optimize,
    Perf,
    About,
}

/// Sidebar order. `None` entries are group headings.
pub const PAGES: [(Page, &str, Icon); 9] = [
    (Page::Home, "Home", Icon::Home),
    (Page::Themes, "Themes", Icon::Palette),
    (Page::Glass, "Explorer", Icon::Glass),
    (Page::Widgets, "Widgets", Icon::Widgets),
    (Page::Dock, "Dock", Icon::Dock),
    (Page::TopBar, "Top Bar", Icon::Clock),
    (Page::Optimize, "Optimize", Icon::Sparkle),
    (Page::Perf, "Performance", Icon::Gauge),
    (Page::About, "About", Icon::Info),
];
/// Group heading shown above the page at this index.
const GROUPS: [(usize, &str); 2] = [(1, "Appearance"), (6, "System")];
const NAV_Y: f32 = 78.0;
const NAV_H: f32 = 34.0;
const NAV_PITCH: f32 = 38.0;
const GROUP_H: f32 = 30.0;

fn nav_y(i: usize) -> f32 {
    let groups = GROUPS.iter().filter(|(g, _)| *g <= i).count() as f32;
    NAV_Y + i as f32 * NAV_PITCH + groups * GROUP_H
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenLog,
    OpenFolder,
    RestartExplorer,
    Uninstall,
    RestoreDefaults,
    EditLayout,
    /// Pick an app for the launcher widget at this index.
    PickApp(usize),
    /// Pick a folder for the photo widget at this index.
    PickFolder(usize),
    /// Open the widget gallery on the desktop (edit mode).
    OpenGallery,
    /// Re-render the gallery thumbnails (DangerOS-Widgets.exe --gallery).
    RefreshThumbs,
    /// Look up a city name (Open-Meteo geocoding, via DangerOS-Widgets.exe --geocode).
    CitySearch(String),
    /// v0.6: pick an app (exe / shortcut) to pin to the dock.
    DockPickApp,
    /// v0.6: show the Windows taskbar again right now (safety button).
    RestoreTaskbar,
    /// Optimize page requests (run by the daemon's optimize module).
    Opt(crate::optimize::Cmd),
    /// Open Danger Files (the suite's file manager).
    OpenFiles,
    Close,
    Minimize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// cfg changed; `final_` = save to disk now (otherwise a live preview while dragging).
    Apply { final_: bool },
    /// wdoc changed; `final_` = save now.
    Widgets { final_: bool },
    /// v0.6: ddoc (dock.toml) changed; `final_` = save now.
    Dock { final_: bool },
    Action(Action),
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub version: String,
    pub os_build: u32,
    pub win11: bool,
    /// Explorer processes that have the engine loaded.
    pub engine_procs: u32,
    /// An Explorer process still runs an older engine (restart Explorer to update).
    pub engine_outdated: bool,
    pub widgets_running: bool,
    pub widgets_found: bool,
    pub on_battery: bool,
    pub screen_w: i32,
    /// v0.6
    pub dock_running: bool,
    pub dock_found: bool,
    pub monitors: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ProcStat {
    pub name: String,
    pub note: String,
    pub cpu: Option<f32>,
    pub ram_mb: Option<f32>,
}

pub struct App {
    pub cfg: Config,
    pub wdoc: WidgetsDoc,
    /// v0.6: dock.toml
    pub ddoc: DockDoc,
    pub page: Page,
    pub status: Status,
    pub stats: Vec<ProcStat>,
    /// Optimize page data (filled by the daemon, lazily per tab).
    pub opt: crate::optimize::OptData,
    pub out: Vec<Out>,
    scroll: f32,
    scroll_target: f32,
    content_h: f32,
    hole: Option<(f32, f32, f32, f32, f32)>,
    next_hole: Option<(f32, f32, f32, f32, f32)>,
    hsv: (f32, f32, f32),
    hsv_rgb: u32,
    hex_text: String,
    text_bufs: Vec<(u64, String)>,
    /// Gallery thumbnails ("clock-small", "preset-liquid", ...) rendered by the widgets engine.
    pub thumbs: std::collections::HashMap<String, tiny_skia::Pixmap>,
    /// v0.6: app icons cached by DangerOS-Dock.exe (%APPDATA%\DangerOS\dock-icons\<icon_key>.png).
    pub dock_icons: std::collections::HashMap<String, tiny_skia::Pixmap>,
    /// key = value lines from %APPDATA%\DangerOS\widgets-perf.txt (Performance page).
    pub widgets_perf: Vec<(String, String)>,
    /// City search results (label, value for `city`) for the weather widget at index .0.
    pub city_results: (usize, Vec<(String, String)>),
    gal_size: usize,
    /// Page the content cross-fades from (page transitions).
    prev_page: Option<Page>,
    /// set_scroll() jumps without the scroll spring.
    scroll_snap: bool,
    /// Static artwork (theme / look miniatures) rendered once and blitted afterwards.
    art_cache: std::collections::HashMap<String, tiny_skia::Pixmap>,
    /// The window's base layer (glass tint, light, rim) for the current size / preview hole.
    base_cache: Option<(String, tiny_skia::Pixmap)>,
}

fn rgb_col(v: u32) -> Col {
    Col::rgb(v)
}

/// File name (without .png) DangerOS-Dock.exe uses for an app's cached icon.
pub fn icon_key(path: &str) -> String {
    format!("{:016x}", hid(&path.to_ascii_lowercase()))
}

/// A stable pleasant colour for an app without an icon (letter tile).
fn name_colour(name: &str) -> Col {
    let h = (hid(name) % 360) as f32 / 360.0;
    hsv_to_rgb(h, 0.55, 0.85)
}

/// Global theme presets (Themes page): key, label, description, explorer style, widgets preset,
/// dock style, accent.
pub const THEMES: [(&str, &str, &str, &str, &str, &str, &str); 4] = [
    ("gallery", "Gallery Dark", "Deep violet-navy glass with indigo pills. The default.", "gallery", "liquid", "gallery", "#5E5CE6"),
    ("clear", "Clear Glass", "Light tint, lots of wallpaper. The v0.5 look.", "clear", "liquid", "gallery", "#6CB8FF"),
    ("frost", "Frost", "Cool, brighter frosted glass.", "frost", "frost", "frost", "#5E5CE6"),
    ("midnight", "Midnight", "Near-black and calm, for busy wallpapers.", "midnight", "midnight", "midnight", "#8AB4F8"),
];

impl App {
    pub fn new(cfg: Config, wdoc: WidgetsDoc, status: Status) -> App {
        let mut a = App {
            cfg,
            wdoc,
            ddoc: DockDoc::default(),
            page: Page::Home,
            status,
            stats: vec![],
            opt: crate::optimize::OptData::default(),
            out: vec![],
            scroll: 0.0,
            scroll_target: 0.0,
            content_h: 0.0,
            hole: None,
            next_hole: None,
            hsv: (0.0, 0.0, 0.0),
            hsv_rgb: 0xFFFF_FFFF,
            hex_text: String::new(),
            text_bufs: vec![],
            thumbs: std::collections::HashMap::new(),
            dock_icons: std::collections::HashMap::new(),
            widgets_perf: vec![],
            city_results: (usize::MAX, vec![]),
            gal_size: 0,
            prev_page: None,
            scroll_snap: false,
            art_cache: std::collections::HashMap::new(),
            base_cache: None,
        };
        a.sync_hsv();
        a
    }

    /// For the preview tool: jump to a scroll position.
    pub fn set_scroll(&mut self, v: f32) {
        self.scroll = v;
        self.scroll_target = v;
        self.scroll_snap = true;
    }

    pub fn set_page(&mut self, p: Page) {
        if self.page != p {
            self.prev_page = Some(self.page);
            self.page = p;
            self.scroll = 0.0;
            self.scroll_target = 0.0;
            self.hole = None;
        }
    }

    /// True where a mouse press should drag the window (custom title bar).
    pub fn is_caption(&self, x: f32, y: f32) -> bool {
        if x >= W - 84.0 && y < 46.0 {
            return false; // caption buttons
        }
        y < TOP - 6.0 || (x < SIDE && y < NAV_Y - 6.0)
    }

    fn tint_rgb(&self) -> u32 {
        self.cfg.tint_display(true)
    }

    fn sync_hsv(&mut self) {
        let rgb = self.tint_rgb();
        if rgb != self.hsv_rgb {
            let (h, s, v) = rgb_to_hsv(rgb_col(rgb));
            // keep the hue when the colour is grey
            let h = if s < 0.01 { self.hsv.0 } else { h };
            self.hsv = (h, s, v);
            self.hsv_rgb = rgb;
        }
    }

    fn apply(&mut self, fin: bool) {
        // A hand-made change turns the look into "custom" unless it still matches a preset.
        let m = self.cfg.matching_style();
        if self.cfg.explorer_style != m {
            self.cfg.explorer_style = m.into();
        }
        self.out.push(Out::Apply { final_: fin });
        if self.cfg.widgets_follow_glass {
            self.sync_widgets_look();
            self.out.push(Out::Widgets { final_: fin });
        } else if self.wdoc.get_str("accent", "") != self.cfg.accent {
            self.wdoc.set_str("accent", &self.cfg.accent.clone());
            self.out.push(Out::Widgets { final_: fin });
        }
    }

    /// "Match Explorer glass": the Live-blur material and the accent follow Explorer's.
    fn sync_widgets_look(&mut self) {
        let g = if self.cfg.lite {
            "lite"
        } else {
            match self.cfg.mode {
                Mode::Blur => "blur",
                _ => "acrylic",
            }
        };
        self.wdoc.set_str("live_material", g);
        let acc = self.cfg.accent.clone();
        self.wdoc.set_str("accent", &acc);
    }

    /// v0.6 global theme: Explorer look + widgets preset + dock style + accent in one click.
    pub fn apply_theme(&mut self, key: &str) {
        let Some(t) = THEMES.iter().find(|t| t.0 == key) else { return };
        let (_, _, _, ex, wp, ds, acc) = *t;
        if ex == "midnight" {
            self.cfg.apply_style("gallery");
            self.cfg.tint = "#0B0D12".into();
            self.cfg.opacity = 78;
            self.cfg.nav_shade = 0;
            self.cfg.explorer_style = "custom".into();
        } else {
            self.cfg.apply_style(ex);
        }
        self.cfg.accent = acc.into();
        self.cfg.theme = key.into();
        self.wdoc.set_str("preset", wp);
        self.wdoc.set_str("accent", acc);
        self.ddoc.set_str("style", ds);
        self.out.push(Out::Apply { final_: true });
        self.out.push(Out::Widgets { final_: true });
        self.out.push(Out::Dock { final_: true });
    }

    /// Applies an Explorer look preset (Explorer page).
    fn apply_explorer_style(&mut self, key: &str) {
        self.cfg.apply_style(key);
        if key == "gallery" {
            self.cfg.accent = "#5E5CE6".into();
        }
        self.out.push(Out::Apply { final_: true });
        if self.cfg.widgets_follow_glass {
            self.sync_widgets_look();
            self.out.push(Out::Widgets { final_: true });
        }
    }

    /// Draws a widget thumbnail rendered by DangerOS-Widgets.exe --gallery (100 % scale, with a
    /// 30 px shadow margin) so that its card lands at (x, y) with width `cw` DIP. Returns false
    /// when there is no thumbnail yet.
    fn draw_thumb(&self, ui: &mut Ui, key: &str, x: f32, y: f32, cw: f32, card_w: f32) -> bool {
        let Some(img) = self.thumbs.get(key) else { return false };
        let k = cw / card_w;
        ui.cv.image_fast(x - 30.0 * k, y - 30.0 * k, img.width() as f32 * k, img.height() as f32 * k, img, 1.0);
        true
    }

    /// Draws static artwork through the cache: the first full, unfaded, unclipped draw is
    /// snapshotted, later frames blit it (a theme tile costs ~0.05 ms instead of ~4 ms).
    fn cached_art(&mut self, ui: &mut Ui, key: String, x: f32, y: f32, w: f32, h: f32, draw: impl FnOnce(&mut Canvas)) {
        let key = format!("{key}|{w}|{h}|{}", ui.cv.scale);
        let sx = (x * ui.cv.scale).round() / ui.cv.scale;
        let sy = (y * ui.cv.scale).round() / ui.cv.scale;
        if let Some(img) = self.art_cache.get(&key) {
            ui.cv.blit(sx, sy, img);
            return;
        }
        if !ui.cv.draw {
            return;
        }
        draw(ui.cv);
        if let Some(img) = ui.cv.snapshot(sx, sy, w, h) {
            if self.art_cache.len() > 48 {
                self.art_cache.clear();
            }
            self.art_cache.insert(key, img);
        }
    }

    fn widgets_changed(&mut self, fin: bool) {
        self.out.push(Out::Widgets { final_: fin });
    }

    fn dock_changed(&mut self, fin: bool) {
        self.out.push(Out::Dock { final_: fin });
    }

    fn buf(&mut self, key: u64, init: &str) -> String {
        if let Some((_, s)) = self.text_bufs.iter().find(|(k, _)| *k == key) {
            return s.clone();
        }
        self.text_bufs.push((key, init.to_string()));
        init.to_string()
    }
    fn set_buf(&mut self, key: u64, v: String) {
        if let Some(e) = self.text_bufs.iter_mut().find(|(k, _)| *k == key) {
            e.1 = v;
        }
    }

    // ==========================================================================================
    // Frame
    // ==========================================================================================
    pub fn frame(&mut self, ui: &mut Ui) {
        self.sync_hsv();
        ui.st.reduce_motion = self.cfg.reduce_motion || ui.st.force_reduce_motion;

        // --- wheel scrolling (content area) ---
        let view = H - TOP;
        if ui.inp.wheel != 0.0 && ui.inp.mx > SIDE {
            let max = (self.content_h - view + 28.0).max(0.0);
            self.scroll_target = (self.scroll_target - ui.inp.wheel * 64.0).clamp(0.0, max);
        }
        let max = (self.content_h - view + 28.0).max(0.0);
        self.scroll_target = self.scroll_target.clamp(0.0, max);
        if std::mem::take(&mut self.scroll_snap) {
            ui.spring_reset(hid("scroll"), self.scroll_target);
        }
        self.scroll = ui.spring(hid("scroll"), self.scroll_target, 3.2, 1.0);

        // --- base layer: the gallery panel's dark tinted glass (alpha < 1 shows DWM blur) ---
        // (cached: a full-window gradient costs several ms per frame on the CPU)
        if ui.cv.draw {
            let key = format!("{}x{}|{:?}", ui.cv.pm.width(), ui.cv.pm.height(), self.hole.map(|h| (h.0 as i32, h.1 as i32, h.2 as i32, h.3 as i32)));
            let hit = self.base_cache.as_ref().map(|(k, _)| *k == key).unwrap_or(false);
            if hit {
                let (_, img) = self.base_cache.as_ref().unwrap();
                ui.cv.pm.data_mut().copy_from_slice(img.data());
            } else {
                ui.cv.clear();
                ui.cv.fill_base(
                    RADIUS,
                    &[(0.0, Col::rgba(0x25, 0x21, 0x3A, 0.80)), (0.45, Col::rgba(0x1E, 0x1B, 0x2E, 0.84)), (1.0, Col::rgba(0x15, 0x13, 0x20, 0.90))],
                    self.hole,
                );
                // soft top light and a hairline rim, like the gallery panel
                ui.cv.fill_rrect_grad(0.0, 0.0, W, 140.0, RADIUS, &[(0.0, Col::white(0.045)), (1.0, Col::white(0.0))], false);
                ui.cv.stroke_rrect(0.0, 0.0, W, H, RADIUS, 1.0, Col::white(0.10));
                ui.cv.fill_rrect(SIDE, 22.0, 1.0, H - 44.0, 0.0, ui.th.sep);
                self.base_cache = Some((key, ui.cv.pm.clone()));
            }
        }

        self.sidebar(ui);
        self.caption_buttons(ui);

        // --- content (cross-fades and rises a little when the page changes) ---
        self.next_hole = None;
        let clip = (SIDE + 1.0, TOP, W - SIDE - 2.0, H - TOP - 2.0);
        ui.set_clip(Some(clip));
        if self.prev_page.take().is_some() {
            ui.tween_from(hid("pagefade"), 0.0, 1.0);
            ui.spring_reset(hid("scroll"), 0.0);
        }
        let fade = ui.tween(hid("pagefade"), 1.0, 0.26);
        let x = SIDE + PAD;
        let y0 = TOP + 2.0 - self.scroll + (1.0 - ease_out(fade)) * 16.0;
        let w = W - SIDE - PAD * 2.0;
        ui.cv.alpha = fade.clamp(0.0, 1.0);
        let end = match self.page {
            Page::Home => self.page_home(ui, x, y0, w),
            Page::Themes => self.page_themes(ui, x, y0, w),
            Page::Glass => self.page_glass(ui, x, y0, w),
            Page::Widgets => self.page_widgets(ui, x, y0, w),
            Page::Dock => self.page_dock(ui, x, y0, w),
            Page::TopBar => self.page_topbar(ui, x, y0, w),
            Page::Optimize => self.page_optimize(ui, x, y0, w),
            Page::Perf => self.page_perf(ui, x, y0, w),
            Page::About => self.page_about(ui, x, y0, w),
        };
        ui.cv.alpha = 1.0;
        self.content_h = end - y0;
        // content scrolls under a soft fade at the top edge
        if self.scroll > 1.0 {
            let a = (self.scroll / 30.0).min(1.0);
            ui.cv.fill_rrect_grad(SIDE + 1.0, TOP, W - SIDE - 2.0, 22.0, 0.0, &[(0.0, Col::rgba(0x24, 0x20, 0x38, 0.92 * a)), (1.0, Col::rgba(0x24, 0x20, 0x38, 0.0))], false);
        }
        // overlay scrollbar
        if self.content_h > view + 28.0 {
            let total = self.content_h + 28.0;
            let bar_h = (view * view / total).max(40.0);
            let t = self.scroll / (total - view).max(1.0);
            let by = TOP + 6.0 + (view - bar_h - 14.0) * t;
            let hov = ui.mouse_in(W - 16.0, TOP, 16.0, view);
            let a = ui.anim(hid("sbar"), if hov { 0.34 } else { 0.14 }, 12.0);
            let bw = ui.anim(hid("sbarw"), if hov { 6.0 } else { 4.0 }, 14.0);
            ui.cv.fill_rrect(W - 6.0 - bw, by, bw, bar_h, bw / 2.0, Col::white(a));
        }
        ui.set_clip(None);
        // the live-preview hole is clipped to the content area
        self.hole = self.next_hole.and_then(|(hx, hy, hw, hh, r)| {
            let top = hy.max(TOP);
            let bot = (hy + hh).min(H - 2.0);
            if bot - top < 2.0 || fade < 0.999 {
                None
            } else {
                Some((hx, top, hw, bot - top, r))
            }
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let th = ui.th;
        icons::logo(ui.cv, 34.0, 34.0, 12.0, th.accent);
        let nw = ui.cv.text(54.0, 23.0, 17.0, Weight::Semibold, th.text, crate::brand::NAME);
        let ver = crate::brand::VERSION;
        let vw = ui.cv.text_w(10.5, Weight::Semibold, ver);
        let vx = 54.0 + nw.max(ui.cv.text_w(17.0, Weight::Semibold, crate::brand::NAME)) + 8.0;
        ui.cv.fill_rrect(vx, 26.0, vw + 12.0, 17.0, 8.5, th.accent.a(0.20));
        ui.cv.text(vx + 6.0, 26.5, 10.5, Weight::Semibold, th.accent.lerp(Col::white(1.0), 0.25), ver);

        for (gi, label) in GROUPS {
            let gy = nav_y(gi) - GROUP_H + 9.0;
            ui.cv.text(30.0, gy, 11.5, Weight::Semibold, th.text3, label);
        }
        let sel_idx = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        let sel_y = ui.spring(hid("navsel"), nav_y(sel_idx), 4.6, 0.82);
        let (nx, nw) = (16.0, SIDE - 32.0);
        ui.cv.fill_rrect(nx, sel_y, nw, NAV_H, 9.0, th.accent.a(0.22));
        for (i, (page, label, icon)) in PAGES.iter().enumerate() {
            let y = nav_y(i);
            let id = hidx("nav", i);
            let r = ui.interact(id, nx, y, nw, NAV_H);
            let on = *page == self.page;
            let hov = ui.anim(id, if r.hovered && !on { 1.0 } else { 0.0 }, 18.0);
            if hov > 0.01 {
                ui.cv.fill_rrect(nx, y, nw, NAV_H, 9.0, Col::white(0.055 * hov));
            }
            let c = if on { th.text } else { th.text2.lerp(th.text, hov) };
            icons::draw(ui.cv, *icon, 30.0, y + 9.0, 16.0, if on { th.accent.lerp(Col::white(1.0), 0.2) } else { c });
            ui.cv.text(56.0, y + 8.0, 13.5, if on { Weight::Semibold } else { Weight::Regular }, c, label);
            if r.clicked && !on {
                self.set_page(*page);
            }
        }

        // status pill at the bottom
        let (dot, text) = self.status_line();
        let by = H - 56.0;
        ui.cv.fill_rrect(16.0, by, SIDE - 32.0, 38.0, 19.0, Col::white(0.045));
        ui.cv.stroke_rrect(16.0, by, SIDE - 32.0, 38.0, 19.0, 1.0, Col::white(0.06));
        ui.cv.fill_circle(35.0, by + 19.0, 7.5, dot.a(0.18));
        ui.cv.fill_circle(35.0, by + 19.0, 4.0, dot);
        ui.cv.text_fit(50.0, by + 10.5, 12.5, Weight::Regular, th.text2, &text, SIDE - 80.0);
    }

    fn status_line(&self) -> (Col, String) {
        let s = &self.status;
        if !self.cfg.enabled {
            (Col::white(0.4), "Explorer glass is off".into())
        } else if s.engine_outdated {
            (Col::rgb(0xFFC857), "Restart Explorer to update".into())
        } else if s.engine_procs == 0 {
            (Col::rgb(0xFFC857), "Waiting for Explorer".into())
        } else {
            let fx = if self.cfg.pause_on_battery && s.on_battery { "Lite (battery)" } else { self.style_label() };
            (Col::rgb(0xA5B4FC), format!("Glass on · {fx}"))
        }
    }

    fn style_label(&self) -> &'static str {
        match self.cfg.explorer_style.as_str() {
            "gallery" => "Gallery Dark",
            "clear" => "Clear glass",
            "frost" => "Frost",
            _ => self.cfg.effect_name(),
        }
    }

    /// Round caption buttons in the top-right corner, like the gallery panel's close button.
    fn caption_buttons(&mut self, ui: &mut Ui) {
        let th = ui.th;
        let r = 14.0;
        for (k, (name, icon, cx)) in [("cap-min", Icon::Minimize, W - 62.0), ("cap-close", Icon::Close, W - 28.0)].iter().enumerate() {
            let id = hid(name);
            let resp = ui.interact(id, cx - r - 2.0, 10.0, 2.0 * r + 4.0, 2.0 * r + 4.0);
            let hv = ui.anim(id, if resp.hovered { 1.0 } else { 0.0 }, 20.0);
            let fill = if k == 1 { Col::white(0.07).lerp(Col::rgb(0xE5484D), hv) } else { Col::white(0.07 + 0.07 * hv) };
            ui.cv.fill_circle(*cx, 26.0, r, fill);
            icons::draw(ui.cv, *icon, cx - 8.0, 18.0, 16.0, th.text2.lerp(Col::white(1.0), hv));
            if resp.clicked {
                self.out.push(Out::Action(if k == 1 { Action::Close } else { Action::Minimize }));
            }
        }
        if ui.st.hot == Some(hid("cap-min")) || ui.st.hot == Some(hid("cap-close")) {
            ui.st.cursor = Cursor::Arrow;
        }
    }

    // ------------------------------------------------------------------------------------------
    // Shared bits
    // ------------------------------------------------------------------------------------------
    fn header(&self, ui: &mut Ui, x: f32, y: f32, w: f32, title: &str, sub: &str) -> f32 {
        let th = ui.th;
        ui.cv.text(x, y + 6.0, 24.0, Weight::Semibold, th.text, title);
        if sub.is_empty() {
            return y + 56.0;
        }
        let h = ui.cv.text_wrap(x, y + 40.0, 13.0, Weight::Regular, th.text2, sub, w - 40.0, 19.0);
        y + 46.0 + h + 18.0
    }

    fn section(&self, ui: &mut Ui, x: f32, y: f32, title: &str) -> f32 {
        let th = ui.th;
        ui.cv.text(x + 4.0, y, 12.5, Weight::Semibold, th.text2, title);
        y + 26.0
    }

    /// One row with a toggle on the right. Returns the next y.
    #[allow(clippy::too_many_arguments)]
    fn toggle_row(&mut self, ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, title: &str, desc: &str, on: bool) -> (f32, Option<bool>) {
        let h = if desc.is_empty() { 52.0 } else { 64.0 };
        let cy = ui.row_text(x + 20.0, y, w - 110.0, h, title, desc);
        let r = ui.toggle(hid(id), x + w - 20.0 - 44.0, cy, on);
        (y + h, r)
    }

    /// Row with a slider and a value label on the right.
    #[allow(clippy::too_many_arguments)]
    fn slider_row(&mut self, ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, title: &str, desc: &str, v: f32, min: f32, max: f32, unit: &str) -> (f32, Option<(f32, bool)>) {
        let th = ui.th;
        let h = if desc.is_empty() { 52.0 } else { 62.0 };
        let cy = ui.row_text(x + 20.0, y, w - 330.0, h, title, desc);
        let val = format!("{}{unit}", v.round() as i64);
        let vw = ui.cv.text_w(13.0, Weight::Semibold, &val);
        ui.cv.text(x + w - 20.0 - vw, cy - 9.0, 13.0, Weight::Semibold, th.text, &val);
        let r = ui.slider(hid(id), x + w - 270.0, cy, 196.0, v, min, max);
        (y + h, r)
    }

    /// Small coloured status dot + text (hero lines).
    fn status_dot(&self, ui: &mut Ui, x: f32, y: f32, w: f32, c: Col, s: &str) {
        let th = ui.th;
        ui.cv.fill_circle(x + 4.0, y + 9.5, 3.5, c);
        ui.cv.text_fit(x + 16.0, y, 13.0, Weight::Regular, th.text2, s, w - 16.0);
    }

    // ==========================================================================================
    // Home
    // ==========================================================================================
    fn page_home(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Home", "Glass for File Explorer, a dock, desktop widgets, a fast file manager and one-click tune-ups. Danger OS sleeps when nothing changes, so it uses no CPU at idle.");

        // Hero
        let hh = 132.0;
        ui.card(x, y, w, hh);
        let on = self.cfg.enabled;
        let lt = ui.anim(hid("hero-on"), if on { 1.0 } else { 0.0 }, 10.0);
        ui.cv.fill_circle(x + 58.0, y + hh / 2.0, 36.0, th.accent.a(0.12 * lt));
        icons::logo(ui.cv, x + 58.0, y + hh / 2.0, 25.0, Col::white(0.35).lerp(th.accent, lt));
        let title = if on { "Danger OS is on" } else { "Explorer glass is off" };
        ui.cv.text(x + 106.0, y + 20.0, 19.0, Weight::Semibold, th.text, title);
        let (dot, l1) = self.engine_text();
        let lw = w - 210.0;
        self.status_dot(ui, x + 106.0, y + 52.0, lw, dot, &l1);
        let l2 = self.widgets_text();
        self.status_dot(ui, x + 106.0, y + 74.0, lw, if self.status.widgets_running { th.ok } else { Col::white(0.35) }, &l2);
        let l3 = self.dock_text();
        self.status_dot(ui, x + 106.0, y + 96.0, lw, if self.status.dock_running { th.ok } else { Col::white(0.35) }, &l3);
        if let Some(v) = ui.toggle(hid("master"), x + w - 24.0 - 44.0, y + hh / 2.0, on) {
            self.cfg.enabled = v;
            self.apply(true);
        }
        y += hh + 14.0;

        if self.status.engine_outdated && self.cfg.enabled {
            let bh = 64.0;
            ui.cv.fill_rrect(x, y, w, bh, 14.0, th.warn.a(0.11));
            ui.cv.stroke_rrect(x, y, w, bh, 14.0, 1.0, th.warn.a(0.32));
            icons::draw(ui.cv, Icon::Warning, x + 18.0, y + 21.0, 22.0, th.warn);
            ui.cv.text(x + 52.0, y + 12.0, 14.0, Weight::Semibold, th.text, "Finish updating");
            ui.cv.text_fit(x + 52.0, y + 33.0, 12.5, Weight::Regular, th.text2, "Explorer still runs the previous glass engine.", w - 250.0);
            let bw = ui.cv.text_w(13.0, Weight::Semibold, "Restart Explorer") + 56.0;
            if ui.button(hid("home-restart"), x + w - bw - 16.0, y + 15.0, "Restart Explorer", Some(Icon::Refresh), true).0 {
                self.out.push(Out::Action(Action::RestartExplorer));
            }
            y += bh + 14.0;
        }

        // Live preview
        y = self.section(ui, x, y + 8.0, "Live preview");
        let ph = 232.0;
        ui.card(x, y, w, ph);
        let (mx, my, mw, mh) = (x + 18.0, y + 18.0, 316.0, ph - 36.0);
        self.mock_window(ui, mx, my, mw, mh);
        let rx = mx + mw + 26.0;
        let rw = x + w - 20.0 - rx;
        ui.cv.text(rx, y + 20.0, 13.5, Weight::Semibold, th.text, "Tint");
        self.swatches(ui, rx, y + 60.0, rw, true);
        ui.cv.text(rx, y + 118.0, 13.5, Weight::Semibold, th.text, "Tint strength");
        let pct = format!("{}%", self.cfg.opacity);
        let pw = ui.cv.text_w(13.0, Weight::Semibold, &pct);
        ui.cv.text(x + w - 20.0 - pw, y + 118.0, 13.0, Weight::Semibold, th.text, &pct);
        if let Some((v, fin)) = ui.slider(hid("home-op"), rx + 10.0, y + 158.0, rw - 20.0, self.cfg.opacity as f32, 0.0, 85.0) {
            self.cfg.opacity = v.round() as u8;
            self.apply(fin);
        }
        ui.cv.text_fit(rx, y + 184.0, 12.0, Weight::Regular, th.text3, "The window on the left is real glass.", rw);
        y += ph + 14.0;

        // Themes, one click
        y = self.section(ui, x, y + 8.0, "Themes · Explorer, widgets and dock together");
        let th_h = 128.0;
        let tw = ((w - 3.0 * 12.0) / 4.0).floor();
        for (i, t) in THEMES.iter().enumerate() {
            let tx = x + i as f32 * (tw + 12.0);
            if self.theme_tile(ui, hidx("home-theme", i), tx, y, tw, th_h, t.0, t.1, "") {
                self.apply_theme(t.0);
            }
        }
        y += th_h + 22.0;

        // Quick settings
        y = self.section(ui, x, y, "Quick settings");
        let rows = 4.0;
        let ch = 64.0 * rows;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let wdesc = if self.status.widgets_found { "Clock, weather, system stats and more on your desktop." } else { "DangerOS-Widgets.exe is not next to DangerOS.exe." };
        let (ny, r) = self.toggle_row(ui, "q-widgets", x, ry, w, "Desktop widgets", wdesc, self.wdoc.enabled());
        if let Some(v) = r {
            self.wdoc.set_bool("enabled", v);
            self.widgets_changed(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let ddesc = if self.status.dock_found { "A floating glass dock with your apps at the bottom of the screen." } else { "DangerOS-Dock.exe is not next to DangerOS.exe." };
        let (ny, r) = self.toggle_row(ui, "q-dock", x, ry, w, "Danger OS Dock", ddesc, self.ddoc.enabled());
        if let Some(v) = r {
            self.ddoc.set_bool("enabled", v);
            self.dock_changed(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let see = self.cfg.clear_backgrounds && self.cfg.glass_text;
        let (ny, r) = self.toggle_row(ui, "q-clear", x, ry, w, "See-through content", "File list, navigation pane, ribbon and status bar.", see);
        if let Some(v) = r {
            self.cfg.clear_backgrounds = v;
            self.cfg.glass_text = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "q-lite", x, ry, w, "Lite mode", "No blur, just tint. The lightest option.", self.cfg.lite);
        if let Some(v) = r {
            self.cfg.lite = v;
            self.apply(true);
        }
        y = ny + 22.0;

        // The suite's apps
        y = self.section(ui, x, y, "Apps");
        let ch = 2.0 * 72.0;
        ui.card(x, y, w, ch);
        let th = ui.th;
        let apps: [(&str, &str, &str, Action, bool); 2] = [
            (crate::brand::FILES_NAME, "Tabs, dual panes, archives as folders, preview on Space.", "Open", Action::OpenFiles, true),
            ("Optimize", "Boost, clean up, startup apps and privacy. All undoable.", "Open", Action::Opt(crate::optimize::Cmd::Load(crate::optimize::Tab::Overview)), false),
        ];
        for (i, (title, desc, btn, act, files)) in apps.into_iter().enumerate() {
            let ry = y + i as f32 * 72.0;
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            if files {
                icons::logo_files(ui.cv, x + 38.0, ry + 36.0, 17.0);
            } else {
                icons::logo(ui.cv, x + 38.0, ry + 36.0, 17.0, th.accent);
            }
            ui.cv.text(x + 70.0, ry + 15.0, 14.0, Weight::Semibold, th.text, title);
            ui.cv.text_fit(x + 70.0, ry + 38.0, 12.0, Weight::Regular, th.text2, desc, w - 200.0);
            let bw = ui.cv.text_w(13.0, Weight::Semibold, btn) + 34.0;
            let (c, _) = ui.button(hidx("home-app", i), x + w - 18.0 - bw, ry + 19.0, btn, None, false);
            if c {
                if files {
                    self.out.push(Out::Action(act));
                } else {
                    self.set_page(Page::Optimize);
                }
            }
        }
        y + ch + 16.0
    }

    fn engine_text(&self) -> (Col, String) {
        let s = &self.status;
        if !self.cfg.enabled {
            return (Col::white(0.35), "File Explorer looks normal.".into());
        }
        if s.engine_outdated {
            return (Col::rgb(0xFFC857), "Restart Explorer to load the new engine.".into());
        }
        if s.engine_procs == 0 {
            return (Col::rgb(0xFFC857), "Open a folder window to see it.".into());
        }
        let fx = if self.cfg.pause_on_battery && s.on_battery { "Lite (on battery)".to_string() } else { self.style_label().to_string() };
        (Col::rgb(0xA5B4FC), format!("File Explorer: {fx} · tint {}%", self.cfg.opacity))
    }

    fn widgets_text(&self) -> String {
        let n = self.wdoc.count();
        if !self.status.widgets_found {
            "Desktop widgets: not installed".into()
        } else if !self.wdoc.enabled() {
            format!("Desktop widgets: off ({n} set up)")
        } else if self.status.widgets_running {
            format!("Desktop widgets: running ({n})")
        } else {
            "Desktop widgets: starting…".into()
        }
    }

    fn dock_text(&self) -> String {
        let n = self.ddoc.apps().len();
        let tb = match self.ddoc.taskbar().as_str() {
            "hide" => ", taskbar hidden",
            "glass" => ", glass taskbar",
            _ => "",
        };
        if !self.status.dock_found {
            "Dock: not installed".into()
        } else if !self.ddoc.enabled() {
            if self.ddoc.taskbar() == "glass" {
                "Dock: off (glass taskbar on)".into()
            } else {
                "Dock: off".into()
            }
        } else if self.status.dock_running {
            format!("Dock: running ({n} apps{tb})")
        } else {
            "Dock: starting…".into()
        }
    }

    /// A theme tile: a miniature desktop (wallpaper, Explorer window, widget and dock) in that
    /// theme's look. Returns true when clicked.
    #[allow(clippy::too_many_arguments)]
    fn theme_tile(&mut self, ui: &mut Ui, id: u64, x: f32, y: f32, w: f32, h: f32, key: &str, label: &str, desc: &str) -> bool {
        let th = ui.th;
        let r = ui.interact(id, x, y, w, h);
        let hov = ui.spring(id, if r.hovered { 1.0 } else { 0.0 }, 6.0, 0.9);
        let sel = self.cfg.theme == key;
        let lift = 2.0 * hov;
        let ty = y - lift;
        if hov > 0.01 {
            ui.cv.soft_shadow(x, ty + 2.0, w, h, 14.0, 8.0, 3.0, 0.35 * hov);
        }
        ui.card(x, ty, w, h);
        let label_h = if desc.is_empty() { 30.0 } else { 52.0 };
        let (sx, sy, sw, sh) = (x + 8.0, ty + 8.0, w - 16.0, h - 16.0 - label_h + 6.0);
        let acc = th.accent;
        let k = key.to_string();
        self.cached_art(ui, format!("theme-{key}-{}", acc.to_u32()), sx, sy, sw, sh, move |cv| mini_scene(cv, sx, sy, sw, sh, &k, acc));
        ui.cv.text(x + 14.0, ty + h - label_h + 4.0, 13.0, Weight::Semibold, if sel { th.text } else { th.text.lerp(th.text2, 0.25) }, label);
        if !desc.is_empty() {
            ui.cv.text_fit(x + 14.0, ty + h - label_h + 24.0, 12.0, Weight::Regular, th.text2, desc, w - 28.0);
        }
        if sel {
            ui.cv.stroke_rrect(x - 1.0, ty - 1.0, w + 2.0, h + 2.0, 15.0, 2.0, th.accent);
            ui.cv.fill_circle(x + w - 18.0, ty + h - label_h + 14.0, 8.0, th.accent);
            icons::draw(ui.cv, Icon::Check, x + w - 24.0, ty + h - label_h + 8.0, 12.0, th.on_accent);
        }
        r.clicked
    }

    /// A small mock Explorer window drawn over a hole in the base layer, so the real DWM glass
    /// shows through with the user's tint on top.
    fn mock_window(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32) {
        self.next_hole = Some((x, y, w, h, 8.0));
        let look = MockLook::from_cfg(&self.cfg, self.tint_rgb(), ui.th.accent);
        explorer_mock(ui.cv, x, y, w, h, &look, false);
    }

    /// Tint presets + Auto. Returns true if a swatch was clicked.
    fn swatches(&mut self, ui: &mut Ui, x: f32, cy: f32, w: f32, with_auto: bool) -> bool {
        let th = ui.th;
        let (auto, rgb) = self.cfg.tint_rgb();
        let mut sx = x + 14.0;
        let mut row_y = cy;
        let count = TINTS.len() as f32 + 1.0 + if with_auto { 1.0 } else { 0.0 };
        let step = ((w - 28.0) / (count - 1.0)).clamp(28.0, 40.0);
        let mut hit = false;
        if with_auto {
            let r = ui.interact(hid("sw-auto"), sx - 14.0, row_y - 14.0, 28.0, 28.0);
            let hov = ui.anim(hid("sw-auto"), if r.hovered { 1.0 } else { 0.0 }, 18.0);
            let sel = ui.anim(hid("sw-auto-sel"), if auto { 1.0 } else { 0.0 }, 18.0);
            if sel > 0.01 {
                ui.cv.stroke_circle(sx, row_y, 16.0, 2.0, th.accent.mul_a(sel));
            }
            ui.cv.fill_rrect_grad(sx - 12.0, row_y - 12.0, 24.0, 24.0, 12.0, &[(0.0, rgb_col(config::AUTO_LIGHT)), (0.5, rgb_col(config::AUTO_LIGHT)), (0.5, rgb_col(config::AUTO_DARK)), (1.0, rgb_col(config::AUTO_DARK))], true);
            ui.cv.stroke_circle(sx, row_y, 12.0, 1.0, Col::white(0.2 + 0.2 * hov));
            if r.clicked && !auto {
                self.cfg.tint = "auto".into();
                self.apply(true);
                hit = true;
            }
            sx += step;
        }
        let mut tints: Vec<&str> = vec!["#1A1826"];
        tints.extend(TINTS.iter().map(|t| t.1));
        for (i, hex) in tints.iter().enumerate() {
            if sx > x + w - 10.0 {
                sx = x + 14.0;
                row_y += 34.0;
            }
            let v = config::parse_hex(hex).unwrap_or(0);
            if ui.swatch(hidx("sw", i), sx, row_y, 12.0, rgb_col(v), !auto && rgb == v) {
                self.cfg.tint = hex.to_string();
                self.apply(true);
                hit = true;
            }
            sx += step;
        }
        hit
    }

    fn page_glass(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Explorer", "Glass for File Explorer windows. Changes show up live in every open folder window.");
        let win11 = self.status.win11;

        // Look presets
        y = self.section(ui, x, y, "Look");
        let tile_h = 196.0;
        let tw = ((w - 2.0 * 14.0) / 3.0).floor();
        for (i, (key, label, desc)) in EXPLORER_STYLES.iter().enumerate() {
            let tx = x + i as f32 * (tw + 14.0);
            let id = hidx("ex-style", i);
            let r = ui.interact(id, tx, y, tw, tile_h);
            let hov = ui.spring(id, if r.hovered { 1.0 } else { 0.0 }, 6.0, 0.9);
            let sel = self.cfg.explorer_style == *key;
            let ty = y - 2.0 * hov;
            if hov > 0.01 {
                ui.cv.soft_shadow(tx, ty + 2.0, tw, tile_h, 14.0, 8.0, 3.0, 0.35 * hov);
            }
            ui.card(tx, ty, tw, tile_h);
            let look = MockLook::from_cfg(&Config { accent: self.cfg.accent.clone(), ..Config::default() }.with_style(key), 0, th.accent);
            let (mx, my, mw) = (tx + 10.0, ty + 10.0, tw - 20.0);
            self.cached_art(ui, format!("look-{key}-{}", self.cfg.accent), mx, my, mw, 116.0, move |cv| explorer_mock(cv, mx, my, mw, 116.0, &look, true));
            ui.cv.text(tx + 14.0, ty + 136.0, 13.5, Weight::Semibold, th.text, label);
            ui.cv.text_wrap(tx + 14.0, ty + 156.0, 11.5, Weight::Regular, th.text2, desc, tw - 28.0, 15.0);
            if sel {
                ui.cv.stroke_rrect(tx - 1.0, ty - 1.0, tw + 2.0, tile_h + 2.0, 15.0, 2.0, th.accent);
                ui.cv.fill_circle(tx + tw - 20.0, ty + 145.0, 8.0, th.accent);
                icons::draw(ui.cv, Icon::Check, tx + tw - 26.0, ty + 139.0, 12.0, th.on_accent);
            }
            if r.clicked && !sel {
                self.apply_explorer_style(key);
            }
        }
        y += tile_h + 8.0;
        if self.cfg.explorer_style == "custom" {
            ui.cv.text_fit(x + 4.0, y, 12.0, Weight::Regular, th.text3, "Custom: you changed a setting below. Pick a look to reset it.", w);
        }
        y += 26.0;

        // Effect
        y = self.section(ui, x, y, "Effect");
        ui.card(x, y, w, 118.0);
        let cy = ui.row_text(x + 20.0, y, 260.0, 68.0, "Material", "How the glass behind Explorer is drawn.");
        let items = ["Blur", "Acrylic", "Mica", "Lite"];
        let sel = if self.cfg.lite {
            3
        } else {
            match self.cfg.mode {
                Mode::Blur => 0,
                Mode::Acrylic => 1,
                _ => 2,
            }
        };
        let sw = ui.segmented_width(&items);
        if let Some(i) = ui.segmented(hid("mode"), x + w - 20.0 - sw, cy, &items, sel, &[false, false, !win11, false]) {
            match i {
                0 => {
                    self.cfg.mode = Mode::Blur;
                    self.cfg.lite = false;
                }
                1 => {
                    self.cfg.mode = Mode::Acrylic;
                    self.cfg.lite = false;
                }
                2 => {
                    self.cfg.mode = Mode::Mica;
                    self.cfg.lite = false;
                }
                _ => self.cfg.lite = true,
            }
            self.apply(true);
        }
        let note = match sel {
            0 => "Blur: smooth and cheap. The best choice on Windows 10, and what the looks above use.",
            1 if !win11 => "Acrylic: richer, but Windows 10 can lag while you drag acrylic windows.",
            1 => "Acrylic: frosted glass with a little noise.",
            2 => "Mica: tinted by your wallpaper, very light on resources (Windows 11).",
            _ => "Lite: plain transparency with your tint, no blur. Lowest cost.",
        };
        ui.cv.fill_rrect(x + 20.0, y + 74.0, w - 40.0, 30.0, 15.0, Col::white(0.04));
        ui.cv.text_fit(x + 32.0, y + 80.0, 12.5, Weight::Regular, th.text2, note, w - 64.0);
        y += 118.0 + 22.0;

        // Tint
        y = self.section(ui, x, y, "Tint");
        let ch = 292.0;
        ui.card(x, y, w, ch);
        // picker (left)
        let (px, py, pw, ph) = (x + 20.0, y + 20.0, 250.0, 140.0);
        let (hue, s, v) = self.hsv;
        ui.cv.sv_square(px, py, pw, ph, 12.0, hue);
        ui.cv.stroke_rrect(px, py, pw, ph, 12.0, 1.0, Col::white(0.12));
        let r = ui.interact(hid("sv"), px, py, pw, ph);
        if r.hovered {
            ui.st.cursor = Cursor::Arrow;
        }
        let releasing = ui.st.active == Some(hid("sv")) && ui.inp.released;
        if r.dragging || releasing {
            let ns = ((ui.inp.mx - px) / pw).clamp(0.0, 1.0);
            let nv = 1.0 - ((ui.inp.my - py) / ph).clamp(0.0, 1.0);
            self.set_hsv(hue, ns, nv, releasing);
        }
        let (kx, ky) = (px + s * pw, py + (1.0 - v) * ph);
        ui.cv.stroke_circle(kx, ky, 7.0, 2.5, Col::white(0.95));
        ui.cv.stroke_circle(kx, ky, 8.5, 1.0, Col::black(0.35));
        // hue bar
        let (hx, hy, hw, hh) = (px, py + ph + 14.0, pw, 12.0);
        ui.cv.hue_bar(hx, hy, hw, hh, 6.0);
        let r = ui.interact(hid("hue"), hx - 4.0, hy - 6.0, hw + 8.0, hh + 12.0);
        let releasing = ui.st.active == Some(hid("hue")) && ui.inp.released;
        if r.dragging || releasing {
            let nh = ((ui.inp.mx - hx) / hw).clamp(0.0, 0.999);
            let (_, s0, v0) = self.hsv;
            // a grey colour gets some saturation so moving the hue is visible
            let s0 = if s0 < 0.05 { 0.6 } else { s0 };
            let v0 = if v0 < 0.05 { 0.3 } else { v0 };
            self.set_hsv(nh, s0, v0, releasing);
        }
        let hk = hx + self.hsv.0 * hw;
        ui.cv.fill_circle(hk, hy + hh / 2.0, 8.0, hsv_to_rgb(self.hsv.0, 1.0, 1.0));
        ui.cv.stroke_circle(hk, hy + hh / 2.0, 8.0, 2.5, Col::white(0.95));

        // right column: current colour, hex, presets
        let rx = px + pw + 28.0;
        let rw = x + w - 20.0 - rx;
        let cur = rgb_col(self.tint_rgb());
        ui.cv.soft_shadow(rx, py, 52.0, 52.0, 14.0, 5.0, 2.0, 0.4);
        ui.cv.fill_rrect(rx, py, 52.0, 52.0, 14.0, cur);
        ui.cv.stroke_rrect(rx, py, 52.0, 52.0, 14.0, 1.0, Col::white(0.18));
        let (auto, _) = self.cfg.tint_rgb();
        ui.cv.text(rx + 66.0, py + 2.0, 14.0, Weight::Semibold, th.text, if auto { "Auto" } else { "Custom colour" });
        if ui.st.focus != Some(hid("hex")) {
            self.hex_text = if auto { config::hex(self.tint_rgb()) } else { self.cfg.tint.clone() };
        }
        let mut t = self.hex_text.clone();
        if let Some(fin) = ui.textbox(hid("hex"), rx + 66.0, py + 24.0, 110.0, &mut t, "#RRGGBB") {
            self.hex_text = t.clone();
            if fin {
                let tt = if t.starts_with('#') { t.clone() } else { format!("#{t}") };
                if let Some(v) = config::parse_hex(&tt) {
                    self.cfg.tint = config::hex(v);
                    self.apply(true);
                }
            }
        } else {
            self.hex_text = t;
        }
        ui.cv.text(rx, py + 76.0, 12.5, Weight::Regular, th.text2, "Presets");
        self.swatches(ui, rx, py + 112.0, rw, true);

        // strength
        let sy = y + 204.0;
        ui.divider(x + 20.0, sy, w - 40.0);
        let cy = ui.row_text(x + 20.0, sy, 300.0, 70.0, "Tint strength", "Higher is easier to read on busy wallpapers.");
        let pct = format!("{}%", self.cfg.opacity);
        let pw2 = ui.cv.text_w(13.0, Weight::Semibold, &pct);
        ui.cv.text(x + w - 20.0 - pw2, cy - 9.0, 13.0, Weight::Semibold, th.text, &pct);
        if let Some((v, fin)) = ui.slider(hid("op"), x + w - 300.0, cy, 230.0, self.cfg.opacity as f32, 0.0, 85.0) {
            self.cfg.opacity = v.round() as u8;
            self.apply(fin);
        }
        y += ch + 22.0;

        // v0.6: toolbar band, pills, ribbon
        y = self.section(ui, x, y, "Toolbar and selection");
        let ch = 64.0 * 3.0 + 52.0 * 2.0 + 44.0;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let bdesc = if win11 { "Windows 10 only. Windows 11 draws its own toolbar." } else { "Title strip, ribbon and address row in your tint, so there is no black or grey seam." };
        let (ny, r) = self.toggle_row(ui, "g-band", x, ry, w, "One-colour toolbar band", bdesc, self.cfg.band_solid);
        if let Some(v) = r {
            self.cfg.band_solid = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "g-pills", x, ry, w, "Rounded selection", "Selected and hovered files and folders become soft accent pills.", self.cfg.pill_selection);
        if let Some(v) = r {
            self.cfg.pill_selection = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "g-ribbon", x, ry, w, "Collapse the ribbon", "Uses Windows' own setting (Ctrl+F1). New folder windows open with just the tabs.", self.cfg.collapse_ribbon);
        if let Some(v) = r {
            self.cfg.collapse_ribbon = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.slider_row(ui, "g-nav", x, ry, w, "Navigation pane shade", "", self.cfg.nav_shade as f32, 0.0, 60.0, "%");
        if let Some((v, fin)) = r {
            self.cfg.nav_shade = v.round() as u8;
            self.apply(fin);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.slider_row(ui, "g-shadow", x, ry, w, "Text shadow", "", self.cfg.text_shadow as f32, 0.0, 100.0, "%");
        if let Some((v, fin)) = r {
            self.cfg.text_shadow = v.round() as u8;
            if self.cfg.text_shadow > 0 && !self.cfg.readability {
                self.cfg.readability = true;
            }
            self.apply(fin);
        }
        ry = ny;
        ui.cv.fill_rrect(x + 20.0, ry + 4.0, w - 40.0, 30.0, 15.0, Col::white(0.04));
        ui.cv.text_fit(x + 34.0, ry + 10.0, 12.0, Weight::Regular, th.text2, "Band, pills and ribbon apply to new folder windows; Restart Explorer applies them everywhere.", w - 68.0);
        y += ch + 22.0;

        // See-through
        y = self.section(ui, x, y, "See-through parts");
        let clear = self.cfg.clear_backgrounds;
        let parts: [(&str, &str, &str, bool); 4] = [
            ("p-nav", "Navigation pane", "The folder tree on the left.", self.cfg.clear_navpane),
            ("p-ribbon", "Ribbon and tab strip", "Windows 10 ribbon (Home, Share, View).", self.cfg.clear_ribbon),
            ("p-status", "Status bar", "The item count at the bottom.", self.cfg.clear_statusbar),
            ("p-address", "Address and search bar", "Glass boxes with a thin outline.", self.cfg.clear_address),
        ];
        let ch = 64.0 * 2.0 + 64.0 * parts.len() as f32;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let (ny, r) = self.toggle_row(ui, "g-clear", x, ry, w, "See-through content area", "Clears Explorer's solid backgrounds so the glass shows.", clear);
        if let Some(v) = r {
            self.cfg.clear_backgrounds = v;
            if v {
                self.cfg.glass_text = true;
            }
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        ui.enabled = clear;
        let (ny, r) = self.toggle_row(ui, "g-text", x, ry, w, "Glass text", "Redraws text so it stays crisp on glass. Needed for see-through.", self.cfg.glass_text);
        if let Some(v) = r {
            self.cfg.glass_text = v;
            self.apply(true);
        }
        ry = ny;
        for (id, t, d, on) in parts {
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, id, x, ry, w, t, d, on);
            if let Some(v) = r {
                match id {
                    "p-nav" => self.cfg.clear_navpane = v,
                    "p-ribbon" => self.cfg.clear_ribbon = v,
                    "p-status" => self.cfg.clear_statusbar = v,
                    _ => self.cfg.clear_address = v,
                }
                self.apply(true);
            }
            ry = ny;
        }
        ui.enabled = true;
        y += ch + 22.0;

        // Title bar & readability
        y = self.section(ui, x, y, "Title bar and text");
        ui.card(x, y, w, 64.0 * 2.0 + 44.0);
        let mut ry = y;
        let tdesc = if win11 { "Windows 11 already draws its title bar on glass." } else { "Glass ribbon tab strip; the caption band shrinks to the buttons." };
        let (ny, r) = self.toggle_row(ui, "g-title", x, ry, w, "Glass title bar (experimental)", tdesc, self.cfg.glass_titlebar);
        if let Some(v) = r {
            self.cfg.glass_titlebar = v;
            self.apply(true);
        }
        ry = ny;
        ui.cv.fill_rrect(x + 20.0, ry, w - 40.0, 34.0, 17.0, th.warn.a(0.08));
        ui.cv.text_fit(x + 32.0, ry + 8.0, 12.0, Weight::Regular, th.text2, "If the minimize / maximize / close buttons look wrong, turn this off.", w - 64.0);
        ry += 44.0;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "g-read", x, ry, w, "Readable text on bright wallpapers", "Soft shadow under text, and Auto tint never gets too thin.", self.cfg.readability);
        if let Some(v) = r {
            self.cfg.readability = v;
            self.apply(true);
        }
        ry = ny + 22.0;

        // v2.0: 1-click Modern System Icon Pack (translucent folders, ZIP, drives, This PC, media)
        ry = self.section(ui, x, ry, "Modern System Icons");
        let ih = 112.0;
        ui.card(x, ry, w, ih);
        ui.cv.text_fit(x + 20.0, ry + 16.0, 14.0, Weight::Semibold, th.text, "Danger OS Modern Icon Pack (16 system icons)", w - 40.0);
        ui.cv.text_fit(x + 20.0, ry + 38.0, 12.0, Weight::Regular, th.text2, "Translucent folders (shows inside previews), ZIP archives, drives, This PC, Recycle Bin & media.", w - 40.0);
        let (ok_apply, bw1) = ui.button(hid("ic-apply"), x + 20.0, ry + 66.0, "Apply Modern Icons", Some(Icon::Check), true);
        if ok_apply {
            Self::run_local_cmd("apply-modern-icons.cmd");
        }
        let (ok_rest, _) = ui.button(hid("ic-restore"), x + 32.0 + bw1, ry + 66.0, "Restore Windows Icons", Some(Icon::Refresh), false);
        if ok_rest {
            Self::run_local_cmd("restore-windows-icons.cmd");
        }
        ry + ih + 16.0
    }

    fn run_local_cmd(script: &str) {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let p = dir.join(script);
                if p.exists() {
                    let _ = std::process::Command::new("cmd")
                        .args(["/C", "start", "", &p.to_string_lossy()])
                        .spawn();
                }
            }
        }
    }


    fn set_hsv(&mut self, h: f32, s: f32, v: f32, fin: bool) {
        self.hsv = (h, s, v);
        let c = hsv_to_rgb(h, s, v);
        let rgb = c.to_u32();
        self.hsv_rgb = rgb;
        self.cfg.tint = config::hex(rgb);
        self.apply(fin);
    }

    // ==========================================================================================
    // Widgets
    // ==========================================================================================

    fn page_widgets(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Widgets", "Liquid-glass widgets on your desktop. They redraw only when something changes and pause while a full-screen or maximised window covers the desktop.");

        // --- master ---
        let mh = 120.0;
        ui.card(x, y, w, mh);
        let en = self.wdoc.enabled();
        let desc = if !self.status.widgets_found {
            "DangerOS-Widgets.exe was not found next to DangerOS.exe."
        } else if !en {
            "Off."
        } else if self.status.widgets_running {
            "Running. Right-click any widget for size, theme and more."
        } else {
            "Starting…"
        };
        let cy = ui.row_text(x + 20.0, y, w - 120.0, 64.0, "Desktop widgets", desc);
        if let Some(v) = ui.toggle(hid("w-master"), x + w - 62.0, cy, en) {
            self.wdoc.set_bool("enabled", v);
            self.widgets_changed(true);
        }
        ui.enabled = self.status.widgets_found;
        let (c, bw) = ui.button(hid("w-edit"), x + 20.0, y + 70.0, "Arrange on desktop", Some(Icon::Move), true);
        if c {
            if !en {
                self.wdoc.set_bool("enabled", true);
                self.widgets_changed(true);
            }
            self.out.push(Out::Action(Action::EditLayout));
        }
        let (c, _) = ui.button(hid("w-galdesk"), x + 32.0 + bw, y + 70.0, "Add on desktop", Some(Icon::Plus), false);
        if c {
            if !en {
                self.wdoc.set_bool("enabled", true);
                self.widgets_changed(true);
            }
            self.out.push(Out::Action(Action::OpenGallery));
        }
        ui.enabled = true;
        y += mh + 22.0;

        // --- look ---
        y = self.section(ui, x, y, "Look");
        let preset = self.wdoc.get_str("preset", "auto");
        let custom = preset == "custom";
        let tiles: [(&str, &str); 5] = [("auto", "Auto"), ("liquid", "Liquid"), ("frost", "Frost"), ("midnight", "Midnight"), ("accent", "Accent")];
        let tw = ((w - 40.0 - 4.0 * 12.0) / 5.0).floor();
        let lh = 172.0 + 64.0 * 4.0 + if custom { 64.0 } else { 0.0 };
        ui.card(x, y, w, lh);
        ui.cv.text(x + 20.0, y + 16.0, 14.0, Weight::Semibold, th.text, "Style");
        ui.cv.text_fit(x + 70.0, y + 17.0, 12.5, Weight::Regular, th.text3, "Auto follows Windows light / dark mode.", w - 200.0);
        let (ck, _) = ui.chip(hid("w-custom"), x + w - 110.0, y + 10.0, "Custom", None, custom);
        if ck {
            self.wdoc.set_str("preset", if custom { "auto" } else { "custom" });
            self.widgets_changed(true);
        }
        for (i, (key, label)) in tiles.iter().enumerate() {
            let tx = x + 20.0 + i as f32 * (tw + 12.0);
            let ty = y + 44.0;
            let r = ui.interact(hidx("w-preset", i), tx, ty, tw, 118.0);
            let sel = preset == *key;
            let hov = ui.anim(hidx("w-preset", i), if r.hovered { 1.0 } else { 0.0 }, 16.0);
            ui.cv.fill_rrect(tx, ty, tw, 118.0, 12.0, Col::white(0.04 + 0.04 * hov));
            let img_key = if *key == "auto" { "preset-liquid".to_string() } else { format!("preset-{key}") };
            ui.set_clip(Some((tx, ty, tw, 96.0)));
            if !self.draw_thumb(ui, &img_key, tx + (tw - 76.0) / 2.0, ty + 10.0, 76.0, 164.0) {
                ui.cv.fill_rrect(tx + (tw - 76.0) / 2.0, ty + 10.0, 76.0, 76.0, 12.0, Col::white(0.08));
            }
            if *key == "auto" {
                // half Liquid, half Frost
                ui.set_clip(Some((tx + tw / 2.0, ty, tw / 2.0, 96.0)));
                self.draw_thumb(ui, "preset-frost", tx + (tw - 76.0) / 2.0, ty + 10.0, 76.0, 164.0);
            }
            ui.set_clip(Some((SIDE, TOP, W - SIDE, H - TOP)));
            ui.cv.text(tx + (tw - ui.cv.text_w(12.5, Weight::Semibold, label)) / 2.0, ty + 96.0, 12.5, Weight::Semibold, if sel { th.accent } else { th.text }, label);
            if sel {
                ui.cv.stroke_rrect(tx, ty, tw, 118.0, 12.0, 2.0, th.accent);
            }
            if r.clicked && !sel {
                self.wdoc.set_str("preset", key);
                self.widgets_changed(true);
            }
        }
        let mut ry = y + 172.0;
        if custom {
            ui.divider(x + 20.0, ry, w - 40.0);
            let cy = ui.row_text(x + 20.0, ry, 140.0, 64.0, "Custom tint", "");
            let cur = self.wdoc.get_str("tint", "#1C2A3A");
            let mut sx = x + 170.0;
            for (i, (_, hex)) in TINTS.iter().enumerate() {
                let v = config::parse_hex(hex).unwrap_or(0);
                if ui.swatch(hidx("w-tint", i), sx, cy, 10.0, rgb_col(v), cur.eq_ignore_ascii_case(hex)) {
                    self.wdoc.set_str("tint", hex);
                    self.widgets_changed(true);
                }
                sx += 26.0;
            }
            let op = self.wdoc.get_int("opacity", 35).clamp(0, 100);
            if let Some((v, fin)) = ui.slider(hid("w-op"), x + w - 170.0, cy, 110.0, op as f32, 0.0, 100.0) {
                self.wdoc.set_int("opacity", v.round() as i64);
                self.widgets_changed(fin);
            }
            let pct = format!("{op}%");
            let pw = ui.cv.text_w(13.0, Weight::Semibold, &pct);
            ui.cv.text(x + w - 20.0 - pw, cy - 9.0, 13.0, Weight::Semibold, th.text, &pct);
            ry += 64.0;
        }
        ui.divider(x + 20.0, ry, w - 40.0);
        let live = self.wdoc.get_str("renderer", "glass") == "live";
        let cy = ui.row_text(x + 20.0, ry, w - 240.0, 64.0, "Renderer", if live { "Live blur: Windows acrylic. Blurs windows too; costs more." } else { "Glass: wallpaper blurred once, cached. Lightest on CPU." });
        let items = ["Glass", "Live blur"];
        let sw = ui.segmented_width(&items);
        if let Some(i) = ui.segmented(hid("w-renderer"), x + w - 20.0 - sw, cy, &items, if live { 1 } else { 0 }, &[]) {
            self.wdoc.set_str("renderer", if i == 1 { "live" } else { "glass" });
            self.widgets_changed(true);
        }
        ry += 64.0;
        ui.divider(x + 20.0, ry, w - 40.0);
        let cy = ui.row_text(x + 20.0, ry, 200.0, 64.0, "Accent and corners", "");
        let mut sx = x + 200.0;
        for (i, hex) in ACCENTS.iter().enumerate() {
            let v = config::parse_hex(hex).unwrap_or(0);
            if ui.swatch(hidx("acc", i), sx, cy, 10.0, rgb_col(v), self.cfg.accent.eq_ignore_ascii_case(hex)) {
                self.cfg.accent = hex.to_string();
                self.wdoc.set_str("accent", hex);
                self.apply(true);
                self.widgets_changed(true);
            }
            sx += 26.0;
        }
        let rad = self.wdoc.get_int("corner_radius", 22).clamp(0, 32);
        let rs = format!("{rad}px");
        let rw = ui.cv.text_w(13.0, Weight::Semibold, &rs);
        ui.cv.text(x + w - 20.0 - rw, cy - 9.0, 13.0, Weight::Semibold, th.text, &rs);
        if let Some((v, fin)) = ui.slider(hid("w-rad"), x + w - 140.0, cy, 76.0, rad as f32, 8.0, 32.0) {
            self.wdoc.set_int("corner_radius", v.round() as i64);
            self.widgets_changed(fin);
        }
        ry += 64.0;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "w-pause", x, ry, w, "Pause when covered", "No updates while a maximised or full-screen window hides the desktop.", self.wdoc.get_bool("pause_when_covered", true));
        if let Some(v) = r {
            self.wdoc.set_bool("pause_when_covered", v);
            self.widgets_changed(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (_, r) = self.toggle_row(ui, "w-follow", x, ry, w, "Match Explorer glass", "Live blur uses Explorer's material; the accent follows Explorer's.", self.cfg.widgets_follow_glass);
        if let Some(v) = r {
            self.cfg.widgets_follow_glass = v;
            self.apply(true);
            self.widgets_changed(true);
        }
        y += lh + 22.0;

        // --- gallery ---
        let items = ["Small", "Medium", "Large"];
        let sw = ui.segmented_width(&items);
        ui.cv.text(x + 2.0, y, 13.0, Weight::Semibold, th.text2, "Gallery");
        if let Some(i) = ui.segmented(hid("w-galsize"), x + w - sw, y + 6.0, &items, self.gal_size, &[]) {
            self.gal_size = i;
        }
        if self.thumbs.is_empty() {
            let (c, _) = ui.button(hid("w-thumbs"), x + 90.0, y - 8.0, "Make previews", Some(Icon::Refresh), false);
            if c {
                self.out.push(Out::Action(Action::RefreshThumbs));
            }
        }
        y += 30.0;
        let size = crate::widgets_cfg::SIZES[self.gal_size];
        let (cols, card_w, card_h) = match self.gal_size {
            0 => (3usize, 164.0f32, 164.0f32),
            1 => (2, 344.0, 164.0),
            _ => (2, 344.0, 344.0),
        };
        let colw = (w - (cols as f32 - 1.0) * 12.0) / cols as f32;
        let scale = ((colw - 48.0) / card_w).min(0.82);
        let tile_h = card_h * scale + 76.0;
        let rows = (KINDS.len() + cols - 1) / cols;
        for (i, (kind, label)) in KINDS.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let tx = x + col as f32 * (colw + 12.0);
            let ty = y + row as f32 * (tile_h + 12.0);
            ui.card(tx, ty, colw, tile_h);
            let cw = card_w * scale;
            let cx = tx + (colw - cw) / 2.0;
            if !self.draw_thumb(ui, &format!("{kind}-{size}"), cx, ty + 16.0, cw, card_w) {
                ui.cv.fill_rrect(cx, ty + 16.0, cw, card_h * scale, 16.0 * scale, Col::white(0.06));
                icons::draw(ui.cv, Icon::for_kind(kind), cx + cw / 2.0 - 14.0, ty + 16.0 + card_h * scale / 2.0 - 14.0, 28.0, th.text3);
            }
            let ly = ty + 16.0 + card_h * scale + 16.0;
            icons::draw(ui.cv, Icon::for_kind(kind), tx + 16.0, ly + 6.0, 18.0, th.accent);
            ui.cv.text_fit(tx + 42.0, ly + 6.0, 13.5, Weight::Semibold, th.text, label, colw - 140.0);
            let (c, _) = ui.button(hidx("w-add", i), tx + colw - 86.0, ly - 2.0, "Add", Some(Icon::Plus), true);
            if c {
                let sw = if self.status.screen_w > 0 { self.status.screen_w } else { 1920 };
                self.wdoc.add(kind, size, sw);
                if !self.wdoc.enabled() {
                    self.wdoc.set_bool("enabled", true);
                }
                self.widgets_changed(true);
            }
        }
        y += rows as f32 * (tile_h + 12.0) + 10.0;

        // --- your widgets ---
        y = self.section(ui, x, y, "Your widgets");
        let n = self.wdoc.count();
        if n == 0 {
            ui.card(x, y, w, 64.0);
            ui.cv.text(x + 20.0, y + 22.0, 13.0, Weight::Regular, th.text2, "No widgets yet. Add one from the gallery above.");
            return y + 64.0 + 16.0;
        }
        let has_opts = |k: &str| matches!(k, "clock" | "weather" | "notes" | "launcher" | "todo" | "countdown" | "timer" | "worldclock" | "photo");
        let row_h = |s: &App, i: usize| -> f32 {
            let k = s.wdoc.kind(i);
            let extra = if k == "weather" && s.city_results.0 == i && !s.city_results.1.is_empty() { 44.0 } else { 0.0 };
            if has_opts(&k) {
                126.0 + extra
            } else {
                76.0
            }
        };
        let total: f32 = (0..n).map(|i| row_h(self, i)).sum();
        ui.card(x, y, w, total);
        let mut ry = y;
        let mut remove: Option<usize> = None;
        for i in 0..n {
            let kind = self.wdoc.kind(i);
            let rh = row_h(self, i);
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            ui.cv.fill_rrect(x + 20.0, ry + 18.0, 40.0, 40.0, 10.0, th.accent.a(0.14));
            icons::draw(ui.cv, Icon::for_kind(&kind), x + 30.0, ry + 28.0, 20.0, th.accent);
            let vis = self.wdoc.wbool(i, "visible", true);
            ui.cv.text(x + 74.0, ry + 16.0, 14.0, Weight::Semibold, th.text.mul_a(if vis { 1.0 } else { 0.5 }), kind_label(&kind));
            let theme = self.wdoc.wstr(i, "theme", "");
            let tlabel = match theme.as_str() {
                "liquid" => "Liquid",
                "frost" => "Frost",
                "midnight" => "Midnight",
                "accent" => "Accent",
                _ => "Theme: same",
            };
            let (c, _) = ui.chip(hidx("w-theme", i), x + 74.0, ry + 38.0, tlabel, None, !theme.is_empty());
            if c {
                let next = match theme.as_str() {
                    "" => "liquid",
                    "liquid" => "frost",
                    "frost" => "midnight",
                    "midnight" => "accent",
                    _ => "",
                };
                self.wdoc.wset(i, "theme", Value::String(next.into()));
                self.widgets_changed(true);
            }
            if ui.icon_button(hidx("w-del", i), x + w - 54.0, ry + 20.0, 34.0, Icon::Trash, true) {
                remove = Some(i);
            }
            if let Some(v) = ui.toggle(hidx("w-vis", i), x + w - 116.0, ry + 37.0, vis) {
                self.wdoc.wset(i, "visible", Value::Boolean(v));
                self.widgets_changed(true);
            }
            let sitems = ["S", "M", "L"];
            let cur = self.wdoc.wstr(i, "size", crate::widgets_cfg::default_size(&kind));
            let ssel = crate::widgets_cfg::SIZES.iter().position(|s| *s == cur).unwrap_or(0);
            let ssw = ui.segmented_width(&sitems);
            if let Some(si) = ui.segmented(hidx("w-size", i), x + w - 140.0 - ssw, ry + 37.0, &sitems, ssel, &[]) {
                self.wdoc.wset(i, "size", Value::String(crate::widgets_cfg::SIZES[si].into()));
                self.widgets_changed(true);
            }
            let ky = ry + 78.0;
            self.widget_options(ui, i, &kind, x, ky, w);
            ry += rh;
        }
        if let Some(i) = remove {
            self.wdoc.remove(i);
            self.text_bufs.clear();
            self.city_results = (usize::MAX, vec![]);
            self.widgets_changed(true);
        }
        ry + 16.0
    }

    /// A text box bound to a widget key; returns the text when committed (Enter / focus loss).
    #[allow(clippy::too_many_arguments)]
    fn wtext(&mut self, ui: &mut Ui, i: usize, key: &str, tag: &str, x: f32, y: f32, w: f32, placeholder: &str) -> Option<String> {
        let id = hidx(tag, i);
        let cur = self.wdoc.wstr(i, key, "");
        let mut t = self.buf(id, &cur);
        if ui.st.focus != Some(id) && t != cur {
            t = cur.clone();
        }
        let mut out = None;
        if let Some(fin) = ui.textbox(id, x, y, w, &mut t, placeholder) {
            if fin {
                out = Some(t.clone());
            }
        }
        self.set_buf(id, t);
        out
    }

    fn widget_options(&mut self, ui: &mut Ui, i: usize, kind: &str, x: f32, ky: f32, w: f32) {
        let th = ui.th;
        let x0 = x + 74.0;
        match kind {
            "clock" => {
                let mut cx = x0;
                const STYLES: [(&str, &str); 8] = [
                    ("ios", "iOS"), ("kinetic", "Kinetic"), ("stacked", "Stacked"), ("horizon", "Horizon"),
                    ("pixel", "Pixel"), ("flip", "Flip"), ("analog", "Analog"), ("minimal", "Minimal"),
                ];
                let cur_st = self.wdoc.wstr(i, "style", "ios");
                let st_idx = STYLES.iter().position(|(id, _)| *id == cur_st).unwrap_or(0);
                let st_lbl = format!("Style: {}", STYLES[st_idx].1);
                let (c, cw) = ui.chip(hidx("c-style", i), cx, ky, &st_lbl, None, true);
                if c {
                    let next = STYLES[(st_idx + 1) % STYLES.len()].0;
                    self.wdoc.wset(i, "style", Value::String(next.into()));
                    if matches!(next, "kinetic" | "stacked" | "horizon") {
                        self.wdoc.wset(i, "frameless", Value::Boolean(true));
                    }
                    self.widgets_changed(true);
                }
                cx += cw + 8.0;
                for (key, label, def) in [("frameless", "No BG", false), ("seconds", "Seconds", false), ("format24", "24-hour", true)] {
                    let on = self.wdoc.wbool(i, key, def);
                    let (c, cw) = ui.chip(hidx(&format!("c-{key}"), i), cx, ky, label, on.then_some(Icon::Check), on);
                    if c {
                        self.wdoc.wset(i, key, Value::Boolean(!on));
                        self.widgets_changed(true);
                    }
                    cx += cw + 10.0;
                }
                let analog = self.wdoc.wstr(i, "style", "digital") == "analog";
                let (c, _) = ui.chip(hidx("c-analog", i), cx, ky, "Analog", analog.then_some(Icon::Check), analog);
                if c {
                    self.wdoc.wset(i, "style", Value::String(if analog { "digital" } else { "analog" }.into()));
                    self.widgets_changed(true);
                }
            }
            "weather" => {
                let city = self.wdoc.wstr(i, "city", "auto");
                let auto = city.trim().is_empty() || city.eq_ignore_ascii_case("auto");
                let (c, aw) = ui.chip(hidx("wx-auto", i), x0, ky, "Find me by IP", auto.then_some(Icon::Check), auto);
                if c && !auto {
                    self.wdoc.wset(i, "city", Value::String("auto".into()));
                    self.widgets_changed(true);
                }
                let bx = x0 + aw + 10.0;
                let id = hidx("city", i);
                let shown = if auto { String::new() } else { city.clone() };
                let mut t = self.buf(id, &shown);
                if ui.st.focus != Some(id) && t != shown {
                    t = shown.clone();
                }
                if let Some(fin) = ui.textbox(id, bx, ky - 1.0, 160.0, &mut t, "Search a city") {
                    if fin && !t.trim().is_empty() && t.trim() != shown.trim() {
                        self.out.push(Out::Action(Action::CitySearch(t.trim().to_string())));
                        self.city_results = (i, vec![]);
                    }
                }
                self.set_buf(id, t.clone());
                let (c, _) = ui.button(hidx("wx-search", i), bx + 170.0, ky - 2.0, "Search", None, false);
                if c && !t.trim().is_empty() {
                    self.out.push(Out::Action(Action::CitySearch(t.trim().to_string())));
                    self.city_results = (i, vec![]);
                }
                let items = ["°C", "°F"];
                let sel = if self.wdoc.wstr(i, "units", "metric") == "imperial" { 1 } else { 0 };
                let usw = ui.segmented_width(&items);
                if let Some(s) = ui.segmented(hidx("units", i), x + w - 20.0 - usw, ky + 15.0, &items, sel, &[]) {
                    self.wdoc.wset(i, "units", Value::String(if s == 1 { "imperial" } else { "metric" }.into()));
                    self.widgets_changed(true);
                }
                if self.city_results.0 == i && !self.city_results.1.is_empty() {
                    let mut cx = x0;
                    let res = self.city_results.1.clone();
                    for (j, (label, value)) in res.iter().enumerate() {
                        let lw = ui.cv.text_w(12.5, Weight::Regular, label) + 26.0;
                        if cx + lw > x + w - 20.0 {
                            break;
                        }
                        let (c, used) = ui.chip(hidx("wx-res", i * 16 + j), cx, ky + 42.0, label, None, false);
                        if c {
                            self.wdoc.wset(i, "city", Value::String(value.clone()));
                            self.city_results = (usize::MAX, vec![]);
                            self.widgets_changed(true);
                        }
                        cx += used + 8.0;
                    }
                }
            }
            "notes" => {
                if let Some(t) = self.wtext(ui, i, "text", "note", x0, ky - 1.0, w - 74.0 - 20.0, "Note text") {
                    self.wdoc.wset(i, "text", Value::String(t));
                    self.widgets_changed(true);
                }
            }
            "countdown" => {
                if let Some(t) = self.wtext(ui, i, "text", "cd-title", x0, ky - 1.0, 200.0, "Title") {
                    self.wdoc.wset(i, "text", Value::String(t));
                    self.widgets_changed(true);
                }
                if let Some(t) = self.wtext(ui, i, "target", "cd-date", x0 + 212.0, ky - 1.0, 170.0, "YYYY-MM-DD HH:MM") {
                    self.wdoc.wset(i, "target", Value::String(t.trim().to_string()));
                    self.widgets_changed(true);
                }
            }
            "timer" => {
                let items = ["Pomodoro", "Timer"];
                let sel = if self.wdoc.wstr(i, "mode", "pomodoro") == "timer" { 1 } else { 0 };
                let msw = ui.segmented_width(&items);
                if let Some(s) = ui.segmented(hidx("tm-mode", i), x0, ky + 15.0, &items, sel, &[]) {
                    self.wdoc.wset(i, "mode", Value::String(if s == 1 { "timer" } else { "pomodoro" }.into()));
                    self.widgets_changed(true);
                }
                let mins = self.wdoc.wnum(i, "minutes", 25.0).clamp(1.0, 120.0);
                let lx = x0 + msw + 20.0;
                ui.cv.text(lx, ky + 6.0, 12.5, Weight::Regular, th.text2, &format!("{} min", mins as i64));
                if let Some((v, fin)) = ui.slider(hidx("tm-min", i), lx + 56.0, ky + 15.0, 100.0, mins as f32, 5.0, 90.0) {
                    self.wdoc.wset(i, "minutes", Value::Integer((v / 5.0).round() as i64 * 5));
                    self.widgets_changed(fin);
                }
                if sel == 0 {
                    let br = self.wdoc.wnum(i, "break_minutes", 5.0).clamp(1.0, 60.0);
                    let bx = lx + 176.0;
                    ui.cv.text(bx, ky + 6.0, 12.5, Weight::Regular, th.text2, &format!("{} break", br as i64));
                    if let Some((v, fin)) = ui.slider(hidx("tm-br", i), bx + 66.0, ky + 15.0, 60.0, br as f32, 1.0, 30.0) {
                        self.wdoc.wset(i, "break_minutes", Value::Integer(v.round() as i64));
                        self.widgets_changed(fin);
                    }
                }
            }
            "worldclock" => {
                let cur = self.wdoc.zones_text(i);
                let id = hidx("zones", i);
                let mut t = self.buf(id, &cur);
                if ui.st.focus != Some(id) && t != cur {
                    t = cur.clone();
                }
                if let Some(fin) = ui.textbox(id, x0, ky - 1.0, w - 74.0 - 20.0, &mut t, "London = GMT Standard Time; Tokyo = Tokyo Standard Time") {
                    if fin {
                        self.wdoc.set_zones_text(i, &t);
                        self.widgets_changed(true);
                    }
                }
                self.set_buf(id, t);
            }
            "photo" => {
                if let Some(t) = self.wtext(ui, i, "folder", "ph-folder", x0, ky - 1.0, 230.0, "Folder with photos") {
                    self.wdoc.wset(i, "folder", Value::String(t.trim().to_string()));
                    self.widgets_changed(true);
                }
                let (c, bw) = ui.button(hidx("ph-browse", i), x0 + 240.0, ky - 2.0, "Browse", Some(Icon::Folder), false);
                if c {
                    self.out.push(Out::Action(Action::PickFolder(i)));
                }
                let iv = self.wdoc.wnum(i, "interval", 10.0).clamp(1.0, 120.0);
                let lx = x0 + 252.0 + bw;
                ui.cv.text(lx, ky + 6.0, 12.5, Weight::Regular, th.text2, &format!("{} min", iv as i64));
                let sw = (x + w - 24.0 - lx - 52.0).max(40.0);
                if let Some((v, fin)) = ui.slider(hidx("ph-iv", i), lx + 52.0, ky + 15.0, sw, iv as f32, 1.0, 60.0) {
                    self.wdoc.wset(i, "interval", Value::Integer(v.round() as i64));
                    self.widgets_changed(fin);
                }
            }
            "todo" => {
                let (n, done) = self.wdoc.todo_count(i);
                ui.cv.text_fit(x0, ky + 6.0, 13.0, Weight::Regular, th.text2, &format!("{n} items, {done} done. Add, tick and delete them right on the desktop."), w - 94.0);
            }
            "launcher" => {
                let items = self.wdoc.launcher_items(i);
                let mut lx = x0;
                let mut del: Option<usize> = None;
                for (j, (name, _)) in items.iter().enumerate() {
                    let label = format!("{name}  ×");
                    let lw = ui.cv.text_w(12.5, Weight::Regular, &label) + 26.0;
                    if lx + lw > x + w - 140.0 {
                        break;
                    }
                    let (c, used) = ui.chip(hidx("li", i * 64 + j), lx, ky, &label, None, false);
                    if c {
                        del = Some(j);
                    }
                    lx += used + 8.0;
                }
                if let Some(j) = del {
                    let mut it = items.clone();
                    it.remove(j);
                    self.wdoc.set_launcher_items(i, &it);
                    self.widgets_changed(true);
                }
                let (c, _) = ui.button(hidx("l-add", i), x + w - 132.0, ky - 2.0, "Add app", Some(Icon::Plus), false);
                if c {
                    self.out.push(Out::Action(Action::PickApp(i)));
                }
            }
            _ => {}
        }
    }

    // ==========================================================================================
    // Performance
    // ==========================================================================================


    // ==========================================================================================
    // Themes
    // ==========================================================================================
    fn page_themes(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Themes", "One click sets the look of File Explorer, the widgets and the dock together. You can still fine-tune each one on its own page.");
        let tw = ((w - 16.0) / 2.0).floor();
        let tile_h = 236.0;
        for (i, t) in THEMES.iter().enumerate() {
            let tx = x + (i % 2) as f32 * (tw + 16.0);
            let ty = y + (i / 2) as f32 * (tile_h + 16.0);
            if self.theme_tile(ui, hidx("th-tile", i), tx, ty, tw, tile_h, t.0, t.1, t.2) {
                self.apply_theme(t.0);
            }
        }
        y += 2.0 * (tile_h + 16.0) + 12.0;

        y = self.section(ui, x, y, "Accent colour");
        let ch = 76.0;
        ui.card(x, y, w, ch);
        ui.cv.text(x + 20.0, y + 14.0, 13.5, Weight::Regular, th.text, "Pills, switches and highlights");
        ui.cv.text(x + 20.0, y + 36.0, 12.0, Weight::Regular, th.text2, "Used by Explorer selection, widgets, the dock and this window.");
        let mut sx = x + w - 20.0 - 13.0 - (ACCENTS.len() as f32 - 1.0) * 32.0;
        for (i, hex) in ACCENTS.iter().enumerate() {
            let v = config::parse_hex(hex).unwrap_or(0);
            if ui.swatch(hidx("th-acc", i), sx, y + ch / 2.0, 12.0, rgb_col(v), self.cfg.accent.eq_ignore_ascii_case(hex)) {
                self.cfg.accent = hex.to_string();
                self.wdoc.set_str("accent", hex);
                self.apply(true);
                self.widgets_changed(true);
                self.dock_changed(true);
            }
            sx += 32.0;
        }
        y += ch + 22.0;

        y = self.section(ui, x, y, "Motion");
        let ch = 64.0;
        ui.card(x, y, w, ch);
        let (_, r) = self.toggle_row(ui, "th-motion", x, y, w, "Reduce motion", "Fewer animations in this window and the dock (no magnification springs).", self.cfg.reduce_motion);
        if let Some(v) = r {
            self.cfg.reduce_motion = v;
            self.apply(true);
            self.ddoc.set_bool("reduce_motion", v);
            self.dock_changed(true);
        }
        y + ch + 16.0
    }

    // ==========================================================================================
    // Dock
    // ==========================================================================================
    fn page_dock(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Dock", "A floating glass dock for your apps. It only wakes up when you point at it or an app opens or closes, so it costs nothing at idle.");

        // master + preview
        let mh = 196.0;
        ui.card(x, y, w, mh);
        let en = self.ddoc.enabled();
        let desc = if !self.status.dock_found {
            "DangerOS-Dock.exe was not found next to DangerOS.exe."
        } else if !en {
            "Off."
        } else if self.status.dock_running {
            "Running. Right-click an icon to pin, unpin or close it."
        } else {
            "Starting…"
        };
        let cy = ui.row_text(x + 20.0, y, w - 120.0, 64.0, "Danger OS Dock", desc);
        if let Some(v) = ui.toggle(hid("d-master"), x + w - 64.0, cy, en) {
            self.ddoc.set_bool("enabled", v);
            if !v && self.ddoc.taskbar() == "hide" {
                self.ddoc.set_str("taskbar", "keep");
            }
            self.dock_changed(true);
        }
        // preview strip: a slice of wallpaper with the dock on it
        let (px, py, pw, ph) = (x + 20.0, y + 70.0, w - 40.0, 108.0);
        ui.cv.fill_rrect(px, py, pw, ph, 12.0, Col::black(0.2));
        ui.set_clip(Some((px, py, pw, ph)));
        self.cached_art(ui, "dock-wall".into(), px, py, pw, ph, move |cv| fake_wallpaper(cv, px, py - 200.0, pw, ph + 200.0, 12.0));
        ui.set_clip(Some((SIDE + 1.0, TOP, W - SIDE - 2.0, H - TOP - 2.0)));
        let apps = self.ddoc.apps();
        let style = self.ddoc.get_str("style", "gallery");
        let isz = (self.ddoc.icon_size() * 0.92).min(54.0);
        self.preview_dock(ui, px + pw / 2.0, py + ph - 12.0, isz, &apps, &style);
        ui.cv.stroke_rrect(px, py, pw, ph, 12.0, 1.0, Col::white(0.08));
        y += mh + 22.0;

        // dock styles: one dock for the whole suite, in seven looks
        y = self.section(ui, x, y, "Dock style");
        let cur = self.ddoc.preset();
        let cols = 4usize;
        let (gap, tile_h) = (12.0, 132.0);
        let tw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let style_now = self.ddoc.get_str("style", "gallery");
        for (i, (key, label, desc)) in crate::dock_look::PRESETS.iter().enumerate() {
            let (cx_, cy_) = (i % cols, i / cols);
            let tx = x + cx_ as f32 * (tw + gap);
            let ty0 = y + cy_ as f32 * (tile_h + gap);
            let id = hidx("d-preset", i);
            let r = ui.interact(id, tx, ty0, tw, tile_h);
            let hov = ui.spring(id, if r.hovered { 1.0 } else { 0.0 }, 6.0, 0.9);
            let sel = cur == *key;
            let ty = ty0 - 2.0 * hov;
            if hov > 0.01 {
                ui.cv.soft_shadow(tx, ty + 2.0, tw, tile_h, 14.0, 8.0, 3.0, 0.35 * hov);
            }
            ui.card(tx, ty, tw, tile_h);
            // the look in miniature
            let (mx, my, mw, mh2) = (tx + 10.0, ty + 10.0, tw - 20.0, 62.0);
            ui.cv.fill_rrect_grad(mx, my, mw, mh2, 9.0, &[(0.0, Col::rgb(0x2B2A4A)), (1.0, Col::rgb(0x121220))], false);
            let st = if *key == "islands" { "gallery" } else { crate::dock_look::preset_bundle(key).0 };
            let st = if sel { style_now.as_str() } else { st };
            let s = 12.0;
            if *key == "islands" {
                // three islands, like Danger Files' dock
                let bw = [mw * 0.24, mw * 0.36, mw * 0.2];
                let mut bx = mx + 6.0;
                for (k, bw) in bw.iter().enumerate() {
                    crate::dock_look::draw_panel(ui.cv, bx, my + mh2 - 22.0, *bw, 16.0, "floating", st);
                    if k == 1 {
                        for j in 0..4 {
                            let c = if j == 0 { Col::rgb(crate::dock_look::ACCENT) } else { Col::white(0.55) };
                            ui.cv.fill_rrect(bx + 5.0 + j as f32 * 13.0, my + mh2 - 19.0, 10.0, 10.0, 3.0, c);
                        }
                    }
                    bx += bw + mw * 0.06;
                }
            } else {
                let shape = crate::dock_look::Shape::of(key);
                let n = 5.0;
                let dw = n * s + (n - 1.0) * 4.0 + 12.0;
                let dh = s + 10.0;
                let dx = mx + (mw - dw) / 2.0;
                let dy = my + mh2 - dh - shape.bottom_margin() * 0.5;
                ui.set_clip(Some((mx, my, mw, mh2)));
                crate::dock_look::draw_panel(ui.cv, dx, dy, dw, dh, key, st);
                ui.set_clip(Some((SIDE + 1.0, TOP, W - SIDE - 2.0, H - TOP - 2.0)));
                for j in 0..5 {
                    let c = if j == 0 { Col::rgb(crate::dock_look::ACCENT) } else { Col::white(if st == "frost" { 0.0 } else { 0.55 }).lerp(Col::rgb(0x8A8FA8), if st == "frost" { 1.0 } else { 0.0 }) };
                    let ix = dx + 6.0 + j as f32 * (s + 4.0);
                    if shape == crate::dock_look::Shape::Minimal {
                        ui.cv.soft_shadow(ix, dy + 5.0, s, s, 3.0, 3.0, 1.0, 0.4);
                    }
                    ui.cv.fill_rrect(ix, dy + 5.0, s, s, 3.5, c);
                }
            }
            ui.cv.text(tx + 12.0, ty + 82.0, 13.0, Weight::Semibold, th.text, label);
            ui.cv.text_wrap(tx + 12.0, ty + 100.0, 10.5, Weight::Regular, th.text2, desc, tw - 24.0, 13.0);
            if sel {
                ui.cv.stroke_rrect(tx - 1.0, ty - 1.0, tw + 2.0, tile_h + 2.0, 15.0, 2.0, th.accent);
                ui.cv.fill_circle(tx + tw - 18.0, ty + 88.0, 8.0, th.accent);
                icons::draw(ui.cv, Icon::Check, tx + tw - 24.0, ty + 82.0, 12.0, th.on_accent);
            }
            if r.clicked && !sel {
                self.ddoc.apply_preset(key);
                self.dock_changed(true);
            }
        }
        let rows = (crate::dock_look::PRESETS.len() + cols - 1) / cols;
        y += rows as f32 * (tile_h + gap) - gap + 8.0;
        let note = if cur == "islands" {
            "Islands is Danger Files' own dock: Danger OS runs it in place of its own, so there is still only one dock."
        } else {
            "Right-click the dock to switch styles any time. Animations follow Reduce motion and Windows' animation setting."
        };
        ui.cv.text_fit(x + 4.0, y, 12.0, Weight::Regular, th.text3, note, w);
        y += 26.0;

        // look and motion
        y = self.section(ui, x, y, "Look and motion");
        let mag = self.ddoc.get_bool("magnify", true);
        let ch = 64.0 + 52.0 + 64.0 + if mag { 52.0 } else { 0.0 } + 64.0;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let cy = ui.row_text(x + 20.0, ry, w - 300.0, 64.0, "Style", "The dock's glass, matching the gallery panel.");
        let items: Vec<&str> = crate::dock_cfg::STYLES.iter().map(|s| s.1).collect();
        let sel = crate::dock_cfg::STYLES.iter().position(|s| s.0 == style).unwrap_or(0);
        let sw = ui.segmented_width(&items);
        if let Some(i) = ui.segmented(hid("d-style"), x + w - 20.0 - sw, cy, &items, sel, &[]) {
            self.ddoc.set_str("style", crate::dock_cfg::STYLES[i].0);
            self.dock_changed(true);
        }
        ry += 64.0;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.slider_row(ui, "d-size", x, ry, w, "Icon size", "", self.ddoc.icon_size(), 32.0, 72.0, " px");
        if let Some((v, fin)) = r {
            self.ddoc.set_int("icon_size", v.round() as i64);
            let ms = self.ddoc.get_int("magnify_size", 76).max(v.round() as i64);
            self.ddoc.set_int("magnify_size", ms);
            self.dock_changed(fin);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-mag", x, ry, w, "Magnification", "Icons swell smoothly under the pointer, like macOS.", mag);
        if let Some(v) = r {
            self.ddoc.set_bool("magnify", v);
            self.dock_changed(true);
        }
        ry = ny;
        if mag {
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.slider_row(ui, "d-magsize", x, ry, w, "Magnified size", "", self.ddoc.magnify_size(), self.ddoc.icon_size(), 128.0, " px");
            if let Some((v, fin)) = r {
                self.ddoc.set_int("magnify_size", v.round() as i64);
                self.dock_changed(fin);
            }
            ry = ny;
        }
        ui.divider(x + 20.0, ry, w - 40.0);
        let (_, r) = self.toggle_row(ui, "d-bounce", x, ry, w, "Bounce when an app opens", "Until its window shows up, at most three bounces.", self.ddoc.get_bool("bounce", true));
        if let Some(v) = r {
            self.ddoc.set_bool("bounce", v);
            self.dock_changed(true);
        }
        y += ch + 22.0;

        // behaviour
        y = self.section(ui, x, y, "Behaviour");
        let monitors = self.status.monitors.max(1) as usize;
        let ch = 64.0 * 5.0 + if monitors > 1 { 64.0 } else { 0.0 };
        ui.card(x, y, w, ch);
        let mut ry = y;
        let auto = self.ddoc.get_bool("autohide", false);
        let (ny, r) = self.toggle_row(ui, "d-auto", x, ry, w, "Automatically hide", "Slides away; point at the bottom edge of the screen to bring it back.", auto);
        if let Some(v) = r {
            self.ddoc.set_bool("autohide", v);
            self.dock_changed(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        ui.enabled = !auto;
        let (ny, r) = self.toggle_row(ui, "d-reserve", x, ry, w, "Keep windows clear of the dock", "Maximised windows stop above it, so it never covers them.", self.ddoc.get_bool("reserve_space", true));
        if let Some(v) = r {
            self.ddoc.set_bool("reserve_space", v);
            self.dock_changed(true);
        }
        ui.enabled = true;
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-running", x, ry, w, "Show open apps that aren't pinned", "They appear after your pinned apps while they run.", self.ddoc.get_bool("show_running", true));
        if let Some(v) = r {
            self.ddoc.set_bool("show_running", v);
            self.dock_changed(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-ind", x, ry, w, "Dots under open apps", "", self.ddoc.get_bool("indicators", true));
        if let Some(v) = r {
            self.ddoc.set_bool("indicators", v);
            self.dock_changed(true);
        }
        let ny = ny + 12.0;
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-stacks", x, ry, w, "Downloads and Recycle Bin", "On the right of the dock, after a divider.", self.ddoc.get_bool("stacks", true));
        if let Some(v) = r {
            self.ddoc.set_bool("stacks", v);
            self.dock_changed(true);
        }
        ry = ny;
        if monitors > 1 {
            ui.divider(x + 20.0, ry, w - 40.0);
            let cy = ui.row_text(x + 20.0, ry, 200.0, 64.0, "Display", "");
            let mut names: Vec<String> = vec!["Main".into()];
            for i in 2..=monitors.min(4) {
                names.push(format!("Display {i}"));
            }
            let items: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            let cur = self.ddoc.get_str("monitor", "primary");
            let sel = cur.parse::<usize>().ok().filter(|n| *n >= 2 && *n <= items.len()).map(|n| n - 1).unwrap_or(0);
            let sw = ui.segmented_width(&items);
            if let Some(i) = ui.segmented(hid("d-mon"), x + w - 20.0 - sw, cy, &items, sel, &[]) {
                if i == 0 {
                    self.ddoc.set_str("monitor", "primary");
                } else {
                    self.ddoc.set_str("monitor", &(i + 1).to_string());
                }
                self.dock_changed(true);
            }
        }
        // v1.2: Top Bar & Control Center settings
        y += ch + 22.0;
        y = self.section(ui, x, y, "Top Bar & Control Center");
        let tb_on = self.ddoc.get_bool("topbar", true);
        let tbh = if tb_on { 64.0 * 5.0 } else { 64.0 };
        ui.card(x, y, w, tbh);
        let mut try_ = y;
        let (ny, r) = self.toggle_row(ui, "d-topbar", x, try_, w, "macOS Glass Top Bar", "Shows active app, Desktops switcher, Control Center, and clock at the top.", tb_on);
        if let Some(v) = r {
            self.ddoc.set_bool("topbar", v);
            self.dock_changed(true);
        }
        try_ = ny;
        if tb_on {
            ui.divider(x + 20.0, try_, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "d-tb-auto", x, try_, w, "Auto-hide Top Bar", "Hides at the top edge; move pointer to top of screen to reveal.", self.ddoc.get_bool("topbar_autohide", false));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_autohide", v);
                self.dock_changed(true);
            }
            try_ = ny;
            ui.divider(x + 20.0, try_, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "d-tb-ram", x, try_, w, "Show live RAM %", "Displays memory usage in the top bar (click opens Task Manager).", self.ddoc.get_bool("topbar_ram", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_ram", v);
                self.dock_changed(true);
            }
            try_ = ny;
            ui.divider(x + 20.0, try_, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "d-tb-media", x, try_, w, "Show Media controls", "Quick Prev / Play-Pause / Next buttons for Spotify, YouTube, and VLC.", self.ddoc.get_bool("topbar_media", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_media", v);
                self.dock_changed(true);
            }
            try_ = ny;
            ui.divider(x + 20.0, try_, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "d-tb-snip", x, try_, w, "Show Quick Snip button", "One-click screenshot tool right in the top bar.", self.ddoc.get_bool("topbar_snip", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_snip", v);
                self.dock_changed(true);
            }
            let _ = ny;
        }
        y += tbh + 22.0;

        // v1.2: Spotlight, Previews, Hot Corners & Dock Buttons
        y = self.section(ui, x, y, "Spotlight, Previews & Hot Corners");
        let exh = 64.0 * 5.0;
        ui.card(x, y, w, exh);
        let mut ery = y;
        let (ny, r) = self.toggle_row(ui, "d-hoverprev", x, ery, w, "Live hover window & browser profiles", "Shows real live DWM window previews and browser profiles on hover.", self.ddoc.get_bool("hover_preview", true));
        if let Some(v) = r {
            self.ddoc.set_bool("hover_preview", v);
            self.dock_changed(true);
        }
        ery = ny;
        ui.divider(x + 20.0, ery, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-corners", x, ery, w, "Clickable screen hot corners", "Bottom-right = Home/Desktop, Bottom-left = Start, Top-left = Desktops.", self.ddoc.get_bool("hot_corners", true));
        if let Some(v) = r {
            self.ddoc.set_bool("hot_corners", v);
            self.dock_changed(true);
        }
        ery = ny;
        ui.divider(x + 20.0, ery, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-startbtn", x, ery, w, "Start button on dock", "Borderless Windows Start icon on the left of the dock.", self.ddoc.get_bool("show_start", true));
        if let Some(v) = r {
            self.ddoc.set_bool("show_start", v);
            self.dock_changed(true);
        }
        ery = ny;
        ui.divider(x + 20.0, ery, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-homebtn", x, ery, w, "Home (Desktop) button on dock", "One-click Show Desktop button on the dock.", self.ddoc.get_bool("show_home", true));
        if let Some(v) = r {
            self.ddoc.set_bool("show_home", v);
            self.dock_changed(true);
        }
        ery = ny;
        ui.divider(x + 20.0, ery, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "d-spotbtn", x, ery, w, "Spotlight AI button on dock", "Opens glassy Apple-style Spotlight search (also works via Alt+Space).", self.ddoc.get_bool("show_spotlight", true));
        if let Some(v) = r {
            self.ddoc.set_bool("show_spotlight", v);
            self.dock_changed(true);
        }
        let _ = ny;
        y += exh - ch;

        y += ch + 22.0;

        // taskbar
        y = self.section(ui, x, y, "Windows taskbar");
        let tb = self.ddoc.taskbar();
        let extra = match tb.as_str() {
            "glass" => 64.0,
            "hide" => 48.0,
            _ => 0.0,
        };
        let ch = 76.0 + extra;
        ui.card(x, y, w, ch);
        let tdesc = match tb.as_str() {
            "glass" => "Translucent taskbar in your tint. Works without the dock too.",
            "hide" => "Hidden while the dock runs; it comes back when the dock quits.",
            _ => "Left as it is.",
        };
        let cy = ui.row_text(x + 20.0, y + 6.0, w - 320.0, 64.0, "Taskbar", tdesc);
        let items = ["Keep", "Glass", "Hide"];
        let sel = match tb.as_str() {
            "glass" => 1,
            "hide" => 2,
            _ => 0,
        };
        let sw = ui.segmented_width(&items);
        if let Some(i) = ui.segmented(hid("d-taskbar"), x + w - 20.0 - sw, cy, &items, sel, &[false, false, !en]) {
            self.ddoc.set_str("taskbar", ["keep", "glass", "hide"][i]);
            self.dock_changed(true);
        }
        let mut ry = y + 76.0;
        if tb == "glass" {
            ui.divider(x + 20.0, ry, w - 40.0);
            let (_, r) = self.slider_row(ui, "d-tbop", x, ry, w, "Taskbar tint", "", self.ddoc.get_int("taskbar_opacity", 60) as f32, 0.0, 100.0, "%");
            if let Some((v, fin)) = r {
                self.ddoc.set_int("taskbar_opacity", v.round() as i64);
                self.dock_changed(fin);
            }
            ry += 64.0;
        } else if tb == "hide" {
            ui.cv.fill_rrect(x + 20.0, ry - 4.0, w - 40.0, 36.0, 18.0, th.warn.a(0.08));
            ui.cv.text_fit(x + 34.0, ry + 4.0, 12.0, Weight::Regular, th.text2, "If the taskbar ever stays hidden: disable.cmd brings it back.", w - 200.0);
            let (c, _) = ui.button(hid("d-restore"), x + w - 150.0, ry - 3.0, "Show it now", None, false);
            if c {
                self.ddoc.set_str("taskbar", "keep");
                self.dock_changed(true);
                self.out.push(Out::Action(Action::RestoreTaskbar));
            }
            ry += 48.0;
        }
        let _ = ry;
        y += ch + 22.0;

        // pinned apps
        y = self.section(ui, x, y, "Pinned apps");
        let n = apps.len();
        let row_h = 56.0;
        let ch = row_h * n as f32 + 62.0;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let mut act: Option<(usize, u8)> = None;
        for (i, (name, path)) in apps.iter().enumerate() {
            if i > 0 {
                ui.divider(x + 64.0, ry, w - 84.0);
            }
            self.app_icon(ui, x + 20.0, ry + 12.0, 32.0, name, path);
            ui.cv.text_fit(x + 66.0, ry + 9.0, 13.5, Weight::Semibold, th.text, name, w - 260.0);
            ui.cv.text_fit(x + 66.0, ry + 29.0, 11.5, Weight::Regular, th.text3, path, w - 260.0);
            let bx = x + w - 20.0 - 32.0;
            if ui.icon_button(hidx("d-del", i), bx, ry + 12.0, 32.0, Icon::Trash, true) {
                act = Some((i, 0));
            }
            ui.enabled = i + 1 < n;
            if ui.icon_button(hidx("d-dn", i), bx - 38.0, ry + 12.0, 32.0, Icon::ArrowDown, false) {
                act = Some((i, 2));
            }
            ui.enabled = i > 0;
            if ui.icon_button(hidx("d-up", i), bx - 76.0, ry + 12.0, 32.0, Icon::ArrowUp, false) {
                act = Some((i, 1));
            }
            ui.enabled = true;
            ry += row_h;
        }
        if n > 0 {
            ui.divider(x + 20.0, ry, w - 40.0);
        }
        let (c, _) = ui.button(hid("d-add"), x + 20.0, ry + 14.0, "Add app…", Some(Icon::Plus), true);
        if c {
            self.out.push(Out::Action(Action::DockPickApp));
        }
        ui.cv.text_fit(x + 150.0, ry + 22.0, 12.0, Weight::Regular, th.text3, "Or right-click any open app in the dock and choose Keep in Dock.", w - 170.0);
        if let Some((i, k)) = act {
            match k {
                0 => self.ddoc.remove_app(i),
                1 => self.ddoc.move_app(i, true),
                _ => self.ddoc.move_app(i, false),
            }
            self.dock_changed(true);
        }
        y + ch + 16.0
    }

    /// An app icon from the dock's icon cache, or a letter tile.
    fn app_icon(&self, ui: &mut Ui, x: f32, y: f32, s: f32, name: &str, path: &str) {
        if let Some(sec) = crate::dock_look::Section::parse(path) {
            crate::dock_look::draw_section(ui.cv, sec, x, y, s);
        } else if let Some(img) = self.dock_icons.get(&icon_key(path)) {
            ui.cv.image(x, y, s, s, img, 1.0);
        } else {
            letter_tile(ui.cv, x, y, s, name);
        }
    }

    /// The dock in miniature (Dock page preview), centred at cx with its bottom at `bottom`.
    fn preview_dock(&self, ui: &mut Ui, cx: f32, bottom: f32, s: f32, apps: &[(String, String)], style: &str) {
        let gap = s * 0.22;
        let pad = s * 0.24;
        let stacks = self.ddoc.get_bool("stacks", true);
        let n = apps.len().min(12);
        let extra = if stacks { 2.0 * (s + gap) + gap } else { 0.0 };
        let dw = n as f32 * (s + gap) - gap + 2.0 * pad + extra;
        let dh = s + 2.0 * pad;
        let (x, y) = (cx - dw / 2.0, bottom - dh);
        crate::dock_look::draw_panel(ui.cv, x, y, dw, dh, &self.ddoc.preset(), style);
        let mut ix = x + pad;
        for (i, (name, path)) in apps.iter().take(n).enumerate() {
            self.app_icon(ui, ix, y + pad, s, name, path);
            if i % 3 == 0 && self.ddoc.get_bool("indicators", true) {
                ui.cv.fill_circle(ix + s / 2.0, y + dh - pad * 0.45, 2.0, Col::rgb(crate::dock_look::INDICATOR).a(0.9));
            }
            ix += s + gap;
        }
        if stacks {
            ui.cv.fill_rrect(ix - gap / 2.0 + gap / 2.0, y + pad + 4.0, 1.0, s - 8.0, 0.0, dock_fg(style).a(0.22));
            ix += gap;
            for (k, name) in ["Downloads", "Recycle Bin"].iter().enumerate() {
                let key = if k == 0 { "::downloads" } else { "::recyclebin" };
                if let Some(img) = self.dock_icons.get(&icon_key(key)) {
                    ui.cv.image(ix, y + pad, s, s, img, 1.0);
                } else {
                    stack_icon(ui.cv, ix, y + pad, s, k == 1);
                }
                let _ = name;
                ix += s + gap;
            }
        }
    }

    // ==========================================================================================
    // Top Bar (dedicated v2.0 page)
    // ==========================================================================================

    fn page_topbar(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.header(
            ui,
            x,
            y,
            w,
            "Top Bar",
            "macOS-style liquid-glass menu bar with live Control Center, Calendar, Focus Timer, Media & CPU/RAM stats. All changes apply live.",
        );

        let tb_on = self.ddoc.get_bool("topbar", true);
        y = self.section(ui, x, y, "Menu Bar");
        let h1 = if tb_on { 64.0 * 4.0 } else { 64.0 };
        ui.card(x, y, w, h1);
        let mut ry = y;
        let (ny, r) = self.toggle_row(ui, "tb-en", x, ry, w, "Enable macOS Glass Top Bar", "Shows the translucent menu bar across the top of your screen (0% idle CPU).", tb_on);
        if let Some(v) = r {
            self.ddoc.set_bool("topbar", v);
            self.dock_changed(true);
        }
        ry = ny;
        if tb_on {
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-auto", x, ry, w, "Auto-hide Top Bar", "Hides cleanly at the top edge; touch the top of your screen to slide it in.", self.ddoc.get_bool("topbar_autohide", false));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_autohide", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-app", x, ry, w, "Show active app name", "Displays the currently focused application on the left of the Top Bar.", self.ddoc.get_bool("topbar_app", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_app", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-desk", x, ry, w, "Show Virtual Desktops pill", "Switch desktops with ‹ ›, open Task View, or add a new desktop with +.", self.ddoc.get_bool("topbar_desktops", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_desktops", v);
                self.dock_changed(true);
            }
            let _ = ny;
        }
        y += h1 + 22.0;

        // Dedicated iOS Dynamic Island v4.0 Settings Card
        y = self.section(ui, x, y, "iOS Dynamic Island");
        let isl_on = self.ddoc.get_bool("island_controls", true);
        let ih_card = if isl_on { 64.0 * 6.0 + 52.0 } else { 64.0 };
        ui.card(x, y, w, ih_card);
        let mut iry = y;
        let (ny, r) = self.toggle_row(ui, "tb-isl", x, iry, w, "Enable iOS Dynamic Island", "Morphing jet-obsidian Dynamic Island at top-center with Close, Minimize, Media, Focus & Notifications.", isl_on);
        if let Some(v) = r {
            self.ddoc.set_bool("island_controls", v);
            self.dock_changed(true);
        }
        iry = ny;
        if isl_on {
            ui.divider(x + 20.0, iry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-isl-ao", x, iry, w, "Always show compact Island pill", "Keeps a sleek iPhone-style compact pill resting at top-center (expands smoothly on hover).", self.ddoc.get_bool("island_always_on", false));
            if let Some(v) = r {
                self.ddoc.set_bool("island_always_on", v);
                self.dock_changed(true);
            }
            iry = ny;
            ui.divider(x + 20.0, iry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-isl-ntf", x, iry, w, "Mirror Windows notifications in Island", "Shows incoming Windows toast alerts inside the top-center Dynamic Island with auto-dismiss bar.", self.ddoc.get_bool("island_notifs", true));
            if let Some(v) = r {
                self.ddoc.set_bool("island_notifs", v);
                self.dock_changed(true);
            }
            iry = ny;
            ui.divider(x + 20.0, iry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-isl-med", x, iry, w, "Show Media, Focus & Quick Actions", "Adds Prev/Play/Next, live Focus Timer, Snip, Mute & Spotlight right inside the expanded Island.", self.ddoc.get_bool("island_media", true));
            if let Some(v) = r {
                self.ddoc.set_bool("island_media", v);
                self.dock_changed(true);
            }
            iry = ny;
            ui.divider(x + 20.0, iry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-isl-all", x, iry, w, "Trigger on all windows", "Hover top-center over any window to reveal (off = maximized & fullscreen apps only).", self.ddoc.get_bool("island_all_windows", true));
            if let Some(v) = r {
                self.ddoc.set_bool("island_all_windows", v);
                self.dock_changed(true);
            }
            iry = ny;
            ui.divider(x + 20.0, iry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-isl-app", x, iry, w, "Show active app name", "Displays the focused app name inside the Dynamic Island pill.", self.ddoc.get_bool("island_show_app", true));
            if let Some(v) = r {
                self.ddoc.set_bool("island_show_app", v);
                self.dock_changed(true);
            }
            iry = ny;
            ui.divider(x + 20.0, iry, w - 40.0);
            let (clicked, _) = ui.button(hid("tb-isl-test"), x + 20.0, iry + 10.0, "Test Dynamic Island Notification", Some(Icon::Check), true);
            if clicked {
                let p = crate::config::dir().join("island_test.txt");
                let _ = std::fs::write(p, "Danger OS v4.0|Dynamic Island Notifications are live!");
            }
        }
        y += ih_card + 22.0;

        if tb_on {
            y = self.section(ui, x, y, "Clock & Focus Timer");
            let h2 = 64.0 * 4.0;
            ui.card(x, y, w, h2);
            let mut ry = y;
            let (ny, r) = self.toggle_row(ui, "tb-24h", x, ry, w, "24-hour clock format", "Show 23:45 instead of 11:45 PM in the Top Bar and Calendar.", self.ddoc.get_bool("topbar_24h", false));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_24h", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-sec", x, ry, w, "Show seconds in clock", "Displays live seconds in the Top Bar clock.", self.ddoc.get_bool("topbar_seconds", false));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_seconds", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-foc", x, ry, w, "Show live Focus Timer pill", "Shows a glowing countdown badge in the Top Bar while Focus Timer is running.", self.ddoc.get_bool("topbar_focus_pill", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_focus_pill", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-wc", x, ry, w, "World Clock in Calendar", "Shows live New York, London & Tokyo clocks inside the Calendar Hub.", self.ddoc.get_bool("topbar_world_clock", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_world_clock", v);
                self.dock_changed(true);
            }
            let _ = ny;
            y += h2 + 22.0;

            y = self.section(ui, x, y, "System & Media Modules");
            let h3 = 64.0 * 5.0;
            ui.card(x, y, w, h3);
            let mut ry = y;
            let (ny, r) = self.toggle_row(ui, "tb-med", x, ry, w, "Media controls pill", "Crisp vector Prev / Play-Pause / Next buttons for Spotify, YouTube & VLC.", self.ddoc.get_bool("topbar_media", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_media", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-cpu", x, ry, w, "Live CPU % indicator", "Ultra-low-end CPU usage pill (click opens Task Manager).", self.ddoc.get_bool("topbar_cpu", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_cpu", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-ram", x, ry, w, "Live RAM % indicator", "Memory usage pill with color-coded load dot (click opens Task Manager).", self.ddoc.get_bool("topbar_ram", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_ram", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-snp", x, ry, w, "Quick Snip screenshot button", "One-click screen capture icon right in the Top Bar.", self.ddoc.get_bool("topbar_snip", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_snip", v);
                self.dock_changed(true);
            }
            ry = ny;
            ui.divider(x + 20.0, ry, w - 40.0);
            let (ny, r) = self.toggle_row(ui, "tb-bat", x, ry, w, "Battery capsule (laptops)", "macOS-style battery icon with live charge percentage and charging glow.", self.ddoc.get_bool("topbar_battery", true));
            if let Some(v) = r {
                self.ddoc.set_bool("topbar_battery", v);
                self.dock_changed(true);
            }
            let _ = ny;
            y += h3 + 16.0;
        }
        y
    }

    fn page_perf(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "Performance", "Danger OS only wakes up for a click, a settings change or a new folder window. Glass is drawn by Windows' compositor, so no dedicated GPU is needed.");
        let ch = 64.0 * 4.0;
        ui.card(x, y, w, ch);
        let mut ry = y;
        let (ny, r) = self.toggle_row(ui, "pf-lite", x, ry, w, "Lite mode", "No blur, just tint. The lightest look for older PCs.", self.cfg.lite);
        if let Some(v) = r {
            self.cfg.lite = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let bat = if self.status.on_battery { "On battery now." } else { "Plugged in now." };
        let (ny, r) = self.toggle_row(ui, "pf-bat", x, ry, w, "Lite mode on battery", &format!("Switches Explorer glass to Lite while unplugged. {bat}"), self.cfg.pause_on_battery);
        if let Some(v) = r {
            self.cfg.pause_on_battery = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "pf-start", x, ry, w, "Start with Windows", "Runs quietly in the tray when you sign in.", self.cfg.run_at_startup);
        if let Some(v) = r {
            self.cfg.run_at_startup = v;
            self.apply(true);
        }
        ry = ny;
        ui.divider(x + 20.0, ry, w - 40.0);
        let (ny, r) = self.toggle_row(ui, "pf-motion", x, ry, w, "Reduce motion", "Turns off animations in this window.", self.cfg.reduce_motion);
        if let Some(v) = r {
            self.cfg.reduce_motion = v;
            self.apply(true);
        }
        let _ = ny;
        y += ch + 22.0;

        y = self.section(ui, x, y, "Resource use (live)");
        let n = self.stats.len().max(1);
        let ch = 68.0 * n as f32;
        ui.card(x, y, w, ch);
        if self.stats.is_empty() {
            ui.cv.text(x + 20.0, y + 24.0, 13.0, Weight::Regular, th.text2, "Measuring…");
        }
        let mut ry = y;
        for (i, s) in self.stats.clone().iter().enumerate() {
            if i > 0 {
                ui.divider(x + 20.0, ry, w - 40.0);
            }
            ui.cv.text(x + 20.0, ry + 14.0, 14.0, Weight::Regular, th.text, &s.name);
            ui.cv.text_fit(x + 20.0, ry + 36.0, 12.0, Weight::Regular, th.text3, &s.note, w - 330.0);
            let bx = x + w - 300.0;
            if let Some(cpu) = s.cpu {
                let t = (cpu / 10.0).clamp(0.0, 1.0);
                ui.cv.fill_rrect(bx, ry + 32.0, 120.0, 6.0, 3.0, Col::white(0.1));
                let col = if cpu < 3.0 { th.ok } else if cpu < 10.0 { th.warn } else { th.danger };
                ui.cv.fill_rrect(bx, ry + 32.0, (120.0 * t).max(4.0), 6.0, 3.0, col);
                ui.cv.text(bx, ry + 10.0, 12.5, Weight::Regular, th.text2, &format!("CPU {cpu:.1}%"));
            }
            if let Some(ram) = s.ram_mb {
                let txt = format!("{ram:.1} MB");
                let tw = ui.cv.text_w(15.0, Weight::Semibold, &txt);
                ui.cv.text(x + w - 20.0 - tw, ry + 14.0, 15.0, Weight::Semibold, th.text, &txt);
                let lw = ui.cv.text_w(11.5, Weight::Regular, "memory");
                ui.cv.text(x + w - 20.0 - lw, ry + 38.0, 11.5, Weight::Regular, th.text3, "memory");
            }
            ry += 68.0;
        }
        y += ch + 16.0;

        // Widgets engine readout (DangerOS-Widgets.exe writes it when asked)
        if !self.widgets_perf.is_empty() {
            y = self.section(ui, x, y + 6.0, "Widgets engine (live)");
            let rows: [(&str, &str, &str); 10] = [
                ("renderer", "Renderer", ""),
                ("widgets", "Widgets shown", ""),
                ("renders", "Redraws since start", ""),
                ("avg_render_ms", "Average redraw", " ms"),
                ("max_render_ms", "Slowest redraw", " ms"),
                ("avg_base_ms", "Glass recompose (move / theme)", " ms"),
                ("wallpaper_ms", "Wallpaper blur cache", " ms"),
                ("covered_monitors", "Paused (covered) screens", ""),
                ("cpu_pct", "CPU (last 10 s)", " %"),
                ("working_set_mb", "Memory", " MB"),
            ];
            let get = |k: &str| self.widgets_perf.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_else(|| "–".into());
            let n = rows.len();
            let half = (n + 1) / 2;
            let ch = 40.0 * half as f32 + 12.0;
            ui.card(x, y, w, ch);
            for (i, (k, label, unit)) in rows.iter().enumerate() {
                let col = (i / half) as f32;
                let row = (i % half) as f32;
                let cx = x + 20.0 + col * (w / 2.0);
                let cy = y + 10.0 + row * 40.0;
                ui.cv.text(cx, cy + 10.0, 13.0, Weight::Regular, th.text2, label);
                let v = format!("{}{}", get(k), unit);
                let vw = ui.cv.text_w(13.5, Weight::Semibold, &v);
                ui.cv.text(cx + w / 2.0 - 40.0 - vw, cy + 9.0, 13.5, Weight::Semibold, th.text, &v);
            }
            y += ch + 16.0;
        }
        y
    }

    // ==========================================================================================
    // About
    // ==========================================================================================
    fn page_about(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let th = ui.th;
        let mut y = self.header(ui, x, y, w, "About", "");
        let ch = 132.0;
        ui.card(x, y, w, ch);
        icons::logo(ui.cv, x + 62.0, y + ch / 2.0, 34.0, th.accent);
        ui.cv.text(x + 116.0, y + 26.0, 24.0, Weight::Semibold, th.text, crate::brand::NAME);
        let ver = format!("Version {}", if self.status.version.is_empty() { env!("CARGO_PKG_VERSION") } else { &self.status.version });
        ui.cv.text(x + 116.0, y + 62.0, 13.0, Weight::Regular, th.text2, &ver);
        let os = if self.status.os_build >= 22000 { "Windows 11" } else { "Windows 10" };
        let osl = format!("{os} · build {}", self.status.os_build);
        ui.cv.text(x + 116.0, y + 84.0, 13.0, Weight::Regular, th.text3, &osl);
        let tag = "Native code. No WebView, no Electron.";
        let tw = ui.cv.text_w(12.5, Weight::Regular, tag);
        ui.cv.text(x + w - 24.0 - tw, y + 30.0, 12.5, Weight::Regular, th.text3, tag);
        y += ch + 22.0;

        y = self.section(ui, x, y, "Tools");
        let ch = 132.0;
        ui.card(x, y, w, ch);
        let mut bx = x + 20.0;
        let by = y + 20.0;
        let btns: [(&str, Icon, Action); 3] = [
            ("Open log", Icon::Doc, Action::OpenLog),
            ("Open settings folder", Icon::Folder, Action::OpenFolder),
            ("Restart Explorer", Icon::Refresh, Action::RestartExplorer),
        ];
        for (i, (l, ic, a)) in btns.iter().enumerate() {
            let (c, bw) = ui.button(hidx("ab", i), bx, by, l, Some(*ic), false);
            if c {
                self.out.push(Out::Action(a.clone()));
            }
            bx += bw + 10.0;
        }
        let (c, bw) = ui.button(hid("ab-reset"), x + 20.0, by + 50.0, "Restore defaults", Some(Icon::Refresh), false);
        if c {
            self.out.push(Out::Action(Action::RestoreDefaults));
        }
        let (c, _) = ui.button_ex(hid("ab-uninst"), x + 30.0 + bw, by + 50.0, "Uninstall Danger OS…", Some(Icon::Trash), 2);
        if c {
            self.out.push(Out::Action(Action::Uninstall));
        }
        y += ch + 22.0;

        y = self.section(ui, x, y, "If something goes wrong");
        let tips = [
            "Hold Esc while Explorer starts and Danger OS stays out of it.",
            "disable.cmd (next to DangerOS.exe) turns the glass off immediately.",
            "If Explorer restarts 3 times in 2 minutes, Danger OS turns its effect off by itself.",
            "Danger OS never edits system files. Uninstall restores everything and restarts Explorer.",
        ];
        let ch = 20.0 + tips.len() as f32 * 28.0 + 8.0;
        ui.card(x, y, w, ch);
        for (i, t) in tips.iter().enumerate() {
            let ty = y + 18.0 + i as f32 * 28.0;
            ui.cv.fill_circle(x + 26.0, ty + 10.0, 2.5, th.accent);
            ui.cv.text_fit(x + 38.0, ty, 13.0, Weight::Regular, th.text2, t, w - 60.0);
        }
        y + ch + 16.0
    }
}

// ==============================================================================================
// Miniatures (theme tiles, Explorer looks, dock preview). Drawn with the same canvas, no images.
// ==============================================================================================

/// What a miniature Explorer window looks like under a given config.
pub struct MockLook {
    pub enabled: bool,
    pub tint: Col,
    pub alpha: f32,
    pub band: bool,
    pub pills: bool,
    pub nav_shade: f32,
    pub collapse: bool,
    pub clear: bool,
    pub clear_ribbon: bool,
    pub clear_address: bool,
    pub clear_nav: bool,
    pub clear_status: bool,
    pub glass_title: bool,
    pub accent: Col,
    pub shadow: f32,
}

impl MockLook {
    /// `tint_rgb` 0 = take the tint from cfg.
    pub fn from_cfg(c: &Config, tint_rgb: u32, accent: Col) -> MockLook {
        let rgb = if tint_rgb != 0 { tint_rgb } else { c.tint_display(true) };
        let mut a = c.opacity as f32 / 100.0;
        if c.readability && c.tint_rgb().0 {
            a = a.max(0.30);
        }
        if c.lite {
            a = (a + 0.1).min(1.0);
        }
        MockLook {
            enabled: c.enabled,
            tint: Col::rgb(rgb),
            alpha: a,
            band: c.band_solid,
            pills: c.pill_selection,
            nav_shade: c.nav_shade as f32 / 100.0,
            collapse: c.collapse_ribbon,
            clear: c.clear_backgrounds,
            clear_ribbon: c.clear_ribbon,
            clear_address: c.clear_address,
            clear_nav: c.clear_navpane,
            clear_status: c.clear_statusbar,
            glass_title: c.glass_titlebar,
            accent: config::parse_hex(&c.accent).map(Col::rgb).unwrap_or(accent),
            shadow: if c.readability { c.text_shadow as f32 / 100.0 } else { 0.0 },
        }
    }
}

/// The wallpaper stand-in for miniatures: a dusk gradient with soft light blobs (already
/// "blurred"), close to the purple wallpapers in the previews.
pub fn fake_wallpaper(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32) {
    cv.fill_rrect_grad(
        x,
        y,
        w,
        h,
        r,
        &[(0.0, Col::rgb(0x1C1A3A)), (0.38, Col::rgb(0x3A2C5C)), (0.62, Col::rgb(0x8A4E78)), (0.80, Col::rgb(0xC9736A)), (1.0, Col::rgb(0x4A3157))],
        false,
    );
    let blobs: [(f32, f32, f32, u32, f32); 4] = [(0.22, 0.30, 0.34, 0x5B7BD5, 0.22), (0.78, 0.22, 0.30, 0xB56FB0, 0.20), (0.60, 0.78, 0.38, 0xF0A070, 0.18), (0.15, 0.85, 0.30, 0x2A2050, 0.35)];
    for (bx, by, br, c, a) in blobs {
        let rr = br * w.max(h) * 0.5;
        cv.glow(x + bx * w, y + by * h, rr, Col::rgb(c).a(a * 1.6));
    }
}

/// A miniature Explorer window. `wallpaper` paints the stand-in wallpaper under it (theme tiles);
/// without it the caller provides real glass behind (the live preview hole).
pub fn explorer_mock(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, l: &MockLook, wallpaper: bool) {
    let r = 8.0;
    if wallpaper {
        fake_wallpaper(cv, x, y, w, h, r);
    }
    let k = (w / 300.0).clamp(0.6, 1.4);
    if !l.enabled {
        cv.fill_rrect(x, y, w, h, r, Col::rgb(0x191919));
    } else {
        cv.fill_rrect(x, y, w, h, r, l.tint.a(l.alpha));
    }
    let light = l.enabled && l.tint.luma() > 0.6;
    let fg = if light { Col::black(0.78) } else { Col::white(0.92) };
    let fg2 = fg.mul_a(0.55);
    let band_col = l.tint;
    let (t_h, tab_h, rib_h, adr_h, st_h) = (18.0 * k, 16.0 * k, if l.collapse { 0.0 } else { 26.0 * k }, 22.0 * k, 13.0 * k);
    let band_h = t_h + tab_h + rib_h + adr_h;
    let band = l.enabled && l.band;
    if band {
        cv.fill_rrect(x, y, w, band_h, r, band_col);
        cv.fill_rrect(x, y + r, w, band_h - r, 0.0, band_col);
        cv.fill_rrect(x, y + band_h, w, 1.0, 0.0, Col::white(0.06));
        // Windows 10 still draws the caption buttons on its own dark frame
        cv.fill_rrect(x + w - 54.0 * k, y, 54.0 * k - r * 0.5, t_h, 0.0, Col::rgb(0x0B0B0E));
        cv.fill_rrect(x + w - r, y, r, t_h, r * 0.5, Col::rgb(0x0B0B0E));
    } else {
        cv.fill_rrect(x, y, w, t_h, r, Col::black(if l.enabled { 0.62 } else { 1.0 }));
        cv.fill_rrect(x, y + r, w, t_h - r, 0.0, Col::black(if l.enabled { 0.62 } else { 1.0 }));
        if !l.glass_title || !l.enabled {
            cv.fill_rrect(x, y + t_h, w, tab_h, 0.0, Col::black(if l.enabled { 0.55 } else { 1.0 }));
        }
        if rib_h > 0.0 {
            cv.fill_rrect(x, y + t_h + tab_h, w, rib_h, 0.0, Col::rgb(0x0E0E10).a(if l.enabled { 0.96 } else { 1.0 }));
        }
        cv.fill_rrect(x, y + t_h + tab_h + rib_h, w, adr_h, 0.0, Col::rgb(0x2A2A2C).a(if l.enabled && l.clear && l.clear_address { 0.55 } else { 1.0 }));
    }
    // title + caption glyphs
    cv.text(x + 9.0 * k, y + 2.0 * k, 9.5 * k, Weight::Regular, fg, "Documents");
    for (i, ic) in [Icon::Minimize, Icon::Close].iter().enumerate() {
        icons::draw(cv, *ic, x + w - 38.0 * k + i as f32 * 18.0 * k, y + 4.0 * k, 10.0 * k, Col::white(0.75));
    }
    // tabs
    let ty = y + t_h;
    cv.fill_rrect(x + 6.0 * k, ty + 2.0 * k, 24.0 * k, tab_h - 4.0 * k, 3.0 * k, Col::rgb(0x1979CA));
    cv.text(x + 11.0 * k, ty + 1.5 * k, 8.5 * k, Weight::Regular, Col::white(1.0), "File");
    cv.text(x + 38.0 * k, ty + 1.5 * k, 8.5 * k, Weight::Regular, fg2, "Home   Share   View");
    if rib_h > 0.0 {
        let ry = ty + tab_h;
        for i in 0..6 {
            let bx = x + 10.0 * k + i as f32 * 34.0 * k;
            cv.fill_rrect(bx, ry + 5.0 * k, 12.0 * k, 10.0 * k, 2.0 * k, fg2.mul_a(0.8));
            cv.fill_rrect(bx - 2.0 * k, ry + 18.0 * k, 18.0 * k, 3.0 * k, 1.5 * k, fg2.mul_a(0.6));
        }
    }
    // address row: pills
    let ay = ty + tab_h + rib_h;
    let pill = |cv: &mut Canvas, px: f32, pw: f32| {
        cv.fill_rrect(px, ay + 4.0 * k, pw, adr_h - 8.0 * k, (adr_h - 8.0 * k) / 2.0, if light { Col::black(0.07) } else { Col::white(0.08) });
        cv.stroke_rrect(px, ay + 4.0 * k, pw, adr_h - 8.0 * k, (adr_h - 8.0 * k) / 2.0, 1.0, if light { Col::black(0.06) } else { Col::white(0.07) });
    };
    for i in 0..3 {
        icons::draw(cv, Icon::Chevron, x + 6.0 * k + i as f32 * 11.0 * k, ay + 6.0 * k, 9.0 * k, fg2);
    }
    pill(cv, x + 42.0 * k, w - 42.0 * k - 86.0 * k);
    cv.text(x + 50.0 * k, ay + 5.5 * k, 8.5 * k, Weight::Regular, fg2, "This PC  ›  Documents");
    pill(cv, x + w - 80.0 * k, 72.0 * k);
    // nav pane
    let by = y + band_h + 1.0;
    let bh = h - band_h - 1.0 - st_h;
    let nav_w = (w * 0.28).round();
    if l.enabled && l.nav_shade > 0.0 {
        cv.fill_rrect(x, by, nav_w, bh, 0.0, Col::black(l.nav_shade));
    }
    if l.enabled && !(l.clear && l.clear_nav) {
        cv.fill_rrect(x, by, nav_w, bh, 0.0, Col::rgb(0x191919));
    }
    let row = 13.0 * k;
    let shadow = |cv: &mut Canvas, tx: f32, ty: f32, s: &str, c: Col, sz: f32| {
        if l.shadow > 0.0 && !light {
            cv.text(tx + 0.7, ty + 0.8, sz, Weight::Regular, Col::black(0.55 * l.shadow), s);
        }
        cv.text(tx, ty, sz, Weight::Regular, c, s);
    };
    for (i, n) in ["Quick access", "Desktop", "Downloads", "Documents", "Pictures", "This PC"].iter().enumerate() {
        let ly = by + 5.0 * k + i as f32 * row;
        if ly + row > by + bh {
            break;
        }
        if i == 3 {
            sel_row(cv, x + 4.0 * k, ly, nav_w - 8.0 * k, row - 1.0, l, light);
        }
        cv.fill_rrect(x + 8.0 * k, ly + 3.0 * k, 7.0 * k, 6.0 * k, 1.5 * k, if i == 0 { Col::rgb(0x4FA3F7) } else { Col::rgb(0xF3C14E) });
        shadow(cv, x + 19.0 * k, ly + 0.5 * k, n, fg, 8.0 * k);
    }
    // file list
    if l.enabled && !l.clear {
        cv.fill_rrect(x + nav_w, by, w - nav_w, bh, 0.0, Col::rgb(0x191919));
    }
    let cx0 = x + nav_w + 8.0 * k;
    let lw = w - nav_w - 16.0 * k;
    let files = ["Projects", "Invoices", "Danger OS", "Photos 2026", "notes.txt", "budget.xlsx", "trip.pdf"];
    for (i, n) in files.iter().enumerate() {
        let ly = by + 5.0 * k + i as f32 * row;
        if ly + row > by + bh {
            break;
        }
        if i == 2 {
            sel_row(cv, cx0 - 4.0 * k, ly, lw, row - 1.0, l, light);
        } else if i == 4 && l.pills && l.enabled {
            cv.fill_rrect(cx0 - 4.0 * k, ly, lw, row - 1.0, (row - 1.0) / 2.0 * 0.7, if light { Col::black(0.05) } else { Col::white(0.06) });
        }
        let folder = i < 4;
        if folder {
            cv.fill_rrect(cx0, ly + 3.0 * k, 8.0 * k, 6.0 * k, 1.5 * k, Col::rgb(0xF3C14E));
        } else {
            cv.fill_rrect(cx0 + 1.0 * k, ly + 2.0 * k, 6.0 * k, 8.0 * k, 1.0 * k, Col::white(0.85));
        }
        shadow(cv, cx0 + 12.0 * k, ly + 0.5 * k, n, fg, 8.0 * k);
        let d = "12/3/2026 19:22";
        let dw = cv.text_w(7.5 * k, Weight::Regular, d);
        if cx0 + 12.0 * k + 70.0 * k < x + w - dw - 10.0 * k {
            cv.text(x + w - dw - 10.0 * k, ly + 1.0 * k, 7.5 * k, Weight::Regular, fg2, d);
        }
    }
    // status bar
    if l.enabled && !(l.clear && l.clear_status) {
        cv.fill_rrect(x, y + h - st_h, w, st_h, 0.0, Col::rgb(0x191919));
    }
    cv.text(x + 7.0 * k, y + h - st_h, 7.5 * k, Weight::Regular, fg2, "7 items   1 selected");
    cv.stroke_rrect(x, y, w, h, r, 1.0, Col::white(0.14));
}

fn sel_row(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, l: &MockLook, light: bool) {
    if l.pills && l.enabled {
        cv.fill_rrect(x, y, w, h, h / 2.0 * 0.7, l.accent.a(0.34));
        cv.stroke_rrect(x, y, w, h, h / 2.0 * 0.7, 1.0, l.accent.a(0.55));
    } else {
        cv.fill_rrect(x, y, w, h, 0.0, if light { Col::rgb(0xCCE8FF) } else { Col::rgb(0x777777).a(0.45) });
    }
}

/// Text colour on a dock style.
pub fn dock_fg(style: &str) -> Col {
    if style == "frost" {
        Col::rgb(0x1A1D26)
    } else {
        Col::white(1.0)
    }
}

/// The dock's panel in miniature (the real one samples the blurred wallpaper; see dock/).
pub fn dock_panel(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, style: &str) {
    let r = (h * 0.36).min(22.0);
    let (top, bot, a0, a1) = match style {
        "frost" => (Col::rgb(0xF4F6FB), Col::rgb(0xE3E8F2), 0.62, 0.55),
        "midnight" => (Col::rgb(0x12141A), Col::rgb(0x07080B), 0.86, 0.92),
        _ => (Col::rgb(0x2A2540), Col::rgb(0x15131F), 0.62, 0.74),
    };
    cv.soft_shadow(x, y, w, h, r, 10.0, 4.0, 0.45);
    cv.fill_rrect_grad(x, y, w, h, r, &[(0.0, top.a(a0)), (1.0, bot.a(a1))], false);
    cv.fill_rrect_grad(x + 1.0, y + 1.0, w - 2.0, h * 0.5, r - 1.0, &[(0.0, Col::white(0.10)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x, y, w, h, r, 1.0, Col::white(if style == "frost" { 0.65 } else { 0.16 }));
}

/// A letter tile for an app without a cached icon.
pub fn letter_tile(cv: &mut Canvas, x: f32, y: f32, s: f32, name: &str) {
    let c = name_colour(name);
    let r = s * 0.225;
    cv.fill_rrect_grad(x, y, s, s, r, &[(0.0, c.lerp(Col::white(1.0), 0.18)), (1.0, c.lerp(Col::black(1.0), 0.22))], false);
    cv.stroke_rrect(x, y, s, s, r, 1.0, Col::white(0.18));
    let ch: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    let sz = s * 0.46;
    let tw = cv.text_w(sz, Weight::Semibold, &ch);
    cv.text(x + (s - tw) / 2.0, y + s * 0.22, sz, Weight::Semibold, Col::white(0.95), &ch);
}

/// Downloads stack / Recycle Bin stand-ins for the preview.
pub fn stack_icon(cv: &mut Canvas, x: f32, y: f32, s: f32, bin: bool) {
    let r = s * 0.225;
    if bin {
        cv.fill_rrect_grad(x + s * 0.18, y + s * 0.2, s * 0.64, s * 0.72, s * 0.1, &[(0.0, Col::rgb(0xE8EDF5)), (1.0, Col::rgb(0xAEB7C6))], false);
        cv.fill_rrect(x + s * 0.12, y + s * 0.12, s * 0.76, s * 0.1, s * 0.05, Col::rgb(0xD0D7E2));
        for i in 0..3 {
            cv.fill_rrect(x + s * (0.32 + 0.13 * i as f32), y + s * 0.32, s * 0.05, s * 0.5, s * 0.025, Col::rgb(0x8A94A6));
        }
    } else {
        cv.fill_rrect_grad(x, y, s, s, r, &[(0.0, Col::rgb(0x5AA8FF)), (1.0, Col::rgb(0x2D6CE0))], false);
        icons::draw(cv, Icon::ArrowDown, x + s * 0.22, y + s * 0.2, s * 0.56, Col::white(0.95));
    }
}

/// A miniature desktop in a theme: wallpaper, a small Explorer window, a widget and the dock.
pub fn mini_scene(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, key: &str, accent: Col) {
    fake_wallpaper(cv, x, y, w, h, 10.0);
    let t = THEMES.iter().find(|t| t.0 == key).copied().unwrap_or(THEMES[0]);
    let mut c = Config::default().with_style(if t.3 == "midnight" { "gallery" } else { t.3 });
    c.accent = t.6.into();
    if t.3 == "midnight" {
        c.tint = "#0B0D12".into();
        c.opacity = 78;
        c.nav_shade = 0;
    }
    let look = MockLook::from_cfg(&c, 0, accent);
    let (ew, eh) = ((w * 0.62).min(230.0), h * 0.66);
    explorer_mock(cv, x + w * 0.06, y + h * 0.08, ew, eh, &look, false);
    // a widget card
    let (wx, wy, ws) = (x + w * 0.06 + ew + w * 0.05, y + h * 0.08, (w - (w * 0.06 + ew + w * 0.05) - w * 0.06).max(20.0));
    let (wt, wa) = match t.4 {
        "frost" => (Col::rgb(0xF4F6FA), 0.55),
        "midnight" => (Col::rgb(0x0B0D12), 0.82),
        _ => (Col::rgb(0x141A24), 0.40),
    };
    cv.soft_shadow(wx, wy, ws, ws, ws * 0.18, 5.0, 2.0, 0.35);
    cv.fill_rrect(wx, wy, ws, ws, ws * 0.18, wt.a(wa));
    cv.stroke_rrect(wx, wy, ws, ws, ws * 0.18, 1.0, Col::white(0.22));
    let fg = if t.4 == "frost" { Col::rgb(0x1A1D26) } else { Col::white(0.95) };
    let tsz = ws * 0.28;
    cv.text(wx + ws * 0.12, wy + ws * 0.18, tsz, Weight::Semibold, fg, "19:22");
    cv.fill_rrect(wx + ws * 0.12, wy + ws * 0.66, ws * 0.5, ws * 0.07, ws * 0.035, fg.mul_a(0.45));
    // dock
    let s = (h * 0.12).clamp(8.0, 16.0);
    let n = 6;
    let gap = s * 0.3;
    let dw = n as f32 * (s + gap) + gap * 1.6;
    let dh = s + gap * 2.0;
    let dx = x + (w - dw) / 2.0;
    let dy = y + h - dh - h * 0.04;
    dock_panel(cv, dx, dy, dw, dh, t.5);
    let cols = [0x4FA3F7u32, 0x34C759, 0xFF9F0A, 0xBF5AF2, 0xFF375F, 0x64D2FF];
    for i in 0..n {
        let ix = dx + gap * 0.8 + i as f32 * (s + gap);
        cv.fill_rrect_grad(ix, dy + gap, s, s, s * 0.24, &[(0.0, Col::rgb(cols[i]).lerp(Col::white(1.0), 0.15)), (1.0, Col::rgb(cols[i]).lerp(Col::black(1.0), 0.15))], false);
    }
}
