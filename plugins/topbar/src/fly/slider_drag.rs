//! Capture one slider's geometry on press. Keep only the latest pointer position
//! until the next display frame, but always commit the release coordinate.
use super::*;

pub(super) const TIMER: usize = 911;
const VOLUME: u8 = 1;
const BRIGHTNESS: u8 = 2;

#[derive(Clone, Copy)]
struct Drag {
    kind: u8,
    left: i32,
    len: i32,
    x: i32,
    queued: bool,
}

impl Drag {
    fn request(&mut self, x: i32) -> bool {
        let x = x.clamp(self.left, self.left + self.len);
        if x == self.x { return false; }
        self.x = x;
        !std::mem::replace(&mut self.queued, true)
    }

    fn fraction(self) -> f32 {
        ((self.x - self.left) as f32 / self.len.max(1) as f32).clamp(0., 1.)
    }
}

thread_local! {
    static POINTER: Cell<Option<Drag>> = const { Cell::new(None) };
    static TRACK: Cell<Option<RECT>> = const { Cell::new(None) };
}

/// The normal style reserves a percentage label on the right. The glass
/// capsule has no label and its hit rectangle is inset 7 from each end.
pub(super) fn bounds(rc: RECT, glass: bool) -> (i32, i32) {
    if glass {
        (rc.left + sc(8), rc.right - sc(8))
    } else {
        (rc.left + sc(10), rc.right - sc(10 + SL_PCT_W))
    }
}

pub(super) fn fraction(a: Act, fallback: f32) -> f32 {
    let kind = if a == Act::VolSlide { VOLUME } else { BRIGHTNESS };
    POINTER.get().filter(|d| d.kind == kind).map_or(fallback, Drag::fraction)
}

// Do not treat presses on the percentage label as a jump to maximum.
// Once captured, dragging past the track still reaches 100%.
fn accepts_press(x: i32, right: i32, label_width: i32) -> bool {
    x < right - label_width
}

unsafe fn commit(d: Drag) {
    let preview = PREVIEW.load(Relaxed);
    if d.kind == VOLUME {
        let (last, muted) = VOL.get();
        let (_, write) = crate::slider::volume_at(if muted { 0 } else { last }, d.x, d.left, d.len);
        if let Some(level) = write {
            if preview { VOL.set((level, level == 0)); } else { set_volume(level); }
        }
    } else {
        let (level, write) = crate::slider::brightness_at(BRIGHT.get(), d.x, d.left, d.len);
        BRIGHT.set(level);
        if let Some(level) = write.filter(|_| !preview) { set_brightness(level); }
    }
}

pub(super) unsafe fn begin(hw: HWND, a: Act, rc: RECT, x: i32) {
    let glass = crate::mac();
    if !accepts_press(x, rc.right, if glass { 0 } else { sc(SL_PCT_W) }) { return; }
    let kind = if a == Act::VolSlide {
        VOLUME
    } else {
        BRIGHT_READ.with_borrow_mut(ReadSlot::invalidate);
        BRIGHTNESS
    };
    let (left, right) = bounds(rc, glass);
    let len = (right - left).max(1);
    let drag = Drag { kind, left, len, x: x.clamp(left, left + len), queued: false };
    SetCapture(hw);
    if GetCapture() == hw {
        DRAG.set(kind);
        POINTER.set(Some(drag));
        TRACK.set(Some(rc));
    }
    commit(drag);
}

pub(super) unsafe fn motion(hw: HWND, x: i32) {
    if let Some(mut d) = POINTER.get() {
        let schedule = d.request(x);
        POINTER.set(Some(d));
        if schedule { winrust_common::frames::next(hw, TIMER); }
    }
}

pub(super) unsafe fn tick(hw: HWND) {
    let Some(mut d) = POINTER.get().filter(|d| d.queued) else { return };
    d.queued = false;
    POINTER.set(Some(d));
    let old = VOL.get();
    commit(d);
    let (v, muted) = VOL.get();
    if let Some(rc) = TRACK.get() {
        let speaker_changed = (old.0 == 0, old.1) != (v == 0, muted);
        let pct = if d.kind == BRIGHTNESS { BRIGHT.get() } else if muted { 0 } else { v };
        let ink = i18n::style::atmos::current().filter(|_| d.kind == VOLUME && muted).map_or(pal().dim, |t| t.bad);
        if !speaker_changed && draw::redraw_track(hw, rc, d.fraction(), pct, ink, false) { return; }
    }
    InvalidateRect(hw, null(), 0);
}

pub(super) fn cancel() -> bool {
    POINTER.set(None);
    TRACK.set(None);
    DRAG.replace(0) != 0
}

pub(super) unsafe fn finish(hw: HWND, x: i32) {
    let Some(mut d) = POINTER.get() else { return };
    cancel(); // ReleaseCapture synchronously dispatches WM_CAPTURECHANGED
    if GetCapture() == hw { ReleaseCapture(); }
    d.request(x);
    if d.kind == VOLUME && !PREVIEW.load(Relaxed) {
        // VOL is an optimistic preview. An endpoint switch, a delayed poll or
        // a quick click at the displayed value must not suppress the release.
        let (target, _) = crate::slider::volume_at(-1, d.x, d.left, d.len);
        set_volume(target);
    } else {
        commit(d);
    }
    InvalidateRect(hw, null(), 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentage_is_not_a_volume_button() {
        assert!(accepts_press(249, 296, 46));
        assert!(!accepts_press(250, 296, 46));
        assert!(!accepts_press(280, 296, 46));
        assert!(accepts_press(280, 296, 0)); // glass has no label
    }

    #[test]
    fn fast_drag_coalesces_but_release_uses_final_position() {
        let mut d = Drag { kind: VOLUME, left: 10, len: 330, x: 10, queued: false };
        assert!(d.request(100));
        assert!(!d.request(260));
        assert!(!d.request(175));
        assert_eq!(d.fraction(), 0.5);
        assert!(d.queued);
        d.queued = false;
        assert!(!d.request(175));
        assert!(d.request(176));
        assert!(d.fraction() > 0.5 && d.fraction() < 0.51);
        assert!(!d.request(400));
        assert_eq!(d.fraction(), 1.);
        assert!(!d.request(-100));
        assert_eq!(d.fraction(), 0.);
    }

    #[test]
    fn a_lost_capture_cannot_drive_a_later_flyout() {
        POINTER.set(Some(Drag { kind: VOLUME, left: 0, len: 10, x: 8, queued: true }));
        DRAG.set(VOLUME);
        assert_eq!(fraction(Act::BrightSlide, 0.1), 0.1);
        assert!(cancel());
        assert_eq!(fraction(Act::VolSlide, 0.1), 0.1);
        assert!(!cancel());
    }
}
