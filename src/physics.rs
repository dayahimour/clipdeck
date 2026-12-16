//! Analytical Critically-Damped Harmonic Spring ODE Solver (60–240 Hz VSync-locked, 0% idle CPU).
//!
//! Solves the exact closed-form ODE for critical damping (zeta = 1):
//!
//!   x''(t) + 2 * omega0 * x'(t) + omega0^2 * (x(t) - target) = 0
//!
//! Solution:
//!   x(t)  = target + exp(-omega0 * t) * ((x0 - target) * (1 + omega0 * t) + v0 * t)
//!   x'(t) = exp(-omega0 * t) * (v0 * (1 - omega0 * t) - omega0^2 * (x0 - target) * t)
//!
//! Properties:
//! - Exact for any frame delta `dt` (zero Euler drift across 60.11 Hz, 120 Hz, 144 Hz, 240 Hz).
//! - Preserves C1 velocity continuity when target changes mid-flight (rapid arrow navigation / scrolling).
//! - Auto-sleeps to exact target when |x - target| < eps_x && |v| < eps_v -> 0.00% idle CPU.

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
    /// Angular frequency omega0 (rad/s).
    /// By Lambert-W: (1 + omega0*T)*exp(-omega0*T) = 1e-3 => omega0*T = 9.2334.
    /// - 66.0 rad/s -> ~140 ms crisp settling (UI selection / toggles / popup fade)
    /// - 50.0 rad/s -> ~185 ms silky kinetic scroll
    pub omega0: f64,
    pub eps_x: f64,
    pub eps_v: f64,
    active: bool,
}

impl Spring {
    pub fn new(initial: f64, omega0: f64) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            omega0,
            eps_x: 0.20,
            eps_v: 0.50,
            active: false,
        }
    }

    /// Snappy UI spring (140 ms to 0.1% precision, sub-pixel threshold 0.20 px).
    pub fn ui(initial: f64) -> Self {
        Self::new(initial, 66.0)
    }

    /// Normalized [0.0..1.0] spring (opacity, toggle knob, hover blend) with tight epsilon.
    pub fn unit(initial: f64) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            omega0: 66.0,
            eps_x: 0.002,
            eps_v: 0.01,
            active: false,
        }
    }

    /// Silky kinetic scroll spring (~175 ms settling).
    pub fn scroll(initial: f64) -> Self {
        Self::new(initial, 52.0)
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub fn set_target(&mut self, target: f64) {
        if (target - self.target).abs() > self.eps_x * 0.25 || (target - self.value).abs() > self.eps_x {
            self.target = target;
            self.active = true;
        }
    }

    #[inline]
    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.active = false;
    }

    /// Advance by `dt` seconds using the exact analytical closed-form solution.
    /// Returns `true` if still animating (frame loop should stay armed).
    #[inline]
    pub fn step(&mut self, dt: f64) -> bool {
        if !self.active {
            return false;
        }
        // Clamp pathological dt (e.g. system resume from suspend) to 100ms max.
        let dt = dt.clamp(0.0001, 0.100);
        let w = self.omega0;
        let dx = self.value - self.target;
        let v = self.velocity;
        let wt = w * dt;
        let decay = (-wt).exp();

        let new_x = self.target + decay * (dx * (1.0 + wt) + v * dt);
        let new_v = decay * (v * (1.0 - wt) - (w * w) * dx * dt);

        if (new_x - self.target).abs() < self.eps_x && new_v.abs() < self.eps_v {
            self.value = self.target;
            self.velocity = 0.0;
            self.active = false;
            return false;
        }

        self.value = new_x;
        self.velocity = new_v;
        true
    }
}

/// Bundle of all animated springs in the popup window.
/// When `any_active()` is false, the epoll `timerfd` disarms -> 0.00% idle CPU.
#[derive(Debug, Clone)]
pub struct PopupSprings {
    pub opacity: Spring,
    pub selection_y: Spring,
    pub scroll_y: Spring,
    pub toast_opacity: Spring,
}

impl Default for PopupSprings {
    fn default() -> Self {
        Self {
            opacity: Spring::unit(1.0),
            selection_y: Spring::ui(0.0),
            scroll_y: Spring::scroll(0.0),
            toast_opacity: Spring::unit(0.0),
        }
    }
}

impl PopupSprings {
    pub fn any_active(&self) -> bool {
        self.opacity.is_active()
            || self.selection_y.is_active()
            || self.scroll_y.is_active()
            || self.toast_opacity.is_active()
    }

    pub fn step_all(&mut self, dt: f64) -> bool {
        let a = self.opacity.step(dt);
        let b = self.selection_y.step(dt);
        let c = self.scroll_y.step(dt);
        let d = self.toast_opacity.step(dt);
        a || b || c || d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_critically_damped_spring_no_overshoot_and_exact_sleep() {
        let mut s = Spring::ui(0.0);
        s.set_target(250.0);
        let dt = 1.0 / 60.11;
        let mut frames = 0;
        let mut max_val = 0.0_f64;
        while s.step(dt) {
            frames += 1;
            max_val = max_val.max(s.value);
            assert!(s.value <= 250.0001, "critically damped spring must never overshoot");
            assert!(frames < 60, "must settle well under 1 second");
        }
        assert!(!s.is_active());
        assert_eq!(s.value, 250.0);
        assert_eq!(s.velocity, 0.0);
        assert!(frames >= 8 && frames <= 16, "unexpected settle frames: {frames}");
    }

    #[test]
    fn test_c1_velocity_continuity_on_retarget() {
        let mut s = Spring::ui(0.0);
        s.set_target(100.0);
        s.step(1.0 / 60.0);
        let v_before = s.velocity;
        assert!(v_before > 0.0);
        s.set_target(200.0);
        // Velocity is preserved seamlessly on retarget
        assert_eq!(s.velocity, v_before);
    }

    #[test]
    fn test_refresh_rate_invariance() {
        // Exact analytical ODE: 1 step of 1/60s MUST match 4 steps of 1/240s to floating-point precision!
        let mut s60 = Spring::ui(0.0);
        s60.set_target(300.0);
        s60.step(1.0 / 60.0);

        let mut s240 = Spring::ui(0.0);
        s240.set_target(300.0);
        for _ in 0..4 {
            s240.step(1.0 / 240.0);
        }
        assert!((s60.value - s240.value).abs() < 1e-9);
        assert!((s60.velocity - s240.velocity).abs() < 1e-9);
    }
}
