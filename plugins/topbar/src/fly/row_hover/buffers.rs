//! Recycle only the allocation, never the rendered state or hit targets.
use super::*;

// Two offscreen states and one scratch surface for the visible Start list.
pub(super) struct Surface(pub(super) HDC, HBITMAP, HGDIOBJ, pub(super) *mut u8, pub(super) i32, pub(super) i32);
impl Surface {
    pub(super) unsafe fn new(src:HDC,w:i32,h:i32)->Option<Self>{
        let dc=CreateCompatibleDC(src);
        if dc.is_null(){return None}
        let (bmp,bits)=crate::mac::dib(src,w,h);
        if bmp.is_null(){DeleteDC(dc);return None}
        let old=SelectObject(dc,bmp);
        if old.is_null(){DeleteObject(bmp);DeleteDC(dc);return None}
        Some(Self(dc,bmp,old,bits.cast(),w,h))
    }
}
impl Drop for Surface {
    fn drop(&mut self){unsafe{SelectObject(self.0,self.2);DeleteObject(self.1);DeleteDC(self.0);}}
}

thread_local! {
    static SPARE: RefCell<Option<[Surface; 3]>> = const { RefCell::new(None) };
}

/// Only one flyout can be active. A same-size repaint reuses its three
/// top-down DIBs. Both source layers are overwritten before any blending.
pub(in crate::fly) fn recycle() {
    if let Some(l) = LAYERS.take() { store([l.cold, l.hot, l.tmp]); }
}

pub(super) fn store(surfaces: [Surface; 3]) { SPARE.set(Some(surfaces)); }
pub(super) fn discard() { SPARE.take(); }

pub(super) unsafe fn acquire(dc: HDC, w: i32, h: i32) -> Option<[Surface; 3]> {
    if let Some(saved) = SPARE.take().filter(|set| set.iter().all(|s| (s.4, s.5) == (w, h))) {
        return Some(saved);
    }
    Some([Surface::new(dc, w, h)?, Surface::new(dc, w, h)?, Surface::new(dc, w, h)?])
}

#[cfg(test)]
#[test]
fn same_size_reuses_storage_and_a_resize_replaces_it() {
    unsafe {
        let screen = GetDC(null_mut());
        let target = Surface::new(screen, 90, 90).unwrap();
        ReleaseDC(null_mut(), screen);
        let first = acquire(target.0, 40, 30).unwrap();
        let handles = first.each_ref().map(|s| s.0);
        store(first);
        let same = acquire(target.0, 40, 30).unwrap();
        assert_eq!(handles, same.each_ref().map(|s| s.0));
        store(same);
        let changed = acquire(target.0, 40, 31).unwrap();
        assert!(changed.iter().all(|s| s.4 == 40 && s.5 == 31));
        store(changed);
        super::clear();
        assert!(SPARE.take().is_none());
    }
}
