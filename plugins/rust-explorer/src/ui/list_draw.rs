#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
mod detail;
use std::path::Path;
use windows_sys::Win32::{UI::Input::KeyboardAndMouse::{GetFocus}};
use winrust_common::{lang, Lang, tr, trf};

/// Today's and yesterday's local date texts, the days `friendly_date_in` names. Made once for a batch of rows, so a
/// batch converts each row's time once instead of three times.
pub(crate) struct Days { pub(crate) today: String, pub(crate) yest: String }

pub(crate) fn days_now() -> Days {
    let mut now: windows_sys::Win32::Foundation::FILETIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime(&mut now) };
    let now = (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64;
    Days { today: date_text(now), yest: date_text(now.saturating_sub(864_000_000_000)) } // 24 h in 100 ns ticks
}

/// "Today, 09:48" / "Yesterday, 21:50" for recent files, the plain date otherwise.
pub(crate) fn friendly_date(ft: u64) -> String {
    let format = crate::date_format::current();
    if !format.relative() { return date_text(ft); }
    thread_local!(static DAYS: RefCell<Option<(std::time::Instant, Days, crate::date_format::Format)>> = const { RefCell::new(None) });
    DAYS.with_borrow_mut(|d| {
        if d.as_ref().is_none_or(|(at, _, f)| *f != format || at.elapsed().as_secs() >= 1) {
            *d = Some((std::time::Instant::now(), days_now(), format));
        }
        friendly_date_in(date_text(ft), &d.as_ref().unwrap().1)
    })
}

/// `friendly_date` of the date text `s` (from `date_text`) against `days`.
pub(crate) fn friendly_date_in(s: String, days: &Days) -> String {
    if !crate::date_format::current().relative() { return s; }
    let (today, yest) = (&days.today, &days.yest);
    match s.get(..10) {
        Some(d) if s.len() >= 16 && today.get(..10) == Some(d) => trf!("rust_explorer.today_2", &s[11..]),
        Some(d) if s.len() >= 16 && yest.get(..10) == Some(d) => trf!("rust_explorer.yesterday_2", &s[11..]),
        _ => s,
    }
}

/// "3 items" with the right plural: the status line counts rows and the selection.
pub(crate) fn items_text(k: usize) -> String {
    match lang!() {
        Lang::Ru => match (k % 10, k % 100) {
            (1, x) if x != 11 => format!("{k} объект"),
            (2..=4, x) if !(12..=14).contains(&x) => format!("{k} объекта"),
            _ => format!("{k} объектов"),
        },
        Lang::Uk => match (k % 10, k % 100) {
            (1, x) if x != 11 => format!("{k} об'єкт"),
            (2..=4, x) if !(12..=14).contains(&x) => format!("{k} об'єкти"),
            _ => format!("{k} об'єктів"),
        },
        Lang::Ja => format!("{k} 個の項目"),
        Lang::Pt => format!("{k} ite{}", if k == 1 { "m" } else { "ns" }),
        Lang::Zh => format!("{k} 个项目"),
        Lang::ZhTw => format!("{k} 個項目"),
        Lang::Tr => format!("{k} öğe"),
        Lang::Ko => format!("{k}개 항목"),
        Lang::Fr => format!("{k} élément{}", if k == 1 { "" } else { "s" }),
        Lang::De => format!("{k} Element{}", if k == 1 { "" } else { "e" }),
        Lang::Es => format!("{k} elemento{}", if k == 1 { "" } else { "s" }),
        Lang::Pl => match (k, k % 10, k % 100) {
            (1, _, _) => format!("{k} element"),
            (_, 2..=4, x) if !(12..=14).contains(&x) => format!("{k} elementy"),
            _ => format!("{k} elementów"),
        },
        Lang::Ar => match (k, k % 100) {
            (1, _) => format!("{k} عنصر"),
            (2, _) => format!("{k} عنصران"),
            (_, 3..=10) => format!("{k} عناصر"),
            (_, 11..=99) => format!("{k} عنصرًا"),
            _ => format!("{k} عنصر"),
        },
        Lang::En | Lang::Cs => format!("{k} item{}", if k == 1 { "" } else { "s" }),
    }
}

/// Top of the empty area below the last details row, or `None` when rows fill the view.
pub(crate) fn empty_below_top(hdr_h: i32, last_bottom: Option<i32>, client_bottom: i32) -> Option<i32> {
    let top = last_bottom.unwrap_or(hdr_h).max(hdr_h);
    (top < client_bottom).then_some(top)
}

/// Paints over comctl32's themed `LVP_COLUMNDETAIL` divider lines below the last row in Details view.
pub(crate) unsafe fn clear_below_rows(list: HWND, dc: HDC, cr: RECT, count: isize) {
    let hdr = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
    let mut hr: RECT = std::mem::zeroed();
    let hdr_h = if !hdr.is_null() && GetWindowRect(hdr, &mut hr) != 0 { hr.bottom - hr.top } else { 0 };
    let last_bottom = if count > 0 {
        let mut r = RECT { left: LVIR_BOUNDS as i32, ..std::mem::zeroed() };
        if SendMessageW(list, LVM_GETITEMRECT, (count - 1) as usize, &mut r as *mut _ as isize) != 0 { Some(r.bottom) } else { Some(cr.bottom) }
    } else {
        None
    };
    if let Some(top) = empty_below_top(hdr_h, last_bottom, cr.bottom) {
        fill_rect_solid(dc, &rc(0, top, cr.right, cr.bottom), listbg());
    }
}

/// The name a details row shows for `name`: of a search hit, which is an absolute path, only the file name.
pub(crate) fn row_title(name: &str, drives: bool, is_dir: bool) -> String {
    if drives { return drive_text(name, 0); }
    let p = Path::new(name);
    let file = if p.is_absolute() { p.file_name().map(|n| n.to_string_lossy()) } else { None };
    crate::shown_name(file.as_deref().unwrap_or(name), false, is_dir)
}

/// Width of the usage bar in This PC's "Free space" column.
pub(crate) const USAGE_W: i32 = 110;

/// The colour of a row or tile card: the selection (stronger while the list has the focus), a soft one under the pointer.
pub(crate) fn card_bg(sel: bool, hot: bool, focus: bool) -> u32 {
    match (sel, focus) {
        (true, true) => mix(listbg(), pal().accent, if hot { 0.26 } else { 0.20 }),
        (true, false) => mix(listbg(), pal().text, 0.10),
        _ if hot => mix(listbg(), pal().text, 0.055),
        _ => listbg(),
    }
}

/// The details rows, painted by hand (NM_CUSTOMDRAW of the list): a rounded accent pill with a marker for the selection,
/// a soft one under the pointer, the name bright and the rest dimmed. The thumbnail view keeps the list's own drawing.
pub unsafe fn list_draw(lp: LPARAM) -> LRESULT {
    let cd = &*(lp as *const NMLVCUSTOMDRAW);
    let list = cd.nmcd.hdr.hwndFrom;
    if overlays::in_layout(list) { return CDRF_DODEFAULT as isize; }
    let (drives, thumbs, grouped_icons) = ST.with(|c| c.try_borrow().map_or((false, true, false), |s| (this_pc(&s.dir) && !searching(), s.thumbs, s.grouped_icons && s.glist == list)));
    if grouped_icons { return grouped_icons_draw(lp); } // the system list's date headings, repainted like the details ones
    if thumbs && drives { return drive_tiles::draw(cd); }
    if thumbs { return overlays::icon_list_draw(cd); }
    let dc = cd.nmcd.hdc;
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(list, &mut cr);
    thread_local! {
        static LIST_METRICS: Cell<(isize, [i32; 5], isize, i32, i32)> = const { Cell::new((0, [0; 5], 0, 0, 0)) };
    }
    let fetch_metrics = || {
        let cw = [
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 0, 0) as i32,
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 1, 0) as i32,
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 2, 0) as i32,
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 3, 0) as i32,
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 4, 0) as i32,
        ];
        let himl = SendMessageW(list, LVM_GETIMAGELIST, LVSIL_SMALL as usize, 0);
        let (mut iw, mut ih) = (0, 0);
        ImageList_GetIconSize(himl as _, &mut iw, &mut ih);
        (list as isize, cw, himl, iw, ih)
    };
    let get_metrics = || {
        let m = LIST_METRICS.get();
        if m.0 == list as isize { m } else { fetch_metrics() }
    };
    match cd.nmcd.dwDrawStage {
        CDDS_PREPAINT => {
            if !overlays::non_empty_rect(cd.nmcd.rc) || cd.dwItemType == overlays::LVCDI_GROUP { return CDRF_DODEFAULT as isize; }
            LIST_METRICS.set(fetch_metrics());
            let wheel=smooth_scroll::preview(list,LV_VIEW_DETAILS).map(|(pos,_)| {
                let hdr=SendMessageW(list,LVM_GETHEADER,0,0) as HWND;
                let mut r=RECT::default();
                if !hdr.is_null() { GetClientRect(hdr,&mut r); }
                (r.bottom,pos)
            });
            if let Some((header, offset)) = wheel.or_else(||capsule::viewport(list)) {
                if detail::paint_viewport(list, dc, cr, drives, header, offset, get_metrics()) { return CDRF_SKIPDEFAULT as isize; }
            }
            overlays::begin_paint_frame(list, dc);
            (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as isize
        }
        CDDS_POSTPAINT => {
            if !overlays::non_empty_rect(cd.nmcd.rc) || cd.dwItemType == overlays::LVCDI_GROUP { return CDRF_DODEFAULT as isize; }
            let items = overlays::take_painted_items(list, dc);
            let Some(_guard) = overlays::try_enter_overlay_paint() else { return CDRF_DODEFAULT as isize };
            let hdr = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
            let mut hr: RECT = std::mem::zeroed();
            let mut top = 0;
            if !hdr.is_null() { GetClientRect(hdr, &mut hr); top = hr.bottom; }
            let n = SendMessageW(list, LVM_GETITEMCOUNT, 0, 0);
            clear_below_rows(list, dc, cr, n);
            // The Explorer list theme draws column lines in the body, but the rows painted above cover them. Draw the
            // dividers over the whole body so they pass over the rows too, aligned with the header separators.
            let cw = get_metrics().1;
            let mut x = 0;
            for w in cw {
                x += w;
                if x > 1 && x < cr.right { fill(dc, rc(x - 1, top, x, cr.bottom), pal().line, 0); }
            }
            if n == 0 {
                // an empty folder says so instead of showing a blank list
                let (f_big, f_txt) = (kept_font(40, 400, winrust_common::style::icon_face()) as HFONT, kept_font(14, 400, ui_face()) as HFONT);
                SetBkMode(dc, TRANSPARENT as i32);
                let mid = cr.bottom / 3;
                let of = SelectObject(dc, f_big);
                text(dc, "\u{E8B7}", rc(0, mid - sc(40), cr.right, mid + sc(10)), mix(listbg(), pal().dim, 0.5), DT_CENTER);
                SelectObject(dc, f_txt);
                let msg = if crate::listing::loading() {
                    tr!("rust_explorer.loading_3")
                } else if SEARCHING.with_borrow(|s| s.is_some()) {
                    if crate::finding::search_live() {
                        tr!("rust_explorer.searching")
                    } else {
                        tr!("rust_explorer.nothing_found")
                    }
                } else if ST.with(|c| c.try_borrow().is_ok_and(|s| crate::is_network(&s.dir))) {
                    tr!("rust_explorer.no_computers_found_network_discovery_may")
                } else {
                    tr!("rust_explorer.this_folder_is_empty")
                };
                text(dc, msg, rc(0, mid + sc(14), cr.right, mid + sc(40)), pal().dim, DT_CENTER);
                SelectObject(dc, of);
            }
            let clip = overlays::clip_rect(dc, cr);
            #[cfg(test)]
            overlays::record_test_overlay_pass(items.len());
            overlays::draw_link_arrows_for(list, dc, cr, clip, true, &items);
            if let Some(mr) = marquee_rect_for(list) {
                draw_marquee(dc, rc(0, top, cr.right, cr.bottom), mr); // the drag box sits above the margins and the rows
            }
            CDRF_DODEFAULT as isize
        }
        CDDS_ITEMPREPAINT => {
            let i = cd.nmcd.dwItemSpec;
            overlays::record_painted_item(list, dc, i);
            let mut r = RECT { left: LVIR_BOUNDS as i32, ..RECT::default() };
            SendMessageW(list, LVM_GETITEMRECT, i, &mut r as *mut _ as isize);
            detail::detail_row(list, dc, cr, drives, i, r, get_metrics())
        }
        _ => CDRF_DODEFAULT as isize,
    }
}
