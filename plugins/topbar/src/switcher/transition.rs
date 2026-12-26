//! Retarget the ring from its current colour. The actual choice is synchronous.
use super::*;

pub(super) const TIMER: usize = 0x84a;
const DURATION: u64 = 94;
type State = [f32;3]; // selected, hovered, close button
#[derive(Clone,Copy,PartialEq,Eq)]
pub(super) struct Targets([Option<usize>;3]);

impl Targets {
    fn for_card(self, k:usize) -> State {
        self.0.map(|v| if v == Some(k) { 1.0 } else { 0.0 })
    }
}
pub(super) fn targets() -> Targets {
    Targets([SW.with_borrow(|(_,i)| Some(*i)), SW_HOVER.get(), SW_X.get()])
}
struct Change { k:usize, from:State, to:State, start:u64 }
impl Change {
    fn at(&self, ms:u64) -> State {
        let p = (ms.saturating_sub(self.start) as f32 / DURATION as f32).min(1.0);
        // Fast response at the leading edge, gentle deceleration at the end.
        let t = p*(2.0-p);
        std::array::from_fn(|i| self.from[i] + (self.to[i]-self.from[i])*t)
    }
}
thread_local! {
    static FADES: RefCell<Vec<Change>> = const { RefCell::new(Vec::new()) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

fn retarget(v:&mut Vec<Change>, k:usize, old:State, to:State, ms:u64) {
    let from = if let Some(i) = v.iter().position(|f| f.k==k) {
        v.swap_remove(i).at(ms)
    } else { old };
    if from != to { v.push(Change { k, from, to, start:ms }); }
}

pub(super) unsafe fn level(k:usize, selected:usize) -> State {
    FADES.with_borrow(|v| v.iter().find(|f| f.k==k).map(|f| f.at(now_ms())))
        .unwrap_or_else(|| Targets([Some(selected), SW_HOVER.get(), SW_X.get()]).for_card(k))
}

unsafe fn dirty(hwnd:HWND, k:usize) {
    SW_CARDS.with_borrow(|(r,_)| {
        if let Some(rect) = r.get(k) { InvalidateRect(hwnd,rect,0); }
    });
}

pub(super) unsafe fn change(hwnd:HWND, before:Targets) {
    let after=targets();
    if after==before { return; }
    let ms=now_ms();
    let animate=winrust_common::motion::enabled();
    let [a,b,c]=before.0;
    let [d,e,f]=after.0;
    let ends=[a,b,c,d,e,f];
    FADES.with_borrow_mut(|v| {
        for (i,key) in ends.iter().enumerate() {
            let Some(k)=*key else {continue};
            if ends[..i].contains(key) { continue; }
            let (a,b)=(before.for_card(k),after.for_card(k));
            if a==b {continue;}
            if animate { retarget(v,k,a,b,ms); }
            dirty(hwnd,k);
        }
    });
    if !animate {
        FADES.with_borrow_mut(Vec::clear);
        stop(hwnd);
    } else if !RUNNING.replace(true) {
        anim::request_timer_resolution(true);
        if !frame_clock::start(hwnd) && SetTimer(hwnd,TIMER,10,None)==0 {
            FADES.with_borrow_mut(Vec::clear);
            stop(hwnd);
        }
    }
}

pub(super) unsafe fn tick(hwnd: HWND) {
    let ms=now_ms();
    let done=FADES.with_borrow_mut(|v| {
        v.retain(|f| {
            dirty(hwnd,f.k);
            ms.saturating_sub(f.start)<DURATION
        });
        v.is_empty()
    });
    if done { stop(hwnd); }
}

unsafe fn stop(hwnd:HWND) {
    if RUNNING.replace(false) {
        frame_clock::stop(hwnd);
        KillTimer(hwnd,TIMER);
        anim::request_timer_resolution(false);
    }
}
pub(super) unsafe fn reset(hwnd:HWND) {
    stop(hwnd);
    FADES.with_borrow_mut(Vec::clear);
    thumbs::release_grid();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_reversals_keep_the_current_colour_and_end_on_target() {
        let mut v=vec![];
        let (off,on)=([0.0;3],[1.0,0.0,0.0]);
        retarget(&mut v,1,off,on,100);
        let half=v[0].at(128);
        assert!(half[0]>0.0 && half[0]<1.0);
        retarget(&mut v,1,on,off,128);
        assert_eq!(v[0].at(128),half);
        assert_eq!(v[0].at(222),off);
        retarget(&mut v,1,off,on,222);
        assert_eq!(v.len(),1);
        assert_eq!(v[0].at(400),on);
    }

    #[test]
    fn hover_only_keeps_selection_and_key_input_clears_the_mouse() {
        let s=Targets([Some(2),Some(0),Some(0)]);
        assert_eq!(s.for_card(2),[1.0,0.0,0.0]);
        assert_eq!(s.for_card(0),[0.0,1.0,1.0]);
        SW_HOVER.set(Some(0));
        SW_X.set(Some(0));
        anchor_keyboard((225,315));
        assert_eq!(SW_HOVER.get(),None);
        assert_eq!(SW_X.get(),None);
        assert_eq!(SW_PT.take(),Some((225,315)));
    }
}
