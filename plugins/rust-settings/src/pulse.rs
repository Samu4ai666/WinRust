use super::*;
use std::{cell::Cell,time::Instant};
pub(super) const PROP:&str="WinRust.Settings.Pulse.v1";
pub(super) const MESSAGE:u32=WM_APP+0x513;
pub(super) const TIMER:usize=905;
const PEAK:f32=26.;
const END:f32=200.;
thread_local! {
    static RUN:Cell<Option<(Instant,f32)>> = const {Cell::new(None)};
    static BUFFER:Cell<Option<(HBITMAP,i32,i32)>> = const {Cell::new(None)};
}
fn level(ms:f32,from:f32)->f32{
    let smooth=|x:f32| x*x*(3.-2.*x);
    if ms<50. {from+(PEAK-from)*smooth(ms/50.)}
    else if ms<END {PEAK*(1.-smooth((ms-50.)/(END-50.)))}
    else {0.}
}
fn current()->f32{RUN.get().map_or(0.,|(t,f)|level(t.elapsed().as_secs_f32()*1000.,f))}
pub(super) fn active()->bool{RUN.get().is_some()}
pub(super) fn finished()->bool{RUN.get().is_some_and(|(t,_)|t.elapsed().as_millis()>=END as u128)}
pub(super) unsafe fn start(hwnd:HWND){
    unsafe {
        if IsIconic(hwnd)!=0 || IsWindowVisible(hwnd)==0 {return;}
        if !active() {
            if SetTimer(hwnd,TIMER,10,None)==0{return;}
            // Refresh the backing bitmap after direct hover updates.
            InvalidateRect(hwnd,std::ptr::null(),0);
        }
        RUN.set(Some((Instant::now(),current())));
    }
}
pub(super) unsafe fn stop(hwnd:HWND){
    unsafe {
        KillTimer(hwnd,TIMER);
        RUN.set(None);
        if let Some((b,..))=BUFFER.take(){DeleteObject(b);}
    }
}
// Always blend the pristine frame, never a previously brightened result.
pub(super) unsafe fn present(dc:HDC,src:HDC,w:i32,h:i32){
    unsafe{
        let a=current().round() as u8;
        if a>0 && w>0 && h>0 {
            if let Some((b,x,y))=BUFFER.get(){
                if (x,y)!=(w,h){DeleteObject(b);BUFFER.set(None);}
            }
            if BUFFER.get().is_none(){
                let b=CreateCompatibleBitmap(dc,w,h);
                if !b.is_null(){BUFFER.set(Some((b,w,h)));}
            }
            if let Some((b,..))=BUFFER.get(){
                let tmp=CreateCompatibleDC(dc);
                if !tmp.is_null(){
                    let old=SelectObject(tmp,b);
                    let ok=PatBlt(tmp,0,0,w,h,WHITENESS)!=0 &&
                        AlphaBlend(tmp,0,0,w,h,src,0,0,w,h,BLENDFUNCTION{BlendOp:0,BlendFlags:0,SourceConstantAlpha:255-a,AlphaFormat:0})!=0 &&
                        BitBlt(dc,0,0,w,h,tmp,0,0,SRCCOPY)!=0;
                    SelectObject(tmp,old);
                    DeleteDC(tmp);
                    if ok{return;}
                }
            }
        }
        BitBlt(dc,0,0,w,h,src,0,0,SRCCOPY);
    }
}
#[test]
fn pulse_restarts_continuously_and_stays_bounded(){
    for ms in 0..=200{
        let a=level(ms as f32,0.);
        assert_eq!(level(0.,a),a);
        assert_eq!(level(50.,a),PEAK);
        assert_eq!(level(200.,a),0.);
        for t in 0..=200{assert!((0.0..=PEAK).contains(&level(t as f32,a)));}
    }
}
