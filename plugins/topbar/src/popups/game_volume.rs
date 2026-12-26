//! Volume keys over a composited fullscreen window. Never activate the popup,
//! touch the game's input, or unhide the taskbar to display a level.
use super::*;

const STEP: usize = 1;
const PREVIEW: usize = 2;
const HOLD: u64 = 1080;
const END: u64 = 1220;
const RISE: u64 = 86;

#[derive(Clone, Copy)]
struct Pulse {
    time: u64,
    alpha: u8,
    from: f32,
    to: f32,
    motion: bool,
}

impl Pulse {
    fn sample(self, now: u64) -> (u8, f32) {
        let age = now.saturating_sub(self.time);
        if age >= END { return (0, self.to); }
        if !self.motion { return (255, self.to); }
        let t = (age as f32 / RISE as f32).min(1.0);
        let rise = 1.0 - (1.0 - t).powi(3);
        let f = age.saturating_sub(HOLD) as f32 / (END - HOLD) as f32;
        let alpha = (self.alpha as f32 + (255 - self.alpha) as f32 * rise) * (1.0 - f*f*(3.0-2.0*f));
        (alpha.round() as u8, self.from + (self.to - self.from) * rise)
    }

    fn restart(prev: Option<Self>, now: u64, old: i32, new: i32, motion: bool) -> Self {
        let (alpha, from) = prev.filter(|p| now.saturating_sub(p.time) < END)
            .map_or((0, old as f32), |p| p.sample(now));
        Self { time: now, alpha, from, to: new as f32, motion }
    }
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static PULSE: Cell<Option<Pulse>> = const { Cell::new(None) };
    static LEVEL: Cell<(i32,bool)> = const { Cell::new((0,false)) };
}

fn allowed(state: i32, island_visible: bool, confirmed_window: bool) -> bool {
    use windows_sys::Win32::UI::Shell::{QUNS_BUSY, QUNS_ACCEPTS_NOTIFICATIONS};
    // With no Explorer, the elevated shell can receive S_OK + 0 for a game
    // reported as QUNS_BUSY to a regular process. In that case require both
    // WinRust's fullscreen detection and a framed, screen-filling window.
    !island_visible && (matches!(state, QUNS_BUSY | QUNS_ACCEPTS_NOTIFICATIONS)
        || (state == 0 && confirmed_window))
}

pub(crate) unsafe fn show(old: (i32, bool)) -> bool {
    let (result, handled) = check(old);
    // The foreground may be in transition when a hardware key arrives. Retry
    // once after the key dispatch, without changing the level or raising the bar.
    let bar = BAR.load(Relaxed) as HWND;
    if !bar.is_null() {
        KillTimer(bar, RETRY);
        if FULLSCREEN.load(Relaxed) && matches!(result, 1..=4 | 7 | 8 | 9) {
            SetTimer(bar, RETRY, 68, None);
        }
    }
    handled
}

pub(crate) const RETRY: usize = 0x6841;

/// Result codes are for an explicit, read-only smoke check in the real bar.
/// The boolean says whether the regular desktop indicator must stand down.
pub(crate) unsafe fn check(old: (i32, bool)) -> (i32,bool) {
    let fg = GetForegroundWindow();
    if fg.is_null() || IsIconic(fg) != 0 || IsWindowVisible(fg)==0 { return (1,false); }
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 { return (2,false); }
    let style = GetWindowLongW(fg,GWL_STYLE) as u32;
    if !crate::fullscreen::window_covers_monitor(fg, mi.rcMonitor, style, IsZoomed(fg)!=0) {
        return (3,false);
    }
    let mut q = 0;
    if windows_sys::Win32::UI::Shell::SHQueryUserNotificationState(&mut q) < 0 { return (4,false); }
    if !FULLSCREEN.load(Relaxed) && q != windows_sys::Win32::UI::Shell::QUNS_BUSY { return (5,false); }
    let island = crate::island::alerting() && opt(Opt::IslandFullscreen) != 0;
    let windowed = FULLSCREEN.load(Relaxed) && style & WS_CAPTION == WS_CAPTION;
    if !allowed(q,island,windowed) { return (if island { 6 } else { 20+q },true); }
    if GetForegroundWindow() != fg { return (7,true); }
    let level = VOL.get();
    if level.0 < 0 { return (8,true); }
    display(mi.rcMonitor, old, level);
    let hw = WINDOW.get();
    if hw.is_null() { return (9,true); }
    if IsWindowVisible(hw)==0 { return (10,true); }
    (100,true)
}

pub(crate) unsafe fn init() {
    if !WINDOW.get().is_null() { return; }
    let hi = GetModuleHandleW(null());
    let class = wide("topbar_volume");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class.as_ptr(), ..zeroed() });
    let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
    let hw = CreateWindowExW(ex,class.as_ptr(),null(),WS_POPUP,0,0,1,1,null_mut(),null_mut(),hi,null());
    WINDOW.set(hw);
}

unsafe fn display(m: RECT, old: (i32,bool), new: (i32,bool)) {
    if new.0 < 0 { return; }
    let (w,h) = (sc(204),sc(52));
    let (x,y) = (m.left+(m.right-m.left-w)/2, m.bottom-sc(48)-h);
    init();
    let hw = WINDOW.get();
    if hw.is_null() { return; }
    let now = now_ms();
    let level = |v: (i32,bool)| if v.1 { 0 } else { v.0.clamp(0,100) };
    let animate = opt(Opt::GameVolumeMotion) == 1 || winrust_common::motion::enabled();
    let pulse = Pulse::restart(PULSE.get(), now, level(old), level(new), animate);
    PULSE.set(Some(pulse));
    LEVEL.set((pulse.from.round() as i32,new.1));
    let mut rect: RECT = zeroed();
    GetWindowRect(hw,&mut rect);
    if IsWindowVisible(hw)==0 || rect.left != x || rect.top != y || rect.right-x != w || rect.bottom-y != h {
        let region = CreateRoundRectRgn(0,0,w+1,h+1,rr(16),rr(16));
        if SetWindowRgn(hw,region,0)==0 { DeleteObject(region); }
        SetLayeredWindowAttributes(hw,0,pulse.sample(now).0,LWA_ALPHA);
        SetWindowPos(hw,HWND_TOPMOST,x,y,w,h,SWP_NOACTIVATE|SWP_SHOWWINDOW);
    }
    step(hw);
    InvalidateRect(hw,null(),0);
}

unsafe fn step(hw: HWND) {
    KillTimer(hw, STEP);
    let Some(p) = PULSE.get() else { return };
    let now = now_ms();
    let age = now.saturating_sub(p.time);
    if age >= END {
        PULSE.set(None);
        ShowWindow(hw,SW_HIDE);
        if crate::fly::PREVIEW.load(Relaxed) { PostQuitMessage(0); }
        return;
    }
    let (alpha, v) = p.sample(now);
    let next = (v.round() as i32, LEVEL.get().1);
    if LEVEL.replace(next) != next { InvalidateRect(hw,null(),0); }
    SetLayeredWindowAttributes(hw,0,alpha,LWA_ALPHA);
    if p.motion && !(RISE..HOLD).contains(&age) {
        winrust_common::frames::next(hw,STEP);
    } else {
        let end = if p.motion { HOLD } else { END };
        SetTimer(hw,STEP,(end-age) as u32,None);
    }
}

unsafe extern "system" fn proc(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => return 1,
        WM_TIMER if wp==STEP => step(hw),
        WM_TIMER if wp==PREVIEW && crate::fly::PREVIEW.load(Relaxed) => {
            KillTimer(hw,PREVIEW);
            display(preview_rect(),(30,false),(76,false));
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hw,&mut ps);
            let mut r: RECT = zeroed();
            GetClientRect(hw,&mut r);
            vol_osd::paint_solid(dc,r,LEVEL.get());
            EndPaint(hw,&ps);
        }
        WM_NCDESTROY => { WINDOW.set(null_mut()); PULSE.set(None); return DefWindowProcW(hw,msg,wp,lp); }
        _ => return DefWindowProcW(hw,msg,wp,lp),
    }
    0
}

fn preview_rect() -> RECT {
    let [left,top,right,bottom] = crate::barmon::rect();
    RECT { left,top,right,bottom }
}

pub(crate) unsafe fn preview() {
    display(preview_rect(),(20,false),(30,false));
    if WINDOW.get().is_null() { PostQuitMessage(1); } else { SetTimer(WINDOW.get(),PREVIEW,410,None); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn borderless_game_only_when_not_already_shown() {
        assert!(allowed(2,false,false) && allowed(5,false,false));
        assert!(!allowed(2,true,false));
        assert!(allowed(0,false,true));
        assert!(!allowed(0,true,true) && !allowed(0,false,false));
        for n in [1,3,4,6,7] { assert!(!allowed(n,false,true)); }
    }
    #[test]
    fn repeats_continue_from_current_frame_even_during_fade() {
        let p = Pulse::restart(None,0,30,34,true);
        for at in [17,80,400,1140] {
            let next = Pulse::restart(Some(p),at,34,38,true);
            assert_eq!(next.sample(at),p.sample(at));
            assert_eq!(next.sample(at+RISE),(255,38.0));
            assert_eq!(next.sample(at+END),(0,38.0));
        }
    }
    #[test]
    fn reduced_motion_still_hides_on_time() {
        let p = Pulse::restart(None,50,45,0,false);
        assert_eq!(p.sample(50),(255,0.0));
        assert_eq!(p.sample(50+END),(0,0.0));
    }
}
