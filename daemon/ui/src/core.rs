//! A tiny immediate-mode UI. Each frame the app code calls controls; a control hit-tests the
//! current input and draws itself. The same frame code runs for input handling (draw = false,
//! nothing rasterised) and for painting, so layout and hit-testing can never disagree.

use crate::gfx::{Canvas, Col, Weight};
use crate::icons::{self, Icon};
use std::collections::HashMap;

pub type Id = u64;

pub fn hid(s: &str) -> Id {
    // FNV-1a
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
pub fn hidx(s: &str, i: usize) -> Id {
    hid(s) ^ ((i as u64 + 1).wrapping_mul(0x9E3779B97F4A7C15))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Back,
    Delete,
    Enter,
    Esc,
    Left,
    Right,
    Home,
    End,
    Tab,
}

#[derive(Default, Clone, Debug)]
pub struct Input {
    pub mx: f32,
    pub my: f32,
    pub inside: bool,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: f32,
    pub chars: Vec<char>,
    pub keys: Vec<Key>,
}

impl Input {
    /// Clears the one-shot edges after a frame consumed them.
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.wheel = 0.0;
        self.chars.clear();
        self.keys.clear();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    IBeam,
}

#[derive(Default)]
pub struct UiState {
    pub hot: Option<Id>,
    next_hot: Option<Id>,
    pub active: Option<Id>,
    pub focus: Option<Id>,
    /// A text box that lost focus by a click elsewhere: it commits its text next frame.
    pub blurred: Option<Id>,
    pub caret: usize,
    anims: HashMap<Id, f32>,
    springs: HashMap<Id, (f32, f32)>,
    tweens: HashMap<Id, (f32, f32, f32, f32)>,
    pub animating: bool,
    pub dt: f32,
    pub reduce_motion: bool,
    /// Host override (v0.4.1 CPU watchdog): behave as if reduce motion were on.
    pub force_reduce_motion: bool,
    pub cursor: Cursor,
    /// Something changed state this frame (a value was edited): the host should repaint.
    pub dirty: bool,
}

/// Palette: the v0.6 "Gallery Dark" look (dark tinted glass, soft white text, blue pills).
#[derive(Clone, Copy)]
pub struct Theme {
    pub accent: Col,
    pub on_accent: Col,
    pub text: Col,
    pub text2: Col,
    pub text3: Col,
    pub card: Col,
    pub card_border: Col,
    pub hover: Col,
    pub control: Col,
    pub control_border: Col,
    pub sep: Col,
    pub danger: Col,
    pub warn: Col,
    pub ok: Col,
}

impl Theme {
    pub fn dark(accent: Col) -> Theme {
        let on = if accent.luma() > 0.62 { Col::rgb(0x0B0F16) } else { Col::white(1.0) };
        Theme {
            accent,
            on_accent: on,
            text: Col::white(0.96),
            text2: Col::rgba(222, 220, 236, 0.66),
            text3: Col::rgba(222, 220, 236, 0.42),
            card: Col::rgba(255, 255, 255, 0.045),
            card_border: Col::rgba(255, 255, 255, 0.055),
            hover: Col::white(0.06),
            control: Col::rgba(255, 255, 255, 0.075),
            control_border: Col::rgba(255, 255, 255, 0.09),
            sep: Col::white(0.075),
            danger: Col::rgb(0xFF6B6B),
            warn: Col::rgb(0xFFC857),
            ok: Col::rgb(0xA5B4FC),
        }
    }
}

/// Ease-out cubic.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[derive(Default, Clone, Copy)]
pub struct Resp {
    pub hovered: bool,
    pub pressed: bool,
    pub clicked: bool,
    pub dragging: bool,
}

pub struct Ui<'a> {
    pub cv: &'a mut Canvas,
    pub inp: &'a Input,
    pub st: &'a mut UiState,
    pub th: Theme,
    /// Interactive region (clip) in DIPs: controls outside it are not hit-testable.
    pub clip: Option<(f32, f32, f32, f32)>,
    pub enabled: bool,
}

impl<'a> Ui<'a> {
    pub fn new(cv: &'a mut Canvas, inp: &'a Input, st: &'a mut UiState, th: Theme) -> Ui<'a> {
        st.next_hot = None;
        st.animating = false;
        st.cursor = Cursor::Arrow;
        Ui { cv, inp, st, th, clip: None, enabled: true }
    }

    pub fn finish(self) {
        let st = self.st;
        st.hot = st.next_hot;
        if self.inp.released {
            st.active = None;
        }
        if self.inp.pressed && st.focus.is_some() && st.next_hot != st.focus {
            st.blurred = st.focus.take();
        }
    }

    pub fn set_clip(&mut self, r: Option<(f32, f32, f32, f32)>) {
        self.clip = r;
        self.cv.set_clip(r);
    }

    fn in_clip(&self) -> bool {
        match self.clip {
            None => true,
            Some((x, y, w, h)) => self.inp.mx >= x && self.inp.my >= y && self.inp.mx < x + w && self.inp.my < y + h,
        }
    }

    pub fn mouse_in(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.inp.inside && self.inp.mx >= x && self.inp.my >= y && self.inp.mx < x + w && self.inp.my < y + h && self.in_clip()
    }

    pub fn interact(&mut self, id: Id, x: f32, y: f32, w: f32, h: f32) -> Resp {
        if !self.enabled {
            return Resp::default();
        }
        let over = self.mouse_in(x, y, w, h);
        let mut r = Resp::default();
        let free = self.st.active.is_none() || self.st.active == Some(id);
        if over && free {
            r.hovered = true;
            self.st.next_hot = Some(id);
            if self.st.cursor == Cursor::Arrow {
                self.st.cursor = Cursor::Hand;
            }
        }
        if over && self.inp.pressed && self.st.active.is_none() {
            self.st.active = Some(id);
            r.pressed = true;
        }
        if self.st.active == Some(id) {
            r.dragging = self.inp.down || self.inp.pressed;
            if self.inp.released && over {
                r.clicked = true;
                self.st.dirty = true;
            }
        }
        r
    }

    /// Smoothly approaches `target`. First use snaps (no animation when a page opens).
    pub fn anim(&mut self, id: Id, target: f32, speed: f32) -> f32 {
        let v = self.st.anims.entry(id).or_insert(target);
        if self.st.reduce_motion {
            *v = target;
            return target;
        }
        let k = 1.0 - (-self.st.dt * speed).exp();
        *v += (target - *v) * k;
        if (target - *v).abs() < 0.003 {
            *v = target;
        } else {
            self.st.animating = true;
        }
        *v
    }

    pub fn anim_reset(&mut self, id: Id, v: f32) {
        self.st.anims.insert(id, v);
    }

    /// Damped spring towards `target` (`freq` Hz, `damping` 1 = critical, < 1 = a little
    /// overshoot). First use snaps. Settles exactly, so idle frames stop animating.
    pub fn spring(&mut self, id: Id, target: f32, freq: f32, damping: f32) -> f32 {
        let reduce = self.st.reduce_motion;
        let dt = self.st.dt;
        let e = self.st.springs.entry(id).or_insert((target, 0.0));
        if reduce || dt > 0.1 {
            // reduce motion, or a long gap between frames (first paint, a stall): settle at once
            *e = (target, 0.0);
            return target;
        }
        let w = std::f32::consts::TAU * freq;
        let n = ((dt / 0.004).ceil() as usize).clamp(1, 16);
        let h = dt / n as f32;
        for _ in 0..n {
            let a = -w * w * (e.0 - target) - 2.0 * damping * w * e.1;
            e.1 += a * h;
            e.0 += e.1 * h;
        }
        let scale = target.abs().max(1.0);
        if (e.0 - target).abs() < 0.0015 * scale && e.1.abs() < 0.02 * scale {
            *e = (target, 0.0);
        } else {
            self.st.animating = true;
        }
        e.0
    }

    pub fn spring_reset(&mut self, id: Id, v: f32) {
        self.st.springs.insert(id, (v, 0.0));
    }

    /// Time-based ease-out tween to `target` over `secs`. A new target restarts from the
    /// current value. First use snaps.
    pub fn tween(&mut self, id: Id, target: f32, secs: f32) -> f32 {
        let reduce = self.st.reduce_motion;
        let dt = self.st.dt;
        let e = self.st.tweens.entry(id).or_insert((target, target, 1.0, target));
        if reduce {
            *e = (target, target, 1.0, target);
            return target;
        }
        // (from, to, progress 0..1, current)
        if (e.1 - target).abs() > f32::EPSILON {
            *e = (e.3, target, 0.0, e.3);
        }
        if e.2 < 1.0 {
            e.2 = (e.2 + dt / secs.max(0.01)).min(1.0);
            e.3 = e.0 + (e.1 - e.0) * ease_out(e.2);
            if e.2 < 1.0 {
                self.st.animating = true;
            } else {
                e.3 = e.1;
            }
        }
        e.3
    }

    /// Restarts a tween from `from` (used for page transitions).
    pub fn tween_from(&mut self, id: Id, from: f32, to: f32) {
        self.st.tweens.insert(id, (from, to, 0.0, from));
    }

    // ------------------------------------------------------------------------------------------
    // Building blocks
    // ------------------------------------------------------------------------------------------
    pub fn card(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.cv.fill_rrect(x, y, w, h, 14.0, self.th.card);
        self.cv.stroke_rrect(x, y, w, h, 14.0, 1.0, self.th.card_border);
    }

    pub fn label(&mut self, x: f32, y: f32, size: f32, wt: Weight, c: Col, s: &str) -> f32 {
        let c = if self.enabled { c } else { c.mul_a(0.45) };
        self.cv.text(x, y, size, wt, c, s)
    }

    /// A settings row: title + optional description on the left, control area on the right.
    /// Returns the y of the control's vertical centre.
    pub fn row_text(&mut self, x: f32, y: f32, w: f32, h: f32, title: &str, desc: &str) -> f32 {
        let th = self.th;
        let ty = if desc.is_empty() { y + h / 2.0 - 10.0 } else { y + h / 2.0 - 19.0 };
        self.label(x, ty, 13.5, Weight::Regular, th.text, title);
        if !desc.is_empty() {
            let c = th.text2;
            let c = if self.enabled { c } else { c.mul_a(0.45) };
            self.cv.text_fit(x, ty + 20.0, 12.0, Weight::Regular, c, desc, w);
        }
        y + h / 2.0
    }

    pub fn divider(&mut self, x: f32, y: f32, w: f32) {
        self.cv.fill_rrect(x, y, w, 1.0, 0.0, self.th.sep);
    }

    /// iOS-style switch: spring knob with a slight overshoot, the knob stretches while pressed.
    pub fn toggle(&mut self, id: Id, x: f32, cy: f32, on: bool) -> Option<bool> {
        let (w, h) = (44.0, 26.0);
        let y = cy - h / 2.0;
        let r = self.interact(id, x - 6.0, y - 6.0, w + 12.0, h + 12.0);
        let t = self.spring(id, if on { 1.0 } else { 0.0 }, 4.2, 0.78);
        let tc = t.clamp(0.0, 1.0);
        let hov = self.anim(id ^ 1, if r.hovered { 1.0 } else { 0.0 }, 16.0);
        let press = self.spring(id ^ 2, if r.dragging && r.hovered { 1.0 } else { 0.0 }, 6.0, 1.0);
        let th = self.th;
        let dim = if self.enabled { 1.0 } else { 0.4 };
        let off_fill = Col::white(0.13 + 0.04 * hov);
        let on_fill = th.accent.lerp(Col::white(1.0), 0.06 * hov);
        self.cv.fill_rrect(x, y, w, h, h / 2.0, off_fill.lerp(on_fill, tc).mul_a(dim));
        let kr = h / 2.0 - 2.5;
        let stretch = 6.0 * press;
        let travel = w - 2.0 * (kr + 2.5) - stretch;
        let kx = x + 2.5 + travel * t + if on { 0.0 } else { 0.0 };
        let kw = 2.0 * kr + stretch;
        self.cv.soft_shadow(kx, cy - kr, kw, 2.0 * kr, kr, 3.0, 1.0, 0.5 * dim);
        self.cv.fill_rrect(kx, cy - kr, kw, 2.0 * kr, kr, Col::white(0.98).mul_a(dim));
        if r.clicked {
            return Some(!on);
        }
        None
    }

    /// Pill segmented control with a sliding accent pill. Returns a new selection when clicked.
    pub fn segmented(&mut self, id: Id, x: f32, cy: f32, items: &[&str], sel: usize, disabled: &[bool]) -> Option<usize> {
        let h = 32.0;
        let y = cy - h / 2.0;
        let pad = 14.0;
        let widths: Vec<f32> = items.iter().map(|s| self.cv.text_w(13.0, Weight::Semibold, s) + pad * 2.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 6.0;
        let th = self.th;
        let dim = if self.enabled { 1.0 } else { 0.4 };
        self.cv.fill_rrect(x, y, total, h, h / 2.0, th.control.mul_a(dim));
        self.cv.stroke_rrect(x, y, total, h, h / 2.0, 1.0, th.control_border.mul_a(dim));
        let mut sx = x + 3.0;
        let mut sel_x = sx;
        for (i, w) in widths.iter().enumerate() {
            if i == sel {
                sel_x = sx;
            }
            sx += w;
        }
        let hx = self.spring(id, sel_x - x, 5.0, 0.86);
        let hw = self.spring(id ^ 7, widths.get(sel).copied().unwrap_or(0.0), 5.0, 0.86);
        self.cv.soft_shadow(x + hx, y + 3.0, hw, h - 6.0, (h - 6.0) / 2.0, 3.0, 1.0, 0.35 * dim);
        self.cv.fill_rrect(x + hx, y + 3.0, hw, h - 6.0, (h - 6.0) / 2.0, th.accent.mul_a(dim));
        let mut out = None;
        let mut ix = x + 3.0;
        for (i, s) in items.iter().enumerate() {
            let w = widths[i];
            let dis = disabled.get(i).copied().unwrap_or(false);
            let was = self.enabled;
            if dis {
                self.enabled = false;
            }
            let r = self.interact(hidx("seg", i) ^ id, ix, y, w, h);
            self.enabled = was;
            let hv = self.anim(hidx("segh", i) ^ id, if r.hovered && i != sel { 1.0 } else { 0.0 }, 18.0);
            if hv > 0.01 {
                self.cv.fill_rrect(ix, y + 3.0, w, h - 6.0, (h - 6.0) / 2.0, th.hover.mul_a(hv));
            }
            let c = if i == sel { th.on_accent } else if dis { th.text3.mul_a(0.6) } else { th.text2.lerp(th.text, hv) };
            let tw = self.cv.text_w(13.0, Weight::Semibold, s);
            self.cv.text(ix + (w - tw) / 2.0, cy - 9.0, 13.0, Weight::Semibold, c.mul_a(dim), s);
            if r.clicked && i != sel && !dis {
                out = Some(i);
            }
            ix += w;
        }
        out
    }

    pub fn segmented_width(&self, items: &[&str]) -> f32 {
        items.iter().map(|s| self.cv.text_w(13.0, Weight::Semibold, s) + 28.0).sum::<f32>() + 6.0
    }

    /// Horizontal slider. Returns Some((value, final)) while dragging / on release.
    pub fn slider(&mut self, id: Id, x: f32, cy: f32, w: f32, v: f32, min: f32, max: f32) -> Option<(f32, bool)> {
        let r = self.interact(id, x - 12.0, cy - 15.0, w + 24.0, 30.0);
        let th = self.th;
        let dim = if self.enabled { 1.0 } else { 0.4 };
        let t = ((v - min) / (max - min)).clamp(0.0, 1.0);
        let t = self.spring(id ^ 9, t, 9.0, 1.0);
        let grow = self.spring(id ^ 3, if r.dragging { 1.0 } else if r.hovered { 0.45 } else { 0.0 }, 6.0, 0.9);
        self.cv.fill_rrect(x, cy - 2.5, w, 5.0, 2.5, Col::white(0.14).mul_a(dim));
        self.cv.fill_rrect(x, cy - 2.5, (w * t).max(5.0), 5.0, 2.5, th.accent.mul_a(dim));
        let tx = x + w * t;
        let kr = 9.5 + 1.5 * grow;
        self.cv.soft_shadow(tx - kr, cy - kr, 2.0 * kr, 2.0 * kr, kr, 3.5, 1.2, 0.55 * dim);
        self.cv.fill_circle(tx, cy, kr, Col::white(0.98).mul_a(dim));
        let releasing = self.st.active == Some(id) && self.inp.released;
        if r.dragging || releasing {
            let nt = ((self.inp.mx - x) / w).clamp(0.0, 1.0);
            let nv = min + (max - min) * nt;
            let fin = releasing;
            if (nv - v).abs() > f32::EPSILON || fin {
                self.st.dirty = true;
                return Some((nv, fin));
            }
        }
        None
    }

    pub fn button(&mut self, id: Id, x: f32, y: f32, label: &str, icon: Option<Icon>, primary: bool) -> (bool, f32) {
        self.button_ex(id, x, y, label, icon, if primary { 1 } else { 0 })
    }

    /// Pill button. style: 0 = standard, 1 = accent, 2 = danger. Returns (clicked, width).
    pub fn button_ex(&mut self, id: Id, x: f32, y: f32, label: &str, icon: Option<Icon>, style: u8) -> (bool, f32) {
        let h = 34.0;
        let tw = self.cv.text_w(13.0, Weight::Semibold, label);
        let iw = if icon.is_some() { 22.0 } else { 0.0 };
        let w = tw + 34.0 + iw;
        let r = self.interact(id, x, y, w, h);
        let hov = self.anim(id, if r.hovered { 1.0 } else { 0.0 }, 18.0);
        let press = self.spring(id ^ 11, if r.dragging && r.hovered { 1.0 } else { 0.0 }, 7.0, 1.0);
        let th = self.th;
        let dim = if self.enabled { 1.0 } else { 0.4 };
        let (fill, fg) = match style {
            1 => (th.accent.lerp(Col::white(1.0), 0.10 * hov).lerp(Col::black(1.0), 0.12 * press), th.on_accent),
            2 => (th.danger.a(0.15 + 0.09 * hov), th.danger),
            _ => (Col::white(0.085 + 0.05 * hov - 0.02 * press), th.text),
        };
        let k = 1.5 * press;
        if style == 1 {
            self.cv.soft_shadow(x + k, y + k, w - 2.0 * k, h - 2.0 * k, h / 2.0, 5.0, 2.0, (0.35 + 0.15 * hov) * dim);
        }
        self.cv.fill_rrect(x + k, y + k, w - 2.0 * k, h - 2.0 * k, h / 2.0, fill.mul_a(dim));
        if style == 0 {
            self.cv.stroke_rrect(x + k, y + k, w - 2.0 * k, h - 2.0 * k, h / 2.0, 1.0, Col::white(0.08).mul_a(dim));
        }
        let mut tx = x + 17.0;
        if let Some(ic) = icon {
            icons::draw(self.cv, ic, tx - 2.0, y + 9.0, 16.0, fg.mul_a(dim));
            tx += iw;
        }
        self.cv.text(tx, y + 8.0, 13.0, Weight::Semibold, fg.mul_a(dim), label);
        (r.clicked, w)
    }

    pub fn icon_button(&mut self, id: Id, x: f32, y: f32, size: f32, icon: Icon, danger: bool) -> bool {
        let r = self.interact(id, x, y, size, size);
        let hov = self.anim(id, if r.hovered { 1.0 } else { 0.0 }, 18.0);
        let th = self.th;
        let dim = if self.enabled { 1.0 } else { 0.3 };
        let col = if danger { th.text2.lerp(th.danger, hov) } else { th.text2.lerp(th.text, hov) };
        self.cv.fill_circle(x + size / 2.0, y + size / 2.0, size / 2.0, Col::white(0.085 * hov));
        icons::draw(self.cv, icon, x + (size - 16.0) / 2.0, y + (size - 16.0) / 2.0, 16.0, col.mul_a(dim));
        r.clicked
    }

    /// Small pill chip (toggle style). Returns true when clicked.
    pub fn chip(&mut self, id: Id, x: f32, y: f32, label: &str, icon: Option<Icon>, on: bool) -> (bool, f32) {
        let h = 30.0;
        let tw = self.cv.text_w(12.5, Weight::Semibold, label);
        let iw = if icon.is_some() { 20.0 } else { 0.0 };
        let w = tw + 26.0 + iw;
        let r = self.interact(id, x, y, w, h);
        let hov = self.anim(id, if r.hovered { 1.0 } else { 0.0 }, 18.0);
        let sel = self.anim(id ^ 13, if on { 1.0 } else { 0.0 }, 16.0);
        let th = self.th;
        let fill = Col::white(0.065 + 0.05 * hov).lerp(th.accent.a(0.24 + 0.06 * hov), sel);
        self.cv.fill_rrect(x, y, w, h, h / 2.0, fill);
        self.cv.stroke_rrect(x, y, w, h, h / 2.0, 1.0, Col::white(0.08).lerp(th.accent.a(0.55), sel));
        let mut tx = x + 13.0;
        let fg = th.text2.lerp(th.text, hov.max(sel));
        if let Some(ic) = icon {
            icons::draw(self.cv, ic, tx - 2.0, y + 7.0, 16.0, if on { th.accent } else { fg });
            tx += iw;
        }
        self.cv.text(tx, y + 6.5, 12.5, Weight::Semibold, fg, label);
        (r.clicked, w)
    }

    pub fn swatch(&mut self, id: Id, cx: f32, cy: f32, r: f32, col: Col, selected: bool) -> bool {
        let resp = self.interact(id, cx - r - 3.0, cy - r - 3.0, 2.0 * r + 6.0, 2.0 * r + 6.0);
        let hov = self.spring(id, if resp.hovered { 1.0 } else { 0.0 }, 6.0, 0.8);
        let s = self.anim(id ^ 5, if selected { 1.0 } else { 0.0 }, 18.0);
        let th = self.th;
        if s > 0.01 {
            self.cv.stroke_circle(cx, cy, r + 4.0, 2.0, th.accent.mul_a(s));
        }
        let rr = r + 1.2 * hov;
        self.cv.fill_circle(cx, cy, rr, col);
        self.cv.stroke_circle(cx, cy, rr, 1.0, Col::white(0.16 + 0.16 * hov));
        resp.clicked
    }

    /// Single-line text box. Returns Some(final) when the text changed (final = Enter / focus lost).
    pub fn textbox(&mut self, id: Id, x: f32, y: f32, w: f32, text: &mut String, placeholder: &str) -> Option<bool> {
        let h = 32.0;
        let r = self.interact(id, x, y, w, h);
        if r.hovered {
            self.st.cursor = Cursor::IBeam;
        }
        let th = self.th;
        let mut changed = None;
        if r.pressed {
            self.st.focus = Some(id);
            self.st.caret = text.chars().count();
        }
        if self.st.blurred == Some(id) {
            self.st.blurred = None;
            changed = Some(true);
            self.st.dirty = true;
        }
        let focused = self.st.focus == Some(id) && self.enabled;
        if focused {
            let n = text.chars().count();
            if self.st.caret > n {
                self.st.caret = n;
            }
            for &c in &self.inp.chars {
                if !c.is_control() && text.chars().count() < 200 {
                    let bi = byte_idx(text, self.st.caret);
                    text.insert(bi, c);
                    self.st.caret += 1;
                    changed = Some(false);
                }
            }
            for &k in &self.inp.keys {
                match k {
                    Key::Back if self.st.caret > 0 => {
                        let bi = byte_idx(text, self.st.caret - 1);
                        text.remove(bi);
                        self.st.caret -= 1;
                        changed = Some(false);
                    }
                    Key::Delete if self.st.caret < text.chars().count() => {
                        let bi = byte_idx(text, self.st.caret);
                        text.remove(bi);
                        changed = Some(false);
                    }
                    Key::Left => self.st.caret = self.st.caret.saturating_sub(1),
                    Key::Right => self.st.caret = (self.st.caret + 1).min(text.chars().count()),
                    Key::Home => self.st.caret = 0,
                    Key::End => self.st.caret = text.chars().count(),
                    Key::Enter | Key::Esc | Key::Tab => {
                        self.st.focus = None;
                        changed = Some(true);
                    }
                    _ => {}
                }
            }
            if changed.is_some() {
                self.st.dirty = true;
            }
        }
        let f = self.anim(id, if focused { 1.0 } else { 0.0 }, 18.0);
        if f > 0.01 {
            self.cv.stroke_rrect(x - 3.0, y - 3.0, w + 6.0, h + 6.0, 12.0, 3.0, th.accent.a(0.22 * f));
        }
        self.cv.fill_rrect(x, y, w, h, 9.0, Col::black(0.18 + 0.06 * f));
        self.cv.stroke_rrect(x, y, w, h, 9.0, 1.0, Col::white(0.10).lerp(th.accent.a(0.85), f));
        if text.is_empty() && !focused {
            self.cv.text(x + 10.0, y + 7.0, 13.0, Weight::Regular, th.text3, placeholder);
        } else {
            self.cv.text_fit(x + 10.0, y + 7.0, 13.0, Weight::Regular, th.text, text, w - 20.0);
        }
        if focused {
            let pre: String = text.chars().take(self.st.caret).collect();
            let cx = x + 10.0 + self.cv.text_w(13.0, Weight::Regular, &pre).min(w - 20.0);
            self.cv.fill_rrect(cx, y + 8.0, 1.2, 16.0, 0.0, th.text);
        }
        changed
    }
}

fn byte_idx(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}
