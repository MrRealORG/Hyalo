//! Edit-mode chrome: the floating toolbar, the widget gallery panel and alignment guides.
//! Shared by the Windows engine and the preview renderer.

use super::glyphs as g;
use super::*;
use crate::model::{Data, Kind, Size, WidgetCfg};

// --- toolbar --------------------------------------------------------------------------------

pub const TOOLBAR: (f32, f32) = (452.0, 56.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolHit {
    Add,
    Snap,
    Done,
}

fn tool_rects() -> [(R, ToolHit); 3] {
    [
        (R::new(186.0, 10.0, 118.0, 36.0), ToolHit::Add),
        (R::new(312.0, 10.0, 48.0, 36.0), ToolHit::Snap),
        (R::new(368.0, 10.0, 74.0, 36.0), ToolHit::Done),
    ]
}

pub fn toolbar_hit(x: f32, y: f32) -> Option<ToolHit> {
    tool_rects().iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
}

pub fn draw_toolbar(c: &mut dyn Canvas, th: &Theme, hover: Option<ToolHit>, snap: bool) {
    g::apps(c, 30.0, 28.0, 18.0, th.accent);
    c.text("Edit widgets", R::new(48.0, 9.0, 140.0, 20.0), &Text::new(14.0, 600, th.fg));
    c.text("Drag to arrange", R::new(48.0, 28.0, 140.0, 18.0), &Text::new(11.5, 400, th.fg2));
    for (r, h) in tool_rects() {
        let hov = hover == Some(h);
        match h {
            ToolHit::Add => {
                c.fill_rrect(r, 18.0, if hov { mix(th.accent, rgb(0xFFFFFF, 1.0), 0.12) } else { th.accent });
                g::plus(c, r.x + 20.0, r.cy(), 15.0, rgb(0xFFFFFF, 1.0));
                c.text("Add widget", R::new(r.x + 32.0, r.y, r.w - 36.0, r.h), &Text::new(13.0, 600, rgb(0xFFFFFF, 1.0)));
            }
            ToolHit::Snap => {
                let on = snap;
                c.fill_rrect(r, 18.0, if on { with_alpha(th.accent, 0.22) } else if hov { mul_alpha(th.fill, 1.8) } else { th.fill });
                // grid glyph
                let col = if on { th.accent } else { th.fg2 };
                for i in 0..3 {
                    let o = (i as f32 - 1.0) * 6.0;
                    c.line(r.cx() + o, r.cy() - 8.0, r.cx() + o, r.cy() + 8.0, 1.5, col);
                    c.line(r.cx() - 8.0, r.cy() + o, r.cx() + 8.0, r.cy() + o, 1.5, col);
                }
            }
            ToolHit::Done => {
                c.fill_rrect(r, 18.0, if hov { mul_alpha(th.fill, 2.0) } else { mul_alpha(th.fill, 1.4) });
                c.text("Done", r, &Text::new(13.5, 600, th.fg).center());
            }
        }
    }
}

// --- gallery --------------------------------------------------------------------------------
//
// Apple widget-gallery layout: a search field and the widget list in a sidebar; on the right
// the selected widget at full size (live data), style chips for clocks, size dots, and an
// "Add Widget" button.

pub const GALLERY: (f32, f32) = (920.0, 680.0);
/// Previews are drawn at full size.
pub const THUMB: f32 = 1.0;
pub const SIDEBAR_W: f32 = 252.0;
const ROW_H: f32 = 34.0;
const LIST_Y: f32 = 126.0;
const LIST_BOTTOM: f32 = 660.0;
pub const CLOCK_STYLES: [(&str, &str); 8] = [
    ("ios", "iOS"),
    ("pixel", "Pixel"),
    ("flip", "Flip"),
    ("analog", "Analog"),
    ("minimal", "Minimal"),
    ("kinetic", "Kinetic"),
    ("stacked", "Stacked"),
    ("horizon", "Horizon"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GalHit {
    Close,
    Search,
    Kind(Kind),
    Size(Size),
    Style(usize),
    Prev,
    Next,
    Add,
}

/// What the gallery shows (owned by the engine; the preview renderer builds one too).
#[derive(Debug, Clone, PartialEq)]
pub struct GalState {
    pub sel: Kind,
    pub size: Size,
    pub style: usize,
    pub search: String,
    /// First visible list row.
    pub scroll: usize,
    pub hover: Option<GalHit>,
    /// The search field has keyboard focus (draws a caret).
    pub search_focus: bool,
}

impl Default for GalState {
    fn default() -> Self {
        GalState { sel: Kind::Clock, size: Size::Small, style: 0, search: String::new(), scroll: 0, hover: None, search_focus: false }
    }
}

/// Kinds matching the search text.
pub fn gallery_kinds(search: &str) -> Vec<Kind> {
    let q = search.trim().to_ascii_lowercase();
    Kind::ALL.iter().copied().filter(|k| q.is_empty() || k.label().to_ascii_lowercase().contains(&q) || k.name().contains(&q)).collect()
}

pub fn visible_rows() -> usize {
    ((LIST_BOTTOM - LIST_Y) / ROW_H).floor() as usize
}

fn list_row(i: usize) -> R {
    R::new(16.0, LIST_Y + i as f32 * ROW_H, SIDEBAR_W - 32.0, ROW_H - 2.0)
}

pub fn search_rect() -> R {
    R::new(16.0, 74.0, SIDEBAR_W - 32.0, 36.0)
}

fn close_rect() -> R {
    R::new(GALLERY.0 - 50.0, 20.0, 30.0, 30.0)
}

/// The right-hand pane.
fn pane() -> R {
    R::new(SIDEBAR_W + 24.0, 0.0, GALLERY.0 - SIDEBAR_W - 48.0, GALLERY.1)
}

fn has_styles(k: Kind) -> bool {
    k == Kind::Clock
}

fn style_rects() -> Vec<R> {
    let p = pane();
    let cols = 4usize;
    let w = 96.0;
    let h = 26.0;
    let gap_x = 8.0;
    let gap_y = 6.0;
    let row_w = cols as f32 * w + (cols as f32 - 1.0) * gap_x;
    let x0 = p.cx() - row_w / 2.0;
    (0..CLOCK_STYLES.len())
        .map(|i| {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            R::new(x0 + col * (w + gap_x), 104.0 + row * (h + gap_y), w, h)
        })
        .collect()
}

/// Where the preview card sits (panel DIP) for a size.
pub fn preview_rect(size: Size) -> R {
    let p = pane();
    let (w, h) = dims(size);
    let top = 160.0;
    let area_h = 400.0;
    R::new((p.cx() - w / 2.0).round(), (top + (area_h - h) / 2.0).round(), w, h)
}

fn dots_y() -> f32 {
    592.0
}

fn size_dot(i: usize, n: usize) -> R {
    let p = pane();
    let gap = 22.0;
    let x0 = p.cx() - (n as f32 - 1.0) * gap / 2.0;
    R::new(x0 + i as f32 * gap - 9.0, dots_y() - 9.0, 18.0, 18.0)
}

fn arrow_rects() -> (R, R) {
    let p = pane();
    (R::new(p.x, 344.0, 36.0, 36.0), R::new(p.right() - 36.0, 344.0, 36.0, 36.0))
}

fn add_rect() -> R {
    let p = pane();
    R::new(p.cx() - 86.0, 616.0, 172.0, 40.0)
}

pub fn gallery_hit(st: &GalState, x: f32, y: f32) -> Option<GalHit> {
    if close_rect().contains(x, y) {
        return Some(GalHit::Close);
    }
    if search_rect().contains(x, y) {
        return Some(GalHit::Search);
    }
    let kinds = gallery_kinds(&st.search);
    for (row, k) in kinds.iter().skip(st.scroll).take(visible_rows()).enumerate() {
        if list_row(row).contains(x, y) {
            return Some(GalHit::Kind(*k));
        }
    }
    if has_styles(st.sel) {
        if let Some(i) = style_rects().iter().position(|r| r.contains(x, y)) {
            return Some(GalHit::Style(i));
        }
    }
    let sizes = st.sel.sizes();
    for (i, s) in sizes.iter().enumerate() {
        if size_dot(i, sizes.len()).inset(-4.0).contains(x, y) {
            return Some(GalHit::Size(*s));
        }
    }
    if sizes.len() > 1 {
        let (l, r) = arrow_rects();
        if l.contains(x, y) {
            return Some(GalHit::Prev);
        }
        if r.contains(x, y) {
            return Some(GalHit::Next);
        }
    }
    if add_rect().contains(x, y) || preview_rect(st.size).contains(x, y) {
        return Some(GalHit::Add);
    }
    None
}

/// The config the gallery previews / adds for its current selection.
pub fn gallery_cfg(st: &GalState) -> WidgetCfg {
    let mut c = super::sample::cfg(st.sel, st.sel.fit_size(st.size));
    if has_styles(st.sel) {
        c.style = CLOCK_STYLES[st.style.min(CLOCK_STYLES.len() - 1)].0.to_string();
        if matches!(c.style.as_str(), "analog" | "horizon" | "kinetic" | "stacked") {
            c.seconds = true;
        }
        c.frameless = matches!(c.style.as_str(), "kinetic" | "stacked" | "horizon");
    }
    c
}

/// Draws the gallery chrome and the preview's content. The preview's glass base is composed
/// by the caller at `preview_rect`, so only content is drawn here.
pub fn draw_gallery(c: &mut dyn Canvas, th: &Theme, st: &GalState, item: &mut dyn FnMut(&WidgetCfg) -> Data) {
    let (gw, gh) = GALLERY;
    let hover = st.hover;
    // sidebar backdrop and title
    c.fill_rrect(R::new(8.0, 8.0, SIDEBAR_W - 8.0, gh - 16.0), 20.0, rgb(0x000000, if th.dark { 0.16 } else { 0.04 }));
    c.text("Widgets", R::new(24.0, 24.0, 200.0, 34.0), &Text::new(26.0, 700, th.fg));
    // search field
    let sr = search_rect();
    let field = if th.dark { rgb(0x767680, if hover == Some(GalHit::Search) || st.search_focus { 0.36 } else { 0.26 }) } else { rgb(0x767680, 0.14) };
    c.fill_rrect(sr, 10.0, field);
    {
        let (cx, cy) = (sr.x + 18.0, sr.cy());
        c.stroke_arc(cx - 1.0, cy - 1.0, 5.6, 0.0, 360.0, 1.6, th.fg2);
        c.line(cx + 3.2, cy + 3.2, cx + 7.0, cy + 7.0, 1.8, th.fg2);
    }
    if st.search.is_empty() {
        c.text("Search Widgets", R::new(sr.x + 34.0, sr.y, sr.w - 40.0, sr.h), &Text::new(14.0, 500, th.fg3));
    } else {
        c.text(&st.search, R::new(sr.x + 34.0, sr.y, sr.w - 40.0, sr.h), &Text::new(14.0, 500, th.fg));
    }
    if st.search_focus {
        let tw = c.measure(&st.search, 14.0, 500);
        let cx = sr.x + 35.0 + tw;
        c.line(cx, sr.y + 9.0, cx, sr.bottom() - 9.0, 1.5, th.accent);
    }
    // list
    let kinds = gallery_kinds(&st.search);
    if kinds.is_empty() {
        c.text("No widgets match.", R::new(28.0, LIST_Y + 6.0, SIDEBAR_W - 48.0, 20.0), &Text::new(13.5, 500, th.fg3));
    }
    for (row, k) in kinds.iter().skip(st.scroll).take(visible_rows()).enumerate() {
        let r = list_row(row);
        let selected = *k == st.sel;
        if selected {
            c.fill_rrect(r, 9.0, with_alpha(th.accent, 0.26));
        } else if hover == Some(GalHit::Kind(*k)) {
            c.fill_rrect(r, 9.0, th.fill);
        }
        // icon tile, like the iOS gallery's app icons
        let ic = R::new(r.x + 8.0, r.cy() - 11.0, 22.0, 22.0);
        c.fill_squircle(ic, 6.0, if selected { th.accent } else { rgb(0x767680, if th.dark { 0.34 } else { 0.20 }) });
        g::for_kind(c, *k, ic.cx(), ic.cy(), 15.0, rgb(0xFFFFFF, 1.0));
        c.text(k.label(), R::new(r.x + 40.0, r.y, r.w - 44.0, r.h), &Text::new(14.0, if selected { 600 } else { 500 }, th.fg));
    }
    // scroll hints
    if st.scroll > 0 {
        c.fill_rrect(R::new(SIDEBAR_W / 2.0 - 16.0, LIST_Y - 8.0, 32.0, 4.0), 2.0, th.fg3);
    }
    if kinds.len() > st.scroll + visible_rows() {
        c.fill_rrect(R::new(SIDEBAR_W / 2.0 - 16.0, LIST_BOTTOM + 2.0, 32.0, 4.0), 2.0, th.fg3);
    }
    // close
    let cr = close_rect();
    c.fill_circle(cr.cx(), cr.cy(), 15.0, if hover == Some(GalHit::Close) { mul_alpha(th.fill, 2.0) } else { th.fill });
    g::xmark(c, cr.cx(), cr.cy(), 17.0, th.fg2);
    // right pane: title, description
    let p = pane();
    let sel = st.sel;
    c.text(sel.label(), R::new(p.x, 34.0, p.w, 34.0), &Text::new(28.0, 700, th.fg).center());
    c.text(super::sample::description(sel), R::new(p.x + 40.0, 72.0, p.w - 80.0, 20.0), &Text::new(15.0, 400, th.fg2).center());
    if has_styles(sel) {
        for (i, r) in style_rects().iter().enumerate() {
            let on = i == st.style;
            let hov = hover == Some(GalHit::Style(i));
            c.fill_rrect(*r, r.h / 2.0, if on { th.accent } else if hov { mul_alpha(th.fill, 1.9) } else { th.fill });
            c.text(CLOCK_STYLES[i].1, *r, &Text::new(13.0, 600, if on { rgb(0xFFFFFF, 1.0) } else { th.fg }).center());
        }
    }
    // the live preview
    let size = sel.fit_size(st.size);
    let cfg = gallery_cfg(st);
    let data = item(&cfg);
    let pr = preview_rect(size);
    let prev = c.push_local(pr.x, pr.y, THUMB);
    let pth = *th;
    draw_widget(c, &cfg, &data, &pth);
    c.set_local(prev.0, prev.1, prev.2);
    if hover == Some(GalHit::Add) {
        c.stroke_squircle(pr.inset(-4.0), th.radius + 4.0, 2.0, with_alpha(th.accent, 0.9));
    }
    // size arrows and dots
    let sizes = sel.sizes();
    if sizes.len() > 1 {
        let (l, r) = arrow_rects();
        for (rr, h, dir) in [(l, GalHit::Prev, -1.0f32), (r, GalHit::Next, 1.0)] {
            c.fill_circle(rr.cx(), rr.cy(), 18.0, if hover == Some(h) { mul_alpha(th.fill, 2.0) } else { th.fill });
            let (cx, cy) = (rr.cx() - dir * 1.5, rr.cy());
            c.stroke_poly(&[(cx - dir * 4.0, cy - 7.0), (cx + dir * 3.5, cy), (cx - dir * 4.0, cy + 7.0)], 2.2, th.fg2, false);
        }
    }
    for (i, s) in sizes.iter().enumerate() {
        let r = size_dot(i, sizes.len());
        let on = *s == size;
        c.fill_circle(r.cx(), r.cy(), if on { 4.5 } else { 4.0 }, if on { th.fg } else if hover == Some(GalHit::Size(*s)) { th.fg2 } else { th.fg3 });
    }
    c.text(size.label(), R::new(p.x, dots_y() - 28.0, p.w, 18.0), &Text::new(13.0, 600, th.fg2).center());
    // add button
    let ar = add_rect();
    let hov = hover == Some(GalHit::Add);
    c.fill_rrect(ar, ar.h / 2.0, if hov { mix(th.accent, rgb(0xFFFFFF, 1.0), 0.14) } else { th.accent });
    g::plus(c, ar.x + 30.0, ar.cy(), 16.0, rgb(0xFFFFFF, 1.0));
    c.text("Add Widget", R::new(ar.x + 42.0, ar.y, ar.w - 52.0, ar.h), &Text::new(15.0, 600, rgb(0xFFFFFF, 1.0)));
    let _ = gw;
}

// --- guides ---------------------------------------------------------------------------------

/// Alignment guide lines (monitor-local DIP), drawn while dragging in edit mode.
pub fn draw_guides(c: &mut dyn Canvas, th: &Theme, lines: &[(f32, f32, f32, f32)]) {
    for &(x0, y0, x1, y1) in lines {
        c.line(x0, y0, x1, y1, 1.5, with_alpha(th.accent, 0.95));
    }
}

/// Snapping: given the dragged rect (x, y, w, h) and other widgets' rects, returns the snapped
/// position and the guide lines to show. `grid` = (origin x, origin y, pitch) or None, `tol`
/// the snap distance. All in the same units (physical px on Windows).
pub fn snap(r: (f32, f32, f32, f32), others: &[(f32, f32, f32, f32)], grid: Option<(f32, f32, f32)>, tol: f32, bounds: (f32, f32, f32, f32)) -> ((f32, f32), Vec<(f32, f32, f32, f32)>) {
    let (mut x, mut y, w, h) = r;
    let mut guides = Vec::new();
    // edges/centres of others
    let mut best_x: Option<(f32, f32, f32)> = None; // (delta, line x, abs)
    let mut best_y: Option<(f32, f32, f32)> = None;
    for o in others {
        let xs_me = [x, x + w / 2.0, x + w];
        let xs_o = [o.0, o.0 + o.2 / 2.0, o.0 + o.2];
        for (i, a) in xs_me.iter().enumerate() {
            for (j, b) in xs_o.iter().enumerate() {
                if (i == 1) != (j == 1) {
                    continue; // centre to centre, edge to edge
                }
                let d = b - a;
                if d.abs() <= tol && best_x.map(|bx| d.abs() < bx.2).unwrap_or(true) {
                    best_x = Some((d, *b, d.abs()));
                }
            }
        }
        let ys_me = [y, y + h / 2.0, y + h];
        let ys_o = [o.1, o.1 + o.3 / 2.0, o.1 + o.3];
        for (i, a) in ys_me.iter().enumerate() {
            for (j, b) in ys_o.iter().enumerate() {
                if (i == 1) != (j == 1) {
                    continue;
                }
                let d = b - a;
                if d.abs() <= tol && best_y.map(|by| d.abs() < by.2).unwrap_or(true) {
                    best_y = Some((d, *b, d.abs()));
                }
            }
        }
    }
    let mut snapped_x = false;
    let mut snapped_y = false;
    if let Some((d, lx, _)) = best_x {
        x += d;
        snapped_x = true;
        guides.push((lx, bounds.1, lx, bounds.1 + bounds.3));
    }
    if let Some((d, ly, _)) = best_y {
        y += d;
        snapped_y = true;
        guides.push((bounds.0, ly, bounds.0 + bounds.2, ly));
    }
    if let Some((gx, gy, p)) = grid {
        if !snapped_x {
            x = gx + ((x - gx) / p).round() * p;
        }
        if !snapped_y {
            y = gy + ((y - gy) / p).round() * p;
        }
    }
    x = x.clamp(bounds.0, (bounds.0 + bounds.2 - w).max(bounds.0));
    y = y.clamp(bounds.1, (bounds.1 + bounds.3 - h).max(bounds.1));
    ((x, y), guides)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snaps_to_neighbour_edge_and_grid() {
        let others = [(100.0, 100.0, 164.0, 164.0)];
        // left edge 3 px away from the other widget's left edge
        let ((x, y), g) = snap((103.0, 400.0, 164.0, 164.0), &others, Some((0.0, 0.0, 90.0)), 8.0, (0.0, 0.0, 1920.0, 1040.0));
        assert_eq!(x, 100.0);
        assert_eq!(y, 360.0); // grid
        assert_eq!(g.len(), 1);
        // clamped into bounds
        let ((x, _), _) = snap((1900.0, 0.0, 164.0, 164.0), &[], None, 8.0, (0.0, 0.0, 1920.0, 1040.0));
        assert_eq!(x, 1920.0 - 164.0);
    }
    #[test]
    fn gallery_hits() {
        let mut st = GalState::default();
        st.sel = Kind::Weather;
        st.size = Size::Large;
        let r = preview_rect(Size::Large);
        assert_eq!(gallery_hit(&st, r.cx(), r.cy()), Some(GalHit::Add));
        assert_eq!(gallery_hit(&st, 40.0, LIST_Y + 10.0), Some(GalHit::Kind(Kind::ALL[0])));
        assert!(r.bottom() <= dots_y() - 28.0 - 4.0, "large preview overlaps the size label");
        assert!(r.x >= SIDEBAR_W + 36.0 && r.right() <= GALLERY.0 - 36.0, "preview overlaps the arrows");
        assert!(add_rect().bottom() <= GALLERY.1 - 12.0);
        assert!(preview_rect(Size::Small).y >= 150.0, "preview overlaps the style chips");
        st.search = "clo".into();
        assert_eq!(gallery_kinds(&st.search), vec![Kind::Clock, Kind::WorldClock]);
    }
}

/// Text colours for floating panels (they use `panel_material`, which can differ from the
/// widgets' material).
pub fn panel_theme(th: &Theme) -> Theme {
    *th
}

/// Material for floating panels (toolbar, gallery): the theme's glass, more opaque. The iOS
/// themes use the dark tinted Liquid glass here (the panel look users liked in v0.5).
pub fn panel_material(th: &Theme, extra: f32) -> crate::glass::Material {
    let mut m = match th.preset {
        Preset::Ios => Theme::new(Preset::Liquid, th.accent_rgb, 0, 0, th.radius as u32).material,
        Preset::IosLight => Theme::new(Preset::Frost, th.accent_rgb, 0, 0, th.radius as u32).material,
        _ => th.material,
    };
    m.tint_a_top = (m.tint_a_top + extra).min(0.95);
    m.tint_a_bot = (m.tint_a_bot + extra).min(0.95);
    m
}
