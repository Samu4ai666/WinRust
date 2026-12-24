// A scoped frame clock for Start and the snap preview. WM_TIMER has a 10 ms floor.
// Only the UI thread touches HWND state. At most one wakeup per active window is queued.
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
pub const MSG: u32 = WM_APP + 0x3681;
static NEXT: AtomicUsize = AtomicUsize::new(1);
thread_local! { static ACTIVE:RefCell<HashMap<(usize,u32),(usize,Arc<AtomicBool>)>>=RefCell::new(HashMap::new()); }
pub const HOVER: u32 = MSG + 1;
pub fn start_hover(h: HWND) -> bool {
    start_kind(h, HOVER)
}
pub fn stop_hover(h: HWND) {
    ACTIVE.with_borrow_mut(|m| {
        m.remove(&(h as usize, HOVER));
    });
}
pub fn stop(h: HWND) {
    ACTIVE.with_borrow_mut(|m| {
        m.remove(&(h as usize, MSG));
    });
}
pub fn accept(h: HWND, id: usize) -> bool {
    accept_kind(h, id, MSG)
}
pub fn accept_kind(h: HWND, id: usize, msg: u32) -> bool {
    ACTIVE.with_borrow(|m| {
        m.get(&(h as usize, msg))
            .is_some_and(|(key, p)| *key == id && p.swap(false, Ordering::Relaxed))
    })
}
pub fn start(h: HWND) -> bool {
    start_kind(h, MSG)
}
fn start_kind(h: HWND, msg: u32) -> bool {
    let target = h as usize;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let flag = Arc::new(AtomicBool::new(false));
    let weak = Arc::downgrade(&flag);
    ACTIVE.with_borrow_mut(|m| {
        m.insert((target, msg), (id, flag));
    });
    let worker = std::thread::Builder::new().name("frame-wake".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_micros(6944));
            let Some(pending) = weak.upgrade() else { break };
            if !pending.swap(true, Ordering::Relaxed) && unsafe { PostMessageW(target as HWND, msg, id, 0) } == 0 {
                pending.store(false, Ordering::Relaxed);
            }
        }
    });
    if worker.is_err() {
        if msg == MSG {
            stop(h)
        } else {
            stop_hover(h)
        };
        return false;
    }
    true
}
