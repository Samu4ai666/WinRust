//! ListView keeps all input and selection. Only hover feedback is interpolated.
//! One compositor wake per list, with bounded work independent of folder size.
#![allow(unsafe_op_in_unsafe_fn)]
use super::*;

pub(super) const TIMER: usize = 0x5748;
const LIMIT: usize = 8;
const RISE: u64 = 58;
const FALL: u64 = 94;
const PULSE: u64 = 20;

#[derive(Clone, Copy)]
struct Fade {
    row: isize,
    start: u64,
    from: f32,
    peak: f32,
}

impl Fade {
    fn level(self, hot: isize, age: u64) -> f32 {
        if self.row == hot {
            return self.from + (1. - self.from) * ease((age as f32 / RISE as f32).min(1.));
        }
        let rise = if self.peak > self.from { PULSE } else { 0 };
        if age < rise {
            self.from + (self.peak - self.from) * ease(age as f32 / rise as f32)
        } else {
            self.peak * (1. - ease(((age - rise) as f32 / FALL as f32).min(1.)))
        }
    }
}

struct Trail {
    hot: isize,
    last: Option<(POINT, u64)>,
    fades: Vec<Fade>,
}

impl Default for Trail {
    fn default() -> Self { Self { hot: -1, last: None, fades: Vec::with_capacity(LIMIT) } }
}

impl Trail {
    fn level(&self, row: isize, t: u64) -> f32 {
        self.fades.iter().find(|f| f.row == row)
            .map_or(if self.hot == row { 1. } else { 0. }, |f| f.level(self.hot, t.saturating_sub(f.start)))
    }

    fn add(&mut self, row: isize, peak: f32, t: u64) {
        let from = self.level(row, t);
        self.fades.retain(|f| f.row != row);
        if self.fades.len() == LIMIT { self.fades.remove(0); }
        self.fades.push(Fade { row, start: t, from, peak: from.max(peak) });
    }

    fn change(&mut self, row: isize, crossed: &[isize], t: u64, animate: bool) {
        if !animate {
            self.fades.clear();
        } else {
            if self.hot >= 0 {
                self.add(self.hot, if row >= 0 { 0.32 } else { 0. }, t);
            }
            for &id in crossed {
                if id >= 0 && id != row && id != self.hot { self.add(id, 0.34, t); }
            }
            if row >= 0 { self.add(row, 0., t); }
        }
        self.hot = row;
    }

    fn prune(&mut self, t: u64) {
        self.fades.retain(|f| {
            let duration = if self.hot == f.row { RISE } else if f.peak > f.from { PULSE + FALL } else { FALL };
            t.saturating_sub(f.start) < duration
        });
    }

    // Snapshot IDs before any SendMessage. A native list can synchronously re-enter painting.
    fn rows(&self) -> [isize; LIMIT + 1] {
        let mut ids = [-1; LIMIT + 1];
        ids[0] = self.hot;
        for (i, f) in self.fades.iter().enumerate() {
            if f.row != self.hot { ids[i+1] = f.row; }
        }
        ids
    }
}

thread_local! {
    static LISTS: RefCell<HashMap<usize, Trail>> = RefCell::new(HashMap::new());
}

pub(crate) fn row_hover(list: HWND, row: usize) -> f32 {
    LISTS.with_borrow(|m| m.get(&(list as usize)).map_or(0., |s| s.level(row as isize, now())))
}

unsafe fn dirty(h: HWND, ids: [isize; LIMIT + 1]) {
    let details = SendMessageW(h, LVM_GETVIEW, 0, 0) == LV_VIEW_DETAILS as isize;
    for id in ids.into_iter().filter(|&id| id >= 0) {
        if details {
            redraw_row(h, id);
        } else {
            let mut r = RECT { left: LVIR_BOUNDS as i32, ..std::mem::zeroed() };
            if SendMessageW(h, LVM_GETITEMRECT, id as usize, &mut r as *mut _ as isize) != 0 { InvalidateRect(h, &r, 0); }
        }
    }
}

pub(super) unsafe fn reset(h: HWND, repaint: bool) {
    if let Some(state) = LISTS.with_borrow_mut(|m| m.remove(&(h as usize))) {
        KillTimer(h, TIMER);
        if repaint { dirty(h, state.rows()); }
    }
}

pub(super) unsafe fn change(h: HWND, row: isize, point: Option<POINT>, drag: bool) -> bool {
    let t = now();
    let (old, last) = LISTS.with_borrow_mut(|m| {
        let s = m.entry(h as usize).or_default();
        let last = s.last;
        s.last = point.map(|p| (p, t));
        (s.hot, last)
    });
    if old == row { return false; }
    let animate = !drag && winrust_common::motion::enabled();
    let mut crossed = [-1; LIMIT - 2];
    if animate && old >= 0 && row >= 0 {
        if let (Some((a, then)), Some(b)) = (last, point) {
            if t.saturating_sub(then) <= 75 {
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let n = (dx.abs().max(dy.abs()) / sc(28).max(1)).min(crossed.len() as i32);
                // Native hits also handle wrapping, small icons and group headings.
                for j in 1..=n {
                    let mut ht: LVHITTESTINFO = std::mem::zeroed();
                    ht.pt = POINT { x: a.x + dx * j / (n+1), y: a.y + dy * j / (n+1) };
                    crossed[j as usize-1] = SendMessageW(h, LVM_HITTEST, 0, &mut ht as *mut _ as isize);
                }
            }
        }
    }
    let before = LISTS.with_borrow_mut(|m| {
        let s = m.entry(h as usize).or_default();
        let ids = s.rows();
        s.change(row, &crossed, t, animate);
        ids
    });
    dirty(h, before); // also clears evicted rows
    if row >= 0 { redraw_row(h, row); }
    if animate { winrust_common::frames::next(h, TIMER); }
    true
}

pub(super) unsafe fn tick(h: HWND) {
    let pending = LISTS.with_borrow_mut(|m| {
        let s = m.get_mut(&(h as usize))?;
        let ids = s.rows();
        if winrust_common::motion::enabled() { s.prune(now()); } else { s.fades.clear(); }
        Some((ids, !s.fades.is_empty()))
    });
    KillTimer(h, TIMER);
    if let Some((ids, more)) = pending {
        dirty(h, ids);
        if more { winrust_common::frames::next(h, TIMER); }
    }
}

// Native grid items retain their own selection, focus ring, thumbnails and labels.
// Add a slight moving tint only to unselected cells, below the marquee and headers.
pub(super) unsafe fn tint_grid(list: HWND, dc: HDC) {
    let Some(rows) = LISTS.with_borrow(|m| m.get(&(list as usize)).map(Trail::rows)) else { return };
    let mut clip: RECT = std::mem::zeroed();
    GetClipBox(dc, &mut clip);
    for id in rows.into_iter().filter(|&id| id >= 0) {
        let alpha = (row_hover(list, id as usize) * 13.).round() as u8;
        if alpha == 0 || EDIT_ROW.get() == id { continue; }
        let mut r = RECT { left: LVIR_BOUNDS as i32, ..std::mem::zeroed() };
        if SendMessageW(list, LVM_GETITEMRECT, id as usize, &mut r as *mut _ as isize) == 0 { continue; }
        let r = grid_card_rect(r);
        if r.bottom <= clip.top || r.top >= clip.bottom || r.left >= clip.right || r.right <= clip.left { continue; }
        if SendMessageW(list, LVM_GETITEMSTATE, id as usize, (LVIS_SELECTED | LVIS_DROPHILITED) as isize) != 0 { continue; }
        use winrust_common::backbuf::BackBuffer;
        thread_local!(static SWATCH: BackBuffer = const { BackBuffer::new() });
        let src = SWATCH.with(|s| s.get(dc, 1, 1));
        if src.is_null() { return; }
        SetPixel(src, 0, 0, pal().text);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 0 };
        AlphaBlend(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, src, 0, 0, 1, 1, blend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_reverse_crosses_rows_without_changing_the_target() {
        let mut s = Trail::default();
        s.change(12, &[], 10, true);
        s.change(7, &[11, 10, 9, 8], 20, true);
        assert_eq!(s.hot, 7);
        assert!(s.level(9, 40) > 0. && s.level(9, 40) < 0.5);
        let before = s.level(10, 42);
        s.change(10, &[8, 9], 42, true);
        assert_eq!(s.level(10, 42), before);
        s.prune(220);
        assert!(s.fades.is_empty());
        assert_eq!(s.level(10, 220), 1.);
        assert_eq!(s.level(7, 220), 0.);
    }

    #[test]
    fn bounded_and_stops_after_leave_or_reduced_motion() {
        let mut s = Trail::default();
        for row in 0..1000 {
            s.change(row, &[], row as u64, true);
            assert!(s.fades.len() <= LIMIT);
        }
        s.change(-1, &[], 1001, true);
        s.prune(1200);
        assert!(s.fades.is_empty());
        assert!(s.rows().iter().all(|i| *i < 0));
        s.change(1, &[], 1250, true);
        s.change(7, &[2, 4], 1251, false);
        assert!(s.fades.is_empty());
        assert_eq!(s.level(7, 1251), 1.);
        assert_eq!(s.level(2, 1251), 0.);
    }
}
