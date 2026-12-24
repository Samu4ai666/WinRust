use super::*;
use std::cell::Cell;

thread_local! {
    static LIST:Cell<bool>=const{Cell::new(false)};
    static HIDDEN:Cell<bool>=const{Cell::new(false)};
    static REGION:Cell<(i32,i32)>=const{Cell::new((0,0))};
}
pub(super) const FOOT:i32=38;
pub(super) const EXIT:usize=13;
pub(super) fn exit_rect(w:i32,h:i32,dpi:i32)->RECT{
    let p=|v:i32|v*dpi/96;
    RECT{left:p(6),right:w-p(6),top:h-p(FOOT),bottom:h-p(6)}
}
pub(super) fn list() -> bool {
    LIST.get()
}
pub(super) fn header() -> i32 {
    if HIDDEN.get() { 0 } else { 40 }
}
fn path() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("APPDATA")?)
            .join("WinRust")
            .join("settings-view.txt"),
    )
}
pub(super) fn load() {
    if let Some(s) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
        LIST.set(s.lines().any(|l| l == "list"));
        HIDDEN.set(s.lines().any(|l| l == "hidden"));
    }
}
fn save() {
    if let Some(p) = path() {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            p,
            format!(
                "{}\n{}\n",
                if list() { "list" } else { "grid" },
                if HIDDEN.get() { "hidden" } else { "visible" }
            ),
        );
    }
}
pub(super) fn size(compact: bool, dpi: i32) -> (i32, i32) {
    let (w, h) = if compact { (308, 478) } else { (616, 296) };
    (w * dpi / 96, (h + header() + FOOT) * dpi / 96)
}
unsafe fn resize(hwnd: HWND, (w, h): (i32, i32)) {
    unsafe {
        if IsZoomed(hwnd) != 0 || IsIconic(hwnd) != 0 {
            return;
        }
        let mut r = RECT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetWindowRect(hwnd, &mut r) == 0
            || GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) == 0
        {
            return;
        }
        let m = info.rcWork;
        let w = w.min(m.right - m.left);
        let h = h.min(m.bottom - m.top);
        let x = ((r.left + r.right - w) / 2).clamp(m.left, m.right - w);
        let y = ((r.top + r.bottom - h) / 2).clamp(m.top, m.bottom - h);
        SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
pub(super) fn detail_size(dpi:i32)->(i32,i32){(896*dpi/96,620*dpi/96)}
pub(super) unsafe fn detail(hwnd: HWND) {
    if APP.with_borrow(|a|a.home){
        let size=detail_size(APP.with_borrow(|a|a.dpi));
        unsafe{resize(hwnd,size);}
    }
}
pub(super) unsafe fn back(hwnd: HWND) {
    let wh=size(list(),APP.with_borrow(|a|a.dpi));
    unsafe{resize(hwnd,wh);}
}
pub(super) unsafe fn round(hwnd:HWND){
    unsafe{
        let mut r=RECT::default();
        if GetClientRect(hwnd,&mut r)==0 || r.right<1 || r.bottom<1{return}
        if REGION.replace((r.right,r.bottom))==(r.right,r.bottom){return}
        let d=APP.with_borrow(|a|a.dpi.max(96)*28/96);
        let shape=CreateRoundRectRgn(0,0,r.right+1,r.bottom+1,d,d);
        if !shape.is_null() && SetWindowRgn(hwnd,shape,1)==0{DeleteObject(shape);}
    }
}
pub(super) fn drag(cw:i32,x:i32,y:i32)->bool{
    APP.with_borrow(|a|{
        let p=|v:i32|v*a.dpi/96;
        if x<p(5)||x>=cw-p(5)||y<p(5){return true}
        if !a.home{return y<p(18)}
        if y>=p(header()){return false}
        !buttons(cw,a.dpi).iter().any(|r|x>=r.left&&x<r.right&&y>=r.top&&y<r.bottom)
    })
}
fn labels() -> [&'static str; 2] {
    [
        t!("Плитки","Grid",ja:"タイル",pt:"Grade",zh:"网格",es:"Mosaico",de:"Raster",fr:"Grille",tr:"Izgara",tw:"格狀",ko:"격자"),
        t!("Список","List",ja:"リスト",pt:"Lista",zh:"列表",es:"Lista",de:"Liste",fr:"Liste",tr:"Liste",tw:"清單",ko:"목록"),
    ]
}
fn buttons(cw: i32, dpi: i32) -> [RECT; 3] {
    let p = |v: i32| v * dpi / 96;
    let x = (cw - p(204)) / 2;
    [0, 1, 2].map(|i| RECT {
        left: x + p(86 * i),
        right: x + p(86 * i + if i == 2 { 32 } else { 86 }),
        top: p(6),
        bottom: p(40),
    })
}
pub(super) unsafe fn draw(dc: HDC, a: &App, t: &Theme, cw: i32) {
    if HIDDEN.get() {
        return;
    }
    unsafe {
        let p = |v: i32| v * a.dpi / 96;
        let b = buttons(cw, a.dpi);
        let rad = if t.square { 0 } else { p(15) };
        shape(
            dc,
            RECT {
                right: b[1].right,
                ..b[0]
            },
            t.card,
            rad,
        );
        for (i, label) in labels().iter().enumerate() {
            let r = b[i];
            let chosen = i == usize::from(list());
            let ink = if chosen { t.fg } else { t.dim };
            if chosen {
                shape(
                    dc,
                    RECT {
                        left: r.left + p(2),
                        top: r.top + p(2),
                        right: r.right - p(2),
                        bottom: r.bottom - p(2),
                    },
                    mix(t.card, t.accent, 0.28),
                    rad,
                );
            }
            let color = if chosen { t.accent } else { t.dim };
            let mark = |x: i32, y: i32, w: i32, h: i32| {
                shape(
                    dc,
                    RECT {
                        left: r.left + p(x),
                        top: r.top + p(y),
                        right: r.left + p(x + w),
                        bottom: r.top + p(y + h),
                    },
                    color,
                    p(2),
                );
            };
            if i == 0 {
                for x in [11, 18] {
                    for y in [11, 18] {
                        mark(x, y, 5, 5)
                    }
                }
            } else {
                for y in [11, 16, 21] {
                    mark(11, y, 3, 2);
                    mark(16, y, 8, 2)
                }
            }
            text(
                dc,
                a.fonts[4],
                label,
                RECT {
                    left: r.left + p(26),
                    right: r.right - p(4),
                    ..r
                },
                ink,
                DT_CENTER,
            );
        }
        text(dc, a.fonts[0], "•••", b[2], t.dim, DT_CENTER);
    }
}
unsafe fn apply(hwnd: HWND, cmd: usize) {
    let dpi = APP.with_borrow(|a| a.dpi);
    match cmd {
        1 | 2 => {
            if LIST.replace(cmd == 2) == (cmd == 2) {
                return;
            }
        }
        3 => HIDDEN.set(!HIDDEN.get()),
        _ => return,
    }
    save();
    APP.with_borrow_mut(|a| {
        a.scroll = 0;
        a.focus = None;
        a.hover = None;
    });
    home::FX.with_borrow_mut(|f| f.enter(None));
    unsafe {
        resize(hwnd, size(list(), dpi));
        InvalidateRect(hwnd, null(), 0);
    }
}
pub(super) unsafe fn menu(hwnd: HWND, key: bool) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, label) in labels().iter().enumerate() {
            AppendMenuW(
                menu,
                if i == usize::from(list()) {
                    MF_CHECKED
                } else {
                    MF_STRING
                },
                i + 1,
                wide(label).as_ptr(),
            );
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let label = t!("Показывать переключатель вида","Show view switcher",ja:"表示切り替えを表示",pt:"Mostrar seletor de vista",zh:"显示视图切换器",es:"Mostrar selector de vista",de:"Ansichtsschalter anzeigen",fr:"Afficher le sélecteur de vue",tr:"Görünüm seçiciyi göster",tw:"顯示檢視切換器",ko:"보기 전환 표시");
        AppendMenuW(
            menu,
            if HIDDEN.get() { MF_STRING } else { MF_CHECKED },
            3,
            wide(label).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu,MF_STRING,4,wide(t!("Закрыть","Close",ja:"閉じる",pt:"Fechar",zh:"关闭",es:"Cerrar",de:"Schließen",fr:"Fermer",tr:"Kapat",tw:"關閉",ko:"닫기")).as_ptr());
        let mut pos = POINT { x: 20, y: 20 };
        if key {
            ClientToScreen(hwnd, &mut pos);
        } else {
            GetCursorPos(&mut pos);
        }
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        if cmd==4{PostMessageW(hwnd,WM_CLOSE,0,0);}else{apply(hwnd,cmd as usize);}
    }
}
pub(super) unsafe fn hit(hwnd: HWND, cw: i32, x: i32, y: i32) -> bool {
    if HIDDEN.get() || !APP.with_borrow(|a| a.home) {
        return false;
    }
    let dpi = APP.with_borrow(|a| a.dpi);
    if y >= header() * dpi / 96 {
        return false;
    }
    for (i, r) in buttons(cw, dpi).iter().enumerate() {
        if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
            unsafe { if i == 2 { menu(hwnd, false) } else { apply(hwnd, i + 1) } }
            break;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_geometry_and_switcher() {
        for dpi in [96, 120, 144, 192] {
            for hidden in [false, true] {
                HIDDEN.set(hidden);
                LIST.set(true);
                let (w, h) = size(true, dpi);
                assert_eq!(size(false, dpi).0, 2 * w);
                let cw = w;
                let rows = home::tiles(13, cw, dpi);
                assert_eq!(home::home_max_scroll(13, cw, h, dpi), 0);
                for (i, r) in rows.iter().enumerate() {
                    assert_eq!(home::tile_at(13, cw, dpi, 0, cw / 2, (r.top + r.bottom) / 2), Some(i));
                    assert!(rows[i + 1..].iter().all(|b| b.top >= r.bottom || b.bottom <= r.top));
                }
                assert_eq!(home::neighbor(&rows, 0, VK_DOWN), 1);
                assert_eq!(home::neighbor(&rows, 10, VK_DOWN), 12);
                assert_eq!(
                    home::tile_at(13, cw, dpi, 36, cw / 2, (header() + 22) * dpi / 96),
                    Some(1)
                );
                assert!((h-rows[12].bottom-(6+FOOT)*dpi/96).abs()<=1);
                LIST.set(false);
                let (gw,gh)=size(false,dpi);
                let grid=home::tiles(13,gw,dpi);
                assert!((gh-grid[12].bottom-(6+FOOT)*dpi/96).abs()<=1);
                assert_eq!(home::home_max_scroll(13,gw,gh,dpi),0);
                LIST.set(true);
                if !hidden {
                    assert_eq!(home::tile_at(13, cw, dpi, 42, cw / 2, 36 * dpi / 96), None);
                }
            }
        }
        LIST.set(false);
        HIDDEN.set(false);
    }
}
