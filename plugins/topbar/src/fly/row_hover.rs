use super::*;
thread_local! {
    static TYPING: Cell<bool> = const { Cell::new(false) };
    static FADES: RefCell<Vec<(Act,f32)>> = const { RefCell::new(Vec::new()) };
    static WAVES:RefCell<Vec<(Act,u64)>>=const{RefCell::new(Vec::new())};
    static ORIGIN:Cell<Option<(i32,i32,u64)>>=const{Cell::new(None)};
    static TRACKED:Cell<bool>=const{Cell::new(false)};
    static CHANGE: Cell<u64> = const { Cell::new(0) };
    static RECTS: RefCell<Vec<(RECT,Act)>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<u64> = const { Cell::new(0) };
}
pub(super) fn reset(){
    wheel::cancel(); editing(); TYPING.set(false); LIGHTS.with_borrow_mut(Vec::clear);
    TRACKED.set(false); CHANGE.set(0); LAST.set(0); ACTIVE.set(false);
}
// Only pointer feedback uses the last rendered layout. Clicks and keyboard actions
// always resolve against the live model.
pub(super) fn cache(layout:&StartLayout,sy:i32) {
    RECTS.with_borrow_mut(|v|{
        v.clear();
        if OPEN_PIN_GROUP.get().is_some(){return}
        let top_y=list_y();let bottom_y=start_vp_bottom();
        for node in &layout.nodes {
            let (left,top,right,bottom,a)=match *node{
                StartNode::AppRow{idx,left,top,right,bottom,..}=>(left,top,right,bottom,Act::App(idx)),
                StartNode::PinTile{idx,left,top,right,bottom}=>(left,top,right,bottom,Act::PinItem(idx)),
                _=>continue
            };
            let y1=(top+top_y-sy).max(top_y);
            let y2=(bottom+top_y-sy).min(bottom_y);
            if y2>y1 {v.push((r(left,y1,right,y2),a));}
        }
    });
}
pub(super) unsafe fn track(hw:HWND){
    if !TRACKED.get(){
        let mut t=TRACKMOUSEEVENT{cbSize:size_of::<TRACKMOUSEEVENT>() as u32,dwFlags:TME_LEAVE,hwndTrack:hw,dwHoverTime:0};
        TRACKED.set(TrackMouseEvent(&mut t)!=0);
    }
}
pub(super) unsafe fn leave(hw:HWND){TRACKED.set(false);ORIGIN.set(None);change(hw,None,&[]);}
pub(super) fn hit(x:i32,y:i32)->Option<Act>{
    if let Some(result)=LAYERS.with_borrow(|slot|slot.as_ref().map(|l|l.hits.iter().rev().find(|(r,_)|x>=r.left && x<r.right && y>=r.top && y<r.bottom).map(|p|p.1))){return result}
    if FLY.get()==Some(Kind::Cal){return act_at(Kind::Cal,x,y).map(|p|p.1)}
    if !crate::mac() && OPEN_PIN_GROUP.get().is_none(){
        let a=RECTS.with_borrow(|v|v.iter().rev().find(|(r,_)|x>=r.left && x<r.right && y>=r.top && y<r.bottom).map(|p|p.1));
        if a.is_some(){ return a; }
    }
    act_at(Kind::Start,x,y).map(|p|p.1)
}
fn row(a:Option<Act>)->bool{matches!(a,Some(Act::App(_)|Act::PinItem(_)|Act::Store|Act::CalDay(_)|Act::CalPrev|Act::CalNext|Act::CalToday|Act::NoteClear|Act::NoteOpen(_)|Act::Note(_)))}
fn alpha(start:f32,on:bool,ms:u64)->f32{
    let u=(ms as f32/if on {46.} else {105.}).min(1.);
    let remaining=(1.-u)*(1.-u);
    if on {1.-(1.-start)*remaining} else {start*remaining}
}
fn intensity(id:Act,start:f32,on:bool,ms:u64)->f32{
    if id!=Act::Store{return alpha(start,on,ms)}
    let t=(ms as f32/if on{86.}else{105.}).min(1.);
    let eased=t*t*(3.-2.*t);
    if on{start+(1.-start)*eased}else{start*(1.-eased)}
}
pub(super) unsafe fn level(a:Act,on:bool)->f32{
    if let Some(on)=FORCE.get(){return if on{1.}else{0.}}
    if FLY.get()==Some(Kind::Cal){return light(a,now_ms())}
    let elapsed=now_ms().saturating_sub(CHANGE.get());
    FADES.with_borrow(|v|v.iter().find(|p|p.0==a)
        .map_or(if on {1.} else {0.},|p|intensity(a,p.1,on,elapsed))).max(wave(a,now_ms()))
}
pub(super) unsafe fn seed(hw:HWND,mut pt:POINT){
    if ScreenToClient(hw,&mut pt)!=0 && !crate::mac(){ORIGIN.set(Some((pt.x,pt.y,now_ms())));}
}
fn crossed(rects:&[(RECT,Act)],from:(i32,i32),to:(i32,i32),out:&mut Vec<Act>){
    let dy=to.1-from.1;
    if dy==0{return}
    for (rc,id) in rects{
        let mid=(rc.top+rc.bottom)/2;
        let t=(mid-from.1) as f32/dy as f32;
        if !(0.0..=1.0).contains(&t){continue}
        let x=from.0 as f32+t*(to.0-from.0) as f32;
        if x>=rc.left as f32 && x<rc.right as f32 {out.push(*id);}
    }
}
mod lighting;
use lighting::*;
pub(super) unsafe fn motion(hw:HWND,x:i32,y:i32){
    TYPING.set(false);
    let now=now_ms();
    let mut a=hit(x,y);
    if FLY.get()==Some(Kind::Cal){
        // Bridge narrow gutters visually only. Never expand a click target.
        if a.is_none(){
            a=RECTS.with_borrow(|rs|nearest(rs,x,y));
        }
        change(hw,a,&[]);
        return;
    }
    let mut path=Vec::new();
    if let Some((px,py,t))=ORIGIN.replace(Some((x,y,now))){
        if now.saturating_sub(t)<=180 && (py-y).abs()>=4 && (a!=OVER.get() || a.is_none()){
            RECTS.with_borrow(|rs|crossed(rs,(px,py),(x,y),&mut path));
            if y<py{path.reverse();}
        }
    }
    change(hw,a,&path);
}
fn pulse(age:u64)->f32{
    let t=if age<24{age as f32/24.}else{(120-age.min(120)) as f32/96.};
    0.39*t*t*(3.-2.*t)
}
fn wave(id:Act,now:u64)->f32{
    WAVES.with_borrow(|ws|ws.iter().find(|p|p.0==id).map_or(0.,|p|pulse(now.saturating_sub(p.1))))
}
unsafe fn change(hw:HWND,a:Option<Act>,path:&[Act]){
    let prev=OVER.replace(a);
    if prev==a && path.is_empty(){return}
    let now=now_ms();
    if row(prev)||row(a)||!path.is_empty(){
        if FLY.get()==Some(Kind::Cal){
            CHANGE.set(now);
            let (y,m)=CAL.get();
            let first=cal_grid(y,m).0;
            LIGHTS.with_borrow_mut(|ls|retarget(ls,a,first,now));
        }else{
        let dt=now.saturating_sub(CHANGE.replace(now));
        FADES.with_borrow_mut(|v|{
            if let Some(old)=prev.filter(|_|row(prev)){
                if !v.iter().any(|p|p.0==old){v.push((old,1.));}
            }
            for (id,value) in v.iter_mut(){*value=intensity(*id,*value,Some(*id)==prev,dt);}
            let mut steps=path.to_vec();
            if dt<=50 && steps.is_empty(){
                let mut missing=Vec::new();
                RECTS.with_borrow(|rs|bridge(rs,prev,a,&mut missing));
                steps.extend(missing.into_iter().map(|p|p.0));
            }
            if row(prev) && prev!=Some(Act::Store) && dt<22 && !steps.contains(&prev.unwrap()){steps.insert(0,prev.unwrap());}
            WAVES.with_borrow_mut(|ws|{
                ws.retain(|(id,t)|now.saturating_sub(*t)<120 && Some(*id)!=a);
                for (i,&id) in steps.iter().enumerate(){
                    if Some(id)==a || ws.iter().any(|p|p.0==id){continue}
                    if Some(id)==prev && dt>=22{continue}
                    ws.push((id,now+(i as u64*24/steps.len() as u64)));
                }
            });            v.retain(|p|p.1>0.003);
            if let Some(next)=a.filter(|_|row(a)){
                if !v.iter().any(|p|p.0==next){v.push((next,0.));}
            }
        });
        }
        wake(hw);
    }
    if (prev.is_none() || row(prev)) && (a.is_none() || row(a)) && LAYERS.with_borrow(|l|l.is_some()){return}
    InvalidateRect(hw,null(),0);
    if now.saturating_sub(LAST.get())>=7 {LAST.set(now); UpdateWindow(hw);}
}
pub(super) fn typing() -> bool { TYPING.get() }
pub(super) fn editing() {
    clear(); TYPING.set(true);
    OVER.set(None); ORIGIN.set(None);
    RECTS.with_borrow_mut(Vec::clear); FADES.with_borrow_mut(Vec::clear);
    WAVES.with_borrow_mut(Vec::clear);
}
pub(super) unsafe fn wake(hw: HWND) {
    if !ACTIVE.get() {
        ACTIVE.set(crate::frame_clock::start_hover(hw));
        if !ACTIVE.get(){SetTimer(hw, 909, 10, None);}
    }
}
pub(super) unsafe fn tick(hw:HWND){
    let now = now_ms();
    if now.saturating_sub(CHANGE.get())>=105 && WAVES.with_borrow(|ws|ws.iter().all(|p|now.saturating_sub(p.1)>=120)){
        WAVES.with_borrow_mut(Vec::clear);
        FADES.with_borrow_mut(Vec::clear); ACTIVE.set(false);
        crate::frame_clock::stop_hover(hw);KillTimer(hw,909);
    }
    if !wheel::active() && !quick(hw){InvalidateRect(hw,null(),0);}
}
// Only interpolate visible app rows in the same column. Never synthesize input.
fn bridge(rects:&[(RECT,Act)],prev:Option<Act>,next:Option<Act>,v:&mut Vec<(Act,f32)>){
    let (Some(Act::App(i)),Some(Act::App(j)))=(prev,next) else{return};
    let find=|id|rects.iter().find(|p|p.1==Act::App(id)).map(|p|&p.0);
    let (Some(a),Some(b))=(find(i),find(j)) else{return};
    if a.left!=b.left || a.right!=b.right || a.top==b.top{return}
    let (lo,hi)=(a.top.min(b.top),a.top.max(b.top));
    for (rc,id) in rects {
        if rc.left!=a.left || rc.right!=a.right || !matches!(id,Act::App(_)){continue}
        if *id==Act::App(i) || (rc.top>lo && rc.top<hi){
            if let Some(p)=v.iter_mut().find(|p|p.0==*id){p.1=p.1.max(0.34);}
            else {v.push((*id,0.34));}
        }
    }
}
mod buffers;
use buffers::Surface;
pub(super) use buffers::recycle;
struct Layers{hits:Vec<(RECT,Act)>,cold:Surface,hot:Surface,tmp:Surface,rows:Vec<(RECT,Act,u8)>}
thread_local!{
    static LAYERS:RefCell<Option<Layers>>=const{RefCell::new(None)};
    static FORCE:Cell<Option<bool>>=const{Cell::new(None)};
}
pub(super) fn clear(){LAYERS.take(); buffers::discard();}
pub(super) unsafe fn prepare(dc:HDC,w:i32,h:i32,mut draw:impl FnMut(HDC))->bool{
    let cal=FLY.get()==Some(Kind::Cal);
    let calendar = cal.then(|| rects(Kind::Cal));
    if let Some(hits) = &calendar {
        RECTS.with_borrow_mut(|rs| {
            rs.clear();
            rs.extend(hits.iter().copied().filter(|p|row(Some(p.1)) && !matches!(p.1,Act::Note(_))));
        });
    }
    if (!row(OVER.get()) && OVER.get().is_some() && !ACTIVE.get()) || OPEN_PIN_GROUP.get().is_some() || PIN_DRAG.get().is_some() || CTX.with_borrow(|c|c.is_some()){return false}
    let Some([cold, hot, tmp]) = buffers::acquire(dc, w, h) else { return false; };
    for (dst,on) in [(cold.0,false),(hot.0,true)]{
        if BitBlt(dst,0,0,w,h,dc,0,0,SRCCOPY)==0{return false}
        let saved=SaveDC(dst);
        if saved==0{return false}
        SetBkMode(dst,TRANSPARENT as i32);
        SelectObject(dst,GetCurrentObject(dc,OBJ_FONT as u32));
        FORCE.set(Some(on));draw(dst);FORCE.set(None);
        if RestoreDC(dst,saved)==0{return false}
        if BUSY.get(){buffers::store([cold,hot,tmp]); return false;}
    }
    if BitBlt(dc,0,0,w,h,cold.0,0,0,SRCCOPY)==0{return false}
    let mut rows:Vec<_>=RECTS.with_borrow(|rs|rs.iter().map(|(rc,id)|(*rc,*id,0)).collect());
    let hits=calendar.unwrap_or_else(|| rects(Kind::Start));
    if let Some((rc,_))=hits.iter().find(|p|p.1==Act::Store){rows.push((*rc,Act::Store,0));}
    LAYERS.with_borrow_mut(|l|*l=Some(Layers{hits,cold,hot,tmp,rows}));
    compose(dc)
}
unsafe fn compose(dst:HDC)->bool{
    LAYERS.with_borrow_mut(|slot|{
        let Some(l)=slot.as_mut() else{return false};
        let stamp=now_ms();
        let now=stamp.saturating_sub(CHANGE.get());
        let target=OVER.get();
        let calendar=FLY.get()==Some(Kind::Cal);
        #[cfg(any(target_arch="x86_64",all(target_arch="aarch64",target_feature="neon")))]
        let mut synced=false;
        for (rc,id,last) in &mut l.rows{
            let a = if calendar { light(*id, stamp) } else {
                let on=target==Some(*id);
                let f=FADES.with_borrow(|v|v.iter().find(|p|p.0==*id).map_or(if on{1.}else{0.},|p|intensity(*id,p.1,on,now)));
                f.max(wave(*id,stamp))
            };
            let a=(255. * a).round() as u8;
            let a=if a<4{0}else{a};
            if a==*last || (a!=0 && a!=255 && a.abs_diff(*last)<4){continue}
            let (x,y,w,h)=(rc.left,rc.top,rc.right-rc.left,rc.bottom-rc.top);
            let src=if a==0{l.cold.0}else if a==255{l.hot.0}else{
                #[cfg(any(target_arch="x86_64",all(target_arch="aarch64",target_feature="neon")))]
                let direct=if x>=0 && y>=0 && w>0 && h>0
                    && [&l.cold,&l.hot,&l.tmp].iter().all(|s|!s.3.is_null() && s.4==l.tmp.4 && rc.right<=s.4 && rc.bottom<=s.5){
                    // These top-down 32-bit DIBs are private to the UI thread.
                    // Complete any pending GDI reads before reusing the scratch pixels.
                    if !synced {synced=GdiFlush()!=0;}
                    if synced{
                        let stride=l.tmp.4 as usize*4;
                        let off=y as usize*stride+x as usize*4;
                        mix_scanlines(l.cold.3.add(off),l.hot.3.add(off),l.tmp.3.add(off),stride,w as usize*4,h as usize,a);
                    }
                    synced
                }else{false};
                #[cfg(not(any(target_arch="x86_64",all(target_arch="aarch64",target_feature="neon"))))]
                let direct=false;
                if !direct{
                if BitBlt(l.tmp.0,x,y,w,h,l.cold.0,x,y,SRCCOPY)==0{return false}
                if AlphaBlend(l.tmp.0,x,y,w,h,l.hot.0,x,y,w,h,BLENDFUNCTION{BlendOp:0,BlendFlags:0,SourceConstantAlpha:a,AlphaFormat:0})==0{return false}
                }
                l.tmp.0
            };
            if BitBlt(dst,x,y,w,h,src,x,y,SRCCOPY)==0{return false}
            // Cached rows can overlap in a custom layout. Flush before the next write.
            #[cfg(any(target_arch="x86_64",all(target_arch="aarch64",target_feature="neon")))]
            if src==l.tmp.0{synced=false;}
            *last=a;
        }
        true
    })
}
unsafe fn quick(hw:HWND)->bool{
    if !LAYERS.with_borrow(|l|l.is_some()) || GetUpdateRect(hw,null_mut(),0)!=0 || PIN_DRAG.get().is_some(){return false}
    let dc=GetDC(hw);
    if dc.is_null(){return false}
    let ok=compose(dc);
    ReleaseDC(hw,dc);
    ok
}


mod blend;
use blend::mix_scanlines;
#[cfg(test)]
mod tests;
