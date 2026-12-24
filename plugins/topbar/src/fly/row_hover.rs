use super::*;
thread_local! {
    static FADES: RefCell<Vec<(Act,f32)>> = const { RefCell::new(Vec::new()) };
    static WAVES:RefCell<Vec<(Act,u64)>>=const{RefCell::new(Vec::new())};
    static ORIGIN:Cell<Option<(i32,i32,u64)>>=const{Cell::new(None)};
    static TRACKED:Cell<bool>=const{Cell::new(false)};
    static CHANGE: Cell<u64> = const { Cell::new(0) };
    static RECTS: RefCell<Vec<(RECT,Act)>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<u64> = const { Cell::new(0) };
}
pub(super) fn reset() {
    clear();
    WAVES.with_borrow_mut(Vec::clear);
    ORIGIN.set(None);
    TRACKED.set(false);
    FADES.with_borrow_mut(Vec::clear);
    CHANGE.set(0);
    LAST.set(0);
    ACTIVE.set(false);
    RECTS.with_borrow_mut(Vec::clear);
}
// Only pointer feedback uses the last rendered layout. Clicks and keyboard actions
// always resolve against the live model.
pub(super) fn cache(layout: &StartLayout, sy: i32) {
    RECTS.with_borrow_mut(|v| {
        v.clear();
        if OPEN_PIN_GROUP.get().is_some() {
            return;
        }
        let top_y = list_y();
        let bottom_y = start_vp_bottom();
        for node in &layout.nodes {
            let (left, top, right, bottom, a) = match *node {
                StartNode::AppRow {
                    idx,
                    left,
                    top,
                    right,
                    bottom,
                    ..
                } => (left, top, right, bottom, Act::App(idx)),
                StartNode::PinTile {
                    idx,
                    left,
                    top,
                    right,
                    bottom,
                } => (left, top, right, bottom, Act::PinItem(idx)),
                _ => continue,
            };
            let y1 = (top + top_y - sy).max(top_y);
            let y2 = (bottom + top_y - sy).min(bottom_y);
            if y2 > y1 {
                v.push((r(left, y1, right, y2), a));
            }
        }
    });
}
pub(super) unsafe fn track(hw: HWND) {
    if !TRACKED.get() {
        let mut t = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hw,
            dwHoverTime: 0,
        };
        TRACKED.set(TrackMouseEvent(&mut t) != 0);
    }
}
pub(super) unsafe fn leave(hw: HWND) {
    TRACKED.set(false);
    ORIGIN.set(None);
    change(hw, None, &[]);
}
pub(super) fn hit(x: i32, y: i32) -> Option<Act> {
    if let Some(result) = LAYERS.with_borrow(|slot| {
        slot.as_ref().map(|l| {
            l.hits
                .iter()
                .rev()
                .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                .map(|p| p.1)
        })
    }) {
        return result;
    }
    if !crate::mac() && OPEN_PIN_GROUP.get().is_none() {
        let a = RECTS.with_borrow(|v| {
            v.iter()
                .rev()
                .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                .map(|p| p.1)
        });
        if a.is_some() {
            return a;
        }
    }
    act_at(Kind::Start, x, y).map(|p| p.1)
}
fn row(a: Option<Act>) -> bool {
    matches!(a, Some(Act::App(_) | Act::PinItem(_) | Act::Store))
}
fn alpha(start: f32, on: bool, ms: u64) -> f32 {
    let u = (ms as f32 / if on { 46. } else { 105. }).min(1.);
    let remaining = (1. - u) * (1. - u);
    if on {
        1. - (1. - start) * remaining
    } else {
        start * remaining
    }
}
fn intensity(id: Act, start: f32, on: bool, ms: u64) -> f32 {
    if id != Act::Store {
        return alpha(start, on, ms);
    }
    let t = (ms as f32 / if on { 86. } else { 105. }).min(1.);
    let eased = t * t * (3. - 2. * t);
    if on {
        start + (1. - start) * eased
    } else {
        start * (1. - eased)
    }
}
pub(super) unsafe fn level(a: Act, on: bool) -> f32 {
    if let Some(on) = FORCE.get() {
        return if on { 1. } else { 0. };
    }
    let elapsed = now_ms().saturating_sub(CHANGE.get());
    FADES
        .with_borrow(|v| {
            v.iter()
                .find(|p| p.0 == a)
                .map_or(if on { 1. } else { 0. }, |p| intensity(a, p.1, on, elapsed))
        })
        .max(wave(a, now_ms()))
}
pub(super) unsafe fn seed(hw: HWND, mut pt: POINT) {
    if ScreenToClient(hw, &mut pt) != 0 && !crate::mac() {
        ORIGIN.set(Some((pt.x, pt.y, now_ms())));
    }
}
fn crossed(rects: &[(RECT, Act)], from: (i32, i32), to: (i32, i32), out: &mut Vec<Act>) {
    let dy = to.1 - from.1;
    if dy == 0 {
        return;
    }
    for (rc, id) in rects {
        let mid = (rc.top + rc.bottom) / 2;
        let t = (mid - from.1) as f32 / dy as f32;
        if !(0.0..=1.0).contains(&t) {
            continue;
        }
        let x = from.0 as f32 + t * (to.0 - from.0) as f32;
        if x >= rc.left as f32 && x < rc.right as f32 {
            out.push(*id);
        }
    }
}
pub(super) unsafe fn motion(hw: HWND, x: i32, y: i32) {
    let now = now_ms();
    let a = hit(x, y);
    let mut path = Vec::new();
    if let Some((px, py, t)) = ORIGIN.replace(Some((x, y, now))) {
        if now.saturating_sub(t) <= 180 && (py - y).abs() >= 4 && (a != OVER.get() || a.is_none()) {
            RECTS.with_borrow(|rs| crossed(rs, (px, py), (x, y), &mut path));
            if y < py {
                path.reverse();
            }
        }
    }
    change(hw, a, &path);
}
fn pulse(age: u64) -> f32 {
    let t = if age < 24 {
        age as f32 / 24.
    } else {
        (120 - age.min(120)) as f32 / 96.
    };
    0.39 * t * t * (3. - 2. * t)
}
fn wave(id: Act, now: u64) -> f32 {
    WAVES.with_borrow(|ws| {
        ws.iter()
            .find(|p| p.0 == id)
            .map_or(0., |p| pulse(now.saturating_sub(p.1)))
    })
}
unsafe fn change(hw: HWND, a: Option<Act>, path: &[Act]) {
    let prev = OVER.replace(a);
    if prev == a && path.is_empty() {
        return;
    }
    let now = now_ms();
    if row(prev) || row(a) || !path.is_empty() {
        let dt = now.saturating_sub(CHANGE.replace(now));
        FADES.with_borrow_mut(|v| {
            if let Some(old) = prev.filter(|_| row(prev)) {
                if !v.iter().any(|p| p.0 == old) {
                    v.push((old, 1.));
                }
            }
            for (id, value) in v.iter_mut() {
                *value = intensity(*id, *value, Some(*id) == prev, dt);
            }
            let mut steps = path.to_vec();
            if dt <= 50 && steps.is_empty() {
                let mut missing = Vec::new();
                RECTS.with_borrow(|rs| bridge(rs, prev, a, &mut missing));
                steps.extend(missing.into_iter().map(|p| p.0));
            }
            if row(prev) && prev != Some(Act::Store) && dt < 22 && !steps.contains(&prev.unwrap()) {
                steps.insert(0, prev.unwrap());
            }
            WAVES.with_borrow_mut(|ws| {
                ws.retain(|(id, t)| now.saturating_sub(*t) < 120 && Some(*id) != a);
                for (i, &id) in steps.iter().enumerate() {
                    if Some(id) == a || ws.iter().any(|p| p.0 == id) {
                        continue;
                    }
                    if Some(id) == prev && dt >= 22 {
                        continue;
                    }
                    ws.push((id, now + (i as u64 * 24 / steps.len() as u64)));
                }
            });
            v.retain(|p| p.1 > 0.003);
            if let Some(next) = a.filter(|_| row(a)) {
                if !v.iter().any(|p| p.0 == next) {
                    v.push((next, 0.));
                }
            }
        });
        if !ACTIVE.get() {
            ACTIVE.set(crate::frame_clock::start_hover(hw));
            if !ACTIVE.get() {
                SetTimer(hw, 909, 10, None);
            }
        }
    }
    if (prev.is_none() || row(prev)) && (a.is_none() || row(a)) && LAYERS.with_borrow(|l| l.is_some()) {
        return;
    }
    InvalidateRect(hw, null(), 0);
    if now.saturating_sub(LAST.get()) >= 7 {
        LAST.set(now);
        UpdateWindow(hw);
    }
}
pub(super) unsafe fn tick(hw: HWND) {
    if now_ms().saturating_sub(CHANGE.get()) >= 105
        && WAVES.with_borrow(|ws| ws.iter().all(|p| now_ms().saturating_sub(p.1) >= 120))
    {
        WAVES.with_borrow_mut(Vec::clear);
        FADES.with_borrow_mut(Vec::clear);
        ACTIVE.set(false);
        crate::frame_clock::stop_hover(hw);
        KillTimer(hw, 909);
    }
    if !quick(hw) {
        InvalidateRect(hw, null(), 0);
    }
}
#[test]
fn continuous_reversal() {
    for t in 0..100 {
        let x = alpha(0., true, t);
        let y = alpha(x, false, 13);
        assert_eq!(alpha(x, false, 0), x);
        assert!((alpha(y, true, 0) - y).abs() < 0.00001);
        assert!(y <= x && alpha(y, true, 7) >= y);
        assert_eq!(alpha(y, true, 46), 1.);
        assert_eq!(alpha(x, false, 105), 0.);
    }
}
// Only interpolate visible app rows in the same column. Never synthesize input.
fn bridge(rects: &[(RECT, Act)], prev: Option<Act>, next: Option<Act>, v: &mut Vec<(Act, f32)>) {
    let (Some(Act::App(i)), Some(Act::App(j))) = (prev, next) else {
        return;
    };
    let find = |id| rects.iter().find(|p| p.1 == Act::App(id)).map(|p| &p.0);
    let (Some(a), Some(b)) = (find(i), find(j)) else { return };
    if a.left != b.left || a.right != b.right || a.top == b.top {
        return;
    }
    let (lo, hi) = (a.top.min(b.top), a.top.max(b.top));
    for (rc, id) in rects {
        if rc.left != a.left || rc.right != a.right || !matches!(id, Act::App(_)) {
            continue;
        }
        if *id == Act::App(i) || (rc.top > lo && rc.top < hi) {
            if let Some(p) = v.iter_mut().find(|p| p.0 == *id) {
                p.1 = p.1.max(0.34);
            } else {
                v.push((*id, 0.34));
            }
        }
    }
}
#[test]
fn fast_pass() {
    let rows = [
        (r(0, 0, 100, 30), Act::App(0)),
        (r(0, 30, 100, 60), Act::App(1)),
        (r(0, 60, 100, 90), Act::App(2)),
        (r(100, 30, 200, 60), Act::App(3)),
    ];
    for (i, j) in [(0, 2), (2, 0)] {
        let mut v = vec![(Act::App(i), 0.01)];
        bridge(&rows, Some(Act::App(i)), Some(Act::App(j)), &mut v);
        assert!(v.len() == 2 && v[0].1 >= 0.34 && v[1].0 == Act::App(1));
    }
    let mut v = vec![];
    bridge(&rows, Some(Act::App(0)), Some(Act::App(3)), &mut v);
    assert!(v.is_empty());
}

// Two offscreen states and one scratch surface for the visible Start list.
struct Surface(HDC, HBITMAP, HGDIOBJ, *mut u8, i32, i32);
impl Surface {
    unsafe fn new(src: HDC, w: i32, h: i32) -> Option<Self> {
        let dc = CreateCompatibleDC(src);
        if dc.is_null() {
            return None;
        }
        let (bmp, bits) = crate::mac::dib(src, w, h);
        if bmp.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bmp);
        if old.is_null() {
            DeleteObject(bmp);
            DeleteDC(dc);
            return None;
        }
        Some(Self(dc, bmp, old, bits.cast(), w, h))
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.0, self.2);
            DeleteObject(self.1);
            DeleteDC(self.0);
        }
    }
}
struct Layers {
    hits: Vec<(RECT, Act)>,
    cold: Surface,
    hot: Surface,
    tmp: Surface,
    rows: Vec<(RECT, Act, u8)>,
}
thread_local! {
    static LAYERS:RefCell<Option<Layers>>=const{RefCell::new(None)};
    static FORCE:Cell<Option<bool>>=const{Cell::new(None)};
}
pub(super) fn clear() {
    LAYERS.with_borrow_mut(|l| *l = None);
}
pub(super) unsafe fn prepare(dc: HDC, w: i32, h: i32, mut draw: impl FnMut(HDC)) -> bool {
    if (!row(OVER.get()) && OVER.get().is_some() && !ACTIVE.get())
        || OPEN_PIN_GROUP.get().is_some()
        || PIN_DRAG.get().is_some()
        || CTX.with_borrow(|c| c.is_some())
    {
        return false;
    }
    let (Some(cold), Some(hot), Some(tmp)) = (Surface::new(dc, w, h), Surface::new(dc, w, h), Surface::new(dc, w, h))
    else {
        return false;
    };
    for (dst, on) in [(cold.0, false), (hot.0, true)] {
        if BitBlt(dst, 0, 0, w, h, dc, 0, 0, SRCCOPY) == 0 {
            return false;
        }
        let saved = SaveDC(dst);
        if saved == 0 {
            return false;
        }
        SetBkMode(dst, TRANSPARENT as i32);
        SelectObject(dst, GetCurrentObject(dc, OBJ_FONT as u32));
        FORCE.set(Some(on));
        draw(dst);
        FORCE.set(None);
        RestoreDC(dst, saved);
        if BUSY.get() {
            return false;
        }
    }
    if BitBlt(dc, 0, 0, w, h, cold.0, 0, 0, SRCCOPY) == 0 {
        return false;
    }
    let mut rows: Vec<_> = RECTS.with_borrow(|rs| rs.iter().map(|(rc, id)| (*rc, *id, 0)).collect());
    let hits = rects(Kind::Start);
    if let Some((rc, _)) = hits.iter().find(|p| p.1 == Act::Store) {
        rows.push((*rc, Act::Store, 0));
    }
    LAYERS.with_borrow_mut(|l| {
        *l = Some(Layers {
            hits,
            cold,
            hot,
            tmp,
            rows,
        })
    });
    compose(dc)
}
unsafe fn compose(dst: HDC) -> bool {
    LAYERS.with_borrow_mut(|slot| {
        let Some(l) = slot.as_mut() else { return false };
        let stamp = now_ms();
        let now = stamp.saturating_sub(CHANGE.get());
        let target = OVER.get();
        #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")))]
        let mut synced = false;
        for (rc, id, last) in &mut l.rows {
            let on = target == Some(*id);
            let f = FADES.with_borrow(|v| {
                v.iter()
                    .find(|p| p.0 == *id)
                    .map_or(if on { 1. } else { 0. }, |p| intensity(*id, p.1, on, now))
            });
            let a = (255. * f.max(wave(*id, stamp))).round() as u8;
            let a = if a < 4 { 0 } else { a };
            if a == *last || (a != 0 && a != 255 && a.abs_diff(*last) < 4) {
                continue;
            }
            let (x, y, w, h) = (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top);
            let src = if a == 0 {
                l.cold.0
            } else if a == 255 {
                l.hot.0
            } else {
                #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")))]
                let direct = if x >= 0
                    && y >= 0
                    && w > 0
                    && h > 0
                    && [&l.cold, &l.hot, &l.tmp]
                        .iter()
                        .all(|s| !s.3.is_null() && s.4 == l.tmp.4 && rc.right <= s.4 && rc.bottom <= s.5)
                {
                    // These top-down 32-bit DIBs are private to the UI thread.
                    // Complete any pending GDI reads before reusing the scratch pixels.
                    if !synced {
                        synced = GdiFlush() != 0;
                    }
                    if synced {
                        let stride = l.tmp.4 as usize * 4;
                        let off = y as usize * stride + x as usize * 4;
                        mix_scanlines(
                            l.cold.3.add(off),
                            l.hot.3.add(off),
                            l.tmp.3.add(off),
                            stride,
                            w as usize * 4,
                            h as usize,
                            a,
                        );
                    }
                    synced
                } else {
                    false
                };
                #[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon"))))]
                let direct = false;
                if !direct {
                    if BitBlt(l.tmp.0, x, y, w, h, l.cold.0, x, y, SRCCOPY) == 0 {
                        return false;
                    }
                    if AlphaBlend(
                        l.tmp.0,
                        x,
                        y,
                        w,
                        h,
                        l.hot.0,
                        x,
                        y,
                        w,
                        h,
                        BLENDFUNCTION {
                            BlendOp: 0,
                            BlendFlags: 0,
                            SourceConstantAlpha: a,
                            AlphaFormat: 0,
                        },
                    ) == 0
                    {
                        return false;
                    }
                }
                l.tmp.0
            };
            if BitBlt(dst, x, y, w, h, src, x, y, SRCCOPY) == 0 {
                return false;
            }
            // Cached rows can overlap in a custom layout. Flush before the next write.
            #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")))]
            if src == l.tmp.0 {
                synced = false;
            }
            *last = a;
        }
        true
    })
}
unsafe fn quick(hw: HWND) -> bool {
    if !LAYERS.with_borrow(|l| l.is_some()) || GetUpdateRect(hw, null_mut(), 0) != 0 || PIN_DRAG.get().is_some() {
        return false;
    }
    let dc = GetDC(hw);
    if dc.is_null() {
        return false;
    }
    let ok = compose(dc);
    ReleaseDC(hw, dc);
    ok
}

#[test]
fn three_cached_rows() {
    unsafe {
        let screen = GetDC(null_mut());
        let target = Surface::new(screen, 80, 90).unwrap();
        ReleaseDC(null_mut(), screen);
        let cold = Surface::new(target.0, 80, 90).unwrap();
        let hot = Surface::new(target.0, 80, 90).unwrap();
        let tmp = Surface::new(target.0, 80, 90).unwrap();
        PatBlt(cold.0, 0, 0, 80, 90, BLACKNESS);
        PatBlt(hot.0, 0, 0, 80, 90, WHITENESS);
        let rows = (0..3)
            .map(|i| {
                (
                    RECT {
                        left: 0,
                        top: i * 30,
                        right: 80,
                        bottom: i * 30 + 30,
                    },
                    Act::App(i as usize),
                    0,
                )
            })
            .collect();
        let hits = rects(Kind::Start);
        LAYERS.with_borrow_mut(|l| {
            *l = Some(Layers {
                hits,
                cold,
                hot,
                tmp,
                rows,
            })
        });
        OVER.set(Some(Act::App(2)));
        FADES.with_borrow_mut(|v| *v = vec![(Act::App(0), 0.25), (Act::App(1), 0.55), (Act::App(2), 0.85)]);
        CHANGE.set(u64::MAX);
        assert!(compose(target.0));
        let values = [15, 45, 75].map(|y| GetPixel(target.0, 30, y) & 255);
        assert!(values[0] > 0 && values[0] < values[1] && values[1] < values[2] && values[2] < 255);
        reset();
        OVER.set(None);
    }
}

#[test]
fn sweep_on_open() {
    let rows: Vec<_> = (0..8)
        .map(|i| {
            (
                RECT {
                    left: 10,
                    right: 90,
                    top: 40 * i,
                    bottom: 40 * i + 32,
                },
                Act::App(i as usize),
            )
        })
        .collect();
    let mut ids = Vec::new();
    crossed(&rows, (50, 360), (50, 1), &mut ids);
    assert_eq!(ids.len(), 8);
    ids.clear();
    crossed(&rows, (50, 34), (50, 195), &mut ids);
    assert_eq!(ids.len(), 4);
    ids.clear();
    crossed(&rows, (120, 350), (120, 5), &mut ids);
    assert!(ids.is_empty());
}

#[test]
fn soft_pass() {
    assert_eq!(pulse(0), 0.);
    assert_eq!(pulse(120), 0.);
    assert!(pulse(24) > 0.38);
    for t in 0..120 {
        assert!((pulse(t + 1) - pulse(t)).abs() < 0.026);
    }
}

#[test]
fn store_soft_hover() {
    let id = Act::Store;
    assert!(row(Some(id)));
    assert!(intensity(id, 0., true, 7) < 0.025);
    assert_eq!(intensity(id, 0., true, 86), 1.);
    for t in 0..106 {
        let a = intensity(id, 0., true, t);
        assert!(a <= intensity(id, 0., true, t + 1));
        assert_eq!(intensity(id, a, false, 0), a);
        assert_eq!(intensity(id, a, false, 105), 0.);
        assert_eq!(intensity(Act::App(0), 0., true, t), alpha(0., true, t));
    }
}

// Windows ARM64 provides NEON. Compute round(p/255) exactly for p in 0..=65025.
// The caller supplies three distinct BGRX surfaces with the same stride and
// bounds-checked rows. Unaligned loads are allowed; never read past a row.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
unsafe fn mix_scanlines(c: *const u8, h: *const u8, d: *mut u8, stride: usize, width: usize, height: usize, alpha: u8) {
    use std::arch::aarch64::*;
    let a = vdup_n_u8(alpha);
    let b = vdup_n_u8(255 - alpha);
    let bias = vdupq_n_u16(128);
    let blend = |x, y| {
        let p = vmlal_u8(vmull_u8(x, b), y, a);
        let q = vaddq_u16(p, bias);
        vaddhn_u16(q, vshrq_n_u16::<8>(q))
    };
    for row in 0..height {
        let start = row * stride;
        let mut j = 0;
        while j + 16 <= width {
            let i = start + j;
            let x = vld1q_u8(c.add(i));
            let y = vld1q_u8(h.add(i));
            let lo = blend(vget_low_u8(x), vget_low_u8(y));
            let hi = blend(vget_high_u8(x), vget_high_u8(y));
            vst1q_u8(d.add(i), vcombine_u8(lo, hi));
            j += 16;
        }
        for i in start + j..start + width {
            *d.add(i) = ((*c.add(i) as u16 * (255 - alpha as u16) + *h.add(i) as u16 * alpha as u16 + 127) / 255) as u8;
        }
    }
}
// x86-64 guarantees SSE2. Only enter the wider kernel after runtime detection.
#[cfg(target_arch = "x86_64")]
unsafe fn mix_scanlines(c: *const u8, h: *const u8, d: *mut u8, stride: usize, width: usize, height: usize, alpha: u8) {
    if is_x86_feature_detected!("avx2") {
        mix_avx2(c, h, d, stride, width, height, alpha);
    } else {
        mix_sse2(c, h, d, stride, width, height, alpha);
    }
}
// Blend BGRX bytes with rounded division by 255, matching GDI constant alpha.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn mix_avx2(c: *const u8, h: *const u8, d: *mut u8, stride: usize, width: usize, height: usize, alpha: u8) {
    use std::arch::x86_64::*;
    let a = _mm256_set1_epi16(alpha as i16);
    let b = _mm256_set1_epi16(255 - alpha as i16);
    let zero = _mm256_setzero_si256();
    let blend = |x, y| {
        let p = _mm256_add_epi16(_mm256_mullo_epi16(x, b), _mm256_mullo_epi16(y, a));
        _mm256_mulhi_epu16(_mm256_add_epi16(p, _mm256_set1_epi16(128)), _mm256_set1_epi16(257))
    };
    for row in 0..height {
        let start = row * stride;
        let mut j = 0;
        while j + 32 <= width {
            let i = start + j;
            let x = _mm256_loadu_si256(c.add(i).cast());
            let y = _mm256_loadu_si256(h.add(i).cast());
            let lo = blend(_mm256_unpacklo_epi8(x, zero), _mm256_unpacklo_epi8(y, zero));
            let hi = blend(_mm256_unpackhi_epi8(x, zero), _mm256_unpackhi_epi8(y, zero));
            _mm256_storeu_si256(d.add(i).cast(), _mm256_packus_epi16(lo, hi));
            j += 32;
        }
        for i in start + j..start + width {
            *d.add(i) = ((*c.add(i) as u16 * (255 - alpha as u16) + *h.add(i) as u16 * alpha as u16 + 127) / 255) as u8;
        }
    }
}
// Blend BGRX bytes with rounded division by 255, matching GDI constant alpha.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn mix_sse2(c: *const u8, h: *const u8, d: *mut u8, stride: usize, width: usize, height: usize, alpha: u8) {
    use std::arch::x86_64::*;
    let a = _mm_set1_epi16(alpha as i16);
    let b = _mm_set1_epi16(255 - alpha as i16);
    let zero = _mm_setzero_si128();
    let blend = |x, y| {
        let p = _mm_add_epi16(_mm_mullo_epi16(x, b), _mm_mullo_epi16(y, a));
        _mm_mulhi_epu16(_mm_add_epi16(p, _mm_set1_epi16(128)), _mm_set1_epi16(257))
    };
    for row in 0..height {
        let start = row * stride;
        let mut j = 0;
        while j + 16 <= width {
            let i = start + j;
            let x = _mm_loadu_si128(c.add(i).cast());
            let y = _mm_loadu_si128(h.add(i).cast());
            let lo = blend(_mm_unpacklo_epi8(x, zero), _mm_unpacklo_epi8(y, zero));
            let hi = blend(_mm_unpackhi_epi8(x, zero), _mm_unpackhi_epi8(y, zero));
            _mm_storeu_si128(d.add(i).cast(), _mm_packus_epi16(lo, hi));
            j += 16;
        }
        for i in start + j..start + width {
            *d.add(i) = ((*c.add(i) as u16 * (255 - alpha as u16) + *h.add(i) as u16 * alpha as u16 + 127) / 255) as u8;
        }
    }
}
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")))]
#[test]
fn blend_matches_rounding_and_preserves_edges() {
    #[cfg(target_arch = "x86_64")]
    let mut baseline = [77u8; 512];
    let c: Vec<u8> = (0..512).map(|i| (i * 37) as u8).collect();
    let h: Vec<u8> = (0..512).map(|i| (i * 103 + 13) as u8).collect();
    let mut dst = [77u8; 512];
    for a in 0..=255u8 {
        unsafe {
            mix_scanlines(
                c.as_ptr().add(4),
                h.as_ptr().add(4),
                dst.as_mut_ptr().add(4),
                128,
                108,
                4,
                a,
            );
        }
        #[cfg(target_arch = "x86_64")]
        unsafe {
            mix_sse2(
                c.as_ptr().add(4),
                h.as_ptr().add(4),
                baseline.as_mut_ptr().add(4),
                128,
                108,
                4,
                a,
            );
        }
        #[cfg(target_arch = "x86_64")]
        assert_eq!(baseline, dst);
        for i in 0..512 {
            let expected = if (4..112).contains(&(i % 128)) {
                ((c[i] as u32 * (255 - a as u32) + h[i] as u32 * a as u32 + 127) / 255) as u8
            } else {
                77
            };
            assert_eq!(dst[i], expected);
        }
    }
}
