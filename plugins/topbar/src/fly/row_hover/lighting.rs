use super::*;
thread_local! {
    pub(super) static LIGHTS:RefCell<Vec<Light>>=const{RefCell::new(Vec::new())};
}
pub(super) struct Light { id:Act, from:f32, to:f32, at:u64 }
impl Light {
    fn value(&self,now:u64)->f32{
        let duration=if self.to>self.from {48.}else{88.};
        let u=(now.saturating_sub(self.at) as f32/duration).min(1.);
        self.from+(self.to-self.from)*u*(2.-u)
    }
}
pub(super) fn light(id:Act,now:u64)->f32{
    LIGHTS.with_borrow(|ls|ls.iter().find(|l|l.id==id).map_or(0.,|l|l.value(now)))
}
pub(super) fn nearest(rs:&[(RECT,Act)],x:i32,y:i32)->Option<Act>{
    let pad=sc(3);
    rs.iter().filter(|(_,a)|matches!(a,Act::CalDay(_)|Act::NoteOpen(_)))
        .filter(|(r,_)|x>=r.left-pad && x<r.right+pad && y>=r.top-pad && y<r.bottom+pad)
        .min_by_key(|(r,_)|(x-(r.left+r.right)/2).abs()+(y-(r.top+r.bottom)/2).abs()).map(|p|p.1)
}
pub(super) fn retarget(ls:&mut Vec<Light>,focus:Option<Act>,first:i32,now:u64){
    // One transition per cell/card. A new target leaves unrelated fades running.
    let mut goals=[None;5];
    match focus {
        Some(Act::CalDay(d))=>{
            let col=(first+d-1)%7;
            goals[0]=Some((Act::CalDay(d),1.));
            for (i,n) in [d-7,d+7,if col>0{d-1}else{0},if col<6{d+1}else{0}].into_iter().enumerate(){
                if (1..=31).contains(&n){goals[i+1]=Some((Act::CalDay(n),0.38));}
            }
        }
        Some(Act::Note(id))=>goals[0]=Some((Act::NoteOpen(id),1.)),
        Some(a@Act::NoteOpen(_))=>goals[0]=Some((a,0.74)),
        Some(a) if row(Some(a))=>goals[0]=Some((a,1.)),
        _=>{}
    }
    ls.retain_mut(|l|{
        let to=goals.iter().flatten().find(|g|g.0==l.id).map_or(0.,|g|g.1);
        let value=l.value(now);
        if l.to!=to{l.from=value;l.to=to;l.at=now;}
        to>0. || value>0.001
    });
    for (id,to) in goals.into_iter().flatten(){
        if !ls.iter().any(|l|l.id==id){ls.push(Light{id,from:0.,to,at:now});}
    }
}
#[test]
fn cross_and_edges(){
    let mut ls=vec![];
    retarget(&mut ls,Some(Act::CalDay(10)),0,0);
    assert_eq!(ls.len(),5);
    for d in [3,9,11,17]{assert!(ls.iter().any(|l|l.id==Act::CalDay(d)&&l.to==0.38));}
    retarget(&mut ls,Some(Act::CalDay(7)),0,100);
    assert!(!ls.iter().any(|l|l.id==Act::CalDay(8)&&l.to>0.));
}
#[test]
fn circular_motion(){
    let mut ls=vec![];
    for t in 0..100{
        retarget(&mut ls,Some(if t%3==0{Act::Note(1)}else{Act::NoteOpen(t%2+1)}),0,t as u64*12);
        assert!(ls.len()<=2);
        assert!(ls.iter().all(|l|(0.0..=1.).contains(&l.value(t as u64*12))));
    }
    retarget(&mut ls,None,0,1200);
    assert!(ls.iter().all(|l|l.value(1300).abs()<0.001));
}
