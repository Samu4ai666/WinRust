//! During a drag only the track and percentage change. Reuse the flyout buffer.
use super::*;

pub(in crate::fly) unsafe fn redraw_track(hw: HWND, area: RECT, fraction: f32, percent: i32,
                                         ink: u32, mixer: bool) -> bool {
    // Defer to a pending full paint for hover, layout and theme changes.
    if crate::mac() || style().glass() || BUSY.get() || GetUpdateRect(hw, null_mut(), 0) != 0 {
        return false;
    }
    let mut surface = CANVAS.take();
    let dc = surface.dc;
    let saved = if dc.is_null() { 0 } else { SaveDC(dc) };
    if saved == 0 { CANVAS.set(surface); return false; }
    let frame = if !mixer && style() == i18n::style::Style::Normal { surface.direct_fills() } else { None };
    let font = if mixer { surface.font(ui_face(), sc(12), 400) } else { surface.font(ui_face(), sc(13), 600) };
    let bg = if mixer { mix(card(), pal().accent, 0.09) } else { card() };
    // Include the knob's one-pixel shadow, but keep the name above
    // the mixer row untouched. The active row always has focus.
    let dirty = RECT { left: area.left - 1, top: area.top + sc(3), bottom: area.bottom - sc(2), ..area };
    let label = if mixer {
        RECT { left: area.right - sc(46), right: area.right - sc(3), ..area }
    } else {
        RECT { left: area.right - sc(SL_PCT_W), right: area.right - sc(4), ..area }
    };
    SetBkMode(dc, TRANSPARENT as i32);
    fill(dc, dirty, bg, 0);
    track(dc, area, fraction);
    drop(frame);
    SelectObject(dc, font);
    text(dc, &format!("{}%", percent.clamp(0, 100)), label, ink, DT_RIGHT);
    RestoreDC(dc, saved);
    let dst = GetDC(hw);
    let sent = !dst.is_null() && BitBlt(dst, dirty.left, dirty.top, dirty.right - dirty.left,
        dirty.bottom - dirty.top, dc, dirty.left, dirty.top, SRCCOPY) != 0;
    if !dst.is_null() { ReleaseDC(hw, dst); }
    CANVAS.set(surface);
    sent
}
