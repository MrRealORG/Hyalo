//! Edit mode and everything around it: the floating toolbar, the widget gallery, alignment
//! guides, the right-click menu, the inline note / to-do editor, adding and removing widgets,
//! and `--gallery` (PNG previews for the settings app). The toolbar and gallery are glass
//! panels drawn by the same code as the widgets (`ui::chrome`).

use super::surface::Surface;
use super::*;
use crate::glass::{self, BaseParams};
use crate::model::{Kind, Size, WidgetCfg};
use crate::ui::{self, chrome, sample};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorKind {
    Note,
    Todo,
    /// The gallery's search field (live filter).
    Search,
}

pub struct EditState {
    toolbar: HWND,
    tool_surf: Option<Surface>,
    tool_hover: Option<chrome::ToolHit>,
    tool_geom: (i32, i32, f32, i32), // x, y (card), k, margin
    gallery: HWND,
    gal_surf: Option<Surface>,
    gal_base: Vec<u8>,
    gal_base_key: u64,
    pub gal: chrome::GalState,
    gal_geom: (i32, i32, f32, i32),
    gal_mon: usize,
    guides: [HWND; 2],
    pub drag_dirty: bool,
    editor: Option<(HWND, HWND, usize, EditorKind)>,
    editor_font: HFONT,
    editor_brush: HBRUSH,
    tracking: bool,
}

impl Default for EditState {
    fn default() -> Self {
        EditState {
            toolbar: HWND::default(),
            tool_surf: None,
            tool_hover: None,
            tool_geom: (0, 0, 1.0, 0),
            gallery: HWND::default(),
            gal_surf: None,
            gal_base: Vec::new(),
            gal_base_key: 0,
            gal: chrome::GalState::default(),
            gal_geom: (0, 0, 1.0, 0),
            gal_mon: 0,
            guides: [HWND::default(), HWND::default()],
            drag_dirty: false,
            editor: None,
            editor_font: HFONT::default(),
            editor_brush: HBRUSH::default(),
            tracking: false,
        }
    }
}

const ID_SIZE0: u32 = 200; // + 0..2
const ID_THEME0: u32 = 300; // + 0..7
const ID_STYLE0: u32 = 320; // + 0..7 (chrome::CLOCK_STYLES)
const ID_SECONDS: u32 = 226;
const ID_FORMAT24: u32 = 227;
const ID_DOT_ROUND: u32 = 228;
const ID_DOT_SQUARE: u32 = 229;
const ID_GLOW: u32 = 270;
const ID_BLINK: u32 = 271;
const ID_COLOR0: u32 = 280; // + 0..6 (notes colours)
const ID_CAPTURE: u32 = 290;
const ID_FRAMELESS: u32 = 291;
const ID_NOTE: u32 = 230;
const ID_TODO_ADD: u32 = 231;
const ID_PHOTO_NEXT: u32 = 232;
const ID_LOCK: u32 = 240;
const THEME_NAMES: [&str; 8] = ["", "ios", "ios-dark", "ios-light", "liquid", "frost", "midnight", "accent"];
const NOTE_COLORS: [(&str, &str); 7] = [("", "Notes (yellow header)"), ("yellow", "Yellow sticky"), ("green", "Green sticky"), ("blue", "Blue sticky"), ("pink", "Pink sticky"), ("purple", "Purple sticky"), ("orange", "Orange sticky")];
const ID_EDIT: u32 = 250;
const ID_ADD: u32 = 251;
const ID_SETTINGS: u32 = 252;
const ID_REMOVE: u32 = 253;
const ID_LOG: u32 = 260;
const ID_QUIT: u32 = 261;

// ---------------------------------------------------------------------------------------------
// Edit mode on/off
// ---------------------------------------------------------------------------------------------

pub fn toggle_edit(a: &mut App) {
    let on = !a.edit;
    set_edit(a, on);
}

pub fn set_edit(a: &mut App, on: bool) {
    if a.edit == on {
        return;
    }
    a.edit = on;
    wlog!("edit mode {}", if on { "on" } else { "off" });
    for w in a.widgets.iter_mut() {
        w.hover = None;
    }
    if on {
        update_chrome(a);
        if a.cfg.jiggle && a.cfg.animations {
            widget::start_anim(a);
        }
    } else {
        close_gallery(a);
        unsafe {
            if !a.ed.toolbar.is_invalid() {
                let _ = DestroyWindow(a.ed.toolbar);
            }
        }
        a.ed.toolbar = HWND::default();
        a.ed.tool_surf = None;
        show_guides(a, &[]);
    }
    widget::refresh_all(a);
}

fn primary_mon(a: &App) -> usize {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    a.mons.iter().position(|m| pt.x >= m.rect.left && pt.x < m.rect.right && pt.y >= m.rect.top && pt.y < m.rect.bottom).unwrap_or(0)
}

fn chrome_window(topmost: bool) -> HWND {
    unsafe {
        let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if topmost {
            ex |= WS_EX_TOPMOST;
        }
        CreateWindowExW(ex, w!("DangerOSEditChrome"), w!("Danger OS edit"), WS_POPUP, 0, 0, 1, 1, HWND::default(), HMENU::default(), hinst(), None).unwrap_or_default()
    }
}

/// Creates / re-renders the toolbar (and the gallery if open).
pub fn update_chrome(a: &mut App) {
    if !a.edit {
        return;
    }
    if a.ed.toolbar.is_invalid() {
        a.ed.toolbar = chrome_window(true);
        let mi = primary_mon(a);
        if let Some(m) = a.mons.get(mi) {
            let k = m.dpi as f32 / 96.0;
            let (tw, _) = chrome::TOOLBAR;
            let x = (m.work.left + m.work.right) / 2 - (tw * k / 2.0) as i32;
            let y = m.work.top + (14.0 * k) as i32;
            a.ed.tool_geom = (x, y, k, glass::margin_px(k) as i32);
        }
    }
    render_toolbar(a);
    if !a.ed.gallery.is_invalid() {
        render_gallery(a);
    }
}

fn panel_base(a: &App, x: i32, y: i32, w: f32, h: f32, k: f32, radius: f32, extra: f32) -> (Vec<u8>, usize, usize) {
    let mi = a.mons.iter().position(|m| x >= m.rect.left && x < m.rect.right && y >= m.rect.top && y < m.rect.bottom).unwrap_or(0);
    let map = a.mons.get(mi).map(|m| &m.map);
    let bp = BaseParams { w: (w * k).round(), h: (h * k).round(), k, screen_x: x as f32, screen_y: y as f32, radius: radius * k, lift: 0.0 };
    glass::compose(map, &bp, &chrome::panel_material(&a.theme, extra))
}

fn render_toolbar(a: &mut App) {
    let (x, y, k, m) = a.ed.tool_geom;
    let (tw, th) = chrome::TOOLBAR;
    let (base, bw, bh) = panel_base(a, x, y, tw, th, k, th / 2.0, 0.25);
    if a.ed.tool_surf.as_ref().map(|s| s.w != bw as u32 || s.h != bh as u32).unwrap_or(true) {
        a.ed.tool_surf = Surface::new(&a.shared, bw as u32, bh as u32);
    }
    let ap: *mut App = a;
    let Some(s) = a.ed.tool_surf.as_ref() else { return };
    s.load_base(&base);
    unsafe {
        s.rt.BeginDraw();
        {
            let mut cv = d2d::D2DCanvas::new(&mut (&mut *ap).shared, &s.rt, &s.brush, &s.images, m as f32, m as f32, k);
            chrome::draw_toolbar(&mut cv, &chrome::panel_theme(&(&*ap).theme), (&*ap).ed.tool_hover, (&*ap).cfg.snap);
        }
        let _ = s.rt.EndDraw(None, None);
        let _ = s.present(a.ed.toolbar, x - m, y - m, 255);
        if !IsWindowVisible(a.ed.toolbar).as_bool() {
            let _ = ShowWindow(a.ed.toolbar, SW_SHOWNOACTIVATE);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------------------------

pub fn open_gallery(a: &mut App) {
    if !a.edit {
        set_edit(a, true);
    }
    if a.ed.gallery.is_invalid() {
        a.ed.gallery = chrome_window(true);
        let mi = primary_mon(a);
        a.ed.gal_mon = mi;
        if let Some(m) = a.mons.get(mi) {
            let k = m.dpi as f32 / 96.0;
            let (gw, gh) = chrome::GALLERY;
            let x = (m.work.left + m.work.right) / 2 - (gw * k / 2.0) as i32;
            let y = (m.work.top + m.work.bottom) / 2 - (gh * k / 2.0) as i32 + (20.0 * k) as i32;
            a.ed.gal_geom = (x, y, k, glass::margin_px(k) as i32);
        }
        a.ed.gal_base_key = 0;
    }
    render_gallery(a);
}

pub fn close_gallery(a: &mut App) {
    if a.ed.editor.map(|e| e.3 == EditorKind::Search).unwrap_or(false) {
        close_editor(a, false);
    }
    a.ed.gal.search_focus = false;
    a.ed.gal.hover = None;
    unsafe {
        if !a.ed.gallery.is_invalid() {
            let _ = DestroyWindow(a.ed.gallery);
        }
    }
    a.ed.gallery = HWND::default();
    a.ed.gal_surf = None;
    a.ed.gal_base.clear();
}

/// Data for the gallery preview: live data where the engine has it, samples otherwise.
fn gallery_data(a: &App, cfg: &WidgetCfg) -> Data {
    let k = ui::kind_of(cfg);
    let mut d = a.data.clone();
    d.edit_mode = false;
    d.hover = None;
    d.lift = 0.0;
    d.media.has_art = false;
    d.icons = Vec::new();
    d.photo = false;
    let sd = sample::data(d.now);
    match k {
        Kind::Weather | Kind::Sun => {
            d.weather = a.weather.values().find(|w| w.ok).cloned().unwrap_or(sd.weather.clone());
            d.place = Some((d.weather.lat, d.weather.lon, d.weather.city.clone())).filter(|p| p.0 != 0.0 || p.1 != 0.0).or(sd.place);
        }
        Kind::WorldClock => d.zones = a.zones_db.as_ref().map(|z| z.times(&cfg.zones)).unwrap_or(sd.zones),
        Kind::Timer => d.timer = sd.timer,
        Kind::SysStats | Kind::SysGraph if d.stats.ram_total_gb == 0.0 => d.stats = sd.stats,
        Kind::SysGraph if d.net.down_hist.is_empty() => d.net = sd.net,
        Kind::Network if !d.net.ok => d.net = sd.net,
        Kind::Disks if d.disks.is_empty() => d.disks = super::sys::disks(),
        Kind::Battery => d.battery = super::sys::battery(),
        Kind::Media if !d.media.has_session => d.media = crate::model::MediaInfo { has_art: false, ..sd.media },
        Kind::ScreenTime => d.screentime = a.screentime.as_ref().map(|s| s.snapshot()).filter(|s| s.total_s > 0).unwrap_or(sd.screentime),
        Kind::Clipboard => d.clipboard = if a.clip.items.is_empty() { sd.clipboard } else { a.clip.items.clone() },
        Kind::RecycleBin => d.recycle = super::extra::recycle(),
        Kind::Palette => d.palette = a.mons.get(a.ed.gal_mon).map(|m| crate::glass::palette(&m.map, 5)).unwrap_or(sd.palette),
        Kind::Calculator => d.calc = sd.calc,
        Kind::Sliders => {
            if !d.volume.ok {
                d.volume = sd.volume;
            }
            if d.brightness.is_none() {
                d.brightness = sd.brightness;
            }
        }
        _ => {}
    }
    d
}

fn render_gallery(a: &mut App) {
    let (x, y, k, m) = a.ed.gal_geom;
    let (gw, gh) = chrome::GALLERY;
    let size = a.ed.gal.sel.fit_size(a.ed.gal.size);
    let cfg = chrome::gallery_cfg(&a.ed.gal);
    let data = gallery_data(a, &cfg);
    let bd = ui::backdrop_for(&cfg, &data, &a.theme);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    (x, y, a.theme_epoch, a.wp_epoch, (k * 100.0) as i32, size, bd).hash(&mut h);
    let key = h.finish() | 1;
    if a.ed.gal_base_key != key || a.ed.gal_base.is_empty() {
        let (mut base, bw, bh) = panel_base(a, x, y, gw, gh, k, 28.0, 0.45);
        // the preview's glass, composed exactly like the widget would be at that spot
        let r = chrome::preview_rect(size);
        let (w, hh) = ui::dims(size);
        let kt = k * chrome::THUMB;
        let sx = x + (r.x * k).round() as i32;
        let sy = y + (r.y * k).round() as i32;
        let mi = a.ed.gal_mon;
        let bp = BaseParams { w: (w * kt).round(), h: (hh * kt).round(), k: kt, screen_x: sx as f32, screen_y: sy as f32, radius: a.theme.radius * kt, lift: 0.0 };
        let (tb, tw, th) = glass::compose(a.mons.get(mi).map(|mm| &mm.map), &bp, &ui::material_for(&a.theme, bd));
        let mt = glass::margin_px(kt) as i32;
        glass::blit_over(&mut base, bw, bh, &tb, tw, th, m + (r.x * k).round() as i32 - mt, m + (r.y * k).round() as i32 - mt);
        a.ed.gal_base = base;
        a.ed.gal_base_key = key;
        if a.ed.gal_surf.as_ref().map(|s| s.w != bw as u32 || s.h != bh as u32).unwrap_or(true) {
            a.ed.gal_surf = Surface::new(&a.shared, bw as u32, bh as u32);
        }
    }
    let ap: *mut App = a;
    let Some(s) = a.ed.gal_surf.as_ref() else { return };
    s.load_base(&a.ed.gal_base);
    unsafe {
        s.rt.BeginDraw();
        {
            let a2 = &mut *ap;
            let th = chrome::panel_theme(&a2.theme);
            let st = a2.ed.gal.clone();
            let mut cv = d2d::D2DCanvas::new(&mut a2.shared, &s.rt, &s.brush, &s.images, m as f32, m as f32, k);
            let d2 = data.clone();
            chrome::draw_gallery(&mut cv, &th, &st, &mut |_| d2.clone());
        }
        let _ = s.rt.EndDraw(None, None);
        let _ = s.present(a.ed.gallery, x - m, y - m, 255);
        if !IsWindowVisible(a.ed.gallery).as_bool() {
            let _ = ShowWindow(a.ed.gallery, SW_SHOWNOACTIVATE);
        }
    }
}

/// First free grid cell (top-right first, like the default layout) on monitor `mi`.
fn free_spot(a: &App, mi: usize, size: Size) -> (i32, i32) {
    let Some(m) = a.mons.get(mi) else { return (100, 100) };
    let k = m.dpi as f32 / 96.0;
    let (w, h) = ui::dims(size);
    let (pw, ph) = ((w * k) as i32, (h * k) as i32);
    let pitch = crate::model::PITCH * k;
    let x0 = m.work.left as f32 + 24.0 * k;
    let y0 = m.work.top as f32 + 24.0 * k;
    let cols = (((m.work.right - m.work.left) as f32 - 48.0 * k) / pitch).floor() as i32;
    let rows = (((m.work.bottom - m.work.top) as f32 - 48.0 * k) / pitch).floor() as i32;
    let span_c = ((w + crate::model::GAP) / crate::model::PITCH).round() as i32;
    let rects: Vec<RECT> = a.widgets.iter().filter(|o| o.mon == mi).map(|o| RECT { left: o.cfg.x, top: o.cfg.y, right: o.cfg.x + o.pw, bottom: o.cfg.y + o.ph }).collect();
    let gap = (8.0 * k) as i32;
    for c in (0..=(cols - span_c).max(0)).rev() {
        for r in 0..rows {
            let x = (x0 + c as f32 * pitch).round() as i32;
            let y = (y0 + r as f32 * pitch).round() as i32;
            if y + ph > m.work.bottom || x + pw > m.work.right {
                continue;
            }
            let hit = rects.iter().any(|o| x < o.right + gap && x + pw + gap > o.left && y < o.bottom + gap && y + ph + gap > o.top);
            if !hit {
                return (x, y);
            }
        }
    }
    ((m.work.left + m.work.right - pw) / 2, (m.work.top + m.work.bottom - ph) / 2)
}

fn defaults_for(kind: Kind) -> Vec<(&'static str, toml_edit::Value)> {
    use toml_edit::Value;
    let mut v: Vec<(&'static str, Value)> = Vec::new();
    match kind {
        Kind::Clock => {
            v.push(("style", "ios".into()));
            v.push(("format24", true.into()));
            v.push(("seconds", false.into()));
        }
        Kind::Weather => {
            v.push(("city", "auto".into()));
            v.push(("units", "metric".into()));
        }
        Kind::Calendar | Kind::Date => v.push(("week_start", "monday".into())),
        Kind::Todo => v.push(("todos", toml_edit::Array::new().into())),
        Kind::Countdown => {
            let y = now().year + 1;
            v.push(("text", "New Year".into()));
            v.push(("target", format!("{y}-01-01").into()));
        }
        Kind::Timer => {
            v.push(("mode", "pomodoro".into()));
            v.push(("minutes", 25i64.into()));
            v.push(("break_minutes", 5i64.into()));
        }
        Kind::WorldClock => {
            let mut a = toml_edit::Array::new();
            for z in sample::default_zones() {
                let mut t = toml_edit::InlineTable::new();
                t.insert("name", z.name.as_str().into());
                t.insert("tz", z.tz.as_str().into());
                a.push(t);
            }
            v.push(("zones", a.into()));
        }
        Kind::Photo => {
            v.push(("folder", "%USERPROFILE%\\Pictures".into()));
            v.push(("interval", 10i64.into()));
        }
        Kind::Launcher => {
            let mut a = toml_edit::Array::new();
            for (n, p) in [("Explorer", "C:\\Windows\\explorer.exe"), ("Notepad", "C:\\Windows\\System32\\notepad.exe"), ("Terminal", "C:\\Windows\\System32\\cmd.exe"), ("Settings", "ms-settings:")] {
                let mut t = toml_edit::InlineTable::new();
                t.insert("name", n.into());
                t.insert("path", p.into());
                a.push(t);
            }
            v.push(("items", a.into()));
        }
        Kind::Notes => v.push(("text", "".into())),
        Kind::Clipboard => v.push(("capture", false.into())),
        Kind::Sun => v.push(("city", "auto".into())),
        _ => {}
    }
    v
}

pub fn add_widget(a: &mut App, kind: Kind, size: Size, mi: usize, style: Option<&str>) {
    let size = kind.fit_size(size);
    let (x, y) = free_spot(a, mi, size);
    let (mon, rx, ry) = a.mons.get(mi).map(|m| (m.name.clone(), x - m.rect.left, y - m.rect.top)).unwrap_or_default();
    let mut keys: Vec<(&str, toml_edit::Value)> = vec![
        ("kind", kind.name().into()),
        ("size", size.name().into()),
        ("x", (x as i64).into()),
        ("y", (y as i64).into()),
        ("monitor", mon.into()),
        ("rx", (rx as i64).into()),
        ("ry", (ry as i64).into()),
        ("visible", true.into()),
    ];
    keys.extend(defaults_for(kind));
    if let Some(st) = style {
        keys.retain(|(k, _)| *k != "style");
        keys.push(("style", st.into()));
        if st == "analog" {
            keys.retain(|(k, _)| *k != "seconds");
            keys.push(("seconds", true.into()));
        }
    }
    if !a.cfg.enabled {
        let _ = cfgio::save_top_keys(&[("enabled", true.into())]);
    }
    wlog!("added widget {} ({}) at {},{}", kind.name(), size.name(), x, y);
    a.appear = Some((kind, x, y));
    apply_text(a, cfgio::add_widget(&keys));
    a.appear = None;
}

/// Removes a widget: it fades out first (when animations are on), then `remove_now` runs.
pub fn remove_widget(a: &mut App, i: usize) {
    if a.widgets[i].removing {
        return;
    }
    if a.glass_mode && a.cfg.animations && !guard::NO_ANIM.load(std::sync::atomic::Ordering::Relaxed) {
        let wd = &mut a.widgets[i];
        wd.removing = true;
        wd.alpha = crate::ui::anim::Spring::smooth(wd.alpha.x);
        wd.alpha.k = 520.0;
        wd.alpha.set(0.0);
        wd.slide.set(6.0);
        widget::start_anim(a);
    } else {
        remove_now(a, i);
    }
}

pub fn remove_now(a: &mut App, i: usize) {
    let idx = a.widgets[i].idx;
    wlog!("removed widget {} ({})", idx, a.widgets[i].kind.name());
    a.calcs.remove(&idx);
    apply_text(a, cfgio::remove_widget(idx));
}

// ---------------------------------------------------------------------------------------------
// Guides (two thin layered windows, shown only while dragging)
// ---------------------------------------------------------------------------------------------

pub fn show_guides(a: &mut App, lines: &[(f32, f32, f32, f32)]) {
    unsafe {
        for (n, g) in a.ed.guides.iter_mut().enumerate() {
            match lines.get(n) {
                Some(&(x0, y0, x1, y1)) => {
                    if g.is_invalid() {
                        *g = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, w!("DangerOSEditChrome"), w!(""), WS_POPUP, 0, 0, 1, 1, HWND::default(), HMENU::default(), hinst(), None).unwrap_or_default();
                        let acc = a.theme.accent_rgb;
                        let _ = SetLayeredWindowAttributes(*g, COLORREF(0), 235, LWA_ALPHA);
                        let _ = SetClassLongPtrW(*g, GCLP_HBRBACKGROUND, 0);
                        let br = CreateSolidBrush(COLORREF(((acc & 0xFF) << 16) | (acc & 0xFF00) | ((acc >> 16) & 0xFF)));
                        let _ = SetWindowLongPtrW(*g, GWLP_USERDATA, br.0 as isize);
                    }
                    let (x, y, w, h) = if (x0 - x1).abs() < 0.5 { (x0 as i32 - 1, y0 as i32, 2, (y1 - y0).abs() as i32) } else { (x0 as i32, y0 as i32 - 1, (x1 - x0).abs() as i32, 2) };
                    let _ = SetWindowPos(*g, HWND_TOPMOST, x, y, w.max(2), h.max(2), SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    let _ = InvalidateRect(*g, None, true);
                }
                None => {
                    if !g.is_invalid() {
                        let _ = ShowWindow(*g, SW_HIDE);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Chrome window procedure (toolbar, gallery, guides)
// ---------------------------------------------------------------------------------------------

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

pub unsafe extern "system" fn chrome_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let is_tool = hwnd == a.ed.toolbar && !hwnd.is_invalid();
    let is_gal = hwnd == a.ed.gallery && !hwnd.is_invalid();
    match msg {
        WM_PAINT => {
            // guide windows: fill with their accent brush
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let br = HBRUSH(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut _);
            if !br.is_invalid() {
                FillRect(dc, &ps.rcPaint, br);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let br = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if br != 0 {
                let _ = DeleteObject(HGDIOBJ(br as *mut _));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE if is_tool || is_gal => {
            if !a.ed.tracking {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                a.ed.tracking = true;
            }
            let (x, y) = lparam_xy(lp);
            if is_tool {
                let (_, _, k, m) = a.ed.tool_geom;
                let h = chrome::toolbar_hit((x - m) as f32 / k, (y - m) as f32 / k);
                if h != a.ed.tool_hover {
                    a.ed.tool_hover = h;
                    render_toolbar(a);
                }
                let _ = SetCursor(LoadCursorW(HINSTANCE::default(), if h.is_some() { IDC_HAND } else { IDC_ARROW }).unwrap_or_default());
            } else {
                let (_, _, k, m) = a.ed.gal_geom;
                let h = chrome::gallery_hit(&a.ed.gal, (x - m) as f32 / k, (y - m) as f32 / k);
                if h != a.ed.gal.hover {
                    a.ed.gal.hover = h;
                    render_gallery(a);
                }
                let _ = SetCursor(LoadCursorW(HINSTANCE::default(), if h.is_some() { IDC_HAND } else { IDC_ARROW }).unwrap_or_default());
            }
            LRESULT(0)
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            a.ed.tracking = false;
            if is_tool && a.ed.tool_hover.take().is_some() {
                render_toolbar(a);
            }
            if is_gal && a.ed.gal.hover.take().is_some() {
                render_gallery(a);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONUP if is_tool => {
            let (x, y) = lparam_xy(lp);
            let (_, _, k, m) = a.ed.tool_geom;
            match chrome::toolbar_hit((x - m) as f32 / k, (y - m) as f32 / k) {
                Some(chrome::ToolHit::Add) => open_gallery(a),
                Some(chrome::ToolHit::Snap) => {
                    let v = !a.cfg.snap;
                    a.cfg.snap = v;
                    if let Some(t) = cfgio::save_top_keys(&[("snap", v.into())]) {
                        a.cfg_text = t;
                    }
                    render_toolbar(a);
                }
                Some(chrome::ToolHit::Done) => set_edit(a, false),
                None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if is_gal => {
            let (x, y) = lparam_xy(lp);
            let (_, _, k, m) = a.ed.gal_geom;
            let hit = chrome::gallery_hit(&a.ed.gal, (x - m) as f32 / k, (y - m) as f32 / k);
            let g = &mut a.ed.gal;
            match hit {
                Some(chrome::GalHit::Close) => close_gallery(a),
                Some(chrome::GalHit::Search) => open_search_editor(a),
                Some(chrome::GalHit::Kind(kk)) => {
                    if g.sel != kk {
                        g.sel = kk;
                        g.size = kk.default_size();
                        g.style = 0;
                    }
                    render_gallery(a);
                }
                Some(chrome::GalHit::Size(sz)) => {
                    g.size = sz;
                    render_gallery(a);
                }
                Some(chrome::GalHit::Style(n)) => {
                    g.style = n;
                    render_gallery(a);
                }
                Some(h @ (chrome::GalHit::Prev | chrome::GalHit::Next)) => {
                    let sizes = g.sel.sizes();
                    let cur = sizes.iter().position(|s| *s == g.sel.fit_size(g.size)).unwrap_or(0);
                    let n = sizes.len();
                    let next = if h == chrome::GalHit::Next { (cur + 1) % n } else { (cur + n - 1) % n };
                    g.size = sizes[next];
                    render_gallery(a);
                }
                Some(chrome::GalHit::Add) => {
                    let (kind, size, mi) = (g.sel, g.sel.fit_size(g.size), a.ed.gal_mon);
                    let style = if kind == Kind::Clock { Some(chrome::CLOCK_STYLES[g.style.min(chrome::CLOCK_STYLES.len() - 1)].0) } else { None };
                    close_gallery(a);
                    add_widget(a, kind, size, mi, style);
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL if is_gal => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let n = chrome::gallery_kinds(&a.ed.gal.search).len();
            let max = n.saturating_sub(chrome::visible_rows());
            let g = &mut a.ed.gal;
            let s0 = g.scroll;
            if delta < 0 {
                g.scroll = (g.scroll + 2).min(max);
            } else if delta > 0 {
                g.scroll = g.scroll.saturating_sub(2);
            }
            if g.scroll != s0 {
                render_gallery(a);
            }
            LRESULT(0)
        }
        WM_NCHITTEST if is_tool || is_gal => {
            let (sx, sy) = lparam_xy(lp);
            let ((gx, gy, k, _), (w, h)) = if is_tool { (a.ed.tool_geom, chrome::TOOLBAR) } else { (a.ed.gal_geom, chrome::GALLERY) };
            let (lx, ly) = ((sx - gx) as f32 / k, (sy - gy) as f32 / k);
            if lx < 0.0 || ly < 0.0 || lx > w || ly > h {
                return LRESULT(-1);
            }
            LRESULT(HTCLIENT as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------------------------------------------------------------------------------------------
// Right-click menu
// ---------------------------------------------------------------------------------------------

pub fn open_settings() {
    unsafe {
        if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\DangerOSOpenWidgetSettings")) {
            let _ = SetEvent(ev);
            let _ = CloseHandle(ev);
            return;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let h = dir.join("DangerOS.exe");
            if h.exists() && widget::shell_open(&h.to_string_lossy(), Some("--settings widgets")) {
                return;
            }
        }
    }
    let _ = widget::shell_open(&cfgio::config_path().to_string_lossy(), None);
}

pub fn show_menu(a: &mut App, i: usize) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let wd = &a.widgets[i];
        let chk = |b: bool| if b { MF_STRING | MF_CHECKED } else { MF_STRING };
        if let Ok(sm) = CreatePopupMenu() {
            for (n, s) in Size::ALL.iter().enumerate() {
                if !wd.kind.sizes().contains(s) {
                    continue;
                }
                let label = wide(s.label());
                let _ = AppendMenuW(sm, chk(wd.cfg.size == *s), (ID_SIZE0 + n as u32) as usize, PCWSTR(label.as_ptr()));
            }
            let _ = AppendMenuW(m, MF_POPUP, sm.0 as usize, w!("Size"));
        }
        if let Ok(tm) = CreatePopupMenu() {
            let names = THEME_NAMES;
            let labels = [w!("Same as all widgets"), w!("iOS (light / dark)"), w!("iOS Dark"), w!("iOS Light"), w!("Liquid"), w!("Frost"), w!("Midnight"), w!("Accent")];
            for (n, l) in labels.iter().enumerate() {
                let _ = AppendMenuW(tm, chk(wd.cfg.theme == names[n]), (ID_THEME0 + n as u32) as usize, *l);
                if n == 0 {
                    let _ = AppendMenuW(tm, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
            let _ = AppendMenuW(m, MF_POPUP, tm.0 as usize, w!("Theme"));
        }
        match wd.kind {
            Kind::Clock => {
                if let Ok(cm) = CreatePopupMenu() {
                    for (n, (id, label)) in chrome::CLOCK_STYLES.iter().enumerate() {
                        let l = wide(label);
                        let _ = AppendMenuW(cm, chk(wd.cfg.style == *id || (n == 0 && !chrome::CLOCK_STYLES.iter().any(|s| s.0 == wd.cfg.style))), (ID_STYLE0 + n as u32) as usize, PCWSTR(l.as_ptr()));
                    }
                    let _ = AppendMenuW(m, MF_POPUP, cm.0 as usize, w!("Clock style"));
                }
                if wd.cfg.style == "pixel" {
                    if let Ok(pm) = CreatePopupMenu() {
                        let _ = AppendMenuW(pm, chk(wd.cfg.dot != "square"), ID_DOT_ROUND as usize, w!("Round dots"));
                        let _ = AppendMenuW(pm, chk(wd.cfg.dot == "square"), ID_DOT_SQUARE as usize, w!("Square dots"));
                        let _ = AppendMenuW(pm, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(pm, chk(wd.cfg.glow), ID_GLOW as usize, w!("Glow"));
                        let _ = AppendMenuW(pm, chk(wd.cfg.blink), ID_BLINK as usize, w!("Blinking colon"));
                        let _ = AppendMenuW(m, MF_POPUP, pm.0 as usize, w!("Pixel options"));
                    }
                }
                let _ = AppendMenuW(m, chk(wd.cfg.frameless), ID_FRAMELESS as usize, w!("No background (floating text)"));
                let _ = AppendMenuW(m, chk(wd.cfg.seconds), ID_SECONDS as usize, w!("Show seconds"));
                let _ = AppendMenuW(m, chk(wd.cfg.format24), ID_FORMAT24 as usize, w!("24-hour time"));
            }
            Kind::Clipboard => {
                let _ = AppendMenuW(m, chk(wd.cfg.capture), ID_CAPTURE as usize, w!("Keep clipboard history"));
            }
            Kind::Notes => {
                let _ = AppendMenuW(m, MF_STRING, ID_NOTE as usize, w!("Edit note…"));
                if let Ok(nm) = CreatePopupMenu() {
                    for (n, (id, label)) in NOTE_COLORS.iter().enumerate() {
                        let l = wide(label);
                        let _ = AppendMenuW(nm, chk(wd.cfg.color == *id), (ID_COLOR0 + n as u32) as usize, PCWSTR(l.as_ptr()));
                    }
                    let _ = AppendMenuW(m, MF_POPUP, nm.0 as usize, w!("Colour"));
                }
            }
            Kind::Todo => {
                let _ = AppendMenuW(m, MF_STRING, ID_TODO_ADD as usize, w!("Add item…"));
            }
            Kind::Photo => {
                let _ = AppendMenuW(m, MF_STRING, ID_PHOTO_NEXT as usize, w!("Next photo"));
            }
            _ => {}
        }
        let _ = AppendMenuW(m, chk(wd.cfg.locked), ID_LOCK as usize, w!("Lock position"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, chk(a.edit), ID_EDIT as usize, w!("Edit widgets"));
        let _ = AppendMenuW(m, MF_STRING, ID_ADD as usize, w!("Add widget…"));
        let _ = AppendMenuW(m, MF_STRING, ID_SETTINGS as usize, w!("Widget settings…"));
        let _ = AppendMenuW(m, MF_STRING, ID_REMOVE as usize, w!("Remove widget"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, ID_LOG as usize, w!("Open widgets log"));
        let _ = AppendMenuW(m, MF_STRING, ID_QUIT as usize, w!("Quit widgets"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let idx = wd.idx;
        let _ = SetForegroundWindow(a.ctl);
        let cmd = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0, pt.x, pt.y, a.ctl, None);
        let _ = PostMessageW(a.ctl, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        let Some(a) = app() else { return };
        let Some(i) = a.widgets.iter().position(|w| w.idx == idx) else { return };
        let cmd = cmd.0 as u32;
        use toml_edit::Value;
        match cmd {
            c if (ID_SIZE0..ID_SIZE0 + 3).contains(&c) => {
                let s = Size::ALL[(c - ID_SIZE0) as usize];
                save_keys(a, idx, &[("size", Value::from(s.name()))]);
                let (cf, t) = (a.cfg.clone(), a.cfg_text.clone());
                apply_config(a, cf, t);
            }
            c if (ID_THEME0..ID_THEME0 + THEME_NAMES.len() as u32).contains(&c) => {
                save_keys(a, idx, &[("theme", Value::from(THEME_NAMES[(c - ID_THEME0) as usize]))]);
                let (cf, t) = (a.cfg.clone(), a.cfg_text.clone());
                apply_config(a, cf, t);
            }
            c if (ID_STYLE0..ID_STYLE0 + chrome::CLOCK_STYLES.len() as u32).contains(&c) => {
                save_keys(a, idx, &[("style", Value::from(chrome::CLOCK_STYLES[(c - ID_STYLE0) as usize].0))]);
                let (cf, t) = (a.cfg.clone(), a.cfg_text.clone());
                apply_config(a, cf, t);
            }
            c if (ID_COLOR0..ID_COLOR0 + NOTE_COLORS.len() as u32).contains(&c) => {
                save_keys(a, idx, &[("color", Value::from(NOTE_COLORS[(c - ID_COLOR0) as usize].0))]);
                let (cf, t) = (a.cfg.clone(), a.cfg_text.clone());
                apply_config(a, cf, t);
            }
            ID_SECONDS | ID_FORMAT24 | ID_FRAMELESS | ID_GLOW | ID_BLINK | ID_CAPTURE | ID_DOT_ROUND | ID_DOT_SQUARE => {
                let w = &a.widgets[i].cfg;
                let (key, v): (&str, Value) = match cmd {
                    ID_SECONDS => ("seconds", (!w.seconds).into()),
                    ID_FORMAT24 => ("format24", (!w.format24).into()),
                    ID_FRAMELESS => ("frameless", (!w.frameless).into()),
                    ID_GLOW => ("glow", (!w.glow).into()),
                    ID_BLINK => ("blink", (!w.blink).into()),
                    ID_CAPTURE => ("capture", (!w.capture).into()),
                    ID_DOT_ROUND => ("dot", "round".into()),
                    _ => ("dot", "square".into()),
                };
                save_keys(a, idx, &[(key, v)]);
                let (cf, t) = (a.cfg.clone(), a.cfg_text.clone());
                apply_config(a, cf, t);
            }
            ID_NOTE => open_editor(a, i, EditorKind::Note),
            ID_TODO_ADD => open_editor(a, i, EditorKind::Todo),
            ID_PHOTO_NEXT => widget::photo_next(a, i),
            ID_LOCK => {
                let v = !a.widgets[i].cfg.locked;
                save_keys(a, idx, &[("locked", Value::from(v))]);
                a.widgets[i].cfg.locked = v;
                widget::render(a, i, true);
            }
            ID_EDIT => toggle_edit(a),
            ID_ADD => open_gallery(a),
            ID_SETTINGS => open_settings(),
            ID_REMOVE => remove_widget(a, i),
            ID_LOG => {
                let _ = widget::shell_open(&log::path().to_string_lossy(), None);
            }
            ID_QUIT => PostQuitMessage(0),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Inline editor (note text, new to-do item): a native EDIT in a small popup
// ---------------------------------------------------------------------------------------------

pub fn open_editor(a: &mut App, i: usize, kind: EditorKind) {
    close_editor(a, true);
    unsafe {
        let wd = &a.widgets[i];
        let k = wd.k;
        let (x, y, w, h) = match kind {
            EditorKind::Note => (wd.cfg.x, wd.cfg.y, wd.pw, wd.ph),
            EditorKind::Todo => (wd.cfg.x + (10.0 * k) as i32, wd.cfg.y + wd.ph - (52.0 * k) as i32, wd.pw - (20.0 * k) as i32, (42.0 * k) as i32),
            EditorKind::Search => return,
        };
        let Ok(popup) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("DangerOSNoteEdit"), w!("Edit"), WS_POPUP | WS_BORDER, x, y, w, h, HWND::default(), HMENU::default(), hinst(), None) else {
            return;
        };
        let pad = (10.0 * k) as i32;
        let mut style = WINDOW_STYLE((WS_CHILD | WS_VISIBLE).0 | ES_AUTOHSCROLL as u32);
        if kind == EditorKind::Note {
            style = WINDOW_STYLE((WS_CHILD | WS_VISIBLE | WS_VSCROLL).0 | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
        }
        let eh = if kind == EditorKind::Note { h - 2 * pad } else { (22.0 * k) as i32 };
        let ey = if kind == EditorKind::Note { pad } else { (h - eh) / 2 };
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), style, pad, ey, w - 2 * pad, eh, popup, HMENU(1 as _), hinst(), None).unwrap_or_default();
        if a.ed.editor_font.is_invalid() {
            let fh = -((14.0 * k) as i32);
            a.ed.editor_font = CreateFontW(fh, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, (DEFAULT_PITCH.0 | FF_SWISS.0) as u32, w!("Segoe UI"));
        }
        let _ = SendMessageW(edit, WM_SETFONT, WPARAM(a.ed.editor_font.0 as usize), LPARAM(1));
        if kind == EditorKind::Note {
            let text = wide(&wd.cfg.text.replace("\r\n", "\n").replace('\n', "\r\n"));
            let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));
        } else {
            let cue = wide("New item, then Enter");
            let _ = SendMessageW(edit, 0x1501 /* EM_SETCUEBANNER */, WPARAM(1), LPARAM(cue.as_ptr() as isize));
        }
        a.ed.editor = Some((popup, edit, wd.idx, kind));
        let _ = ShowWindow(popup, SW_SHOW);
        let _ = SetForegroundWindow(popup);
        let _ = SetFocus(edit);
    }
}

/// The gallery's search field: a hidden native EDIT takes the keystrokes (IME, paste and
/// selection work as usual) while the gallery draws the text and caret itself.
fn open_search_editor(a: &mut App) {
    close_editor(a, true);
    unsafe {
        let Ok(popup) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("DangerOSNoteEdit"), w!("Search"), WS_POPUP, -32000, -32000, 200, 30, HWND::default(), HMENU::default(), hinst(), None) else {
            return;
        };
        let style = WINDOW_STYLE((WS_CHILD | WS_VISIBLE).0 | ES_AUTOHSCROLL as u32);
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), style, 0, 0, 200, 30, popup, HMENU(1 as _), hinst(), None).unwrap_or_default();
        let text = wide(&a.ed.gal.search);
        let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));
        let _ = SendMessageW(edit, 0x00B1 /* EM_SETSEL */, WPARAM(a.ed.gal.search.encode_utf16().count()), LPARAM(-1));
        a.ed.editor = Some((popup, edit, usize::MAX, EditorKind::Search));
        let _ = ShowWindow(popup, SW_SHOW);
        let _ = SetForegroundWindow(popup);
        let _ = SetFocus(edit);
    }
    a.ed.gal.search_focus = true;
    render_gallery(a);
}

/// EN_CHANGE from the search field.
fn search_changed(a: &mut App) {
    let Some((_, edit, _, EditorKind::Search)) = a.ed.editor else { return };
    unsafe {
        let n = GetWindowTextLengthW(edit);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(edit, &mut buf);
        let text = String::from_utf16_lossy(&buf[..got.max(0) as usize]);
        if text != a.ed.gal.search {
            a.ed.gal.search = text;
            a.ed.gal.scroll = 0;
            // keep a selection that still matches; otherwise pick the first match
            let ks = chrome::gallery_kinds(&a.ed.gal.search);
            if !ks.contains(&a.ed.gal.sel) {
                if let Some(k) = ks.first() {
                    a.ed.gal.sel = *k;
                    a.ed.gal.size = k.default_size();
                    a.ed.gal.style = 0;
                }
            }
            render_gallery(a);
        }
    }
}

pub fn close_editor(a: &mut App, commit: bool) {
    let Some((popup, edit, idx, kind)) = a.ed.editor.take() else { return };
    if kind == EditorKind::Search {
        unsafe {
            let _ = DestroyWindow(popup);
        }
        a.ed.gal.search_focus = false;
        if !a.ed.gallery.is_invalid() {
            render_gallery(a);
        }
        return;
    }
    unsafe {
        if commit {
            let n = GetWindowTextLengthW(edit);
            let mut buf = vec![0u16; n as usize + 1];
            let got = GetWindowTextW(edit, &mut buf);
            let text = String::from_utf16_lossy(&buf[..got.max(0) as usize]).replace("\r\n", "\n");
            if let Some(i) = a.widgets.iter().position(|w| w.idx == idx) {
                match kind {
                    EditorKind::Note => {
                        save_keys(a, idx, &[("text", toml_edit::Value::from(text.clone()))]);
                        a.widgets[i].cfg.text = text;
                    }
                    EditorKind::Todo if !text.trim().is_empty() => {
                        a.widgets[i].cfg.todos.push(crate::model::TodoItem { text: text.trim().to_string(), done: false });
                        let v = cfgio::todo_value(&a.widgets[i].cfg.todos);
                        save_keys(a, idx, &[("todos", v)]);
                    }
                    _ => {}
                }
                widget::render(a, i, true);
            }
        }
        let _ = DestroyWindow(popup);
    }
}

/// Keyboard handling for the inline editor (called from the message loop).
pub fn editor_key(a: &mut App, msg: &MSG) -> bool {
    let Some((_, edit, _, kind)) = a.ed.editor else { return false };
    if msg.hwnd != edit {
        return false;
    }
    let vk = msg.wParam.0 as u16;
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    if vk == VK_ESCAPE.0 {
        close_editor(a, false);
        return true;
    }
    if vk == VK_RETURN.0 && (ctrl || kind == EditorKind::Todo || kind == EditorKind::Search) {
        close_editor(a, true);
        return true;
    }
    if vk == b'A' as u16 && ctrl {
        unsafe {
            let _ = SendMessageW(edit, 0x00B1u32, WPARAM(0), LPARAM(-1));
        }
        return true;
    }
    false
}

pub unsafe extern "system" fn note_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if ((wp.0 >> 16) & 0xFFFF) as u32 == 0x0300 /* EN_CHANGE */ => {
            if let Some(a) = app() {
                search_changed(a);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                if let Some(a) = app() {
                    if a.ed.editor.map(|n| n.0 == hwnd).unwrap_or(false) {
                        close_editor(a, true);
                    }
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | WM_ERASEBKGND => {
            let Some(a) = app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let dark = a.theme.dark;
            let (bg, fg) = if dark { (COLORREF(0x00221F1C), COLORREF(0x00F2F2F2)) } else { (COLORREF(0x00F7F5F4), COLORREF(0x00181818)) };
            if a.ed.editor_brush.is_invalid() {
                a.ed.editor_brush = CreateSolidBrush(bg);
            }
            if msg == WM_ERASEBKGND {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(HDC(wp.0 as _), &rc, a.ed.editor_brush);
                return LRESULT(1);
            }
            let hdc = HDC(wp.0 as _);
            SetTextColor(hdc, fg);
            SetBkColor(hdc, bg);
            LRESULT(a.ed.editor_brush.0 as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------------------------------------------------------------------------------------------
// --gallery <dir>: PNG previews of every widget and size for the settings app
// ---------------------------------------------------------------------------------------------

pub fn export_gallery(dir: &std::path::Path) -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let Ok(mut sh) = d2d::Shared::new() else { return 1 };
    let _ = std::fs::create_dir_all(dir);
    let text = std::fs::read_to_string(cfgio::config_path()).unwrap_or_default();
    let cfg = Config::parse(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    let (maps, _) = wallpaper::build(sh.wic.as_ref());
    let Some(mm) = maps.iter().find(|m| m.rect.left <= 0 && m.rect.top <= 0 && m.rect.right > 0 && m.rect.bottom > 0).or(maps.first()) else { return 1 };
    let cx = (mm.rect.left + mm.rect.right) / 2;
    let cy = (mm.rect.top + mm.rect.bottom) / 2;
    let d0 = sample::data(now());
    let mut n = 0;
    let render = |sh: &mut d2d::Shared, th: &ui::Theme, cfgw: &WidgetCfg, data: &Data, file: &str| -> bool {
        let (w, h) = ui::size_for(cfgw);
        let k = 1.0;
        let (x, y) = (cx - (w / 2.0) as i32, cy - (h / 2.0) as i32);
        let bp = BaseParams { w, h, k, screen_x: x as f32, screen_y: y as f32, radius: th.radius, lift: 0.0 };
        let (base, bw, bh) = glass::compose(Some(&mm.map), &bp, &ui::material_for(th, ui::backdrop_for(cfgw, data, th)));
        let Some(s) = Surface::new(sh, bw as u32, bh as u32) else { return false };
        s.load_base(&base);
        let m = glass::margin_px(k) as f32;
        unsafe {
            s.rt.BeginDraw();
            {
                let mut cv = d2d::D2DCanvas::new(sh, &s.rt, &s.brush, &s.images, m, m, k);
                ui::draw_widget(&mut cv, cfgw, data, th);
            }
            let _ = s.rt.EndDraw(None, None);
        }
        s.save_png(sh, &dir.join(file))
    };
    let th = theme_for(&cfg, "", false);
    let mut d = d0.clone();
    d.media.has_art = false;
    d.icons = Vec::new();
    for k in Kind::ALL {
        for s in Size::ALL {
            // every size gets a file; a size the widget does not offer shows the nearest one
            if render(&mut sh, &th, &sample::cfg(k, k.fit_size(s)), &d, &format!("{}-{}.png", k.name(), s.name())) {
                n += 1;
            }
        }
    }
    for p in [ui::Preset::Ios, ui::Preset::IosLight, ui::Preset::Liquid, ui::Preset::Frost, ui::Preset::Midnight, ui::Preset::Accent] {
        let t = theme_for(&cfg, p.name(), false);
        if render(&mut sh, &t, &sample::cfg(Kind::Battery, Size::Small), &d, &format!("preset-{}.png", p.name())) {
            n += 1;
        }
    }
    let stamp = format!("{}|{}|{}|{}|{}\n", cfg.preset, cfg.accent, cfg.tint, cfg.opacity, cfg.corner_radius);
    let _ = std::fs::write(dir.join("stamp.txt"), stamp);
    wlog!("gallery: exported {} previews to {}", n, dir.display());
    0
}
