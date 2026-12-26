//! Cruise at a steady rate between wheel events, then brake over the final 32 ms.
use super::*;

pub(super) const TIMER: usize = 910;

#[derive(Clone, Copy)]
struct Glide { pos: f64, speed: f64, target: i64, last: u64 }

thread_local! {
    static GLIDE: Cell<Option<Glide>> = const { Cell::new(None) };
}

fn destination(base: i64, delta: i32, limit: i32) -> i64 {
    (base - delta as i64 * WHEEL_STEP as i64).clamp(0, limit.max(0) as i64 * 120)
}

impl Glide {
    fn new(pos: i32, now: u64) -> Self {
        Self { pos: pos as f64, speed: 0., target: pos as i64 * 120, last: now }
    }

    fn steer(&mut self, delta: i32, limit: i32) {
        let current = (self.pos * 120.).round() as i64;
        let reverse = (self.target - current).signum() == delta.signum() as i64;
        if reverse { self.target = current; }
        let target = destination(self.target, delta, limit);
        if target != self.target {
            self.target = target;
            // Keep about one notch of lead. Repeated input converges to the
            // wheel's actual rate, without a new acceleration curve per notch.
            self.speed = (target as f64 / 120. - self.pos).abs() / 128.;
        }
    }

    fn step(&mut self, now: u64) -> bool {
        let dt = now.saturating_sub(self.last).min(20) as f64;
        self.last = now;
        let end = self.target as f64 / 120.;
        let left = (end - self.pos).abs();
        if self.speed <= 0. || left < 0.25 { self.pos = end; return false; }
        // Invert the remaining distance so the same path works at any refresh rate.
        const BRAKE: f64 = 32.;
        let travel = left / self.speed;
        let remaining = if travel > BRAKE / 2. { travel + BRAKE / 2. }
            else { (2. * BRAKE * travel).sqrt() };
        let t = (remaining - dt).max(0.);
        let rest = self.speed * if t >= BRAKE { t - BRAKE / 2. } else { t*t / (2.*BRAKE) };
        if rest < 0.25 { self.pos = end; return false; }
        self.pos = end + (self.pos - end).signum() * rest;
        true
    }
}

pub(super) fn cancel() { GLIDE.set(None); }
// Round once in device pixels. At 150% scaling, rounding logical rows first
// alternates between one and two pixels even for constant-speed movement.
pub(super) fn pixel_shift(scroll: i32) -> Option<i32> {
    GLIDE.get().filter(|g| g.pos.round() as i32 == scroll)
        .map(|g| (g.pos * display_scale() as f64).round() as i32)
}

pub(super) fn active() -> bool { GLIDE.get().is_some() }

pub(super) unsafe fn request(hw: HWND, delta: i32, limit: i32) {
    if delta == 0 { return; }
    let from = SCROLL_Y.get();
    let mut g = GLIDE.get().unwrap_or_else(|| Glide::new(from, now_ms()));
    g.steer(delta, limit);
    if g.target == from as i64 * 120 { cancel(); return; }
    let first = !active();
    GLIDE.set(Some(g));
    if first {
        clear_tile_glide();
        row_hover::editing();
        winrust_common::frames::next(hw, TIMER);
    }
}

pub(super) unsafe fn advance(hw: HWND, now: u64) {
    let Some(mut g) = GLIDE.take() else { return };
    let previous = g.pos;
    let moving = g.step(now);
    let next = g.pos.round() as i32;
    if moving {
        GLIDE.set(Some(g));
        winrust_common::frames::next(hw, TIMER);
    } else {
        SCROLL_Y.set(next);
        let mut pt: POINT = zeroed();
        if GetCursorPos(&mut pt) != 0 && ScreenToClient(hw, &mut pt) != 0 {
            OVER.set(act_at(Kind::Start, pt.x, pt.y).map(|p| p.1));
        }
    }
    SCROLL_Y.set(next);
    let scale = display_scale() as f64;
    if !moving || (previous * scale).round() != (g.pos * scale).round() {
        InvalidateRect(hw, null(), 0);
        if moving { UpdateWindow(hw); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_accumulates_and_clamps() {
        let half = destination(0, -60, 300);
        assert_eq!(destination(half, -60, 300), 80 * 120);
        assert_eq!(destination(0, -360, 200), 200 * 120);
        assert_eq!(destination(half, 120, 300), 0);
    }
    #[test]
    fn cruise_and_stop_exactly_in_both_directions() {
        for delta in [-120, 120] {
            for frame in [4, 7, 10, 17] {
                let mut g = Glide::new(80, 0);
                g.steer(delta, 160);
                let mut prev = g.pos;
                for i in 1..=50 {
                    let moving = g.step(i * frame);
                    let distance = (g.pos - prev).abs();
                    if i * frame <= 112 { assert!((distance - frame as f64 * 0.625).abs() < 1e-6); }
                    assert!((g.pos - prev) * delta as f64 <= 0.);
                    prev = g.pos;
                    if !moving { break; }
                }
                assert_eq!(g.pos, g.target as f64 / 120.);
            }
        }
    }
    #[test]
    fn steady_input_converges_without_a_speed_pulse() {
        for interval in [32, 60, 85, 110] {
            let mut g = Glide::new(0, 0);
            for i in 0..28 {
                g.steer(-120, 5000);
                for ms in 1..=interval {
                    let before = g.pos;
                    g.step(i * interval + ms);
                    if i > 24 { assert!((g.pos - before - 80. / interval as f64).abs() < 0.01); }
                }
            }
            let pos = g.pos;
            g.steer(120, 5000);
            g.step(g.last + 7);
            assert!(g.pos < pos);
        }
    }
}
