//! Inline per-application mixer. Keep the existing Quick HWND, anchor and theme.
use super::*;
mod worker;
mod view;
use worker::{Command, Row, Link};
use view::{hit, capacity, bounds};
pub(super) use view::paint;

const READY: u32 = WM_APP + 0x3791;
const RETRY: u32 = READY + 1;
const FRAME: usize = 912;
const REFRESH: usize = 913;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit { Back, Legacy, Next, Prev, Mute(usize), Slider(usize) }

#[derive(Default)]
struct Page {
    link: Option<Link>,
    rows: Vec<Row>,
    waiting: bool,
    failed: bool,
    serial: u64,
    hot: Option<Hit>,
    drag: Option<usize>,
    drag_bounds: (i32, i32),
    pending: bool,
    retry: bool,
    scroll: usize,
    focus: Option<usize>,
}

thread_local! { static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) }; }

pub(super) fn active() -> bool { PAGE.with_borrow(Option::is_some) }
pub(super) fn dismiss() {
    if let Some(mut page) = PAGE.take() { page.flush(); }
}

pub(super) unsafe fn open_page() {
    let hw = FH.get();
    if hw.is_null() || FLY.get() != Some(Kind::Quick) || active() { return; }
    OVER.set(None);
    let mut page = Page { link: worker::connect(hw), ..Page::default() };
    page.refresh();
    PAGE.set(Some(page));
    SetTimer(hw, REFRESH, 1800, None);
    InvalidateRect(hw, null(), 0);
}

impl Page {
    fn send(&self, command: Command) -> bool {
        self.link.as_ref().is_some_and(|l| l.tx.send(command).is_ok())
    }
    fn refresh(&mut self) {
        if self.waiting || self.drag.is_some() { return; }
        self.retry = false;
        self.waiting = self.send(Command::Refresh(self.serial));
        self.failed = !self.waiting;
    }
    fn receive(&mut self, count: usize) -> bool {
        let Some(link) = &self.link else { return false };
        let Ok((serial, result)) = link.rx.try_recv() else { return false };
        self.waiting = false;
        if serial != self.serial || self.drag.is_some() {
            if self.retry { self.refresh(); }
            return false;
        }
        let failed = result.is_none();
        let rows = result.unwrap_or_default();
        if self.rows == rows && self.failed == failed && !rows.is_empty() { return false; }
        self.scroll = self.scroll.min(rows.len().saturating_sub(count));
        self.focus = self.focus.and_then(|i| self.rows.get(i))
            .and_then(|old| rows.iter().position(|row| row.id == old.id))
            .filter(|&i| (self.scroll..self.scroll + count).contains(&i));
        self.failed = failed;
        self.rows = rows;
        self.hot = None;
        true
    }
    fn write(&mut self, command: Command) {
        self.serial = self.serial.wrapping_add(1);
        if !PREVIEW.load(Relaxed) { self.failed = !self.send(command); }
    }
    fn mute(&mut self, i: usize) {
        let row = &mut self.rows[i];
        row.muted = !row.muted;
        let command = Command::Mute(row.id.clone(), row.muted);
        self.write(command);
    }
    fn flush(&mut self) {
        if !std::mem::take(&mut self.pending) { return; }
        if let Some(i) = self.drag {
            let r = &self.rows[i];
            self.write(Command::Level(r.id.clone(), r.level));
        }
    }
    unsafe fn point(&mut self, hw: HWND, x: i32, release: bool) {
        let Some(i) = self.drag else { return };
        let (l, r) = self.drag_bounds;
        let value = ((x-l) as f32 / (r-l).max(1) as f32).clamp(0.,1.);
        if self.rows[i].level == value { return; }
        self.rows[i].level = value;
        if !release && !self.pending { winrust_common::frames::next(hw, FRAME); }
        self.pending = true;
    }
    fn scroll_by(&mut self, n: isize, count: usize) {
        self.scroll = self.scroll.saturating_add_signed(n).min(self.rows.len().saturating_sub(count));
        self.hot = None;
        self.focus = None;
    }
    fn key(&mut self, key: u16, count: usize) {
        if self.rows.is_empty() || self.drag.is_some() { return; }
        let i = self.focus.unwrap_or(self.scroll);
        let next = match key {
            VK_UP if self.focus.is_some() => i.saturating_sub(1),
            VK_DOWN | VK_TAB if self.focus.is_some() => (i+1).min(self.rows.len()-1),
            VK_LEFT | VK_RIGHT if self.focus.is_some() => {
                let r = &mut self.rows[i];
                r.level = (r.level + if key==VK_LEFT { -0.02 } else { 0.02 }).clamp(0.,1.);
                let command = Command::Level(r.id.clone(), r.level);
                self.write(command);
                i
            }
            VK_SPACE | VK_RETURN if self.focus.is_some() => { self.mute(i); i }
            VK_UP | VK_DOWN | VK_TAB => i,
            _ => return,
        };
        self.focus = Some(next);
        self.scroll = self.scroll.min(next).max((next+1).saturating_sub(count));
    }
}

pub(super) unsafe fn handle(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    if !active() {
        return msg == WM_TIMER && matches!(wp, FRAME | REFRESH);
    }
    if !matches!(msg, WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED
        | WM_MOUSEWHEEL | WM_KEYDOWN | WM_CHAR | WM_RBUTTONUP | WM_MBUTTONUP | READY | RETRY | WM_TIMER) { return false; }
    if msg == WM_TIMER && !matches!(wp, FRAME | REFRESH) { return wp == 1; }
    if msg == WM_MOUSEMOVE && PAGE.with_borrow_mut(|slot| {
        let Some(p) = slot.as_mut().filter(|p| p.drag.is_some()) else { return false; };
        p.point(hw, lp as i16 as i32, false);
        true
    }) { return true; }
    if msg == WM_MOUSELEAVE { row_hover::leave(hw); }
    let (w,h) = size(Kind::Quick);
    let count = capacity(h);
    let (x,y) = (lp as i16 as i32, (lp>>16) as i16 as i32);
    let mut exit = None;
    let mut capture = None;
    let redraw = PAGE.with_borrow_mut(|slot| {
        let Some(p) = slot else { return false };
        match msg {
            READY => return p.receive(count),
            RETRY => { p.retry = true; p.refresh(); return false; }
            WM_TIMER if wp==REFRESH => { p.refresh(); return false; }
            WM_TIMER => { KillTimer(hw,FRAME); if !p.pending { return false; } p.flush(); }
            WM_MOUSELEAVE => { p.hot = None; }
            WM_MOUSEMOVE => {
                row_hover::track(hw);
                let hit = hit(p,w,h,x,y);
                if p.hot == hit { return false; }
                p.hot = hit;
            }
            WM_LBUTTONDOWN => match hit(p,w,h,x,y) {
                Some(Hit::Slider(i)) => {
                    p.drag = Some(i); p.focus = Some(i);
                    p.drag_bounds = bounds(w);
                    p.point(hw,x,false);
                    capture = Some(true);
                }
                Some(Hit::Mute(i)) => { p.mute(i); p.focus = Some(i); }
                Some(Hit::Next) => p.scroll_by(count as isize,count),
                Some(Hit::Prev) => p.scroll_by(-(count as isize),count),
                Some(a) => exit = Some(a),
                None => return false,
            },
            WM_CAPTURECHANGED | WM_LBUTTONUP => {
                if p.drag.is_none() { return false; }
                if msg == WM_LBUTTONUP { p.point(hw,x,true); capture=Some(false); }
                p.flush(); p.drag=None;
                if p.retry { p.refresh(); }
            }
            WM_MOUSEWHEEL if p.drag.is_none() => p.scroll_by(-((wp>>16) as i16).signum() as isize,count),
            WM_KEYDOWN if wp as u16 == VK_ESCAPE => exit=Some(Hit::Back),
            WM_KEYDOWN if matches!(wp as u16, VK_SPACE | VK_RETURN) && lp & (1 << 30) != 0 => return false,
            WM_KEYDOWN => p.key(wp as u16,count),
            _ => return false,
        }
        true
    });
    if let Some(a) = exit {
        dismiss();
        KillTimer(hw, REFRESH); KillTimer(hw, FRAME);
        if a == Hit::Legacy && !PREVIEW.load(Relaxed) { close_now(); open_mixer(); return true; }
        OVER.set(None);
    }
    if capture == Some(true) {
        SetCapture(hw);
        if GetCapture() != hw {
            PAGE.with_borrow_mut(|page| if let Some(p) = page { p.flush(); p.drag = None; });
        }
    }
    if (capture == Some(false) || exit.is_some()) && GetCapture()==hw { ReleaseCapture(); }
    if redraw && !(msg == WM_TIMER && wp == FRAME && view::drag_frame(hw, w, h)) {
        InvalidateRect(hw,null(),0);
    }
    true
}


#[cfg(test)]
mod tests {
    use super::*;
    fn row(pid: u32) -> Row {
        Row { id: worker::Target { device: "test".into(), pid }, name: pid.to_string(), level: 0.6, muted: false }
    }
    #[test]
    fn require_selection_before_muting_or_changing_volume() {
        let mut p = Page { rows: vec![row(0)], ..Page::default() };
        for key in [VK_SPACE, VK_RETURN, VK_LEFT, VK_RIGHT] { p.key(key, 1); }
        assert!(p.rows[0] == row(0) && p.serial == 0);
    }
    #[test]
    fn clamp_scroll_and_hide_offscreen_focus_after_refresh() {
        use std::sync::mpsc::channel;
        let (sender, rx) = channel();
        let (tx, _) = channel();
        let mut p = Page { rows: (0..5).map(row).collect(), link: Some(Link { tx, rx }), ..Page::default() };
        p.scroll_by(9,2);
        p.key(VK_TAB,2);
        assert_eq!(p.focus, Some(3));
        sender.send((0, Some(vec![row(3), row(2), row(1)]))).unwrap();
        assert!(p.receive(2));
        assert_eq!((p.scroll,p.focus), (1,None));
        p.scroll_by(-10,2);
        assert_eq!(p.scroll,0);
    }
    #[test]
    fn drop_stale_reads_and_keep_pointer_target_while_dragging() {
        use std::sync::mpsc::channel;
        let (sender, rx) = channel();
        let (tx, _) = channel();
        let mut p = Page { rows: vec![row(1)], serial: 7, link: Some(Link { tx, rx }), ..Page::default() };
        sender.send((6, Some(vec![row(2)]))).unwrap();
        assert!(!p.receive(1));
        p.drag = Some(0);
        sender.send((7, Some(vec![]))).unwrap();
        assert!(!p.receive(1));
        assert!(p.rows[0] == row(1));
    }
}
