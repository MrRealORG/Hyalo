//! Spring animation (iOS-like): a damped spring stepped at the frame rate. Used for hover lift,
//! add / remove fades, the resize fade and drag lift. A spring reports when it has settled so
//! the engine can stop its frame timer.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    /// Stiffness (1/s^2) and damping ratio (1 = critically damped, < 1 overshoots a little).
    pub k: f32,
    pub zeta: f32,
}

impl Spring {
    /// iOS's default "smooth" spring: ~0.35 s response, no visible bounce.
    pub fn smooth(x: f32) -> Spring {
        Spring { x, v: 0.0, target: x, k: 320.0, zeta: 1.0 }
    }
    /// A touch of bounce (iOS "snappy"), for things appearing.
    pub fn snappy(x: f32) -> Spring {
        Spring { x, v: 0.0, target: x, k: 420.0, zeta: 0.78 }
    }
    pub fn set(&mut self, target: f32) {
        self.target = target;
    }
    pub fn jump(&mut self, x: f32) {
        self.x = x;
        self.target = x;
        self.v = 0.0;
    }
    pub fn settled(&self) -> bool {
        (self.x - self.target).abs() < 0.002 && self.v.abs() < 0.02
    }
    /// Advances by `dt` seconds (sub-stepped for stability). Returns true while moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        let dt = dt.clamp(0.0, 0.1);
        let n = (dt / 0.004).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        let c = 2.0 * self.zeta * self.k.sqrt();
        for _ in 0..n {
            let a = -self.k * (self.x - self.target) - c * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
        if self.settled() {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settles_quickly() {
        let mut s = Spring::smooth(0.0);
        s.set(1.0);
        let mut t = 0.0;
        while s.step(1.0 / 60.0) {
            t += 1.0 / 60.0;
            assert!(t < 1.0, "did not settle");
        }
        assert_eq!(s.x, 1.0);
        assert!(t > 0.2 && t < 0.7, "{t}");
        let mut b = Spring::snappy(0.0);
        b.set(1.0);
        let mut peak: f32 = 0.0;
        while b.step(1.0 / 60.0) {
            peak = peak.max(b.x);
        }
        assert!(peak > 1.0 && peak < 1.12, "{peak}");
    }
}
