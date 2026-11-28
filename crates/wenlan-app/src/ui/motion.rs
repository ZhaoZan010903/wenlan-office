//! Shared desktop and editor easing, cubic-bezier(0.22, 1, 0.36, 1).
use std::time::{Duration, Instant};
pub const DURATION: Duration = Duration::from_millis(180);
pub const fn ease(t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    // Invert the Bézier's x component, then evaluate at (0.22, 1), (0.36, 1).
    let (mut lo, mut hi) = (0., 1.);
    let mut i = 0;
    while i < 14 {
        let u = (lo + hi) * 0.5;
        let v = 1. - u;
        if 3. * v * v * u * 0.22 + 3. * v * u * u * 0.36 + u * u * u < t {
            lo = u;
        } else {
            hi = u;
        }
        i += 1;
    }
    let v = 1. - (lo + hi) * 0.5;
    1. - v * v * v
}
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
}
impl Tween {
    pub fn fixed(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
        }
    }
    pub fn at(self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / DURATION.as_secs_f32();
        self.from + (self.to - self.from) * ease(t)
    }
    pub fn target(&mut self, v: f32, now: Instant, motion: bool) -> bool {
        if !motion {
            *self = Self::fixed(v, now);
            return false;
        }
        if (self.to - v).abs() < 0.01 {
            return false;
        }
        *self = Self {
            from: self.at(now),
            to: v,
            start: now,
        };
        true
    }
}
