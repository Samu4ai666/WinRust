//! Alt+Tab. DWM owns the live thumbnails. Repaint just the cards whose
//! selection, hover or close button is changing, in a single backing store.
use super::*;
use super::icons::{Thumbnail, card_icon};

struct Grid {
    frame: preview_material::Frame,
    size: (i32,i32),
    titles: Vec<String>,
}
thread_local! {
    static GRID:RefCell<Option<Grid>> = const { RefCell::new(None) };
}

pub(crate) fn release_grid() { GRID.take(); }

pub(crate) unsafe fn paint(host: HWND, wins: &[HWND], rects: &[RECT], ids: &[Option<Thumbnail>],
    level: impl Fn(usize) -> [f32;3]) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(host, &mut ps);
    let mut r: RECT = zeroed();
    GetClientRect(host, &mut r);
    let size=(r.right,r.bottom);
    let mut cached=GRID.take();
    if cached.as_ref().is_some_and(|g| g.size!=size || g.titles.len()!=wins.len()) {
        cached=None;
    }
    let area=ps.rcPaint;
    let full=cached.is_none() || (area.left==0 && area.top==0 && area.right==r.right && area.bottom==r.bottom);
    if full {
        // A re-layout, theme change or new icon invalidates the entire grid.
        drop(cached);
        let Some(frame)=preview_material::Frame::for_cards(host,dc,r) else {
            EndPaint(host,&ps);
            return;
        };
        cached=Some(Grid { frame, size, titles: wins.iter().map(|&w|win_title(w)).collect() });
    }
    if let Some(grid)=cached.as_ref() {
        let frame=&grid.frame;
        let mem=frame.dc();
        let f = CreateFontW(-sc(12), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide(ui_face()).as_ptr());
        let of = SelectObject(mem, f);
        SetBkMode(mem, TRANSPARENT as i32);
        for (k,(title,c)) in grid.titles.iter().zip(rects).enumerate() {
            if !full && RectVisible(dc,c)==0 {continue;}
            if !full {frame.clear_card(*c);}
            let [on,pointed,hot]=level(k);
            let colors=pal();
            let inner = RECT { left: c.left + sc(2), top: c.top + sc(2), right: c.right - sc(2), bottom: c.bottom - sc(2) };
            let hover_line=mix(colors.hover,colors.text,0.28);
            if on>0.0 || pointed>0.0 {
                let edge=mix(mix(colors.bg,hover_line,pointed),colors.accent,on);
                fill(mem,*c,edge,sc(12));
            }
            // Keep the content and the title at full contrast while the backdrop is translucent.
            frame.opaque(inner,sc(10));
            let base=mix(colors.hover,colors.text,pointed*0.055);
            let bg=mix(base,colors.active,on);
            fill(mem,inner,bg,sc(10));
            let ic=card_icon(host,k);
            let ic=if ic.is_null() {LoadIconW(null_mut(),IDI_APPLICATION)} else {ic};
            let t=sc(TITLE);
            DrawIconEx(mem,c.left+sc(8),c.top+(t-sc(16))/2,ic,sc(16),sc(16),0,null_mut(),DI_NORMAL);
            let x=close_rect(c);
            text(mem,title,RECT {left:c.left+sc(30),top:c.top,right:x.left-sc(4),bottom:c.top+t},colors.text,0);
            let strength=on.max(pointed);
            if strength>0.0 {
                let close=mix(bg,0x001C_2BC4,hot);
                if hot>0.0 {fill(mem,x,close,sc(4));}
                close_glyph(mem,x,mix(close,mix(colors.text,0x00FF_FFFF,hot),strength));
            }
            // Fallback when DWM accepts a thumbnail but returns no visible pixels.
            let a=ids.get(k).and_then(Option::as_ref).map_or_else(|| preview_area_with(c,false),|thumb|thumb.destination);
            let s=sc(48).min(a.right-a.left).min(a.bottom-a.top);
            if s>0 {
                DrawIconEx(mem,(a.left+a.right-s)/2,(a.top+a.bottom-s)/2,ic,s,s,0,null_mut(),DI_NORMAL);
            }
            if !full {frame.present_card(dc,*c);}
        }
        SelectObject(mem,of);
        DeleteObject(f);
        if full {frame.present(dc);}
    }
    GRID.set(cached);
    EndPaint(host,&ps);
}
