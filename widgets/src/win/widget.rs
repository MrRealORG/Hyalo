//! One desktop widget: its window, geometry, rendering (Glass or Live), input and actions.

use super::surface::{self, Surface};
use super::*;
use crate::glass::{self, BaseParams, BlurMap, Image};
use crate::model::{Kind, TimerState, WidgetCfg};
use crate::ui::anim::Spring;
use crate::ui::{self, chrome, Action, Backdrop, Level};
use std::hash::{Hash, Hasher};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1HwndRenderTarget, ID2D1RenderTarget, ID2D1SolidColorBrush};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Controls::{IImageList, MARGINS};
use windows::Win32::UI::Shell::*;

/// Hover lifts a widget part of the way; dragging lifts it fully.
const HOVER_LIFT: f32 = 0.6;

pub struct Photo {
    folder: String,
    files: Vec<std::path::PathBuf>,
    pos: usize,
    pub img: Option<Image>,
    pub gen: u64,
    caption: String,
}

pub struct Widget {
    pub idx: usize,
    pub cfg: WidgetCfg,
    pub kind: Kind,
    pub hwnd: HWND,
    /// Live-blur mode only: the separate shadow window.
    pub shadow: HWND,
    pub mon: usize,
    pub dpi: u32,
    pub k: f32,
    pub pw: i32,
    pub ph: i32,
    /// Glass mode: shadow margin around the card (px).
    pub m: i32,
    pub theme: ui::Theme,
    // glass: the composed glass base for lift 0 and lift 1 (cached), and the rendered frames
    // (base + content) for both, so hover / drag lift animates by blending two ready bitmaps
    pub surf: Option<Surface>,
    base: Vec<u8>,
    base_key: u64,
    base_b: Vec<u8>,
    base_b_key: u64,
    bw: u32,
    bh: u32,
    frame_a: Vec<u8>,
    frame_b: Vec<u8>,
    frames_key: String,
    // live
    hrt: Option<ID2D1HwndRenderTarget>,
    hbrush: Option<ID2D1SolidColorBrush>,
    himages: HashMap<usize, ID2D1Bitmap>,
    himages_gen: u64,
    accent_ok: bool,
    // state
    key: String,
    pub dirty: bool,
    pub hover: Option<usize>,
    tracking: bool,
    /// Hover / drag lift (0..1), overall opacity (add / remove / resize fades) and the
    /// slide-in offset (DIP) - all springs.
    pub lift: Spring,
    pub alpha: Spring,
    pub slide: Spring,
    /// Fading out before removal.
    pub removing: bool,
    /// Last position shown (with jiggle / slide applied), to skip no-op moves.
    shown_at: (i32, i32, u8),
    last_render: Option<std::time::Instant>,
    recreates: Vec<std::time::Instant>,
    icons_ok: Vec<bool>,
    pub photo: Option<Photo>,
    pub(crate) drag: Option<(i32, i32)>,
    pub(crate) slider_drag: Option<(Level, ui::R, bool)>,
    geom_epoch: u64,
}

fn mon_index(a: &App, x: i32, y: i32) -> usize {
    a.mons.iter().position(|m| x >= m.rect.left && x < m.rect.right && y >= m.rect.top && y < m.rect.bottom).unwrap_or_else(|| {
        // nearest monitor by centre distance
        a.mons
            .iter()
            .enumerate()
            .min_by_key(|(_, m)| {
                let cx = (m.rect.left + m.rect.right) / 2;
                let cy = (m.rect.top + m.rect.bottom) / 2;
                ((cx - x) as i64).pow(2) + ((cy - y) as i64).pow(2)
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    })
}

/// Recomputes monitor, DPI, pixel size and margin from cfg (x, y = card top-left).
fn geometry(a: &App, wd: &mut Widget) {
    let (w, h) = ui::size_for(&wd.cfg);
    let mut mi = mon_index(a, wd.cfg.x + 4, wd.cfg.y + 4);
    let dpi = a.mons.get(mi).map(|m| m.dpi).unwrap_or(96);
    let k = wd.cfg.scale * dpi as f32 / 96.0;
    let (pw, ph) = ((w * k).round() as i32, (h * k).round() as i32);
    // keep the card on its monitor (display only; the saved position changes only on drag)
    if let Some(m) = a.mons.get(mi) {
        let r = m.rect;
        let nx = wd.cfg.x.clamp(r.left, (r.right - pw).max(r.left));
        let ny = wd.cfg.y.clamp(r.top, (r.bottom - ph).max(r.top));
        if nx != wd.cfg.x || ny != wd.cfg.y {
            wlog!("widget {} at {},{} was off-screen; shown at {},{}", wd.idx, wd.cfg.x, wd.cfg.y, nx, ny);
            wd.cfg.x = nx;
            wd.cfg.y = ny;
            mi = mon_index(a, nx + 4, ny + 4);
        }
    }
    wd.mon = mi;
    wd.dpi = dpi;
    wd.k = k;
    wd.pw = pw;
    wd.ph = ph;
    wd.m = if a.glass_mode { glass::margin_px(k) as i32 } else { 0 };
    wd.theme = theme_for(&a.cfg, &wd.cfg.theme, !a.glass_mode);
    wd.geom_epoch += 1;
    wd.base_key = 0;
    // live mode: the HWND render target is recreated at the new size
    wd.hrt = None;
    wd.hbrush = None;
}

fn place_window(a: &App, wd: &Widget) {
    unsafe {
        let _ = SetWindowPos(wd.hwnd, HWND::default(), wd.cfg.x - wd.m, wd.cfg.y - wd.m, wd.pw + 2 * wd.m, wd.ph + 2 * wd.m, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    if !a.glass_mode {
        apply_shape(a, wd);
        update_shadow(a, wd);
    }
}

pub fn create(a: &mut App, idx: usize, mut cfg: WidgetCfg, kind: Kind) -> Option<Widget> {
    // Per-monitor persistence: a saved monitor + offset wins when that monitor exists.
    if !cfg.monitor.is_empty() {
        if let Some(m) = a.mons.iter().find(|m| m.name == cfg.monitor) {
            cfg.x = m.rect.left + cfg.rx;
            cfg.y = m.rect.top + cfg.ry;
        }
    }
    unsafe {
        let glass_mode = a.glass_mode;
        let mut ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if glass_mode {
            ex |= WS_EX_LAYERED;
        }
        let owner = if a.owner_mode { a.owner } else { HWND::default() };
        let mk = |owner: HWND| CreateWindowExW(ex, w!("DangerOSWidget"), w!("Danger OS widget"), WS_POPUP | WS_CLIPCHILDREN, cfg.x, cfg.y, 1, 1, owner, HMENU::default(), hinst(), None);
        let hwnd = match mk(owner) {
            Ok(h) => h,
            Err(e) => {
                wlog!("CreateWindowExW (owned by desktop) failed: {e}; retrying unowned");
                mk(HWND::default()).ok()?
            }
        };
        let shadow = if glass_mode {
            HWND::default()
        } else {
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("DangerOSWidgetShadow"), w!(""), WS_POPUP, cfg.x, cfg.y, 1, 1, owner, HMENU::default(), hinst(), None).unwrap_or_default()
        };
        let theme = a.theme;
        let mut wd = Widget {
            idx,
            cfg,
            kind,
            hwnd,
            shadow,
            mon: 0,
            dpi: 96,
            k: 1.0,
            pw: 1,
            ph: 1,
            m: 0,
            theme,
            surf: None,
            base: Vec::new(),
            base_key: 0,
            base_b: Vec::new(),
            base_b_key: 0,
            bw: 0,
            bh: 0,
            frame_a: Vec::new(),
            frame_b: Vec::new(),
            frames_key: String::new(),
            hrt: None,
            hbrush: None,
            himages: HashMap::new(),
            himages_gen: 0,
            accent_ok: false,
            key: String::new(),
            dirty: true,
            hover: None,
            tracking: false,
            lift: Spring::smooth(0.0),
            alpha: Spring::snappy(1.0),
            slide: Spring::snappy(0.0),
            removing: false,
            shown_at: (i32::MIN, i32::MIN, 0),
            last_render: None,
            recreates: Vec::new(),
            icons_ok: Vec::new(),
            photo: None,
            drag: None,
            slider_drag: None,
            geom_epoch: 0,
        };
        geometry(a, &mut wd);
        place_window(a, &wd);
        // a widget the user just added springs in (fade + slide up)
        if glass_mode && a.cfg.animations && a.appear.take_if(|p| p.0 == wd.kind && (p.1 - wd.cfg.x).abs() <= 2 && (p.2 - wd.cfg.y).abs() <= 2).is_some() {
            wd.alpha.jump(0.0);
            wd.alpha.set(1.0);
            wd.slide.jump(16.0);
            wd.slide.set(0.0);
            start_anim(a);
        }
        if !glass_mode {
            apply_accent(a, &mut wd);
            if !wd.shadow.is_invalid() {
                let _ = ShowWindow(wd.shadow, SW_SHOWNOACTIVATE);
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        wlog_once!("first_widget", "first widget created: kind={} size={} at {},{} card {}x{} dpi {} margin {} owner_mode={} renderer={}", kind.name(), wd.cfg.size.name(), wd.cfg.x, wd.cfg.y, wd.pw, wd.ph, wd.dpi, wd.m, a.owner_mode, if glass_mode { "glass" } else { "live" });
        Some(wd)
    }
}

pub fn destroy(_a: &App, wd: Widget) {
    unsafe {
        let _ = DestroyWindow(wd.hwnd);
        if !wd.shadow.is_invalid() {
            let _ = DestroyWindow(wd.shadow);
        }
    }
}

pub fn update_cfg(a: &mut App, wd: &mut Widget, mut wc: WidgetCfg, theme_changed: bool) {
    if !wc.monitor.is_empty() {
        if let Some(m) = a.mons.iter().find(|m| m.name == wc.monitor) {
            wc.x = m.rect.left + wc.rx;
            wc.y = m.rect.top + wc.ry;
        }
    }
    let geom = wd.cfg.x != wc.x || wd.cfg.y != wc.y || wd.cfg.size != wc.size || wd.cfg.scale != wc.scale || wd.cfg.theme != wc.theme || theme_changed;
    if wd.cfg.items != wc.items {
        wd.icons_ok.clear();
        if let Some(s) = wd.surf.as_mut() {
            s.images_gen = 0;
        }
        wd.himages_gen = 0;
    }
    if wd.cfg.folder != wc.folder {
        wd.photo = None;
    }
    let resized = wd.cfg.size != wc.size;
    wd.cfg = wc;
    if resized && a.glass_mode && a.cfg.animations {
        wd.alpha.jump(0.25);
        wd.alpha.set(1.0);
        start_anim(a);
    }
    if geom {
        geometry(a, wd);
        place_window(a, wd);
        if theme_changed && !a.glass_mode {
            apply_accent(a, wd);
        }
    }
    wd.key.clear();
}

/// After a wallpaper / display / DPI change.
pub fn relayout(a: &mut App, i: usize) {
    let ap: *mut App = a;
    let wd = &mut a.widgets[i];
    geometry(unsafe { &*ap }, wd);
    place_window(unsafe { &*ap }, wd);
    wd.key.clear();
}

// ---------------------------------------------------------------------------------------------
// Data and rendering
// ---------------------------------------------------------------------------------------------

pub fn timer_state(a: &App, wd: &Widget) -> TimerState {
    let total_focus = wd.cfg.minutes.max(1) * 60;
    match a.timers.get(&wd.idx) {
        Some(t) => {
            let rem = if t.running { t.end.map(|e| e.saturating_duration_since(std::time::Instant::now()).as_secs() as u32).unwrap_or(t.remaining_s) } else { t.remaining_s };
            TimerState { running: t.running, remaining_s: rem, total_s: t.total_s.max(1), on_break: t.on_break, done: t.done }
        }
        None => TimerState { running: false, remaining_s: total_focus, total_s: total_focus, on_break: false, done: 0 },
    }
}

pub fn widget_data(a: &App, wd: &Widget) -> Data {
    let mut d = a.data.clone();
    d.edit_mode = a.edit;
    d.hover = wd.hover;
    // glass: the lift is animated by blending two cached frames (see `present`); live blur
    // redraws with the current value
    d.lift = if a.glass_mode { 0.0 } else { wd.lift.x };
    match wd.kind {
        Kind::Weather => {
            let k = net::key(&wd.cfg.city, &wd.cfg.units);
            d.weather = a.weather.get(&k).cloned().unwrap_or(WeatherInfo { city: if crate::weather::is_auto(&wd.cfg.city) { String::new() } else { wd.cfg.city.clone() }, ..Default::default() });
        }
        Kind::Sun => {
            let k = net::key(&wd.cfg.city, &wd.cfg.units);
            let w = a.weather.get(&k).filter(|w| w.ok).or_else(|| a.weather.values().find(|w| w.ok));
            d.place = w.map(|w| (w.lat, w.lon, w.city.clone()));
        }
        Kind::WorldClock => {
            let zs = if wd.cfg.zones.is_empty() { ui::sample::default_zones() } else { wd.cfg.zones.clone() };
            d.zones = a.zones_db.as_ref().map(|z| z.times(&zs)).unwrap_or_default();
        }
        Kind::Timer => d.timer = timer_state(a, wd),
        Kind::Photo => {
            d.photo = wd.photo.as_ref().map(|p| p.img.is_some()).unwrap_or(false);
            d.photo_caption = wd.photo.as_ref().map(|p| p.caption.clone()).unwrap_or_default();
        }
        Kind::Launcher => d.icons = wd.icons_ok.clone(),
        Kind::Media => {
            if let Some((pos, dur, at)) = media::TIMELINE.lock().ok().and_then(|g| *g) {
                let p = if d.media.playing { pos + at.elapsed().as_secs_f32() } else { pos };
                d.media.pos_s = p.clamp(0.0, dur);
                d.media.dur_s = dur;
            }
            if d.media.has_art && a.art.is_none() {
                d.media.has_art = false;
            }
        }
        Kind::Calculator => d.calc = a.calcs.get(&wd.idx).cloned().unwrap_or_default(),
        Kind::Clipboard => d.clipboard = if wd.cfg.capture { a.clip.items.clone() } else { Vec::new() },
        Kind::Palette => d.palette = a.palettes.get(wd.mon).cloned().unwrap_or_default(),
        Kind::ScreenTime => d.screentime = a.screentime.as_ref().map(|s| s.snapshot()).unwrap_or_default(),
        _ => {}
    }
    d
}

/// The data hit-testing needs (cheaper than `widget_data`: no clones of the big vectors).
fn hit_data(a: &App, wd: &Widget) -> Data {
    let mut d = Data { edit_mode: a.edit, media: a.data.media.clone(), ..Default::default() };
    match wd.kind {
        Kind::Palette => d.palette = a.palettes.get(wd.mon).cloned().unwrap_or_default(),
        Kind::Clipboard if wd.cfg.capture => d.clipboard = a.clip.items.clone(),
        _ => {}
    }
    d
}

fn base_key(a: &App, wd: &Widget, bd: Backdrop, lift: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (wd.cfg.x, wd.cfg.y, wd.pw, wd.ph, wd.m, (wd.k * 1000.0) as i32, a.theme_epoch, a.wp_epoch, (lift * 4.0).round() as i32, bd, wd.cfg.theme.as_str()).hash(&mut h);
    match bd {
        Backdrop::Art => a.art.as_ref().map(|x| x.0).hash(&mut h),
        Backdrop::Photo => wd.photo.as_ref().map(|p| p.gen).hash(&mut h),
        _ => {}
    }
    h.finish() | 1
}

/// Re-renders every widget whose content changed.
pub fn refresh_all(a: &mut App) {
    for i in 0..a.widgets.len() {
        render(a, i, false);
    }
}

pub fn render(a: &mut App, i: usize, force: bool) {
    if i >= a.widgets.len() {
        return;
    }
    let covered = mon_covered(a, a.widgets[i].mon) && !a.edit;
    if covered && !force {
        if !a.widgets[i].dirty {
            a.perf.skipped_covered += 1;
        }
        a.widgets[i].dirty = true;
        return;
    }
    let data = widget_data(a, &a.widgets[i]);
    let wd = &a.widgets[i];
    let key = format!("{}|{}|{}|{}|{}", ui::content_key(&wd.cfg, &data), a.theme_epoch, a.wp_epoch, wd.geom_epoch, a.art.as_ref().map(|x| x.0).unwrap_or(0));
    if key == wd.key && !force && !wd.dirty {
        return;
    }
    let now_i = std::time::Instant::now();
    if guard::THROTTLE_PAINT.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(t) = wd.last_render {
            if now_i.duration_since(t).as_millis() < 250 {
                guard::count(guard::C::PaintThrottled);
                a.widgets[i].dirty = true;
                unsafe { SetTimer(a.ctl, T_REPAINT, 260, None) };
                return;
            }
        }
    }
    guard::count(guard::C::Invalidate);
    if a.glass_mode {
        render_glass(a, i, &data, &key);
    } else {
        unsafe {
            let _ = InvalidateRect(a.widgets[i].hwnd, None, false);
        }
    }
    let wd = &mut a.widgets[i];
    wd.key = key;
    wd.dirty = false;
    wd.last_render = Some(now_i);
}

fn own_map(a: &App, wd: &Widget, bd: Backdrop) -> Option<BlurMap> {
    let rect = (wd.cfg.x as f32, wd.cfg.y as f32, wd.pw as f32, wd.ph as f32);
    match bd {
        Backdrop::Art => a.art.as_ref().map(|(_, img)| BlurMap::cover(img, rect, ui::ART_BLUR.0 * wd.k, ui::ART_BLUR.1)),
        Backdrop::Photo => wd.photo.as_ref().and_then(|p| p.img.as_ref()).map(|img| BlurMap::cover(img, rect, 0.0, 1.0)),
        _ => None,
    }
}

/// The glass base for `lift` (0 or 1), composed once and cached.
fn ensure_base(a: &mut App, i: usize, bd: Backdrop, lifted: bool) {
    let ap: *mut App = a;
    let a2 = unsafe { &mut *ap };
    let wd = &mut a.widgets[i];
    let lift = if lifted { 1.0 } else { 0.0 };
    let bk = base_key(a2, wd, bd, lift);
    let have = if lifted { wd.base_b_key == bk && !wd.base_b.is_empty() } else { wd.base_key == bk && !wd.base.is_empty() };
    if have {
        return;
    }
    let tb = std::time::Instant::now();
    let mat = ui::material_for(&wd.theme, bd);
    let own = own_map(a2, wd, bd);
    let map = own.as_ref().or_else(|| a2.mons.get(wd.mon).map(|m| &m.map));
    let bp = BaseParams { w: wd.pw as f32, h: wd.ph as f32, k: wd.k, screen_x: wd.cfg.x as f32, screen_y: wd.cfg.y as f32, radius: wd.theme.radius * wd.k, lift };
    let (base, bw, bh) = glass::compose(map, &bp, &mat);
    wd.bw = bw as u32;
    wd.bh = bh as u32;
    if lifted {
        wd.base_b = base;
        wd.base_b_key = bk;
    } else {
        wd.base = base;
        wd.base_key = bk;
    }
    a2.perf.bases += 1;
    a2.perf.base_ms_total += tb.elapsed().as_secs_f64() * 1000.0;
}

/// Renders base + content for one lift state into the surface and returns the frame.
fn render_frame(a: &mut App, i: usize, data: &Data, lifted: bool) -> Option<Vec<u8>> {
    let frameless = a.widgets[i].kind == Kind::Clock && a.widgets[i].cfg.frameless;
    if !frameless {
        let bd = ui::backdrop_for(&a.widgets[i].cfg, data, &a.widgets[i].theme);
        ensure_base(a, i, bd, lifted);
    }
    let ap: *mut App = a;
    let a2 = unsafe { &mut *ap };
    let wd = &mut a.widgets[i];
    if wd.surf.as_ref().map(|s| s.w != wd.bw || s.h != wd.bh).unwrap_or(true) {
        wd.surf = Surface::new(&a2.shared, wd.bw, wd.bh);
        if wd.surf.is_none() {
            wlog_once!("surf_fail", "glass: could not create a layered surface ({}x{}); retrying in 5 s", wd.bw, wd.bh);
            wd.dirty = true;
            unsafe { SetTimer(a2.ctl, T_REPAINT, 5000, None) };
            return None;
        }
    }
    load_images(a2, i);
    let a = unsafe { &mut *ap };
    let wd = &mut a.widgets[i];
    let surf = wd.surf.as_ref()?;
    let zero_buf;
    let base: &[u8] = if frameless {
        zero_buf = vec![0u8; (wd.bw as usize) * (wd.bh as usize) * 4];
        &zero_buf
    } else if lifted {
        &wd.base_b
    } else {
        &wd.base
    };
    if !surf.load_base(base) {
        wlog_once!("lock_fail", "glass: could not lock the WIC bitmap");
    }
    let mut d2 = data.clone();
    d2.lift = if lifted { 1.0 } else { 0.0 };
    unsafe {
        surf.rt.BeginDraw();
        {
            let mut cv = d2d::D2DCanvas::new(&mut a2.shared, &surf.rt, &surf.brush, &surf.images, wd.m as f32, wd.m as f32, wd.k);
            ui::draw_widget(&mut cv, &wd.cfg, &d2, &wd.theme);
        }
        if let Err(e) = surf.rt.EndDraw(None, None) {
            wlog_once!("enddraw", "glass: EndDraw failed: {e}");
        }
    }
    guard::count(guard::C::Paint);
    surf.snapshot()
}

fn render_glass(a: &mut App, i: usize, data: &Data, key: &str) {
    let t0 = std::time::Instant::now();
    let need_b = { let wd = &a.widgets[i]; wd.lift.x > 0.001 || wd.lift.target > 0.0 };
    let Some(fa) = render_frame(a, i, data, false) else { return };
    let fb = if need_b { render_frame(a, i, data, true) } else { None };
    let wd = &mut a.widgets[i];
    wd.frame_a = fa;
    wd.frame_b = fb.unwrap_or_default();
    wd.frames_key = key.to_string();
    wd.shown_at = (i32::MIN, i32::MIN, 0);
    present(a, i);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let p = &mut a.perf;
    p.renders += 1;
    p.render_ms_total += ms;
    p.render_ms_last = ms;
    if ms > p.render_ms_max {
        p.render_ms_max = ms;
    }
}

/// Where the window is shown: the card position plus the slide-in offset and the edit-mode
/// jiggle.
fn shown_pos(a: &App, wd: &Widget) -> (i32, i32) {
    let mut x = wd.cfg.x - wd.m;
    let mut y = wd.cfg.y - wd.m + (wd.slide.x * wd.k).round() as i32;
    if a.edit && a.cfg.jiggle && wd.drag.is_none() && !wd.cfg.locked {
        let ph = a.jiggle_t * std::f32::consts::TAU * 2.6 + wd.idx as f32 * 1.7;
        x += (ph.sin() * 1.2 * wd.k).round() as i32;
        y += ((ph * 1.3).cos() * 0.9 * wd.k).round() as i32;
    }
    (x, y)
}

/// Shows the cached frames for the current lift / opacity / position. Only memcpy (and a
/// blend while the lift moves) + UpdateLayeredWindow: no Direct2D, no glass composition.
pub fn present(a: &mut App, i: usize) {
    let (x, y) = shown_pos(a, &a.widgets[i]);
    let wd = &mut a.widgets[i];
    let Some(surf) = wd.surf.as_ref() else { return };
    if wd.frame_a.is_empty() {
        return;
    }
    let alpha = (wd.alpha.x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mix = wd.lift.x.clamp(0.0, 1.0);
    let b = if wd.frame_b.is_empty() { None } else { Some(wd.frame_b.as_slice()) };
    let r = surf.present_frames(wd.hwnd, &wd.frame_a, b, mix, x, y, alpha);
    wd.shown_at = (x, y, alpha);
    match r {
        Ok(()) => unsafe {
            if !IsWindowVisible(wd.hwnd).as_bool() {
                let _ = ShowWindow(wd.hwnd, SW_SHOWNOACTIVATE);
                send_to_desktop_layer(a, &a.widgets[i]);
            }
            wlog_once!("present_ok", "glass: first layered present ok ({} {}x{})", a.widgets[i].kind.name(), a.widgets[i].bw, a.widgets[i].bh);
        },
        Err(e) => wlog_once!("ulw_fail", "glass: UpdateLayeredWindow failed: {e}"),
    }
}

/// Makes sure the lifted frame exists (on hover enter / drag start), without re-rendering
/// the normal one.
fn ensure_lifted(a: &mut App, i: usize) {
    if !a.glass_mode || !a.widgets[i].frame_b.is_empty() || a.widgets[i].frame_a.is_empty() {
        return;
    }
    let data = widget_data(a, &a.widgets[i]);
    if let Some(fb) = render_frame(a, i, &data, true) {
        a.widgets[i].frame_b = fb;
    }
}

// --- images (album art thumbnail, launcher icons) ---------------------------------------------

pub fn resolve_path(p: &str) -> String {
    unsafe {
        let src = wide(p.trim().trim_matches('"'));
        let mut buf = vec![0u16; 1024];
        let n = ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf));
        let expanded = if n > 0 && (n as usize) <= buf.len() { String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]) } else { p.to_string() };
        if !expanded.contains('\\') && !expanded.contains('/') && !expanded.contains(':') {
            let e = wide(&expanded);
            let mut out = vec![0u16; 1024];
            let n = SearchPathW(PCWSTR::null(), PCWSTR(e.as_ptr()), PCWSTR::null(), Some(&mut out), None);
            if n > 0 && (n as usize) < out.len() {
                return String::from_utf16_lossy(&out[..n as usize]);
            }
        }
        expanded
    }
}

fn shell_icon(path: &str, big: bool) -> Option<HICON> {
    unsafe {
        let wp = wide(path);
        let mut sfi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(PCWSTR(wp.as_ptr()), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX);
        if r != 0 {
            let list = if big { SHIL_JUMBO } else { SHIL_EXTRALARGE };
            if let Ok(il) = SHGetImageList::<IImageList>(list as i32) {
                if let Ok(h) = il.GetIcon(sfi.iIcon, 0x1 /* ILD_TRANSPARENT */) {
                    return Some(h);
                }
            }
        }
        let mut sfi = SHFILEINFOW::default();
        if SHGetFileInfoW(PCWSTR(wp.as_ptr()), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) != 0 && !sfi.hIcon.is_invalid() {
            return Some(sfi.hIcon);
        }
        None
    }
}

fn images_gen(a: &App, wd: &Widget) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (wd.kind as u8, format!("{:?}", wd.cfg.items), (wd.k * 1000.0) as i32, wd.cfg.size, a.art.as_ref().map(|x| x.0)).hash(&mut h);
    h.finish() | 1
}

fn build_images(a: &App, wd: &Widget, rt: &ID2D1RenderTarget) -> (HashMap<usize, ID2D1Bitmap>, Vec<bool>) {
    let mut out = HashMap::new();
    let mut ok = Vec::new();
    match wd.kind {
        Kind::Media => {
            if let Some((_, img)) = a.art.as_ref() {
                let (r, rad) = ui::art_geom(wd.cfg.size);
                let side = (r.w * wd.k).round().max(1.0) as usize;
                let mut t = glass::resize(img, side, side);
                // centre-crop to a square first if the art is not square
                if img.w != img.h {
                    let s = img.w.min(img.h);
                    let mut sq = Image { w: s, h: s, rgba: vec![0; s * s * 4] };
                    let (ox, oy) = ((img.w - s) / 2, (img.h - s) / 2);
                    for y in 0..s {
                        let src = ((y + oy) * img.w + ox) * 4;
                        sq.rgba[y * s * 4..(y + 1) * s * 4].copy_from_slice(&img.rgba[src..src + s * 4]);
                    }
                    t = glass::resize(&sq, side, side);
                }
                glass::round_corners(&mut t, rad * wd.k);
                if let Some(b) = d2d::image_bitmap(rt, &t) {
                    out.insert(ui::IMG_ART, b);
                }
            }
        }
        Kind::Launcher => {
            let big = wd.k * 52.0 > 64.0;
            for (i, it) in wd.cfg.items.iter().enumerate().take(16) {
                let path = resolve_path(&it.path);
                let bmp = shell_icon(&path, big).and_then(|ic| {
                    let b = a.shared.icon_bitmap(rt, ic);
                    d2d::free_icon(ic);
                    b
                });
                if bmp.is_none() {
                    wlog_once!("icon_fail", "launcher: no icon for '{}'", path);
                }
                ok.push(bmp.is_some());
                if let Some(b) = bmp {
                    out.insert(ui::IMG_ICON0 + i, b);
                }
            }
        }
        _ => {}
    }
    (out, ok)
}

fn load_images(a: &mut App, i: usize) {
    let ap: *mut App = a;
    let wd = &mut a.widgets[i];
    if !matches!(wd.kind, Kind::Media | Kind::Launcher) {
        return;
    }
    let gen = images_gen(unsafe { &*ap }, wd);
    let Some(s) = wd.surf.as_mut() else { return };
    if s.images_gen == gen {
        return;
    }
    let rt = s.rt.clone();
    let (imgs, ok) = build_images(unsafe { &*ap }, wd, &rt);
    let s = wd.surf.as_mut().unwrap();
    s.images = imgs;
    s.images_gen = gen;
    if wd.kind == Kind::Launcher {
        wd.icons_ok = ok;
    }
}

// --- Live-blur mode (v0.4 path) ---------------------------------------------------------------

const ACCENT_DISABLED: i32 = 0;
const ACCENT_TRANSPARENTGRADIENT: i32 = 2;
const ACCENT_BLURBEHIND: i32 = 3;
const ACCENT_ACRYLIC: i32 = 4;
const FLAGS_TINT: i32 = 3;
const FLAGS_WIN10_EXTRA: i32 = 0x0E00;

fn abgr(rgb: u32, a: u32) -> u32 {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    (a << 24) | (b << 16) | (g << 8) | r
}

fn apply_accent(a: &App, wd: &mut Widget) {
    unsafe {
        let win10 = !a.win11;
        let m = &wd.theme.material;
        let rgb = ((m.tint_bot[0] * 255.0) as u32) << 16 | ((m.tint_bot[1] * 255.0) as u32) << 8 | (m.tint_bot[2] * 255.0) as u32;
        let mut alpha = (m.tint_a_bot * 255.0).round() as u32;
        let (state, flags) = match a.cfg.live_material.as_str() {
            "lite" => (ACCENT_TRANSPARENTGRADIENT, 2),
            "blur" => (ACCENT_BLURBEHIND, if win10 { FLAGS_TINT } else { 2 }),
            _ => {
                alpha = alpha.max(20);
                (ACCENT_ACRYLIC, if win10 { FLAGS_TINT | FLAGS_WIN10_EXTRA } else { 2 })
            }
        };
        if a.win11 {
            let mm = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            let _ = DwmExtendFrameIntoClientArea(wd.hwnd, &mm);
        }
        let mut ok = false;
        if let Some(f) = a.swca {
            let mut p = AccentPolicy { state, flags, color: abgr(rgb, alpha), anim: 0 };
            let mut d = WcaData { attrib: 19, data: &mut p as *mut _ as *mut _, size: std::mem::size_of::<AccentPolicy>() };
            ok = f(wd.hwnd, &mut d).as_bool();
        }
        wd.accent_ok = ok;
        wlog_once!("accent", "live: first widget accent state={} flags=0x{:X} ok={} build={}", state, flags, ok, a.build);
    }
}

pub fn disable_accent(a: &App, hwnd: HWND) {
    if let Some(f) = a.swca {
        let mut p = AccentPolicy { state: ACCENT_DISABLED, flags: 0, color: 0, anim: 0 };
        let mut d = WcaData { attrib: 19, data: &mut p as *mut _ as *mut _, size: std::mem::size_of::<AccentPolicy>() };
        unsafe {
            let _ = f(hwnd, &mut d);
        }
    }
}

fn apply_shape(a: &App, wd: &Widget) {
    unsafe {
        let r = (wd.theme.radius * wd.k).round() as i32;
        if a.win11 && (6.0..=10.0).contains(&wd.theme.radius) {
            let pref: u32 = 2;
            if DwmSetWindowAttribute(wd.hwnd, DWMWINDOWATTRIBUTE(33), &pref as *const u32 as *const _, 4).is_ok() {
                SetWindowRgn(wd.hwnd, HRGN::default(), true);
                return;
            }
        }
        let rgn = CreateRoundRectRgn(0, 0, wd.pw + 1, wd.ph + 1, 2 * r, 2 * r);
        if SetWindowRgn(wd.hwnd, rgn, true) == 0 {
            let _ = DeleteObject(rgn);
        }
    }
}

/// Live mode: soft shadow in its own click-through layered window (static bitmap).
fn update_shadow(a: &App, wd: &Widget) {
    if wd.shadow.is_invalid() {
        return;
    }
    let mut mat = wd.theme.material;
    // a hollow shadow-only base: transparent card so the DWM blur behind it stays clean
    mat.tint_a_top = 0.0;
    let bp = BaseParams { w: wd.pw as f32, h: wd.ph as f32, k: wd.k, screen_x: 0.0, screen_y: 0.0, radius: wd.theme.radius * wd.k, lift: 0.0 };
    let (mut px, bw, bh) = glass::compose(None, &bp, &mat);
    let mg = glass::margin_px(wd.k) as f32;
    for y in 0..bh {
        for x in 0..bw {
            let (lx, ly) = (x as f32 + 0.5 - mg, y as f32 + 0.5 - mg);
            if lx > 0.0 && ly > 0.0 && lx < wd.pw as f32 && ly < wd.ph as f32 {
                let i = (y * bw + x) * 4;
                px[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    let Some(s) = Surface::new(&a.shared, bw as u32, bh as u32) else { return };
    s.load_base(&px);
    let _ = s.present(wd.shadow, wd.cfg.x - mg as i32, wd.cfg.y - mg as i32, 255);
}

fn move_shadow(wd: &Widget) {
    unsafe {
        if wd.shadow.is_invalid() || guard::NO_ZORDER.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        guard::count(guard::C::ShadowMove);
        let mg = glass::margin_px(wd.k) as i32;
        let mut rc = RECT::default();
        let _ = GetWindowRect(wd.hwnd, &mut rc);
        let _ = SetWindowPos(wd.shadow, HWND::default(), rc.left - mg, rc.top - mg, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

fn paint_live(a: &mut App, i: usize) {
    unsafe {
        let hwnd = a.widgets[i].hwnd;
        guard::count(guard::C::Paint);
        if a.widgets[i].hrt.is_none() {
            let (pw, ph) = (a.widgets[i].pw as u32, a.widgets[i].ph as u32);
            match a.shared.create_hwnd_target(hwnd, pw, ph) {
                Ok(rt) => {
                    let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None).ok();
                    let wd = &mut a.widgets[i];
                    wd.hrt = Some(rt);
                    wd.hbrush = brush;
                    wd.himages_gen = 0;
                }
                Err(e) => {
                    wlog_once!("rt_fail", "live: CreateHwndRenderTarget failed: {e}");
                    let _ = ValidateRect(hwnd, None);
                    SetTimer(a.ctl, T_REPAINT, 5000, None);
                    return;
                }
            }
        }
        let ap: *mut App = a;
        let gen = images_gen(&*ap, &a.widgets[i]);
        if a.widgets[i].himages_gen != gen {
            let rt: ID2D1RenderTarget = a.widgets[i].hrt.as_ref().unwrap().clone().into();
            let (imgs, ok) = build_images(&*ap, &a.widgets[i], &rt);
            let wd = &mut a.widgets[i];
            wd.himages = imgs;
            wd.himages_gen = gen;
            if wd.kind == Kind::Launcher {
                wd.icons_ok = ok;
            }
        }
        let data = widget_data(&*ap, &a.widgets[i]);
        let wd = &mut (&mut *ap).widgets[i];
        let (Some(rt), Some(brush)) = (wd.hrt.clone(), wd.hbrush.clone()) else {
            wd.hrt = None;
            let _ = ValidateRect(hwnd, None);
            return;
        };
        let base: ID2D1RenderTarget = rt.clone().into();
        base.BeginDraw();
        base.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        {
            let mut cv = d2d::D2DCanvas::new(&mut (&mut *ap).shared, &base, &brush, &wd.himages, 0.0, 0.0, wd.k);
            if !wd.accent_ok {
                let (w, h) = ui::size_for(&wd.cfg);
                let t = wd.theme.material.tint_bot;
                ui::Canvas::fill_rrect(&mut cv, ui::R::new(0.0, 0.0, w, h), wd.theme.radius, [t[0], t[1], t[2], 0.9]);
            }
            ui::draw_widget(&mut cv, &wd.cfg, &data, &wd.theme);
        }
        match base.EndDraw(None, None) {
            Ok(()) => {}
            Err(e) if d2d::is_recreate(&e) => {
                guard::count(guard::C::RtRecreate);
                let now_i = std::time::Instant::now();
                wd.hrt = None;
                wd.hbrush = None;
                wd.recreates.retain(|t| now_i.duration_since(*t).as_secs() < 10);
                wd.recreates.push(now_i);
                if wd.recreates.len() <= 3 {
                    let _ = InvalidateRect(hwnd, None, false);
                } else {
                    wlog_once!("rt_lost_loop", "live: render target keeps getting lost; retrying every 3 s");
                    SetTimer((&*ap).ctl, T_REPAINT, 3000, None);
                }
            }
            Err(e) => wlog_once!("enddraw_live", "live: EndDraw failed: {e}"),
        }
        let _ = ValidateRect(hwnd, None);
    }
}

// --- z-order ---------------------------------------------------------------------------------

fn desktop_insert_after(owner: HWND, me: HWND) -> Option<HWND> {
    unsafe {
        if owner.is_invalid() {
            return None;
        }
        let mut prev = GetWindow(owner, GW_HWNDPREV).unwrap_or_default();
        while !prev.is_invalid() && (prev == me || class_name(prev) == "DangerOSWidgetShadow") {
            prev = GetWindow(prev, GW_HWNDPREV).unwrap_or_default();
        }
        if prev.is_invalid() {
            None
        } else {
            Some(prev)
        }
    }
}

pub fn send_to_desktop_layer(a: &App, wd: &Widget) {
    guard::count(guard::C::ZOrder);
    unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if let Some(after) = desktop_insert_after(a.owner, wd.hwnd) {
            let _ = SetWindowPos(wd.hwnd, after, 0, 0, 0, 0, flags);
        }
        if !wd.shadow.is_invalid() {
            let _ = SetWindowPos(wd.shadow, wd.hwnd, 0, 0, 0, 0, flags);
        }
        let below = GetWindow(wd.hwnd, GW_HWNDNEXT).unwrap_or_default();
        wlog_once!("zorder", "z-order: first widget sits above {:?} ({}); desktop window {:?}", below.0, class_name(below), a.owner.0);
    }
}

// ---------------------------------------------------------------------------------------------
// Timers, photos, animation, drag
// ---------------------------------------------------------------------------------------------

pub fn tick_timers(a: &mut App) {
    let now_i = std::time::Instant::now();
    let cfgs: HashMap<usize, (u32, u32, bool)> = a.widgets.iter().filter(|w| w.kind == Kind::Timer).map(|w| (w.idx, (w.cfg.minutes.max(1), w.cfg.break_minutes.max(1), w.cfg.mode != "timer"))).collect();
    let mut beep = false;
    for (idx, t) in a.timers.iter_mut() {
        if !t.running {
            continue;
        }
        let Some(end) = t.end else { continue };
        if now_i >= end {
            beep = true;
            let (focus, brk, pomodoro) = cfgs.get(idx).copied().unwrap_or((25, 5, true));
            if pomodoro {
                if !t.on_break {
                    t.done += 1;
                }
                t.on_break = !t.on_break;
                t.total_s = if t.on_break { brk * 60 } else { focus * 60 };
                t.remaining_s = t.total_s;
                t.end = Some(now_i + std::time::Duration::from_secs(t.total_s as u64));
            } else {
                t.running = false;
                t.remaining_s = 0;
                t.end = None;
            }
        }
    }
    if beep {
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
        }
    }
    if !a.timers.values().any(|t| t.running) {
        unsafe {
            let _ = KillTimer(a.ctl, T_TIMER);
        }
    }
}

fn timer_action(a: &mut App, i: usize, act: Action) {
    let (idx, focus, brk, pomodoro) = {
        let w = &a.widgets[i];
        (w.idx, w.cfg.minutes.max(1) * 60, w.cfg.break_minutes.max(1) * 60, w.cfg.mode != "timer")
    };
    let now_i = std::time::Instant::now();
    let t = a.timers.entry(idx).or_insert(TimerRt { remaining_s: focus, total_s: focus, ..Default::default() });
    match act {
        Action::TimerStartPause => {
            if t.running {
                t.remaining_s = t.end.map(|e| e.saturating_duration_since(now_i).as_secs() as u32).unwrap_or(t.remaining_s);
                t.running = false;
                t.end = None;
            } else {
                if t.remaining_s == 0 {
                    t.remaining_s = t.total_s.max(1);
                }
                t.running = true;
                t.end = Some(now_i + std::time::Duration::from_secs(t.remaining_s as u64));
            }
        }
        Action::TimerReset => {
            *t = TimerRt { remaining_s: focus, total_s: focus, done: t.done, ..Default::default() };
        }
        Action::TimerSkip if pomodoro => {
            if !t.on_break {
                t.done += 1;
            }
            t.on_break = !t.on_break;
            t.total_s = if t.on_break { brk } else { focus };
            t.remaining_s = t.total_s;
            t.end = if t.running { Some(now_i + std::time::Duration::from_secs(t.total_s as u64)) } else { None };
        }
        _ => {}
    }
    schedule_timers(a);
}

fn photo_files(folder: &str) -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(resolve_path(folder))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()).map(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "gif" | "tif" | "tiff" | "webp" | "heic" | "jxr")).unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

pub fn photo_next(a: &mut App, i: usize) {
    let folder = a.widgets[i].cfg.folder.clone();
    if folder.trim().is_empty() {
        return;
    }
    let max_side = (a.widgets[i].pw.max(a.widgets[i].ph) as u32).max(64);
    let wic = a.shared.wic.clone();
    let wd = &mut a.widgets[i];
    if wd.photo.as_ref().map(|p| p.folder != folder).unwrap_or(true) {
        wd.photo = Some(Photo { folder: folder.clone(), files: photo_files(&folder), pos: usize::MAX, img: None, gen: 0, caption: String::new() });
        if wd.photo.as_ref().map(|p| p.files.is_empty()).unwrap_or(true) {
            wlog!("photo: no images in '{}'", folder);
        }
    }
    let p = wd.photo.as_mut().unwrap();
    if p.files.is_empty() {
        return;
    }
    for _ in 0..p.files.len().min(8) {
        p.pos = p.pos.wrapping_add(1) % p.files.len();
        let f = p.files[p.pos].clone();
        if let Some(img) = wic.as_ref().and_then(|w| wallpaper::decode_file(w, &f.to_string_lossy(), max_side)) {
            p.img = Some(img);
            p.gen += 1;
            p.caption = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            break;
        }
    }
    wd.key.clear();
    render(a, i, false);
}

/// One animation frame (T_ANIM, ~60 fps while anything moves). Springs are stepped by the
/// real elapsed time; each moving widget re-presents its cached frames (no re-render). The
/// timer stops as soon as everything has settled (and the jiggle is off).
pub fn anim_tick(a: &mut App) {
    let now_i = std::time::Instant::now();
    let dt = a.anim_last.map(|t| now_i.duration_since(t).as_secs_f32()).unwrap_or(1.0 / 60.0).clamp(0.001, 0.05);
    a.anim_last = Some(now_i);
    let no_anim = guard::NO_ANIM.load(std::sync::atomic::Ordering::Relaxed);
    let jiggle = a.edit && a.cfg.jiggle && a.glass_mode && a.cfg.animations && !no_anim;
    if jiggle {
        a.jiggle_t = (a.jiggle_t + dt) % 1000.0;
    }
    let mut active = jiggle;
    let mut finished: Vec<usize> = Vec::new();
    for i in 0..a.widgets.len() {
        let wd = &mut a.widgets[i];
        let mut snapped = false;
        if no_anim {
            snapped = !(wd.lift.settled() && wd.alpha.settled() && wd.slide.settled());
            let (l, al, sl) = (wd.lift.target, wd.alpha.target, wd.slide.target);
            wd.lift.jump(l);
            wd.alpha.jump(al);
            wd.slide.jump(sl);
        }
        let m1 = wd.lift.step(dt);
        let m2 = wd.alpha.step(dt);
        let m3 = wd.slide.step(dt);
        let moving = m1 || m2 || m3;
        if wd.removing && !m2 && wd.alpha.x <= 0.01 {
            finished.push(wd.idx);
            continue;
        }
        let first_show = wd.shown_at.2 == 0 && wd.alpha.x > 0.0;
        if moving || jiggle || snapped {
            active |= moving;
            if a.glass_mode {
                if m1 || first_show || snapped {
                    present(a, i);
                } else {
                    // opacity / position only
                    let (x, y) = shown_pos(a, &a.widgets[i]);
                    let wd = &mut a.widgets[i];
                    let al = (wd.alpha.x.clamp(0.0, 1.0) * 255.0).round() as u8;
                    if (x, y, al) != wd.shown_at {
                        Surface::move_alpha(wd.hwnd, x, y, al);
                        wd.shown_at = (x, y, al);
                    }
                }
            } else {
                render(a, i, true);
            }
        }
        // free the lifted frame once the widget has settled back down
        let wd = &mut a.widgets[i];
        if !moving && wd.lift.x == 0.0 && !wd.frame_b.is_empty() && wd.drag.is_none() {
            wd.frame_b = Vec::new();
            wd.base_b = Vec::new();
            wd.base_b_key = 0;
        }
    }
    for idx in finished {
        if let Some(i) = a.widgets.iter().position(|w| w.idx == idx) {
            a.widgets[i].removing = false;
            edit::remove_now(a, i);
        }
    }
    if !active {
        a.anim_last = None;
        unsafe {
            let _ = KillTimer(a.ctl, T_ANIM);
        }
    }
}

pub fn start_anim(a: &App) {
    unsafe {
        SetTimer(a.ctl, T_ANIM, 15, None);
    }
}

/// Animates `i`'s lift towards `to` (hover, drag). Instant when animations are off.
fn set_lift(a: &mut App, i: usize, to: f32) {
    if to > 0.0 {
        ensure_lifted(a, i);
    }
    let anim = a.cfg.animations && !guard::NO_ANIM.load(std::sync::atomic::Ordering::Relaxed);
    let wd = &mut a.widgets[i];
    if anim {
        wd.lift.set(to);
        start_anim(a);
    } else {
        wd.lift.jump(to);
        if a.glass_mode {
            present(a, i);
        } else {
            render(a, i, true);
        }
    }
}

/// Dragging moves the window only (the bitmap is not re-uploaded); the glass is recomposed
/// for the new spot once, on drop.
fn drag_move(a: &mut App, i: usize) {
    let Some((ox, oy)) = a.widgets[i].drag else { return };
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let mi = mon_index(a, pt.x, pt.y);
    let Some(m) = a.mons.get(mi) else { return };
    let work = m.work;
    let k = m.dpi as f32 / 96.0;
    let wd = &a.widgets[i];
    let (pw, ph) = (wd.pw as f32, wd.ph as f32);
    let raw = ((pt.x - ox) as f32, (pt.y - oy) as f32, pw, ph);
    let others: Vec<(f32, f32, f32, f32)> = a.widgets.iter().enumerate().filter(|(j, o)| *j != i && o.mon == mi).map(|(_, o)| (o.cfg.x as f32, o.cfg.y as f32, o.pw as f32, o.ph as f32)).collect();
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };
    let bounds = (work.left as f32, work.top as f32, (work.right - work.left) as f32, (work.bottom - work.top) as f32);
    let ((nx, ny), guides) = if alt {
        ((raw.0.clamp(bounds.0, bounds.0 + bounds.2 - pw), raw.1.clamp(bounds.1, bounds.1 + bounds.3 - ph)), Vec::new())
    } else {
        let grid = if a.cfg.snap { Some((work.left as f32 + 24.0 * k, work.top as f32 + 24.0 * k, crate::model::PITCH * k)) } else { None };
        chrome::snap(raw, &others, grid, 10.0 * k, bounds)
    };
    let (nx, ny) = (nx.round() as i32, ny.round() as i32);
    let glass = a.glass_mode;
    let wd = &mut a.widgets[i];
    if nx != wd.cfg.x || ny != wd.cfg.y {
        wd.cfg.x = nx;
        wd.cfg.y = ny;
        if glass {
            let al = wd.shown_at.2.max(1);
            Surface::move_alpha(wd.hwnd, nx - wd.m, ny - wd.m, al);
            wd.shown_at = (nx - wd.m, ny - wd.m, al);
        } else {
            unsafe {
                let _ = SetWindowPos(wd.hwnd, HWND::default(), nx - wd.m, ny - wd.m, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        a.ed.drag_dirty = true;
    }
    edit::show_guides(a, &guides);
}

/// Kept for the timer id; dragging no longer re-renders while moving.
pub fn drag_tick(a: &mut App) {
    unsafe {
        let _ = KillTimer(a.ctl, T_DRAG);
    }
    a.ed.drag_dirty = false;
}

fn drag_end(a: &mut App, i: usize) {
    a.widgets[i].drag = None;
    unsafe {
        let _ = ReleaseCapture();
    }
    edit::show_guides(a, &[]);
    let (x, y, idx) = (a.widgets[i].cfg.x, a.widgets[i].cfg.y, a.widgets[i].idx);
    let mi = mon_index(a, x + 4, y + 4);
    let (name, rx, ry) = a.mons.get(mi).map(|m| (m.name.clone(), x - m.rect.left, y - m.rect.top)).unwrap_or_default();
    save_keys(
        a,
        idx,
        &[
            ("x", toml_edit::Value::from(x as i64)),
            ("y", toml_edit::Value::from(y as i64)),
            ("monitor", toml_edit::Value::from(name)),
            ("rx", toml_edit::Value::from(rx as i64)),
            ("ry", toml_edit::Value::from(ry as i64)),
        ],
    );
    wlog!("widget {} moved to {},{} (monitor {})", idx, x, y, mi);
    a.widgets[i].cfg.monitor = a.mons.get(mi).map(|m| m.name.clone()).unwrap_or_default();
    // recompose the glass for the new spot (both lift states, so the settle animation can
    // blend), then let the lift spring back down
    relayout(a, i);
    a.widgets[i].frame_b = Vec::new();
    {
        let l = a.widgets[i].lift.x;
        a.widgets[i].lift.jump(1.0);
        render(a, i, true);
        a.widgets[i].lift.jump(l.max(0.0));
    }
    let hovering = a.widgets[i].tracking;
    set_lift(a, i, if hovering { HOVER_LIFT } else { 0.0 });
    send_to_desktop_layer(a, &a.widgets[i]);
}

// ---------------------------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------------------------

pub fn shell_open(target: &str, args: Option<&str>) -> bool {
    unsafe {
        let t = wide(target);
        let a = args.map(wide);
        let r = ShellExecuteW(HWND::default(), w!("open"), PCWSTR(t.as_ptr()), a.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(PCWSTR::null()), PCWSTR::null(), SW_SHOWNORMAL);
        r.0 as isize > 32
    }
}

fn save_todos(a: &mut App, i: usize) {
    let idx = a.widgets[i].idx;
    let v = cfgio::todo_value(&a.widgets[i].cfg.todos);
    save_keys(a, idx, &[("todos", v)]);
    a.widgets[i].key.clear();
    render(a, i, false);
}

/// A level slider under the pointer (client px): maps it onto the track and applies it.
fn set_level_from(a: &mut App, i: usize, level: Level, track: ui::R, vertical: bool, client_x: i32, client_y: i32) {
    let wd = &a.widgets[i];
    let (lx, ly) = ((client_x - wd.m) as f32 / wd.k, (client_y - wd.m) as f32 / wd.k);
    let v = if vertical { (track.bottom() - ly) / track.h } else { (lx - track.x) / track.w }.clamp(0.0, 1.0);
    match level {
        Level::Volume => {
            if let Some(au) = a.audio.as_ref() {
                au.set_level(v);
                a.data.volume = au.read();
            }
        }
        Level::Brightness => {
            if a.data.brightness.is_some() {
                if let Some(b) = a.bright.as_ref() {
                    b.set(v);
                }
                a.data.brightness = Some(v);
            }
        }
    }
    render(a, i, false);
}

/// Listens to the clipboard only while a Clipboard widget has capture on.
pub fn update_clip_listener(a: &mut App) {
    let on = a.widgets.iter().any(|w| w.kind == Kind::Clipboard && w.cfg.capture);
    let ctl = a.ctl;
    a.clip.listen(ctl, on);
}

/// Re-renders every widget of a kind (shared sources: clipboard, recycle bin).
pub fn refresh_kind(a: &mut App, k: Kind) {
    for j in 0..a.widgets.len() {
        if a.widgets[j].kind == k {
            render(a, j, false);
        }
    }
}

pub fn do_action(a: &mut App, i: usize, act: Action) {
    match act {
        Action::MediaPrev => media::command(media::Cmd::Prev),
        Action::MediaPlayPause => media::command(media::Cmd::Toggle),
        Action::MediaNext => media::command(media::Cmd::Next),
        Action::Launch(n) => {
            if let Some(it) = a.widgets[i].cfg.items.get(n) {
                let p = resolve_path(&it.path);
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                }
                if !shell_open(&p, None) {
                    wlog!("launcher: could not open '{}'", p);
                }
            }
        }
        Action::TodoToggle(n) => {
            if let Some(t) = a.widgets[i].cfg.todos.get_mut(n) {
                t.done = !t.done;
                save_todos(a, i);
            }
        }
        Action::TodoDelete(n) => {
            if n < a.widgets[i].cfg.todos.len() {
                a.widgets[i].cfg.todos.remove(n);
                a.widgets[i].hover = None;
                save_todos(a, i);
            }
        }
        Action::TodoAdd => edit::open_editor(a, i, edit::EditorKind::Todo),
        Action::TimerStartPause | Action::TimerReset | Action::TimerSkip => {
            timer_action(a, i, act);
            render(a, i, false);
        }
        Action::ToggleDark => {
            let dark = !sys::apps_light_theme();
            sys::set_dark_mode(!dark);
            a.data.dark_mode = !dark;
            render(a, i, false);
        }
        Action::NightLight => {
            let _ = shell_open("ms-settings:nightlight", None);
        }
        Action::Mute => {
            if let Some(au) = a.audio.as_ref() {
                au.toggle_mute();
                a.data.volume = au.read();
            }
            render(a, i, false);
        }
        Action::Slider(..) => {}
        Action::Calc(k) => {
            let idx = a.widgets[i].idx;
            a.calcs.entry(idx).or_default().press(k);
            render(a, i, false);
        }
        Action::ClipCopy(n) => {
            let ctl = a.ctl;
            a.clip.copy(ctl, n);
            refresh_kind(a, Kind::Clipboard);
        }
        Action::ClipCapture(on) => {
            let idx = a.widgets[i].idx;
            save_keys(a, idx, &[("capture", toml_edit::Value::from(on))]);
            a.widgets[i].cfg.capture = on;
            update_clip_listener(a);
            render(a, i, true);
        }
        Action::ClipClear => {
            a.clip.clear();
            refresh_kind(a, Kind::Clipboard);
        }
        Action::EmptyBin => {
            extra::empty_recycle(a.ctl);
            a.data.recycle = extra::recycle();
            refresh_kind(a, Kind::RecycleBin);
        }
        Action::Search => extra::open_search(),
        Action::CopyColor(n) => {
            let mon = a.widgets[i].mon;
            if let Some(c) = a.palettes.get(mon).and_then(|p| p.get(n)) {
                let _ = extra::set_clipboard_text(a.ctl, &format!("#{:06X}", c));
            }
        }
        Action::Open(uri) => {
            let _ = shell_open(uri, None);
        }
        Action::PhotoNext => {
            if a.widgets[i].cfg.folder.trim().is_empty() {
                edit::open_settings();
            } else {
                photo_next(a, i);
            }
        }
        Action::Remove => edit::remove_widget(a, i),
    }
}

// ---------------------------------------------------------------------------------------------
// Window procedures
// ---------------------------------------------------------------------------------------------

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn local(wd: &Widget, x: i32, y: i32) -> (f32, f32) {
    ((x - wd.m) as f32 / wd.k, (y - wd.m) as f32 / wd.k)
}

fn find(a: &App, hwnd: HWND) -> Option<usize> {
    a.widgets.iter().position(|w| w.hwnd == hwnd)
}

pub unsafe extern "system" fn shadow_wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(-1); // HTTRANSPARENT
    }
    DefWindowProcW(h, m, w, l)
}

pub unsafe extern "system" fn widget_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let wi = find(a, hwnd);
    match msg {
        WM_NCHITTEST => {
            // Glass mode: the bitmap includes the shadow margin; only the card (and the edit
            // badge) take the mouse.
            if let Some(i) = wi {
                let wd = &a.widgets[i];
                if wd.m > 0 {
                    let (sx, sy) = lparam_xy(lp);
                    let (x, y) = local(wd, sx - (wd.cfg.x - wd.m), sy - (wd.cfg.y - wd.m));
                    let (w, h) = ui::size_for(&wd.cfg);
                    let on_card = x >= -1.0 && y >= -1.0 && x <= w + 1.0 && y <= h + 1.0;
                    let on_badge = a.edit && (x - 4.0).powi(2) + (y - 4.0).powi(2) <= 14.0 * 14.0;
                    if !on_card && !on_badge {
                        return LRESULT(-1); // HTTRANSPARENT
                    }
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            match wi {
                Some(i) if !a.glass_mode => paint_live(a, i),
                _ => {
                    let _ = ValidateRect(hwnd, None);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let Some(i) = wi else { return LRESULT(0) };
            if a.widgets[i].drag.is_some() {
                drag_move(a, i);
                return LRESULT(0);
            }
            let (cx, cy) = lparam_xy(lp);
            if let Some((lvl, track, vert)) = a.widgets[i].slider_drag {
                set_level_from(a, i, lvl, track, vert, cx, cy);
                return LRESULT(0);
            }
            if !a.widgets[i].tracking {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                a.widgets[i].tracking = true;
                set_lift(a, i, HOVER_LIFT);
            }
            let (x, y) = lparam_xy(lp);
            let d = hit_data(a, &a.widgets[i]);
            let ap: *mut App = a;
            let wd = &mut (&mut *ap).widgets[i];
            let (lx, ly) = local(wd, x, y);
            let h = ui::hit(&wd.cfg, &d, lx, ly).map(|(n, _)| n);
            if h != wd.hover {
                wd.hover = h;
                render(&mut *ap, i, false);
            }
            let _ = SetCursor(LoadCursorW(HINSTANCE::default(), if h.is_some() { IDC_HAND } else if (&*ap).edit && !wd.cfg.locked { IDC_SIZEALL } else { IDC_ARROW }).unwrap_or_default());
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                return LRESULT(1); // set in WM_MOUSEMOVE
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            if let Some(i) = wi {
                let wd = &mut a.widgets[i];
                wd.tracking = false;
                let had = wd.hover.take().is_some();
                if had {
                    render(a, i, false);
                }
                if a.widgets[i].drag.is_none() {
                    set_lift(a, i, 0.0);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let Some(i) = wi else { return LRESULT(0) };
            let (x, y) = lparam_xy(lp);
            let (lx, ly) = local(&a.widgets[i], x, y);
            let d = hit_data(a, &a.widgets[i]);
            let hit = ui::hit(&a.widgets[i].cfg, &d, lx, ly);
            if a.edit {
                if hit.is_none() && !a.widgets[i].cfg.locked && !a.widgets[i].removing {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let wd = &mut a.widgets[i];
                    wd.drag = Some((pt.x - wd.cfg.x, pt.y - wd.cfg.y));
                    SetCapture(hwnd);
                    set_lift(a, i, 1.0);
                }
            } else if let Some((_, Action::Slider(lvl, track, vert))) = hit {
                a.widgets[i].slider_drag = Some((lvl, track, vert));
                SetCapture(hwnd);
                set_level_from(a, i, lvl, track, vert, x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let Some(i) = wi else { return LRESULT(0) };
            if a.widgets[i].drag.is_some() {
                drag_end(a, i);
                return LRESULT(0);
            }
            if a.widgets[i].slider_drag.take().is_some() {
                let _ = ReleaseCapture();
                return LRESULT(0);
            }
            let (x, y) = lparam_xy(lp);
            let (lx, ly) = local(&a.widgets[i], x, y);
            let d = hit_data(a, &a.widgets[i]);
            if let Some((_, act)) = ui::hit(&a.widgets[i].cfg, &d, lx, ly) {
                do_action(a, i, act);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(i) = wi {
                if a.widgets[i].drag.is_some() && HWND(lp.0 as *mut _) != hwnd {
                    drag_end(a, i);
                }
                a.widgets[i].slider_drag = None;
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            if let Some(i) = wi {
                if a.widgets[i].kind == Kind::Notes && !a.edit {
                    edit::open_editor(a, i, edit::EditorKind::Note);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some(i) = wi {
                edit::show_menu(a, i);
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU => LRESULT(0),
        WM_WINDOWPOSCHANGING => {
            guard::count(guard::C::PosChanging);
            if (a.pin_bottom || !a.owner_mode) && !guard::NO_ZORDER.load(std::sync::atomic::Ordering::Relaxed) {
                let p = &mut *(lp.0 as *mut WINDOWPOS);
                if (p.flags & SWP_NOZORDER).0 == 0 {
                    match desktop_insert_after(a.owner, hwnd) {
                        Some(after) if after != hwnd => p.hwndInsertAfter = after,
                        _ => p.flags |= SWP_NOZORDER,
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_WINDOWPOSCHANGED => {
            guard::count(guard::C::PosChanged);
            if let Some(i) = wi {
                if !a.glass_mode {
                    move_shadow(&a.widgets[i]);
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            // We size and place widgets ourselves (per monitor); ignore the suggested rect.
            if let Some(i) = wi {
                if a.widgets[i].drag.is_none() {
                    relayout(a, i);
                    render(a, i, true);
                }
            }
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            let c = (wp.0 & 0xFFF0) as u32;
            if c == SC_MINIMIZE || c == SC_MAXIMIZE || c == SC_CLOSE {
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            if wi.is_some() && !a.quitting && !a.rebuilding {
                wlog!("a widget window was destroyed externally; rebuilding");
                SetTimer(a.ctl, T_REBUILD, 1500, None);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Unused helper kept for API symmetry with D2D_SIZE_U (resizing live targets).
#[allow(dead_code)]
fn resize_live(wd: &Widget) {
    if let Some(rt) = &wd.hrt {
        unsafe {
            let _ = rt.Resize(&D2D_SIZE_U { width: wd.pw as u32, height: wd.ph as u32 });
        }
    }
}

#[allow(dead_code)]
fn unused(_: &Surface) {
    let _ = surface::set_image;
}
