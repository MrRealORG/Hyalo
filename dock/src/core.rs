//! The dock itself, independent of the OS: items, magnification physics, layout, hit-testing
//! and drawing (tiny-skia through danger-ui's canvas). DangerOS-Dock.exe feeds it pointer events
//! and presents the pixels with UpdateLayeredWindow; the Linux preview renders the same frames
//! to PNG.
//!
//! Coordinates are DIPs relative to the dock window. The panel sits at the bottom of the
//! window; magnified icons grow upward out of it, into transparent pixels (which a layered
//! window does not hit-test, so the desktop under them stays clickable).

use danger_ui::dock_look::Shape;
use danger_ui::gfx::{Canvas, Col, Weight};
use tiny_skia::{Pixmap, Transform};

// ------------------------------------------------------------------------------------------
// Style
// ------------------------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Gallery,
    Frost,
    Midnight,
}

impl Style {
    pub fn parse(s: &str) -> Style {
        match s.trim().to_ascii_lowercase().as_str() {
            "frost" => Style::Frost,
            "midnight" => Style::Midnight,
            _ => Style::Gallery,
        }
    }
    /// (tint top, tint bottom, alpha top, alpha bottom, rim alpha, foreground)
    fn material(self) -> (Col, Col, f32, f32, f32, Col) {
        match self {
            // the widget gallery panel: dark violet-navy glass over the blurred wallpaper
            Style::Gallery => (Col::rgb(0x2C2745), Col::rgb(0x17152A), 0.40, 0.56, 0.22, Col::white(0.96)),
            Style::Frost => (Col::rgb(0xF6F8FC), Col::rgb(0xE4E9F2), 0.58, 0.52, 0.70, Col::rgb(0x161922)),
            Style::Midnight => (Col::rgb(0x14161C), Col::rgb(0x07080B), 0.80, 0.88, 0.12, Col::white(0.94)),
        }
    }
    pub fn fg(self) -> Col {
        self.material().5
    }
}

// ------------------------------------------------------------------------------------------
// Springs
// ------------------------------------------------------------------------------------------
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn new(x: f32) -> Spring {
        Spring { x, v: 0.0 }
    }
    /// Steps towards `target`; returns true while still moving.
    pub fn step(&mut self, target: f32, freq: f32, damping: f32, dt: f32) -> bool {
        if dt <= 0.0 {
            return (self.x - target).abs() > 1e-3;
        }
        let w = std::f32::consts::TAU * freq;
        let n = ((dt / 0.004).ceil() as usize).clamp(1, 20);
        let h = (dt / n as f32).min(0.004);
        for _ in 0..n {
            let a = -w * w * (self.x - target) - 2.0 * damping * w * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
        let scale = target.abs().max(1.0);
        if (self.x - target).abs() < 0.002 * scale && self.v.abs() < 0.02 * scale {
            self.x = target;
            self.v = 0.0;
            return false;
        }
        true
    }
    pub fn snap(&mut self, target: f32) {
        self.x = target;
        self.v = 0.0;
    }
}

// ------------------------------------------------------------------------------------------
// Items
// ------------------------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Start,
    Home,
    Spotlight,
    App,
    Downloads,
    Bin,
}

pub struct Item {
    /// Stable key: lower-case target path, "::downloads" or "::recyclebin".
    pub key: String,
    pub name: String,
    /// What the shell opens on click (exe, .lnk, folder, shell: path).
    pub path: String,
    pub args: String,
    pub kind: Kind,
    pub pinned: bool,
    pub running: bool,
    /// Number of open windows for this app (shown as subtle multi-indicator dots).
    pub win_count: usize,
    /// One of its windows is the foreground window.
    pub active: bool,
    /// Icon at (at least) the magnified size in device pixels; None = letter tile.
    pub icon: Option<Pixmap>,
    size: Spring,
    press: Spring,
    /// Launch bounce: seconds left (0 = not bouncing) and phase.
    bounce_left: f32,
    bounce_t: f32,
    /// Running-indicator pulse: seconds left (0 = steady dot).
    pulse_left: f32,
    /// Slide offset (DIP along the dock) left over from a reorder; springs back to 0.
    shift: Spring,
}

impl Item {
    pub fn new(key: &str, name: &str, path: &str, kind: Kind, pinned: bool) -> Item {
        Item {
            key: key.into(),
            name: name.into(),
            path: path.into(),
            args: String::new(),
            kind,
            pinned,
            running: false,
            win_count: 0,
            active: false,
            icon: None,
            size: Spring::new(0.0),
            press: Spring::new(0.0),
            bounce_left: 0.0,
            bounce_t: 0.0,
            pulse_left: 0.0,
            shift: Spring::new(0.0),
        }
    }
    pub fn is_bouncing(&self) -> bool {
        self.bounce_left > 0.0
    }
}

/// One bounce lasts this long; at most three.
pub const BOUNCE_PERIOD: f32 = 0.62;
/// The running indicator pulses this long after an app starts or is brought forward.
pub const PULSE_TIME: f32 = 1.8;

pub struct Look {
    pub icon: f32,
    pub mag: f32,
    pub style: Style,
    pub indicators: bool,
    pub reduce_motion: bool,
    /// The preset's panel shape (dock_look::Shape): floating, pill, bar or minimal.
    pub shape: Shape,
    /// Running-indicator colour (Danger OS indigo).
    pub indicator: Col,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            icon: 48.0,
            mag: 76.0,
            style: Style::Gallery,
            indicators: true,
            reduce_motion: false,
            shape: Shape::Floating,
            indicator: Col::rgb(danger_ui::dock_look::INDICATOR),
        }
    }
}

/// The blurred wallpaper behind the dock: an image and the transform from its pixels to the
/// dock window's device pixels (recomputed when the window moves).
pub struct Backdrop {
    pub img: Pixmap,
    pub to_dev: Transform,
}

/// The backdrop with the tint and sheen already applied, in window device pixels, for the
/// panel's resting height. Built once per backdrop / style / size; the per-frame cost of the
/// glass is then a single pattern fill.
struct GlassCache {
    key: (u32, u32, u32, u32, u8),
    img: Pixmap,
}

pub struct Dock {
    pub items: Vec<Item>,
    /// Items before this index are apps; the divider is drawn before it (stacks follow).
    pub split: usize,
    pub look: Look,
    /// Window size in DIPs.
    pub ww: f32,
    pub wh: f32,
    pub pointer: Option<(f32, f32)>,
    anchor_x: f32,
    pub hover: Option<usize>,
    pub pressed: Option<usize>,
    label: Spring,
    label_item: Option<usize>,
    /// Auto-hide slide: 0 shown, 1 hidden.
    pub hide: Spring,
    pub hide_target: f32,
    pub backdrop: Option<Backdrop>,
    shadow: std::cell::RefCell<Option<ShadowCache>>,
    glass: std::cell::RefCell<Option<GlassCache>>,
    /// Bumped by the host whenever `backdrop` is replaced.
    pub backdrop_gen: u32,
    /// When true (hover preview popup is visible), hide the small floating label pill so it never jitters.
    pub suppress_label: bool,
    /// Set after the first frame: icons added later grow in, the first ones are simply there.
    started: bool,
}

/// The panel's soft shadow, rendered once per panel height / scale as three slices (left,
/// a 1-px middle column that is stretched, right): ~0.1 ms per frame instead of ~2.5 ms.
struct ShadowCache {
    key: (u32, u32),
    left: Pixmap,
    mid_top: Pixmap,
    mid_bot: Pixmap,
    right: Pixmap,
    /// Margin (DIP) of the slices around the panel rect.
    m: f32,
    /// Width (DIP) of the left and right slices, measured from the panel edge outward + inward.
    side: f32,
}

pub struct Geo {
    pub xs: Vec<(f32, f32)>,
    pub panel: (f32, f32, f32, f32),
    pub divider: Option<f32>,
    pub pad: f32,
}

impl Dock {
    pub fn new(look: Look) -> Dock {
        Dock {
            items: vec![],
            split: 0,
            look,
            ww: 800.0,
            wh: 160.0,
            pointer: None,
            anchor_x: 400.0,
            hover: None,
            pressed: None,
            label: Spring::new(0.0),
            label_item: None,
            hide: Spring::new(0.0),
            hide_target: 0.0,
            backdrop: None,
            shadow: std::cell::RefCell::new(None),
            glass: std::cell::RefCell::new(None),
            backdrop_gen: 0,
            suppress_label: false,
            started: false,
        }
    }

    /// Fills the panel with the glass: from the cache when the panel is at rest height,
    /// otherwise (auto-hide slide) layer by layer.
    fn draw_glass(&self, cv: &mut Canvas, px: f32, py: f32, pw: f32, ph: f32, r: f32) {
        let (top, bot, a0, a1, _, _) = self.look.style.material();
        let style_id = self.look.style as u8;
        let at_rest = self.hide.x == 0.0;
        if let (Some(b), true) = (&self.backdrop, at_rest) {
            let (w, h) = (cv.pm.width(), cv.pm.height());
            let key = (w, h, (py * 10.0) as u32, self.backdrop_gen, style_id);
            let mut gc = self.glass.borrow_mut();
            if gc.as_ref().map(|g| g.key != key).unwrap_or(true) {
                let mut img = Pixmap::new(w, h).unwrap();
                let s = cv.scale;
                let pat = tiny_skia::Pattern::new(b.img.as_ref(), tiny_skia::SpreadMode::Pad, tiny_skia::FilterQuality::Bilinear, 1.0, b.to_dev);
                let mut paint = tiny_skia::Paint::default();
                paint.shader = pat;
                if let Some(rc) = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32) {
                    img.fill_rect(rc, &paint, Transform::identity(), None);
                }
                let grad = |img: &mut Pixmap, y0: f32, y1: f32, c0: tiny_skia::Color, c1: tiny_skia::Color| {
                    if let Some(g) = tiny_skia::LinearGradient::new(
                        tiny_skia::Point::from_xy(0.0, y0 * s),
                        tiny_skia::Point::from_xy(0.0, y1 * s),
                        vec![tiny_skia::GradientStop::new(0.0, c0), tiny_skia::GradientStop::new(1.0, c1)],
                        tiny_skia::SpreadMode::Pad,
                        Transform::identity(),
                    ) {
                        let mut p = tiny_skia::Paint::default();
                        p.shader = g;
                        if let Some(rc) = tiny_skia::Rect::from_xywh(0.0, y0 * s, w as f32, (y1 - y0) * s) {
                            img.fill_rect(rc, &p, Transform::identity(), None);
                        }
                    }
                };
                let c = |c: Col, a: f32| tiny_skia::Color::from_rgba(c.r, c.g, c.b, a).unwrap();
                grad(&mut img, py, py + ph, c(top, a0), c(bot, a1));
                grad(&mut img, py, py + ph * 0.55, c(Col::white(1.0), 0.10), c(Col::white(1.0), 0.0));
                *gc = Some(GlassCache { key, img });
            }
            if let Some(g) = gc.as_ref() {
                cv.fill_rrect_pattern(px, py, pw, ph, r, &g.img, Transform::identity());
                return;
            }
        }
        if let Some(b) = &self.backdrop {
            cv.fill_rrect_pattern(px, py, pw, ph, r, &b.img, b.to_dev);
        } else {
            cv.fill_rrect(px, py, pw, ph, r, Col::rgb(0x2A2540).a(0.6));
        }
        cv.fill_rrect_grad(px, py, pw, ph, r, &[(0.0, top.a(a0)), (1.0, bot.a(a1))], false);
        cv.fill_rrect_grad(px + 1.0, py + 1.0, pw - 2.0, ph * 0.55, r - 1.0, &[(0.0, Col::white(0.10)), (1.0, Col::white(0.0))], false);
    }

    fn draw_shadow(&self, cv: &mut Canvas, px: f32, py: f32, pw: f32, ph: f32, r: f32) {
        let scale = cv.scale;
        let key = ((ph * scale).round() as u32, (scale * 100.0) as u32);
        let mut sc = self.shadow.borrow_mut();
        if sc.as_ref().map(|c| c.key != key).unwrap_or(true) {
            let (spread, dy, a) = (16.0, 6.0, 0.55);
            let m = spread + dy + 4.0;
            let side = r + spread + 6.0;
            let w0 = 2.0 * side + 2.0;
            let (tw, th) = (((w0 + 2.0 * m) * scale).ceil() as u32, ((ph + 2.0 * m) * scale).ceil() as u32);
            let mut full = Pixmap::new(tw, th).unwrap();
            // same recipe as Canvas::soft_shadow: stacked, growing, faint rounded rects
            let n = 6;
            for i in 0..n {
                let t = (i as f32 + 1.0) / n as f32;
                let g = spread * t;
                let aa = (a * (1.0 - t) * (1.0 - t) * 0.9 + a * 0.02) / n as f32 * 2.2;
                if let Some(p) = danger_ui::gfx::rrect_path(m - g, m - g + dy, w0 + 2.0 * g, ph + 2.0 * g, r + g) {
                    let mut paint = tiny_skia::Paint::default();
                    paint.set_color(tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, aa.clamp(0.0, 1.0)).unwrap());
                    paint.anti_alias = true;
                    full.fill_path(&p, &paint, tiny_skia::FillRule::Winding, Transform::from_scale(scale, scale), None);
                }
            }
            let cut = |x0: f32, w: f32, y0: f32, h: f32| -> Pixmap {
                let (x0p, wp) = ((x0 * scale).round() as i32, ((w * scale).round() as u32).max(1));
                let (y0p, hp) = ((y0 * scale).round() as i32, ((h * scale).round() as u32).max(1));
                let mut p = Pixmap::new(wp, hp).unwrap();
                p.draw_pixmap(-x0p, -y0p, full.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
                p
            };
            let hh = ph + 2.0 * m;
            let left = cut(0.0, m + side, 0.0, hh);
            // the middle only matters above and below the panel (the glass covers the rest)
            let mid_top = cut(m + side, 1.0 / scale, 0.0, m);
            let mid_bot = cut(m + side, 1.0 / scale, m + ph, m);
            let right = cut(m + side + 2.0, m + side, 0.0, hh);
            *sc = Some(ShadowCache { key, left, mid_top, mid_bot, right, m, side });
        }
        let c = sc.as_ref().unwrap();
        let lw = c.m + c.side;
        cv.image_fast(px - c.m, py - c.m, lw, ph + 2.0 * c.m, &c.left, 1.0);
        let mw = pw - 2.0 * c.side;
        if mw > 0.0 {
            cv.image_fast(px + c.side, py - c.m, mw, c.m, &c.mid_top, 1.0);
            cv.image_fast(px + c.side, py + ph, mw, c.m, &c.mid_bot, 1.0);
        }
        cv.image_fast(px + pw - c.side, py - c.m, lw, ph + 2.0 * c.m, &c.right, 1.0);
    }

    pub fn gap(&self) -> f32 {
        (self.look.icon * 0.20).round()
    }
    pub fn pad(&self) -> f32 {
        (self.look.icon * 0.22).round().max(8.0)
    }
    pub fn panel_h(&self) -> f32 {
        self.look.icon + 2.0 * self.pad()
    }
    /// Distance from the window bottom to the panel bottom.
    pub fn bottom_margin(&self) -> f32 {
        self.look.shape.bottom_margin()
    }
    fn divider_w(&self) -> f32 {
        self.gap() * 2.0 + 1.0
    }

    /// Width of the panel at rest.
    pub fn rest_width(&self) -> f32 {
        let n = self.items.len() as f32;
        let s = self.look.icon;
        let mut w = n * s + (n - 1.0).max(0.0) * self.gap() + 2.0 * self.pad();
        if self.split > 0 && self.split < self.items.len() {
            w += self.divider_w();
        }
        w
    }

    /// Window size (DIPs) that fits the fully magnified dock, its label and a bounce.
    pub fn window_size(&self) -> (f32, f32) {
        let s = self.look.icon;
        let m = self.look.mag.max(s);
        let w = self.rest_width() + (m - s) * 2.6 + 48.0;
        let h = self.bottom_margin() + self.pad() + m + 44.0 + s * 0.45 + 12.0;
        (w.ceil(), h.ceil())
    }

    /// Magnification weight (0..1) of an item whose rest centre is `cx` for pointer x `px`.
    fn weight(&self, cx: f32, px: f32) -> f32 {
        let range = self.look.icon * 2.7;
        let d = ((px - cx).abs() / range).min(1.0);
        0.5 * (1.0 + (std::f32::consts::PI * d).cos())
    }

    /// Rest positions (left x of each icon) of the dock centred in the window.
    fn rest_xs(&self) -> Vec<f32> {
        let s = self.look.icon;
        let g = self.gap();
        let mut x = (self.ww - self.rest_width()) / 2.0 + self.pad();
        let mut out = Vec::with_capacity(self.items.len());
        for i in 0..self.items.len() {
            if i == self.split && i > 0 && self.split < self.items.len() {
                x += self.divider_w();
            }
            out.push(x);
            x += s + g;
        }
        out
    }

    /// Target size of every item for the current pointer.
    fn targets(&self) -> Vec<f32> {
        let s = self.look.icon;
        let m = self.look.mag.max(s);
        let rest = self.rest_xs();
        match (self.pointer, m > s + 0.5) {
            (Some((px, py)), true) if py > self.wh - self.bottom_margin() - self.panel_h() - (m - s) - 30.0 => {
                rest.iter().map(|x| s + (m - s) * self.weight(x + s / 2.0, px)).collect()
            }
            _ => vec![s; self.items.len()],
        }
    }

    /// Current geometry: icon (x, size), the panel rect and the divider x.
    pub fn geometry(&self) -> Geo {
        let s = self.look.icon;
        let g = self.gap();
        let pad = self.pad();
        let rest = self.rest_xs();
        let sizes: Vec<f32> = self.items.iter().map(|it| if it.size.x > 0.0 { it.size.x } else { s }).collect();
        // Anchor the growth at the pointer: the part of each item's growth left of the pointer
        // pushes left, the rest pushes right, so the icon under the pointer stays under it.
        let ax = self.anchor_x;
        let mut extra_left = 0.0;
        for (i, x) in rest.iter().enumerate() {
            let frac = ((ax - x) / s).clamp(0.0, 1.0);
            extra_left += (sizes[i] - s) * frac;
        }
        let mut x = rest.first().copied().unwrap_or(self.ww / 2.0) - extra_left;
        let mut xs = Vec::with_capacity(self.items.len());
        let mut divider = None;
        for i in 0..self.items.len() {
            if i == self.split && i > 0 && self.split < self.items.len() {
                divider = Some(x + self.divider_w() / 2.0 - g / 2.0);
                x += self.divider_w();
            }
            xs.push((x, sizes[i]));
            x += sizes[i] + g;
        }
        let left = xs.first().map(|v| v.0).unwrap_or(self.ww / 2.0) - pad;
        let right = xs.last().map(|v| v.0 + v.1).unwrap_or(self.ww / 2.0) + pad;
        for (i, v) in xs.iter_mut().enumerate() {
            v.0 += self.items[i].shift.x;
        }
        let ph = self.panel_h();
        let slide = self.hide.x * (ph + self.bottom_margin() + 4.0);
        let py = self.wh - self.bottom_margin() - ph + slide;
        Geo { xs, panel: (left, py, right - left, ph), divider, pad }
    }

    /// Which item is under (x, y), if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let geo = self.geometry();
        let (_, py, _, ph) = geo.panel;
        let g = self.gap();
        let bottom = py + ph;
        for (i, (ix, sz)) in geo.xs.iter().enumerate() {
            let top = bottom - geo.pad - sz - 6.0;
            if x >= ix - g / 2.0 && x < ix + sz + g / 2.0 && y >= top && y <= bottom {
                return Some(i);
            }
        }
        None
    }

    /// Is (x, y) on the panel (for the background menu)?
    pub fn on_panel(&self, x: f32, y: f32) -> bool {
        let (px, py, pw, ph) = self.geometry().panel;
        x >= px && x < px + pw && y >= py && y < py + ph
    }

    /// True only when (x, y) is inside the dock panel or icon band (never the floating label pill).
    pub fn in_interactive_band(&self, x: f32, y: f32) -> bool {
        let geo = self.geometry();
        let (px, py, pw, ph) = geo.panel;
        if x < px - 6.0 || x > px + pw + 6.0 || y > py + ph + 8.0 {
            return false;
        }
        // Allow up to the tallest current icon top, but never the floating label above it
        let max_icon = self.items.iter().map(|i| i.size.x).fold(self.look.icon, f32::max);
        let top = (py + ph - geo.pad - max_icon - 4.0).min(py - 4.0);
        y >= top
    }

    pub fn set_pointer(&mut self, p: Option<(f32, f32)>) {
        self.pointer = p;
        if let Some((x, _)) = p {
            self.anchor_x = x;
        }
        self.hover = p.and_then(|(x, y)| self.hit(x, y));
    }

    /// Replaces the items; an item that moved slides from its old place to the new one, and an
    /// item that is new grows in from nothing (both springs, so idle cost stays zero).
    /// Where each item is drawn now, by key (take it before replacing the items).
    pub fn positions(&self) -> std::collections::HashMap<String, f32> {
        if self.items.is_empty() {
            return Default::default();
        }
        let g = self.geometry();
        self.items.iter().zip(g.xs.iter()).map(|(it, (x, _))| (it.key.clone(), *x)).collect()
    }
    pub fn set_items(&mut self, items: Vec<Item>, split: usize, old: &std::collections::HashMap<String, f32>) {
        self.items = items;
        self.split = split.min(self.items.len());
        if old.is_empty() || self.look.reduce_motion {
            return;
        }
        let g = self.geometry();
        for (it, (x, _)) in self.items.iter_mut().zip(g.xs.iter()) {
            if let Some(ox) = old.get(&it.key) {
                let d = ox - (x - it.shift.x);
                if d.abs() > 0.5 {
                    it.shift.snap(d);
                }
            }
        }
    }
    /// Pulses item `i`'s running indicator (an app started or came forward).
    pub fn start_pulse(&mut self, i: usize) {
        if self.look.reduce_motion {
            return;
        }
        if let Some(it) = self.items.get_mut(i) {
            it.pulse_left = PULSE_TIME;
        }
    }
    pub fn is_animating_item(&self, i: usize) -> bool {
        self.items.get(i).map(|it| it.pulse_left > 0.0 || it.bounce_left > 0.0 || it.shift.x != 0.0).unwrap_or(false)
    }

    pub fn start_bounce(&mut self, i: usize) {
        if self.look.reduce_motion {
            return;
        }
        if let Some(it) = self.items.get_mut(i) {
            it.bounce_left = BOUNCE_PERIOD * 3.0;
            it.bounce_t = 0.0;
            it.pulse_left = PULSE_TIME;
        }
    }
    pub fn stop_bounce(&mut self, i: usize) {
        if let Some(it) = self.items.get_mut(i) {
            // finish the current hop instead of snapping down
            let left_in_hop = BOUNCE_PERIOD - (it.bounce_t % BOUNCE_PERIOD);
            it.bounce_left = it.bounce_left.min(left_in_hop);
        }
    }

    /// Advances all animations by `dt` seconds. Returns true while anything still moves (the
    /// host keeps its frame timer running only then).
    pub fn step(&mut self, dt: f32) -> bool {
        let rm = self.look.reduce_motion;
        let targets = self.targets();
        let mut moving = false;
        let grow_in = self.started;
        self.started = true;
        for (i, it) in self.items.iter_mut().enumerate() {
            let t = targets[i];
            if rm || (!grow_in && it.size.x <= 0.0) {
                it.size.snap(t);
            } else {
                if it.size.x <= 0.0 {
                    // a new icon grows in from a dot
                    it.size.x = t * 0.05;
                }
                moving |= it.size.step(t, 7.2, 0.88, dt);
            }
            if it.shift.x != 0.0 {
                if rm {
                    it.shift.snap(0.0);
                } else {
                    moving |= it.shift.step(0.0, 4.2, 0.82, dt);
                }
            }
            if it.pulse_left > 0.0 {
                it.pulse_left = (it.pulse_left - dt).max(0.0);
                moving |= it.pulse_left > 0.0;
            }
            let pt = if self.pressed == Some(i) { 1.0 } else { 0.0 };
            if rm {
                it.press.snap(pt);
            } else {
                moving |= it.press.step(pt, 9.0, 0.9, dt);
            }
            if it.bounce_left > 0.0 {
                it.bounce_left -= dt;
                it.bounce_t += dt;
                if it.bounce_left <= 0.0 {
                    it.bounce_left = 0.0;
                    it.bounce_t = 0.0;
                } else {
                    moving = true;
                }
            }
        }
        // label for the hovered item
        let want = if self.hover.is_some() && self.pressed.is_none() { 1.0 } else { 0.0 };
        if self.hover.is_some() {
            self.label_item = self.hover;
        }
        if rm {
            self.label.snap(want);
        } else {
            moving |= self.label.step(want, 7.0, 1.0, dt);
        }
        if self.label.x <= 0.001 && self.hover.is_none() {
            self.label_item = None;
        }
        if rm {
            self.hide.snap(self.hide_target);
        } else {
            moving |= self.hide.step(self.hide_target, 3.2, 1.0, dt);
        }
        moving
    }

    // --------------------------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------------------------
    pub fn draw(&self, cv: &mut Canvas) {
        cv.clear();
        if self.items.is_empty() {
            return;
        }
        let geo = self.geometry();
        let (px, py, pw, ph) = geo.panel;
        let (_, _, _, _, rim, fg) = self.look.style.material();
        let shape = self.look.shape;
        let r = shape.radius(ph);
        if shape.has_panel() {
            // a bar runs off the bottom edge: its lower corners are outside the window
            let dh = if shape == Shape::Bar { ph + r } else { ph };
            // shadow
            self.draw_shadow(cv, px, py, pw, dh, r);
            // glass: the blurred wallpaper, the tint and a soft sheen; then a crisp rim
            self.draw_glass(cv, px, py, pw, dh, r);
            cv.stroke_rrect(px, py, pw, dh, r, 1.0, Col::white(rim));
            cv.fill_rrect_grad(px + r, py, pw - 2.0 * r, 1.2, 0.6, &[(0.0, Col::white(0.0)), (0.5, Col::white(rim * 1.6)), (1.0, Col::white(0.0))], true);
        }
        if let Some(dx) = geo.divider {
            cv.fill_rrect(dx, py + geo.pad + 2.0, 1.0, ph - 2.0 * geo.pad - 4.0, 0.5, fg.a(0.22));
        }
        // icons
        let bottom = py + ph - geo.pad;
        let s = self.look.icon;
        for (i, it) in self.items.iter().enumerate() {
            let (x, sz) = geo.xs[i];
            let pr = 1.0 - 0.08 * it.press.x;
            let isz = sz * pr;
            let ix = x + (sz - isz) / 2.0;
            let mut iy = bottom - isz - (sz - isz) * 0.5;
            if it.bounce_left > 0.0 {
                let ph_ = (it.bounce_t % BOUNCE_PERIOD) / BOUNCE_PERIOD;
                let h = (std::f32::consts::PI * ph_).sin();
                let decay = 0.65 + 0.35 * (it.bounce_left / (3.0 * BOUNCE_PERIOD)).min(1.0);
                iy -= h * s * 0.55 * decay;
            }
            if isz > 1.0 && shape == Shape::Minimal {
                // no panel to sit on: each icon gets its own soft shadow
                cv.soft_shadow(ix + isz * 0.08, iy + isz * 0.1, isz * 0.84, isz * 0.84, isz * 0.22, isz * 0.12, isz * 0.06, 0.35);
            }
            if isz > 1.0 {
                match &it.icon {
                    Some(img) => cv.image_fast(ix, iy, isz, isz, img, 1.0),
                    None => crate::art::draw_fallback(cv, ix, iy, isz, it),
                }
            }
            if self.look.indicators && (it.running || it.pulse_left > 0.0) {
                let a = if it.active { 0.98 } else { 0.78 };
                let base = (s * 0.045).clamp(1.8, 2.8);
                let (cx, cy) = (x + sz / 2.0, py + ph - geo.pad * 0.42);
                let _ = fg;
                if it.pulse_left > 0.0 {
                    // indigo pulse: the dot breathes and a soft halo fades out
                    let t = 1.0 - it.pulse_left / PULSE_TIME;
                    let w = (t * std::f32::consts::PI * 3.0).sin().abs();
                    cv.fill_circle(cx, cy, base * (2.6 + 1.6 * w), self.look.indicator.a(0.22 * (1.0 - t)));
                    cv.fill_circle(cx, cy, base * (1.0 + 0.45 * w), self.look.indicator.a(a));
                } else if it.active {
                    // the frontmost app: a short indigo bar instead of a dot
                    cv.fill_rrect(cx - base * 2.4, cy - base * 0.6, base * 4.8, base * 1.2, base * 0.6, self.look.indicator.a(a));
                } else {
                    cv.fill_circle(cx, cy, base, self.look.indicator.a(a));
                }
            }
        }
        // label above the hovered icon
        if let (Some(i), true) = (self.label_item, !self.suppress_label && self.label.x > 0.01) {
            if let (Some(it), Some((x, sz))) = (self.items.get(i), geo.xs.get(i)) {
                let t = self.label.x.clamp(0.0, 1.0);
                let fs = 13.0;
                let tw = cv.text_w(fs, Weight::Semibold, &it.name).min(320.0);
                let (lw, lh) = (tw + 24.0, 28.0);
                let cx = x + sz / 2.0;
                let lx = (cx - lw / 2.0).clamp(4.0, self.ww - lw - 4.0);
                let ly = bottom - sz - lh - 12.0 + (1.0 - t) * 6.0;
                cv.alpha = t;
                let (lt, lb, ..) = Style::Gallery.material();
                let _ = lb;
                cv.soft_shadow(lx, ly, lw, lh, lh / 2.0, 6.0, 2.0, 0.45);
                if self.look.style == Style::Frost {
                    cv.fill_rrect(lx, ly, lw, lh, lh / 2.0, Col::rgb(0xF7F9FC).a(0.95));
                    cv.stroke_rrect(lx, ly, lw, lh, lh / 2.0, 1.0, Col::black(0.08));
                } else {
                    cv.fill_rrect(lx, ly, lw, lh, lh / 2.0, lt.lerp(Col::rgb(0x15131F), 0.5).a(0.94));
                    cv.stroke_rrect(lx, ly, lw, lh, lh / 2.0, 1.0, Col::white(0.14));
                }
                let col = if self.look.style == Style::Frost { Col::rgb(0x161922) } else { Col::white(0.96) };
                cv.text_fit(lx + 12.0, ly + 5.5, fs, Weight::Semibold, col, &it.name, lw - 24.0);
                cv.alpha = 1.0;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------
// Menu (custom drawn, same glass family as the gallery panel)
// ------------------------------------------------------------------------------------------
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: u32,
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
    pub sep: bool,
    pub header: bool,
}

impl MenuItem {
    pub fn cmd(id: u32, label: &str) -> MenuItem {
        MenuItem { id, label: label.into(), enabled: true, checked: false, sep: false, header: false }
    }
    pub fn sep() -> MenuItem {
        MenuItem { id: 0, label: String::new(), enabled: false, checked: false, sep: true, header: false }
    }
    pub fn header(label: &str) -> MenuItem {
        MenuItem { id: 0, label: label.into(), enabled: false, checked: false, sep: false, header: true }
    }
    pub fn checked(mut self, c: bool) -> MenuItem {
        self.checked = c;
        self
    }
    pub fn enabled(mut self, e: bool) -> MenuItem {
        self.enabled = e;
        self
    }
}

/// Shadow margin around the menu panel inside its window (DIPs).
pub const MENU_MARGIN: f32 = 18.0;
const ROW_H: f32 = 30.0;
const SEP_H: f32 = 11.0;
const MENU_PAD: f32 = 6.0;

fn row_h(it: &MenuItem) -> f32 {
    if it.sep {
        SEP_H
    } else {
        ROW_H
    }
}

/// Window size (DIPs) of a menu, including the shadow margin.
pub fn menu_size(cv: &Canvas, items: &[MenuItem]) -> (f32, f32) {
    let mut w: f32 = 180.0;
    for it in items {
        if !it.sep {
            w = w.max(cv.text_w(13.0, Weight::Semibold, &it.label) + 64.0);
        }
    }
    let h: f32 = items.iter().map(row_h).sum::<f32>() + 2.0 * MENU_PAD;
    (w.min(360.0) + 2.0 * MENU_MARGIN, h + 2.0 * MENU_MARGIN)
}

pub fn menu_hit(cv: &Canvas, items: &[MenuItem], x: f32, y: f32) -> Option<usize> {
    let (w, _) = menu_size(cv, items);
    let mut ry = MENU_MARGIN + MENU_PAD;
    for (i, it) in items.iter().enumerate() {
        let h = row_h(it);
        if !it.sep && !it.header && it.enabled && x >= MENU_MARGIN && x < w - MENU_MARGIN && y >= ry && y < ry + h {
            return Some(i);
        }
        ry += h;
    }
    None
}

/// Draws a menu (gallery glass: dark violet panel, blue accent pill on the hovered row).
pub fn draw_menu(cv: &mut Canvas, items: &[MenuItem], hover: Option<usize>, style: Style, accent: Col, appear: f32) {
    cv.clear();
    let (w, h) = menu_size(cv, items);
    let (x, y, mw, mh) = (MENU_MARGIN, MENU_MARGIN, w - 2.0 * MENU_MARGIN, h - 2.0 * MENU_MARGIN);
    let t = appear.clamp(0.0, 1.0);
    cv.alpha = t;
    let frost = style == Style::Frost;
    let r = 12.0;
    cv.soft_shadow(x, y, mw, mh, r, 14.0, 5.0, 0.6);
    if frost {
        cv.fill_rrect_grad(x, y, mw, mh, r, &[(0.0, Col::rgb(0xFAFBFD).a(0.97)), (1.0, Col::rgb(0xEEF1F6).a(0.97))], false);
        cv.stroke_rrect(x, y, mw, mh, r, 1.0, Col::black(0.10));
    } else {
        cv.fill_rrect_grad(x, y, mw, mh, r, &[(0.0, Col::rgb(0x2A2541).a(0.97)), (1.0, Col::rgb(0x1A1826).a(0.97))], false);
        cv.fill_rrect_grad(x + 1.0, y + 1.0, mw - 2.0, 40.0, r - 1.0, &[(0.0, Col::white(0.06)), (1.0, Col::white(0.0))], false);
        cv.stroke_rrect(x, y, mw, mh, r, 1.0, Col::white(0.13));
    }
    let fg = if frost { Col::rgb(0x161922) } else { Col::white(0.95) };
    let fg2 = if frost { Col::rgb(0x161922).a(0.55) } else { Col::rgba(222, 220, 236, 0.55) };
    let mut ry = y + MENU_PAD;
    for (i, it) in items.iter().enumerate() {
        let rh = row_h(it);
        if it.sep {
            cv.fill_rrect(x + 12.0, ry + SEP_H / 2.0, mw - 24.0, 1.0, 0.0, if frost { Col::black(0.09) } else { Col::white(0.09) });
        } else {
            let hov = hover == Some(i) && it.enabled && !it.header;
            if hov {
                cv.fill_rrect(x + 5.0, ry + 1.0, mw - 10.0, rh - 2.0, 7.0, accent);
            }
            let c = if hov {
                Col::white(1.0)
            } else if it.header {
                fg2
            } else if it.enabled {
                fg
            } else {
                fg2.mul_a(0.7)
            };
            let wt = if it.header { Weight::Semibold } else { Weight::Regular };
            let size = if it.header { 12.0 } else { 13.0 };
            cv.text_fit(x + 30.0, ry + (rh - 17.0) / 2.0, size, wt, c, &it.label, mw - 44.0);
            if it.checked {
                let cx = x + 15.0;
                let cy = ry + rh / 2.0;
                danger_ui::icons::draw(cv, danger_ui::icons::Icon::Check, cx - 6.0, cy - 6.0, 12.0, if hov { Col::white(1.0) } else { accent });
            }
        }
        ry += rh;
    }
    cv.alpha = 1.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dock(n: usize) -> Dock {
        let mut d = Dock::new(Look::default());
        for i in 0..n {
            d.items.push(Item::new(&format!("k{i}"), &format!("App {i}"), "", Kind::App, true));
        }
        d.split = n;
        let (w, h) = d.window_size();
        d.ww = w;
        d.wh = h;
        d.step(0.016);
        d
    }

    fn settle(d: &mut Dock) -> usize {
        for f in 0..2000 {
            if !d.step(1.0 / 60.0) {
                return f;
            }
        }
        panic!("dock never settled");
    }

    #[test]
    fn reorder_slides_and_pulse_settles() {
        let mut d = dock(4);
        settle(&mut d);
        let before: Vec<f32> = d.geometry().xs.iter().map(|v| v.0).collect();
        let old = d.positions();
        let mut items: Vec<Item> = d.items.drain(..).collect();
        items.swap(0, 3);
        d.set_items(items, 4, &old);
        // right after the swap the moved icons are still drawn where they were
        let now: Vec<f32> = d.geometry().xs.iter().map(|v| v.0).collect();
        assert!((now[0] - before[3]).abs() < 0.6, "{now:?} vs {before:?}");
        d.start_pulse(1);
        assert!(d.is_animating_item(1));
        settle(&mut d);
        let after: Vec<f32> = d.geometry().xs.iter().map(|v| v.0).collect();
        assert!((after[0] - before[0]).abs() < 0.6);
        assert!(!d.is_animating_item(0) && !d.is_animating_item(1));
    }

    #[test]
    fn bar_preset_sits_on_the_edge() {
        let mut d = dock(3);
        d.look.shape = Shape::Bar;
        let (_, py, _, ph) = d.geometry().panel;
        assert!((py + ph - d.wh).abs() < 0.01);
    }

    #[test]
    fn idle_dock_stops_animating() {
        let mut d = dock(8);
        assert!(!d.step(1.0 / 60.0), "a dock nobody touches must not animate");
        let g = d.geometry();
        let (x, s) = g.xs[3];
        d.set_pointer(Some((x + s / 2.0, d.wh - 20.0)));
        assert!(d.step(1.0 / 60.0), "hover starts the magnification");
        let n = settle(&mut d);
        assert!(n < 120, "magnification should settle within 2 s, took {n} frames");
        // pointer resting still: no more frames
        assert!(!d.step(1.0 / 60.0));
        d.set_pointer(None);
        settle(&mut d);
        for it in &d.items {
            assert!((it.size.x - d.look.icon).abs() < 0.01);
        }
    }

    #[test]
    fn magnified_icon_stays_under_pointer_and_fits_window() {
        let mut d = dock(10);
        let g0 = d.geometry();
        let (x, s) = g0.xs[2];
        let px = x + s * 0.5;
        d.set_pointer(Some((px, d.wh - 20.0)));
        settle(&mut d);
        let g = d.geometry();
        let (mx, ms) = g.xs[2];
        assert!(ms > s + 10.0, "hovered icon grows ({ms} vs {s})");
        assert!(px >= mx && px <= mx + ms, "pointer {px} still over the grown icon {mx}..{}", mx + ms);
        let (pl, _, pw, _) = g.panel;
        assert!(pl >= 0.0 && pl + pw <= d.ww, "panel {pl}+{pw} inside window {}", d.ww);
        let top = g.panel.1 + g.panel.3 - g.pad - ms;
        assert!(top > 40.0, "room for the label above the magnified icon (top {top})");
        assert_eq!(d.hit(mx + ms / 2.0, g.panel.1 + g.panel.3 / 2.0), Some(2));
        assert_eq!(d.hit(5.0, 5.0), None);
    }

    #[test]
    fn bounce_runs_three_times_at_most() {
        let mut d = dock(3);
        d.start_bounce(1);
        let n = settle(&mut d);
        let secs = n as f32 / 60.0;
        assert!(secs <= BOUNCE_PERIOD * 3.0 + 0.1, "bounce took {secs}s");
        d.look.reduce_motion = true;
        d.start_bounce(1);
        assert!(!d.items[1].is_bouncing(), "reduce motion: no bounce");
    }

    #[test]
    fn autohide_slides_away_and_back() {
        let mut d = dock(4);
        let y0 = d.geometry().panel.1;
        d.hide_target = 1.0;
        settle(&mut d);
        assert!(d.geometry().panel.1 >= d.wh, "hidden panel is below the window");
        d.hide_target = 0.0;
        settle(&mut d);
        assert!((d.geometry().panel.1 - y0).abs() < 0.01);
    }
}


// ------------------------------------------------------------------------------------------
// Hover Window & Browser-Profile Preview Popup (v0.7)
// ------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct PreviewWin {
    pub id: usize,
    pub title: String,
    pub subtitle: String,
    pub active: bool,
    pub topmost: bool,
    /// Optional live snapshot thumbnail (captured once on hover; None = sleek minimal card).
    pub thumb: Option<Pixmap>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewProfile {
    pub name: String,
    pub launch_args: String,
}

#[derive(Clone)]
pub struct HoverPreview {
    pub app_name: String,
    pub windows: Vec<PreviewWin>,
    pub profiles: Vec<PreviewProfile>,
    pub has_private: bool,
    pub hover_hit: Option<PreviewHit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewHit {
    Window(usize),
    CloseWindow(usize),
    MinimizeWindow(usize),
    PinWindow(usize),
    Profile(usize),
    NewWindow,
    NewPrivate,
    CloseAll,
}

const PV_CARD_W: f32 = 232.0;
const PV_CARD_H: f32 = 166.0;
const PV_THUMB_H: f32 = 124.0;
const PV_GAP: f32 = 10.0;
const PV_PAD: f32 = 12.0;
const PV_HEAD_H: f32 = 28.0;
const PV_PROF_H: f32 = 30.0;

fn pv_cards_origin(hp: &HoverPreview, w: f32) -> (f32, f32) {
    let n = hp.windows.len().clamp(1, 4);
    // Keep true 16:9 widescreen proportion (232x124) so live DWM windows fill the card cleanly!
    let card_w = PV_CARD_W;
    let total_w = n as f32 * card_w + (n.saturating_sub(1)) as f32 * PV_GAP;
    let x0 = ((w - total_w) * 0.5).max(PV_PAD);
    (x0, card_w)
}

pub fn hover_preview_size(hp: &HoverPreview) -> (f32, f32) {
    let cols = hp.windows.len().clamp(1, 4) as f32;
    let cards_w = cols * PV_CARD_W + (cols - 1.0) * PV_GAP;
    let prof_w = if hp.profiles.is_empty() {
        0.0
    } else {
        let pills: f32 = hp.profiles.iter().take(5).map(|p| (p.name.len() as f32 * 6.8 + 20.0).clamp(52.0, 112.0) + 6.0).sum();
        56.0 + pills
    };
    let w = cards_w.max(prof_w).max(248.0) + PV_PAD * 2.0;
    let cards_h = if hp.windows.is_empty() { 40.0 } else { PV_CARD_H };
    let prof_h = if hp.profiles.is_empty() { 0.0 } else { PV_PROF_H + 8.0 };
    let h = PV_PAD * 2.0 + PV_HEAD_H + cards_h + prof_h;
    (w, h)
}

/// Returns the destination rectangle (in physical pixels) for the i-th live DWM window thumbnail.
pub fn hover_preview_thumb_rect(hp: &HoverPreview, i: usize, margin: f32, scale: f32) -> (i32, i32, i32, i32) {
    let (w, _) = hover_preview_size(hp);
    let (x0, card_w) = pv_cards_origin(hp, w);
    let cx = margin + x0 + i as f32 * (card_w + PV_GAP);
    let cy = margin + PV_PAD + PV_HEAD_H;
    let tx = ((cx + 5.0) * scale).round() as i32;
    let ty = ((cy + 5.0) * scale).round() as i32;
    let tr = ((cx + card_w - 5.0) * scale).round() as i32;
    let tb = ((cy + 5.0 + PV_THUMB_H) * scale).round() as i32;
    (tx, ty, tr, tb)
}

pub fn hover_preview_hit(hp: &HoverPreview, mx: f32, my: f32, m: f32) -> Option<PreviewHit> {
    let (w, h) = hover_preview_size(hp);
    let x = mx - m;
    let y = my - m;
    if x < 0.0 || y < 0.0 || x > w || y > h {
        return None;
    }
    // Header right buttons: [Close All] [Private] [+ New]
    if y >= PV_PAD - 3.0 && y <= PV_PAD + 22.0 {
        let mut rx = w - PV_PAD;
        if x >= rx - 58.0 && x <= rx {
            return Some(PreviewHit::NewWindow);
        }
        rx -= 64.0;
        if hp.has_private {
            if x >= rx - 62.0 && x <= rx {
                return Some(PreviewHit::NewPrivate);
            }
            rx -= 68.0;
        }
        if hp.windows.len() >= 2 && x >= rx - 68.0 && x <= rx {
            return Some(PreviewHit::CloseAll);
        }
    }
    let cy = PV_PAD + PV_HEAD_H;
    let (x0, card_w) = pv_cards_origin(hp, w);
    if !hp.windows.is_empty() && y >= cy && y <= cy + PV_CARD_H {
        for (i, _) in hp.windows.iter().take(4).enumerate() {
            let cx = x0 + i as f32 * (card_w + PV_GAP);
            if x >= cx && x <= cx + card_w {
                // Action pills in bottom-right of card footer: [Pin] [–] [×]
                let fy = cy + PV_THUMB_H + 10.0;
                if y >= fy - 2.0 && y <= cy + PV_CARD_H {
                    if x >= cx + card_w - 24.0 {
                        return Some(PreviewHit::CloseWindow(i));
                    }
                    if x >= cx + card_w - 46.0 {
                        return Some(PreviewHit::MinimizeWindow(i));
                    }
                    if x >= cx + card_w - 68.0 {
                        return Some(PreviewHit::PinWindow(i));
                    }
                }
                if x >= cx + card_w - 24.0 && y <= cy + 24.0 {
                    return Some(PreviewHit::CloseWindow(i));
                }
                return Some(PreviewHit::Window(i));
            }
        }
    }
    if !hp.profiles.is_empty() {
        let py = h - PV_PAD - PV_PROF_H + 4.0;
        if y >= py && y <= py + 26.0 {
            let mut px = PV_PAD + 56.0;
            for (i, prof) in hp.profiles.iter().take(5).enumerate() {
                let pw = (prof.name.len() as f32 * 6.8 + 20.0).clamp(52.0, 112.0);
                if x >= px && x <= px + pw {
                    return Some(PreviewHit::Profile(i));
                }
                px += pw + 6.0;
            }
        }
    }
    None
}

fn text_center(cv: &mut Canvas, x: f32, y: f32, w: f32, size: f32, wt: Weight, c: Col, s: &str) {
    let tw = cv.text_w(size, wt, s);
    let tx = x + ((w - tw) * 0.5).max(0.0);
    cv.text_fit(tx, y, size, wt, c, s, w);
}

pub fn draw_hover_preview(cv: &mut Canvas, hp: &HoverPreview, style: Style, accent: Col, m: f32, live_dwm: bool, backdrop: Option<&Backdrop>) {
    let (w, h) = hover_preview_size(hp);
    let x = m;
    let y = m;
    let r = 16.0;
    let has_glass = backdrop.is_some();

    let (bg_top, bg_bot, rim, fg, fg2, card_bg) = match style {
        Style::Frost => (
            Col::rgb(0xF5F7FA).a(if has_glass { 0.54 } else { 0.92 }),
            Col::rgb(0xE8ECF4).a(if has_glass { 0.62 } else { 0.94 }),
            Col::white(0.45),
            Col::rgb(0x14161D),
            Col::rgb(0x4E5566),
            Col::black(0.06),
        ),
        Style::Midnight => (
            Col::rgb(0x13141B).a(if has_glass { 0.50 } else { 0.92 }),
            Col::rgb(0x0B0C12).a(if has_glass { 0.58 } else { 0.94 }),
            Col::white(0.20),
            Col::white(0.97),
            Col::white(0.62),
            Col::white(0.08),
        ),
        Style::Gallery => (
            Col::rgb(0x1E1B2E).a(if has_glass { 0.44 } else { 0.90 }),
            Col::rgb(0x131120).a(if has_glass { 0.54 } else { 0.92 }),
            Col::white(0.26),
            Col::white(0.97),
            Col::white(0.66),
            Col::white(0.08),
        ),
    };

    if m > 0.0 {
        cv.fill_rrect(x - 2.0, y + 5.0, w + 4.0, h + 3.0, r + 2.0, Col::black(0.32));
    }
    if let Some(bd) = backdrop {
        cv.fill_rrect_pattern(x, y, w, h, r, &bd.img, bd.to_dev);
    }
    cv.fill_rrect_grad(x, y, w, h, r, &[(0.0, bg_top), (1.0, bg_bot)], false);
    // Crisp glass top sheen + rim matching the Dock
    cv.fill_rrect_grad(x + 1.0, y + 1.0, w - 2.0, 24.0, r - 1.0, &[(0.0, Col::white(0.16)), (1.0, Col::white(0.0))], false);
    cv.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, 1.0, rim);

    let count_lbl = if hp.windows.is_empty() {
        hp.app_name.clone()
    } else if hp.windows.len() == 1 {
        hp.app_name.clone()
    } else {
        format!("{} · {} windows", hp.app_name, hp.windows.len())
    };
    cv.text_fit(x + PV_PAD, y + PV_PAD - 1.0, 12.0, Weight::Semibold, fg, &count_lbl, w - PV_PAD * 2.0 - 76.0);

    let ny = y + PV_PAD - 3.0;
    let mut rx = x + w - PV_PAD;
    let new_hov = hp.hover_hit == Some(PreviewHit::NewWindow);
    cv.fill_rrect(rx - 58.0, ny, 58.0, 21.0, 10.5, if new_hov { accent.a(0.90) } else { fg.a(0.13) });
    text_center(cv, rx - 58.0, ny + 4.0, 58.0, 10.5, Weight::Semibold, if new_hov { Col::white(0.98) } else { fg }, "+ New");
    rx -= 64.0;
    if hp.has_private {
        let phov = hp.hover_hit == Some(PreviewHit::NewPrivate);
        cv.fill_rrect(rx - 62.0, ny, 62.0, 21.0, 10.5, if phov { Col::rgb(0x8B5CF6).a(0.90) } else { fg.a(0.11) });
        text_center(cv, rx - 62.0, ny + 4.0, 62.0, 10.5, Weight::Semibold, if phov { Col::white(0.98) } else { fg }, "Private");
        rx -= 68.0;
    }
    if hp.windows.len() >= 2 {
        let chov = hp.hover_hit == Some(PreviewHit::CloseAll);
        cv.fill_rrect(rx - 68.0, ny, 68.0, 21.0, 10.5, if chov { Col::rgb(0xEF4444).a(0.90) } else { fg.a(0.11) });
        text_center(cv, rx - 68.0, ny + 4.0, 68.0, 10.5, Weight::Semibold, if chov { Col::white(0.98) } else { fg }, "Close All");
    }

    let cy = y + PV_PAD + PV_HEAD_H;
    let (x0, card_w) = pv_cards_origin(hp, w);
    if hp.windows.is_empty() {
        cv.fill_rrect(x + PV_PAD, cy, w - PV_PAD * 2.0, 36.0, 10.0, card_bg);
        cv.text_fit(x + PV_PAD + 12.0, cy + 11.0, 11.5, Weight::Regular, fg2, "No open windows — pick a profile or click + New", w - PV_PAD * 2.0 - 24.0);
    } else {
        for (i, win) in hp.windows.iter().take(4).enumerate() {
            let cx = x + x0 + i as f32 * (card_w + PV_GAP);
            let hov = hp.hover_hit == Some(PreviewHit::Window(i));
            let close_hov = hp.hover_hit == Some(PreviewHit::CloseWindow(i));
            cv.fill_rrect(cx, cy, card_w, PV_CARD_H, 10.0, if hov { accent.a(0.20) } else { card_bg });
            let border = if win.active || hov { accent.a(0.75) } else { fg.a(0.14) };
            cv.stroke_rrect(cx + 0.5, cy + 0.5, card_w - 1.0, PV_CARD_H - 1.0, 10.0, 1.0, border);

            let tx = cx + 5.0;
            let ty = cy + 5.0;
            let tw = card_w - 10.0;
            if let Some(pm) = &win.thumb {
                cv.image(tx, ty, tw, PV_THUMB_H, pm, 1.0);
            } else if live_dwm {
                cv.fill_rrect(tx, ty, tw, PV_THUMB_H, 6.0, Col::black(0.35));
            }

            let pin_hov = hp.hover_hit == Some(PreviewHit::PinWindow(i));
            let min_hov = hp.hover_hit == Some(PreviewHit::MinimizeWindow(i));
            let fy = cy + PV_THUMB_H + 11.0;

            cv.text_fit(cx + 8.0, fy - 1.0, 11.5, Weight::Semibold, fg, &win.title, card_w - 82.0);
            let sub = if win.topmost { "Pinned on top" } else { &win.subtitle };
            if !sub.is_empty() {
                cv.text_fit(cx + 8.0, fy + 14.0, 10.0, Weight::Regular, if win.topmost { accent } else { fg2 }, sub, card_w - 82.0);
            }

            // Crisp inline card controls in footer right: [Pin] [–] [×] (never cover the live window!)
            let by = fy + 2.0;
            let pin_x = cx + card_w - 66.0;
            let min_x = cx + card_w - 44.0;
            let cls_x = cx + card_w - 22.0;

            cv.fill_rrect(pin_x, by, 18.0, 18.0, 9.0, if win.topmost || pin_hov { accent.a(0.90) } else { fg.a(0.12) });
            text_center(cv, pin_x, by + 2.5, 18.0, 10.0, Weight::Semibold, if win.topmost || pin_hov { Col::white(0.98) } else { fg }, "P");

            cv.fill_rrect(min_x, by, 18.0, 18.0, 9.0, if min_hov { fg.a(0.28) } else { fg.a(0.12) });
            text_center(cv, min_x, by + 1.5, 18.0, 11.5, Weight::Semibold, fg, "–");

            cv.fill_rrect(cls_x, by, 18.0, 18.0, 9.0, if close_hov { Col::rgb(0xEF4444).a(0.92) } else { fg.a(0.12) });
            text_center(cv, cls_x, by + 1.5, 18.0, 11.5, Weight::Semibold, if close_hov { Col::white(0.98) } else { fg }, "×");
        }
    }

    if !hp.profiles.is_empty() {
        let py = y + h - PV_PAD - PV_PROF_H + 4.0;
        cv.fill_rrect(x + PV_PAD, py - 5.0, w - PV_PAD * 2.0, 1.0, 0.5, fg.a(0.12));
        cv.text_fit(x + PV_PAD, py + 5.0, 10.5, Weight::Semibold, fg2, "Profiles", 52.0);
        let mut px = x + PV_PAD + 56.0;
        for (i, prof) in hp.profiles.iter().take(5).enumerate() {
            let pw = (prof.name.len() as f32 * 6.8 + 20.0).clamp(52.0, 112.0);
            if px + pw > x + w - PV_PAD {
                break;
            }
            let hov = hp.hover_hit == Some(PreviewHit::Profile(i));
            cv.fill_rrect(px, py, pw, 22.0, 11.0, if hov { accent.a(0.90) } else { fg.a(0.12) });
            text_center(cv, px, py + 4.5, pw, 10.5, Weight::Semibold, if hov { Col::white(0.98) } else { fg }, &prof.name);
            px += pw + 6.0;
        }
    }
}
