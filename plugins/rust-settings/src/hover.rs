#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub(super) const FRAME: u32 = WM_APP + 0x512;
pub(super) const FALLBACK: usize = 904;
#[derive(Clone, Copy, Default)]
struct Fade {
    at: Option<Instant>,
    from: f32,
    on: bool,
    wave: Option<Instant>,
}
impl Fade {
    fn level(self, now: Instant) -> f32 {
        let t = self.at.map_or(1., |at| {
            (now.saturating_duration_since(at).as_secs_f32() / if self.on { 0.046 } else { 0.105 }).min(1.)
        });
        let remain = (1. - t) * (1. - t);
        let base = if self.on {
            1. - (1. - self.from) * remain
        } else {
            self.from * remain
        };
        let pulse = self.wave.map_or(0., |at| {
            let age = now.saturating_duration_since(at).as_secs_f32();
            let k = if age < 0.024 {
                age / 0.024
            } else {
                ((0.120 - age) / 0.096).max(0.)
            };
            0.39 * k * k * (3. - 2. * k)
        });
        base.max(pulse)
    }
    fn set(&mut self, on: bool, now: Instant) {
        if self.on == on {
            return;
        }
        let current = self.level(now);
        let brief = !on
            && self
                .at
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(22));
        *self = Self {
            at: Some(now),
            from: current,
            on,
            wave: brief.then_some(now),
        };
    }
    fn active(self, now: Instant) -> bool {
        self.at
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(if self.on { 46 } else { 105 }))
            || self
                .wave
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(120))
    }
}
#[derive(Default)]
struct State {
    fades: [Fade; 14],
    prev: Option<(i32, i32, Instant)>,
    current: Option<usize>,
    driver: Option<Arc<AtomicBool>>,
    cache: Option<Cache>,
}
thread_local! {
    static STATE:RefCell<State>=RefCell::new(State::default());
    static FORCE:Cell<Option<f32>>=const{Cell::new(None)};
}
pub(super) fn level(i: usize) -> f32 {
    FORCE
        .get()
        .unwrap_or_else(|| STATE.with_borrow(|s| s.fades.get(i).map_or(0., |f| f.level(Instant::now()))))
}
pub(super) fn clear() {
    STATE.with_borrow_mut(|s| *s = State::default());
}
pub(super) fn invalidate() {
    STATE.with_borrow_mut(|s| s.cache = None);
}
fn crossed(r: &RECT, from: (i32, i32), to: (i32, i32)) -> Option<f32> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (mut lo, mut hi) = (0f32, 1f32);
    for (p, d, a, b) in [(from.0, dx, r.left, r.right), (from.1, dy, r.top, r.bottom)] {
        if d == 0 {
            if p < a || p >= b {
                return None;
            }
        } else {
            let u = (a - p) as f32 / d as f32;
            let v = (b - p) as f32 / d as f32;
            lo = lo.max(u.min(v));
            hi = hi.min(u.max(v));
        }
    }
    (lo < hi).then_some((lo + hi) * 0.5)
}
impl State {
    fn motion(&mut self, pt: Option<(i32, i32)>, target: Option<usize>, rects: &[RECT], now: Instant) -> bool {
        let prev = self.prev.take();
        self.prev = pt.map(|(x, y)| (x, y, now));
        let old = self.current;
        let mut dirty = target != old;
        if let (Some((x, y, t)), Some(to)) = (prev, pt) {
            if now.saturating_duration_since(t) < Duration::from_millis(180) && (dirty || target.is_none()) {
                for (i, (r, f)) in rects.iter().zip(&mut self.fades).enumerate() {
                    if Some(i) == target || Some(i) == old || r.bottom <= r.top {
                        continue;
                    }
                    if let Some(k) = crossed(r, (x, y), to) {
                        if f.wave
                            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_millis(120))
                        {
                            f.wave = Some(now + Duration::from_secs_f32(k * 0.024));
                            dirty = true;
                        }
                    }
                }
            }
        }
        self.current = target;
        if dirty {
            for (i, f) in self.fades.iter_mut().enumerate() {
                f.set(Some(i) == target, now);
            }
        }
        dirty
    }
}
pub(super) unsafe fn motion(hwnd: HWND, pt: Option<(i32, i32)>, target: Option<usize>, cw: i32) {
    let now = Instant::now();
    let dirty = STATE.with_borrow_mut(|s| {
        if s.current == target && target.is_some() {
            s.prev = pt.map(|(x, y)| (x, y, now));
            return false;
        }
        let mut rows = APP.with_borrow(|a| {
            let mut rows = home::tiles(a.pages.len(), cw, a.dpi);
            let scroll = a.scroll * a.dpi / 96;
            for r in &mut rows {
                r.top = (r.top - scroll).max(view_mode::header() * a.dpi / 96);
                r.bottom -= scroll;
            }
            rows
        });
        if cw == 0 {
            rows.clear();
        }
        s.motion(pt, target, &rows, now)
    });
    if !dirty {
        return;
    }
    STATE.with_borrow_mut(|s| {
        if s.driver.is_some() {
            return;
        }
        let flag = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(&flag);
        let id = hwnd as usize;
        let worker = std::thread::Builder::new()
            .name("settings-hover".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_micros(6944));
                    let Some(flag) = weak.upgrade() else { break };
                    if !flag.swap(true, Ordering::Relaxed) && unsafe { PostMessageW(id as HWND, FRAME, 0, 0) } == 0 {
                        break;
                    }
                }
            });
        if worker.is_err() {
            unsafe {
                SetTimer(hwnd, FALLBACK, 10, None);
            }
        }
        s.driver = Some(flag);
    });
}
pub(super) unsafe fn tick(hwnd: HWND) {
    unsafe {
        let now = Instant::now();
        let (active, redraw) = STATE.with_borrow_mut(|s| {
            let Some(driver) = s.driver.as_ref() else {
                return (false, false);
            };
            driver.store(false, Ordering::Relaxed);
            let active = s.fades.iter().any(|f| f.active(now));
            if !active {
                s.driver = None;
            }
            (active, true)
        });
        if !active {
            KillTimer(hwnd, FALLBACK);
        }
        if super::pulse::active() || !redraw || !APP.with_borrow(|a| a.home) || GetUpdateRect(hwnd, null_mut(), 0) != 0 {
            return;
        }
        if STATE.with_borrow(|s| s.cache.is_some()) {
            let dc = GetDC(hwnd);
            if !dc.is_null() {
                let ok = compose(dc);
                ReleaseDC(hwnd, dc);
                if ok {
                    return;
                }
            }
        }
        InvalidateRect(hwnd, null(), 0);
    }
}
struct Surface(HDC, HBITMAP, HGDIOBJ, *mut u8);
impl Surface {
    unsafe fn new(src: HDC, w: i32, h: i32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(src);
            if dc.is_null() {
                return None;
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            };
            let mut ptr = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
            if bmp.is_null() || ptr.is_null() {
                DeleteDC(dc);
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                return None;
            }
            let old = SelectObject(dc, bmp);
            if old.is_null() {
                DeleteDC(dc);
                DeleteObject(bmp);
                return None;
            }
            Some(Self(dc, bmp, old, ptr.cast()))
        }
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
struct Cache {
    cold: Surface,
    hot: Surface,
    tmp: Surface,
    stride: usize,
    rows: Vec<(RECT, usize, u8)>,
}
pub(super) unsafe fn prepare(dc: HDC, a: &App, w: i32, h: i32, draw: impl Fn(HDC)) -> bool {
    unsafe {
        if w < 1
            || h < 1
            || w as i64 * h as i64 > 3_000_000
            || a.focus.is_some()
            || home::FX.with_borrow(|f| f.pressed.is_some() || f.moving())
            || home::animations()
        {
            return false;
        }
        let mut rows = Vec::new();
        for (i, mut r) in home::tiles(a.pages.len(), w, a.dpi).into_iter().enumerate() {
            let scroll = a.scroll * a.dpi / 96;
            r.top = (r.top - scroll).max(view_mode::header() * a.dpi / 96);
            r.bottom = (r.bottom - scroll).min(h-view_mode::FOOT*a.dpi/96);
            if r.top < r.bottom && r.left >= 0 && r.right <= w && r.right > r.left {
                rows.push((r, i, 0));
            }
        }
        let exit=view_mode::exit_rect(w,h,a.dpi);
        if exit.top>=0 && exit.right>exit.left && exit.bottom>exit.top{rows.push((exit,view_mode::EXIT,0));}
        if rows.is_empty() {
            return false;
        }
        let Some(cold) = Surface::new(dc, w, h) else {
            return false;
        };
        let Some(hot) = Surface::new(dc, w, h) else {
            return false;
        };
        let Some(tmp) = Surface::new(dc, w, rows.iter().map(|(r, ..)| r.bottom - r.top).max().unwrap()) else {
            return false;
        };
        for (dst, lit) in [(cold.0, 0.), (hot.0, 1.)] {
            if BitBlt(dst, 0, 0, w, h, dc, 0, 0, SRCCOPY) == 0 {
                return false;
            }
            IntersectClipRect(dst, 0, view_mode::header() * a.dpi / 96, w, h);
            FORCE.set(Some(lit));
            draw(dst);
            FORCE.set(None);
        }
        if BitBlt(dc, 0, 0, w, h, cold.0, 0, 0, SRCCOPY) == 0 {
            return false;
        }
        STATE.with_borrow_mut(|s| {
            s.cache = Some(Cache {
                cold,
                hot,
                tmp,
                stride: w as usize * 4,
                rows,
            })
        });
        compose(dc)
    }
}
pub(super) unsafe fn compose(dc: HDC) -> bool {
    STATE.with_borrow_mut(|s| unsafe {
        let Some(c) = &mut s.cache else { return false };
        let now = Instant::now();
        for (r, id, last) in &mut c.rows {
            let a = (255. * s.fades[*id].level(now)).round() as u8;
            if *last == a {
                continue;
            }
            let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            let (src, u, v) = if a == 0 {
                (c.cold.0, x, y)
            } else if a == 255 {
                (c.hot.0, x, y)
            } else {
                #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")))]
                {
                    if GdiFlush() == 0 {
                        return false;
                    }
                    let off = y as usize * c.stride + x as usize * 4;
                    mix_scanlines(
                        c.cold.3.add(off),
                        c.hot.3.add(off),
                        c.tmp.3,
                        c.stride,
                        w as usize * 4,
                        h as usize,
                        a,
                    );
                }
                #[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon"))))]
                {
                    if BitBlt(c.tmp.0, 0, 0, w, h, c.cold.0, x, y, SRCCOPY) == 0
                        || AlphaBlend(
                            c.tmp.0,
                            0,
                            0,
                            w,
                            h,
                            c.hot.0,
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
                (c.tmp.0, 0, 0)
            };
            if BitBlt(dc, x, y, w, h, src, u, v, SRCCOPY) == 0 {
                return false;
            }
            *last = a;
        }
        true
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversal_and_stop() {
        let t = Instant::now();
        let mut f = Fade::default();
        f.set(true, t);
        assert_eq!(f.level(t), 0.);
        assert_eq!(f.level(t + Duration::from_millis(46)), 1.);
        let at = t + Duration::from_millis(29);
        let x = f.level(at);
        f.set(false, at);
        assert_eq!(f.level(at), x);
        let b = at + Duration::from_millis(19);
        let y = f.level(b);
        f.set(true, b);
        assert!((f.level(b) - y).abs() < 0.00001);
        f.set(false, b + Duration::from_millis(80));
        assert_eq!(f.level(b + Duration::from_millis(185)), 0.);
        assert!(!f.active(b + Duration::from_millis(185)));
    }
    #[test]
    fn sweep() {
        for reverse in [false, true] {
            let mut s = State::default();
            let t = Instant::now();
            let rows: Vec<_> = (0..13)
                .map(|i| RECT {
                    left: 10,
                    top: i * 42,
                    right: 380,
                    bottom: i * 42 + 40,
                })
                .collect();
            let (a, b) = if reverse { (12, 0) } else { (0, 12) };
            s.motion(Some((160, a * 42 + 20)), Some(a as usize), &rows, t);
            s.motion(
                Some((160, b * 42 + 20)),
                Some(b as usize),
                &rows,
                t + Duration::from_millis(9),
            );
            for f in &s.fades[..13] {
                assert!(f.level(t + Duration::from_millis(50)) > 0.15);
                assert!(!f.active(t + Duration::from_millis(160)));
            }
            assert!(crossed(&rows[2], (0, 0), (0, 500)).is_none());
        }
    }
}
