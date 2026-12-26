//! One frame of the window: the picture behind, the view, the header, the sidebar, the caption buttons and what floats on top.

use super::cache::SURFACE;
use super::popups::{paint_bar, paint_pick};
use super::rows::paint_rows;
use super::*;

thread_local! {
    static READY: std::cell::Cell<Option<(i32,i32,u32)>> = const { std::cell::Cell::new(None) };
    // Only a completed, stationary frame may be updated in place.
    static STILL: std::cell::Cell<Option<(i32,i32,i32)>> = const { std::cell::Cell::new(None) };
    static NAV_DIRTY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Invalidate just the sidebar when no page, scroll or pulse animation needs a frame.
pub(crate) unsafe fn invalidate_sidebar(hwnd: HWND, rc: RECT) {
    let dpi = APP.with_borrow(|a| a.dpi);
    if STILL.get() == Some((rc.right, rc.bottom, dpi)) && READY.get().is_none() {
        let side = RECT { right: SIDE * dpi / 96, ..rc };
        NAV_DIRTY.set(true);
        unsafe { InvalidateRect(hwnd, &side, 0); }
    } else {
        unsafe { InvalidateRect(hwnd, null(), 0); }
    }
}

/// Windows combines pending invalidations. A click, timer or page change after
/// the hover widens the dirty rectangle and must take the normal render path.
fn sidebar_only(update: RECT, rc: RECT, dpi: i32, still: Option<(i32,i32,i32)>) -> bool {
    still == Some((rc.right, rc.bottom, dpi)) && update.left == 0 && update.top == 0
        && update.right == SIDE * dpi / 96 && update.right < rc.right && update.bottom == rc.bottom
}

unsafe fn paint_sidebar(hwnd: HWND, dc: HDC, rc: RECT, update: RECT) -> bool {
    let dpi = APP.with_borrow(|a| a.dpi);
    if !sidebar_only(update, rc, dpi, STILL.get()) { return false; }
    let Some((bmp, _, _)) = SURFACE.get().filter(|&(b,w,h)| !b.is_null() && (w,h) == (rc.right,rc.bottom)) else { return false; };
    unsafe {
        let mem = CreateCompatibleDC(dc);
        if mem.is_null() { return false; }
        let old = SelectObject(mem, bmp);
        if old.is_null() { DeleteDC(mem); return false; }
        // Restrict both the cached backdrop copy and DirectWrite's BindDC.
        if IntersectClipRect(mem, 0, 0, update.right, update.bottom) <= 1 {
            SelectObject(mem, old);
            DeleteDC(mem);
            return false;
        }
        let t = theme();
        glass::backdrop(mem, rc.right, rc.bottom, &t, dpi);
        let searching = !GetDlgItem(hwnd, sidebar::NAV_SEARCH).is_null();
        APP.with_borrow(|a| {
            let mut ink = Ink::new(update, 1.0);
            sidebar::paint(mem, a, &t, rc.bottom, searching, &mut ink);
            ink.flush(mem, update, a);
        });
        let copied = BitBlt(dc, 0, 0, update.right, update.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteDC(mem);
        copied != 0
    }
}

/// Complete the first frame in our regular backbuffer before changing the live window.
pub(crate) unsafe fn prepare_large(hwnd: HWND, rc: RECT, zoomed: bool) {
    STILL.set(None);
    NAV_DIRTY.set(false);
    unsafe {
        let dc = GetDC(hwnd);
        if !dc.is_null() && rc.right>0 && rc.bottom>0 {
            let (hz,_)=render(hwnd,dc,rc,zoomed,false);
            READY.set(Some((rc.right,rc.bottom,hz)));
        }
        if !dc.is_null() { ReleaseDC(hwnd,dc); }
    }
}

pub(crate) unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc);
        let nav_dirty = NAV_DIRTY.replace(false);
        if rc.right <= 0 || rc.bottom <= 0 || IsIconic(hwnd) != 0 {
            STILL.set(None);
            EndPaint(hwnd, &ps);
            frame::set_animating(hwnd, 60, false);
            return;
        }
        if nav_dirty && paint_sidebar(hwnd, dc, rc, ps.rcPaint) {
            EndPaint(hwnd, &ps);
            return;
        }
        STILL.set(None);
        let ready = READY.take().filter(|&(w,h,_)| (w,h)==(rc.right,rc.bottom));
        let (hz,pulse) = if let Some((_,_,hz))=ready {
            if let Some((bmp,w,h))=SURFACE.get().filter(|&(b,_,_)| !b.is_null()) {
                let mem = CreateCompatibleDC(dc);
                let old = SelectObject(mem,bmp);
                BitBlt(dc,0,0,w,h,mem,0,0,SRCCOPY);
                SelectObject(mem,old);
                DeleteDC(mem);
            } else {
                shape(dc,rc,theme().bg,0);
            }
            (hz,false)
        } else {
            render(hwnd,dc,rc,IsZoomed(hwnd)!=0,true)
        };
        EndPaint(hwnd, &ps);
        let moving = pulse || fx::FX.with_borrow(|f| f.moving());
        frame::set_animating(hwnd, hz, moving);
        if !moving {
            fx::FX.with_borrow_mut(|f| f.idle());
            APP.with_borrow(|a| {
                if a.pick.is_none() && a.drag.is_none() && a.arr.is_none() && a.thumb.is_none() {
                    STILL.set(Some((rc.right,rc.bottom,a.dpi)));
                }
            });
        }
    }
}

unsafe fn render(hwnd: HWND, dc: HDC, rc: RECT, zoomed: bool, present: bool) -> (u32,bool) {
    unsafe {
        refresh_fonts();
        let (cw, ch) = (rc.right, rc.bottom);
        let mem = CreateCompatibleDC(dc);
        let bmp = SURFACE.with(|c| match c.get() {
            Some((bmp, w, h)) if !bmp.is_null() && (w, h) == (cw, ch) => bmp,
            _ => {
                if let Some((old, ..)) = c.get() {
                    DeleteObject(old as _);
                }
                let bmp = glass::dib(dc, cw.max(1), ch.max(1)).map_or(null_mut(), |b| b.0);
                c.set(Some((bmp, cw, ch)));
                bmp
            }
        });
        if bmp.is_null() {
            if present { shape(dc,rc,theme().bg,0); }
            DeleteDC(mem);
            return (60,false);
        }
        let old = SelectObject(mem, bmp);
        let t = theme();
        let hz = frame::display_refresh_hz(hwnd);
        fx::FX.with_borrow_mut(|f| f.begin(hz));
        let searching = !GetDlgItem(hwnd, sidebar::NAV_SEARCH).is_null();
        APP.with_borrow(|a| {
            let p = |v: i32| v * a.dpi / 96;
            glass::backdrop(mem, cw, ch, &t, a.dpi);
            let view = RECT { left: p(SIDE) + 1, top: p(HEAD), right: cw, bottom: ch };
            let target = a.scroll.min(view_max(a, cw, ch));
            let (scroll, come) = fx::FX.with_borrow_mut(|f| (f.scroll(p(target)), fx::ease_out(f.appear())));
            // the view comes in a little from below; no highlight while the rows move under the pointer
            let hover = a.hover.filter(|_| scroll == p(target));
            let scroll = scroll - ((1.0 - come) * p(14) as f32) as i32;
            let mut ink = Ink::new(view, come);
            let saved = SaveDC(mem);
            IntersectClipRect(mem, view.left, view.top, view.right, view.bottom);
            if a.home {
                overview::paint(mem, a, &t, cw, ch, scroll, &mut ink);
            } else if a.page == SECURITY_PAGE && security::is_home() {
                security::paint_home(mem, a, &t, cw, ch, scroll);
            } else {
                paint_rows(mem, a, t, view, scroll, hover, &mut ink);
            }
            RestoreDC(mem, saved);
            glass::fade(mem, view, 1.0 - come);
            (ink.clip, ink.alpha) = (rc, 1.0);
            paint_header(mem, a, &t, cw, &mut ink);
            sidebar::paint(mem, a, &t, ch, searching, &mut ink);
            if let Some(r) = chrome::thumb_rect(a, cw, ch) {
                let k = if a.thumb.is_some() { 0.5 } else { 0.25 };
                glass::with_canvas(mem, |g| glass::fill_rounded_on(g, r, t.fg, k, if t.square { 0 } else { r.right - r.left }));
            }
            chrome::paint_buttons(mem, a, &t, cw, zoomed, &mut ink);
            ink.flush(mem, rc, a);
            paint_bar(mem, a, &t, cw, ch);
            paint_pick(mem, a, &t, cw, ch);
        });
        let pulse=mini::flash(mem,rc);
        if present { BitBlt(dc,0,0,cw,ch,mem,0,0,SRCCOPY); }
        SelectObject(mem,old);
        DeleteDC(mem);
        (hz,pulse)
    }
}

/// The strip above the page: its title and, under it, what the page is about (the names of its sections).
unsafe fn paint_header(mem: HDC, a: &App, t: &Theme, cw: i32, ink: &mut Ink) {
    let p = |v: i32| v * a.dpi / 96;
    let rd = |v: i32| if t.square { 0 } else { p(v) };
    let (mut l, r) = col(cw, a.dpi);
    let mut right = r;
    let Some(pg) = a.pages.get(a.page) else { return };
    unsafe {
        if show_back(a) {
            let (b, lit) = (back_rect(cw, a.dpi), fx::FX.with_borrow_mut(|f| f.back()));
            glass::with_canvas(mem, |g| glass::field(g, b, t, rd(36), lit));
            ink.icon(13.0, "\u{E72B}", b, t.fg, DT_CENTER);
            l = b.right + p(12);
        }
        if !a.home && a.page == APPS_PAGE {
            let (box_r, ed) = search_rect(cw, a.dpi);
            right = box_r.left - p(12);
            glass::with_canvas(mem, |g| {
                glass::field(g, box_r, t, rd(16), 0.0);
                glass::fill_rounded_on(g, inset(box_r, 1), t.card, 1.0, rd(16) - 2); // the solid colour of the edit control in it
            });
            ink.icon(14.0, "\u{E721}", RECT { right: ed.left, ..box_r }, t.dim, DT_CENTER);
        }
        let (name, sub) = if a.home {
            (overview::title().to_string(), overview::subtitle())
        } else if a.page == SECURITY_PAGE && security::is_home() {
            (pg.title.clone(), security::subtitle().to_string())
        } else {
            let heads: Vec<&str> = pg.rows.iter().filter_map(|r| if let Row::Header(s) = r { Some(s.as_str()) } else { None }).filter(|s| *s != pg.title).collect();
            (if a.page == SECURITY_PAGE { security::page_title() } else { pg.title.clone() }, heads.join(" • "))
        };
        if winrust_common::style::atmos::current().is_some() && winrust_common::style::atmos::config().scenery && (a.home || a.page != APPS_PAGE) {
            let title_width = text_width(mem, a.fonts[1], &name);
            if let Some(art) = landscape(cw, a.dpi, l, right, title_width) {
                winrust_common::style::atmos::scene(mem, art.left, art.top, art.right - art.left, art.bottom - art.top);
                right = right.min(art.left - p(12));
            }
        }
        // the title ends before the caption buttons, the line under it runs below them
        ink.bold(25.0, &name, RECT { left: l, top: p(18), right: right.min(chrome::title_right(cw, a.dpi)), bottom: p(56) }, t.fg, DT_LEFT);
        ink.body(13.5, &sub, RECT { left: l, top: p(56), right, bottom: p(78) }, t.dim, DT_LEFT);
    }
}

/// The content column determines whether the illustration fits. Anchor the
/// actual bitmap to the client edge, below the caption buttons on all widths.
fn landscape(cw: i32, dpi: i32, left: i32, column_end: i32, title: i32) -> Option<RECT> {
    let p = |v: i32| v * dpi / 96;
    let available = column_end - left - title.max(p(226)) - p(16);
    let width = available.min(p(61) * 120 / 44);
    if width < p(120) { return None; }
    let height = (width * 44 + 60) / 120;
    let bottom = p(HEAD) - 1;
    Some(RECT { left: cw - width, top: bottom - height, right: cw, bottom })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_hover_falls_back_on_page_damage_resize_animation_or_dpi_change() {
        let rc = RECT { left: 0, top: 0, right: 1280, bottom: 900 };
        let side = RECT { right: SIDE * 144 / 96, ..rc };
        let still = Some((1280, 900, 144));
        assert!(sidebar_only(side, rc, 144, still));
        assert!(!sidebar_only(rc, rc, 144, still));
        assert!(!sidebar_only(RECT { right: side.right + 1, ..side }, rc, 144, still));
        assert!(!sidebar_only(side, RECT { right: 1400, ..rc }, 144, still));
        assert!(!sidebar_only(side, rc, 144, None));
        assert!(!sidebar_only(side, rc, 120, still));
    }

    #[test]
    fn art_reaches_the_client_edge_without_stretching_or_covering_the_caption() {
        for dpi in [96, 110, 120, 144, 168, 192, 240] {
            for cw in [680, 800, 1024, 1153, 1400, 1920, 3440].map(|w| w * dpi / 96) {
                let (l, r) = col(cw, dpi);
                let title = 220 * dpi / 96;
                let art = landscape(cw, dpi, l, r, title).unwrap();
                assert_eq!(art.right, cw);
                assert_eq!(art.bottom, HEAD * dpi / 96 - 1);
                assert!(art.top >= 37 * dpi / 96);
                let error = (art.right - art.left) * 44 - (art.bottom - art.top) * 120;
                assert!(error.abs() <= 60); // at most half a device pixel in height
                assert!(art.left >= l + title + 16 * dpi / 96);
                assert!(landscape(cw, dpi, l, r, r - l).is_none());
            }
        }
    }

    #[test]
    fn narrow_header_keeps_the_back_button_and_translated_title_first() {
        for dpi in [96, 120, 144, 192, 240] {
            let p = |v: i32| v * dpi / 96;
            let cw = p(680);
            let (l, r) = col(cw, dpi);
            let limit = r - l - p(16) - p(120);
            assert!(landscape(cw, dpi, l, r, limit).is_some());
            assert!(landscape(cw, dpi, l, r, limit + 1).is_none());
            assert!(landscape(cw, dpi, back_rect(cw, dpi).right + p(12), r, p(220)).is_none());
        }
    }
}
