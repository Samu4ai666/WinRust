use super::*;
#[test]
fn three_cached_rows(){
    unsafe{
        let screen=GetDC(null_mut());
        let target=Surface::new(screen,80,90).unwrap();
        ReleaseDC(null_mut(),screen);
        let cold=Surface::new(target.0,80,90).unwrap();
        let hot=Surface::new(target.0,80,90).unwrap();
        let tmp=Surface::new(target.0,80,90).unwrap();
        PatBlt(cold.0,0,0,80,90,BLACKNESS);
        PatBlt(hot.0,0,0,80,90,WHITENESS);
        let rows=(0..3).map(|i|(RECT{left:0,top:i*30,right:80,bottom:i*30+30},Act::App(i as usize),0)).collect();
        let hits=rects(Kind::Start);
    LAYERS.with_borrow_mut(|l|*l=Some(Layers{hits,cold,hot,tmp,rows}));
        OVER.set(Some(Act::App(2)));
        FADES.with_borrow_mut(|v|*v=vec![(Act::App(0),0.25),(Act::App(1),0.55),(Act::App(2),0.85)]);
        CHANGE.set(u64::MAX);
        assert!(compose(target.0));
        let values=[15,45,75].map(|y|GetPixel(target.0,30,y)&255);
        assert!(values[0]>0 && values[0]<values[1] && values[1]<values[2] && values[2]<255);
        reset();OVER.set(None);
    }
}


#[test]
fn sweep_on_open(){
    let rows:Vec<_>=(0..8).map(|i|(RECT{left:10,right:90,top:40*i,bottom:40*i+32},Act::App(i as usize))).collect();
    let mut ids=Vec::new();
    crossed(&rows,(50,360),(50,1),&mut ids);
    assert_eq!(ids.len(),8);
    ids.clear();
    crossed(&rows,(50,34),(50,195),&mut ids);
    assert_eq!(ids.len(),4);
    ids.clear();
    crossed(&rows,(120,350),(120,5),&mut ids);
    assert!(ids.is_empty());
}

#[test]
fn soft_pass(){
    assert_eq!(pulse(0),0.);
    assert_eq!(pulse(120),0.);
    assert!(pulse(24)>0.38);
    for t in 0..120{assert!((pulse(t+1)-pulse(t)).abs()<0.026);}
}

#[test]
fn store_soft_hover(){
    let id=Act::Store;
    assert!(row(Some(id)));
    assert!(intensity(id,0.,true,7)<0.025);
    assert_eq!(intensity(id,0.,true,86),1.);
    for t in 0..106{
        let a=intensity(id,0.,true,t);
        assert!(a<=intensity(id,0.,true,t+1));
        assert_eq!(intensity(id,a,false,0),a);
        assert_eq!(intensity(id,a,false,105),0.);
        assert_eq!(intensity(Act::App(0),0.,true,t),alpha(0.,true,t));
    }
}

#[test]
fn continuous_reversal(){
    for t in 0..100{
        let x=alpha(0.,true,t);
        let y=alpha(x,false,13);
        assert_eq!(alpha(x,false,0),x);
        assert!((alpha(y,true,0)-y).abs()<0.00001);
        assert!(y<=x && alpha(y,true,7)>=y);
        assert_eq!(alpha(y,true,46),1.);
        assert_eq!(alpha(x,false,105),0.);
    }
}

#[test]
fn fast_pass(){
    let rows=[(r(0,0,100,30),Act::App(0)),(r(0,30,100,60),Act::App(1)),
              (r(0,60,100,90),Act::App(2)),(r(100,30,200,60),Act::App(3))];
    for (i,j) in [(0,2),(2,0)]{
        let mut v=vec![(Act::App(i),0.01)];
        bridge(&rows,Some(Act::App(i)),Some(Act::App(j)),&mut v);
        assert!(v.len()==2 && v[0].1>=0.34 && v[1].0==Act::App(1));
    }
    let mut v=vec![];
    bridge(&rows,Some(Act::App(0)),Some(Act::App(3)),&mut v);
    assert!(v.is_empty());
}
