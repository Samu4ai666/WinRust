//! topbar: the Alt+Tab grid.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;
mod transition;


thread_local! {
    pub(super) static SWWND: Cell<HWND> = const { Cell::new(null_mut()) }; // the Alt+Tab switcher
    pub(super) static SW: RefCell<(Vec<HWND>, usize)> = const { RefCell::new((Vec::new(), 0)) }; // its windows (z-order) and selection
    static ORIGIN: Cell<HWND> = const { Cell::new(null_mut()) };
    pub(super) static SW_MON: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) }; // the monitor it is shown on
    pub(super) static SW_CARDS: RefCell<(Vec<RECT>, Vec<Option<thumbs::Thumbnail>>)> = const { RefCell::new((Vec::new(), Vec::new())) }; // card rects, DWM previews
    static SW_X: Cell<Option<usize>> = const { Cell::new(None) };
    pub(super) static SW_HOVER: Cell<Option<usize>> = const { Cell::new(None) };
    pub(super) static SW_CLOSE_PRESS: Cell<Option<HWND>> = const { Cell::new(None) };
    // where the pointer was when the cards were laid out: a window appearing under a still pointer gets a WM_MOUSEMOVE,
    // which must not pick the card under it (#183, #116); None once the pointer really moved
    pub(super) static SW_PT: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    // a game's cursor clip when the switcher opened, and its window: put back on close when we return to it
    pub(super) static SW_CLIP: Cell<Option<(RECT, HWND)>> = const { Cell::new(None) };
}

/// Keep windows on the listed foreground window's monitor, falling back to the pointer
/// only for an unlisted foreground. An unknown monitor leaves the list empty.
fn per_monitor<W: Copy + PartialEq, M: Copy + PartialEq>(
    wins: &mut Vec<W>, foreground: Option<W>, monitor_of: impl Fn(W) -> Option<M>, pointer: impl FnOnce() -> Option<M>, on: bool,
) -> Option<M> {
    if !on { return None; }
    let target = match foreground.filter(|f| wins.contains(f)) {
        Some(f) => monitor_of(f),
        None => pointer(),
    };
    if let Some(m) = target {
        wins.retain(|&w| monitor_of(w) == Some(m));
    } else {
        wins.clear();
    }
    target
}

pub(super) unsafe fn alt_tab(back: bool) {
    let sw = SWWND.get();
    if IsWindowVisible(sw) == 0 {
        let mut v: Vec<HWND> = Vec::new();
        EnumWindows(Some(collect), &mut v as *mut _ as LPARAM); // z-order: the active window first, then the one before it
        let front = GetForegroundWindow(); // one snapshot: the order and the per-monitor pick must agree on the active window
        // per monitor: only the windows on the active window's monitor (the pointer's when the active window is not listed,
        // e.g. the desktop or the bar), shown on that monitor; one window or none too, never another monitor's. A minimized
        // window counts on the monitor of its restore rectangle (MonitorFromWindow uses it), where it comes back.
        let [ml, mt, mr, mb] = crate::barmon::rect();
        let mut mon = RECT { left: ml, top: mt, right: mr, bottom: mb };
        let known = |m: HMONITOR| Some(m).filter(|m| !m.is_null());
        let pointer = || {
            let mut p: POINT = zeroed();
            if GetCursorPos(&mut p) != 0 { known(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)) } else { known(crate::barmon::hmon()) }
        };
        let of = |w: HWND| known(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST));
        let target = per_monitor(&mut v, Some(front), of, pointer, i18n::style::alttab_per_monitor());
        if let Some(m) = target {
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(m, &mut mi) != 0 {
                mon = mi.rcMonitor;
            } else {
                v.clear(); // no rectangle to show it on: nothing, rather than another monitor's windows on the bar's one
            }
        }
        let n = v.len();
        if n == 0 {
            if GetAsyncKeyState(VK_MENU as i32) < 0 {
                keys(&[0xE8]); // the hook ate the Tab: a lone Alt release would open the active app's menu bar
            }
            return SWITCHING.store(false, Relaxed);
        }
        // Filtering preserves z-order within each tier. Only query topmost styles for
        // windows that made the grid, then move overlays behind normal windows (#549).
        let with_topmost: Vec<_> = v.iter().map(|&w| (w, GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0)).collect();
        v = alt_order::switcher_order(&with_topmost, Some(front));
        SW.set((v, if n == 1 { 0 } else if back { n - 1 } else { 1 }));
        SW_MON.set(mon);
        // a game in mouse-look clips the pointer to a pixel at its center and re-clips it while it keeps the focus, so the
        // pointer snaps back the moment it leaves the cards. Take the focus (as the system switcher does) so the game lets
        // the pointer go anywhere, and release the clip too in case it keeps it without the focus.
        let mut c: RECT = zeroed();
        let fg = GetForegroundWindow();
        ORIGIN.set(fg);
        SW_CLIP.set(None);
        if GetClipCursor(&mut c) != 0 && clipped(&c) {
            SW_CLIP.set(Some((c, fg)));
            ClipCursor(null());
            SetTimer(sw, SW_CLIP_TIMER, 10, None);
        }
        sw_layout(sw);
        outside_click::watch();
        // Own the foreground until the handoff, even when the cursor was not clipped.
        force_fg(sw);
    } else {
        let before = transition::targets();
        // Keyboard navigation takes ownership again even after a mouse pass.
        anchor_keyboard(cursor());
        SW.with_borrow_mut(|(v, i)| *i = if back { (*i + v.len() - 1) % v.len() } else { (*i + 1) % v.len() });
        transition::change(sw, before);
        return;
    }
    InvalidateRect(sw, null(), 0);
}

fn anchor_keyboard(at: (i32,i32)) {
    SW_HOVER.set(None);
    SW_X.set(None);
    SW_PT.set(Some(at));
}

/// Sizes the switcher for its windows (centered on its monitor) and puts the live previews on the cards.
pub(super) unsafe fn sw_layout(sw: HWND) {
    transition::reset(sw);
    anchor_keyboard(cursor());
    let mon = SW_MON.get();
    let (scr, sch) = (mon.right - mon.left, mon.bottom - mon.top);
    let pad = sc(thumbs::GAP) + sc(4);
    let wins = SW.with_borrow(|(v, _)| v.clone());
    let k = if opt(Opt::BigAltTab) != 0 { 5 } else { 3 }; // halves: bigger than the hover previews (#190)
    let (mut rects, tw, th) = thumbs::grid(wins.len(), scr * 9 / 10 - 2 * pad, sch * 8 / 10 - 2 * pad, sc(thumbs::CARD_W * k / 2), sc(thumbs::CARD_H * k / 2), sc(thumbs::GAP));
    rects.iter_mut().for_each(|r| *r = RECT { left: r.left + pad, top: r.top + pad, right: r.right + pad, bottom: r.bottom + pad });
    let (w, h) = (tw + 2 * pad, th + 2 * pad);
    SW_CARDS.with_borrow_mut(|(_, ids)| thumbs::unregister(sw, ids));
    SetWindowRgn(sw, CreateRoundRectRgn(0, 0, w + 1, h + 1, rr(18), rr(18)), 1);
    SetWindowPos(sw, HWND_TOPMOST, mon.left + (scr - w) / 2, mon.top + (sch - h) / 2, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let ids = thumbs::register(sw, &wins, &rects);
    SW_CARDS.set((rects, ids));
}

/// Request a normal close without activating the target. The app may cancel, so wait for its window to go away.
pub(super) unsafe fn alt_close(index: usize) {
    let w = SW.with_borrow(|(v, _)| v.get(index).copied());
    if let Some(w) = w {
        PostMessageW(w, WM_CLOSE, 0, 0);
    }
}

pub(super) unsafe fn sw_remove_window(w: HWND) {
    let empty = SW.with_borrow_mut(|(v, i)| {
        let index = v.iter().position(|&candidate| candidate == w)?;
        v.remove(index);
        *i = (*i - usize::from(index < *i)).min(v.len().saturating_sub(1));
        Some(v.is_empty())
    });
    if empty == Some(true) {
        alt_done(true);
        SWITCHING.store(false, Relaxed);
    } else if empty == Some(false) {
        sw_layout(SWWND.get());
        InvalidateRect(SWWND.get(), null(), 0);
    }
}

/// Ignore hidden helper windows (common with Qt / Chromium) but respect modal dialogs.
unsafe fn active_popup(w: HWND) -> HWND {
    let owner = GetAncestor(w, GA_ROOTOWNER);
    let popup = GetLastActivePopup(if IsWindowEnabled(w) == 0 { owner } else { w });
    if popup != w && !popup.is_null() && IsWindowVisible(popup) != 0
        && IsWindowEnabled(popup) != 0
        && GetWindowLongW(popup, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE == 0
        && GetAncestor(popup, GA_ROOTOWNER) == owner
    { popup } else { w }
}

/// Submit the foreground change here. Queuing it behind a busy app on the switch
/// worker would let the next Alt+Tab run against the previous foreground again.
unsafe fn switch_to_card(w: HWND) {
    let target = active_popup(w);
    if GetForegroundWindow() == target && IsIconic(target) == 0 { return; }
    let mut pid = 0;
    GetWindowThreadProcessId(target, &mut pid);
    if pid != 0 { AllowSetForegroundWindow(pid); }
    // Keep slow cross-thread restores off the bar thread. Windows preserves
    // WPF_RESTORETOMAXIMIZED, and the bar remembers windows it minimized itself.
    if IsIconic(w) != 0 { restore_card(w); }
    if target != w && IsIconic(target) != 0 { restore_card(target); }
    if SetForegroundWindow(target) == 0 {
        bring(target); // keep the existing worker fallback for a refused activation
    }
}

fn handoff<T>(target: Option<T>, activate: impl FnOnce(T), hide: impl FnOnce()) {
    if let Some(w) = target { activate(w); }
    hide();
}

/// Task View without Explorer: the Alt+Tab grid, opened or closed by the bar's button and by Win+Tab.
pub(super) unsafe fn toggle_task_grid() {
    if IsWindowVisible(SWWND.get()) != 0 {
        SWITCHING.store(false, Relaxed);
        alt_done(true);
    } else {
        SWITCHING.store(true, Relaxed);
        alt_tab(false);
    }
}

pub(super) unsafe fn alt_done(cancel: bool) {
    let sw = SWWND.get();
    transition::reset(sw);
    KillTimer(sw, SW_CLIP_TIMER);
    outside_click::unwatch();
    let previous = ORIGIN.take();
    let selected = SW.with_borrow(|(v, i)| v.get(*i).copied()).filter(|&w| IsWindowVisible(w) != 0);
    let target = if cancel || selected.is_none() {
        (GetForegroundWindow() == sw && IsWindowVisible(previous) != 0).then_some(previous)
    } else { selected };
    // Hiding the active popup first gives Windows a chance to reactivate the old app.
    handoff(target, |w| {
        if !cancel && w as isize != FS_WND.get() { FS_LEFT.set(now_ms()); }
        switch_to_card(w);
    }, || { ShowWindow(sw, SW_HIDE); });
    SW_HOVER.set(None);
    SW_CLOSE_PRESS.set(None);
    SW_CARDS.with_borrow_mut(|(r, ids)| {
        thumbs::unregister(sw, ids);
        r.clear();
    });
    SW.take();
    if let Some((c, fg)) = SW_CLIP.take() {
        if GetForegroundWindow() == fg { ClipCursor(&c); }
    }
}

pub(super) unsafe extern "system" fn sw_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = ((lp & 0xffff) as i16 as i32, (lp >> 16) as i16 as i32);
    let at = || SW_CARDS.with_borrow(|(r, _)| thumbs::card_at(r, x, y));
    let close_at = |k| SW_CARDS.with_borrow(|(r, _)| {
        let c = thumbs::close_rect(&r[k]);
        x >= c.left && x < c.right && y >= c.top && y < c.bottom
    });
    let close_shown = |k| SW_HOVER.get() == Some(k) || SW.with_borrow(|(_, i)| *i == k);
    match msg {
        WM_PAINT => SW.with_borrow(|(v, sel)| SW_CARDS.with_borrow(|(r, ids)| {
            thumbs::paint(hwnd, v, r, ids, |k| transition::level(k, *sel));
        })),
        frame_clock::MSG if frame_clock::accept(hwnd, wp) => transition::tick(hwnd),
        WM_TIMER if wp == transition::TIMER => transition::tick(hwnd),
        WM_DESTROY => transition::reset(hwnd),
        thumbs::CARD_ICON_READY => thumbs::take_exe_icons(),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
        WM_MOUSEMOVE => {
            if SW_PT.get().is_some_and(|p| nudged(p, cursor(), sc(10))) {
                return 0;
            }
            SW_PT.set(None);
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let hit = at();
            let before = transition::targets();
            SW_HOVER.set(hit);
            // Even when hovering does not pick a window, show which card can be closed.
            if let Some(k) = hit.filter(|_| opt(Opt::NoAltHover) == 0) {
                SW.with_borrow_mut(|(_, i)| *i = k);
            }
            SW_X.set(hit.filter(|&k| close_at(k)));
            transition::change(hwnd, before);
        }
        WM_MOUSELEAVE => {
            let before = transition::targets();
            SW_HOVER.set(None);
            SW_X.set(None);
            transition::change(hwnd, before);
        }
        WM_LBUTTONDOWN => {
            let hit = at().filter(|&k| close_at(k) && close_shown(k));
            SW_CLOSE_PRESS.set(hit.and_then(|k| SW.with_borrow(|(v, _)| v.get(k).copied())));
        }
        WM_LBUTTONUP => {
            let pressed = SW_CLOSE_PRESS.take();
            let Some(k) = at() else { return 0 };
            if let Some(w) = pressed {
                if close_at(k) && SW.with_borrow(|(v, _)| v.get(k) == Some(&w)) {
                    alt_close(k);
                }
            } else {
                SW.with_borrow_mut(|(_, i)| *i = k);
                SWITCHING.store(false, Relaxed);
                if GetAsyncKeyState(VK_MENU as i32) < 0 {
                    keys(&[0xE8]); // Alt is still down: its release must not open the menu bar of the app we switch to
                }
                alt_done(false);
            }
        }
        WM_MBUTTONUP => { if let Some(k) = at() { alt_close(k); } }
        WM_MOUSEWHEEL => alt_tab((wp >> 16) as i16 > 0),
        WM_TIMER if wp == SW_CLIP_TIMER => { ClipCursor(null()); }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests;
