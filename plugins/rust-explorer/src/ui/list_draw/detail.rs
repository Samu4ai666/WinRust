#![allow(unsafe_op_in_unsafe_fn)]
use super::*;

type Metrics = (isize, [i32; 5], isize, i32, i32);

pub(super) unsafe fn detail_row(list: HWND, dc: HDC, cr: RECT, drives: bool, i: usize, r: RECT, metrics: Metrics) -> LRESULT {
    let row = ST.with(|c| {
        let st = c.try_borrow().ok()?;
        let r = st.rows.get(i)?;
        let fetch = (r.icon < 0 && !r.hdr).then(|| (st.dir.clone(), r.name.clone(), r.dir));
        Some((r.name.clone(), r.dir, r.shown_time(), r.size, r.avail, r.icon, r.hdr, fetch))
    });
    let Some((name, is_dir, time, size, avail, mut icon, hdr, fetch)) = row else { return CDRF_DODEFAULT as isize };
    if let Some((dir, fname, fdir)) = fetch {
        icon = icon_soon(GetParent(list), &dir, i, &fname, fdir);
    }
    let clip = if hdr || !clipcue::any() { clipcue::NONE } else { clipcue::state(&ST.with_borrow(|st| crate::exact::row_path(&st.dir, &name))) };
    let right = fitted::rows_right(list, cr.right);
    let base = listbg();
    let row_bg = zebra::stripe_bg(base, winrust_common::style::style().light(), zebra::on(), i, hdr);
    let row_r = rc(0, r.top, cr.right, r.bottom);
    fill_rect_solid(dc, &row_r, row_bg);
    if hdr {
        // a group heading: a chevron (folded / unfolded) and its name in the accent colour, never highlighted
        let folded = ST.with_borrow(|st| st.collapsed.contains(&name[1..]));
        draw_group_heading(dc, rc(r.left, r.top, right, r.bottom), &name[1..], folded, ROWHOT.get() == i as isize);
        return CDRF_SKIPDEFAULT as isize;
    }
    let sel = SendMessageW(list, LVM_GETITEMSTATE, i, (LVIS_SELECTED | LVIS_DROPHILITED) as isize) as u32 & (LVIS_SELECTED | LVIS_DROPHILITED) != 0; // or a drag is over it
    let hot = ROWHOT.get() == i as isize;
    let focus = GetFocus() == list;
    let spacing = compact::cur();
    let pill = rc(sc(CARD_X), r.top + sc(spacing.card_top), right - sc(CARD_X), r.bottom - sc(spacing.card_bottom));
    let bg = card_bg(sel, hot, focus);
    let card = if bg != base { bg } else { row_bg };
    if clip == clipcue::COPY {
        // a copied file waiting to be pasted: a thin accent outline round the row
        fill(dc, pill, mix(base, pal().accent, 0.55), sc(10));
        fill(dc, rc(pill.left + 1, pill.top + 1, pill.right - 1, pill.bottom - 1), card, sc(10) - 2);
    } else if bg != base { fill(dc, pill, bg, sc(10)); }
    if sel { fill(dc, rc(pill.left, pill.top + sc(8), pill.left + sc(3), pill.bottom - sc(8)), if focus { pal().accent } else { pal().dim }, sc(3)); }
    if checks::on() && !drives && (sel || hot) { checks::draw(dc, checks::row_box(r.left, pill), sel); }
    // columns from the header widths cached in CDDS_PREPAINT (left of the row = minus the horizontal scroll)
    let (_, cw, himl, iw, ih) = metrics;
    let x = [r.left, r.left + cw[0], r.left + cw[0] + cw[1], r.left + cw[0] + cw[1] + cw[2], r.left + cw[0] + cw[1] + cw[2] + cw[3]];
    let seen = |r: RECT| RectVisible(dc, &r) != 0; // a dragged divider repaints only what is right of it
    let icon_seen = icon >= 0 && seen(rc(0, r.top, x[0] + icon_x() + iw, r.bottom));
    if icon_seen && clip == clipcue::CUT { draw_dimmed(himl, icon, dc, x[0] + icon_x(), (pill.top + pill.bottom - ih) / 2, iw, ih); } // a cut file waits half-faded, like in Explorer
    else if icon_seen { ImageList_Draw(himl as _, icon, dc, x[0] + icon_x(), (pill.top + pill.bottom - ih) / 2, ILD_TRANSPARENT); }
    let (f_name, f_det) = list_fonts();
    SetBkMode(dc, TRANSPARENT as i32);
    let of = SelectObject(dc, f_name as HFONT);
    let shown = row_title(&name, drives, is_dir);
    if EDIT_ROW.get() == i as isize {
        let er = EDIT_RECT.get();
        let frame = rc(er.left - sc(5), er.top - sc(3), er.right + sc(5), er.bottom + sc(3));
        fill(dc, frame, pal().line, sc(5));
        fill(dc, rc(frame.left + 1, frame.top + 1, frame.right - 1, frame.bottom - 1), self::pill(), sc(4));
        fill(dc, rc(frame.left + 1, frame.bottom - sc(2), frame.right - 1, frame.bottom), pal().accent, sc(2));
    } else if seen(rc(x[0], r.top, x[1], r.bottom)) {
        text(dc, &shown, rc(x[0] + icon_x() + iw + sc(12), pill.top, x[1] - sc(8), pill.bottom), clipcue::ink(pal().text, card, clip), DT_LEFT);
    }
    SelectObject(dc, f_det as HFONT);
    let dim = clipcue::ink(if sel { mix(pal().dim, pal().text, 0.45) } else { pal().dim }, card, clip);
    let details = if drives { drive_text(&name, 1) } else { friendly_date(time) };
    text(dc, &details, rc(x[1] + sc(CELL_LEFT), pill.top, x[2] - sc(CELL_RIGHT), pill.bottom), dim, DT_LEFT);
    if let Some(cap) = if drives { drive_info(&name).and_then(|d| d.2) } else { None } {
        // how full the drive is, right of its free space; a column too narrow for both keeps the number
        let (right, mid) = (x[2] - sc(10), (pill.top + pill.bottom) / 2);
        if x[1] + sc(20) + label_width(dc, &details) <= right - sc(USAGE_W) {
            usage_bar(dc, rc(right - sc(USAGE_W), mid - sc(3), right, mid - sc(3) + sc(7)), card, cap);
        }
    }
    let kind = if drives { drive_text(&name, 2) } else { type_text(&name, is_dir) };
    text(dc, &kind, rc(x[2] + sc(CELL_LEFT), pill.top, x[3] - sc(CELL_RIGHT), pill.bottom), dim, DT_LEFT | DT_PATH_ELLIPSIS);
    if cw[3] > 0 {
        let value = if drives { Some(drive_text(&name, 3)) } else if size != SIZE_UNKNOWN {
            Some(size_text(size))
        } else if is_dir { smart::preview(&name) } else { None };
        if let Some(value) = value { text(dc, &value, size_cell(RECT { right: x[4].min(pill.right), ..pill }, cw[3]), dim, DT_RIGHT); }
    }
    if cw[4] > 0 {
        let av = crate::availability::text(avail);
        if !av.is_empty() { text(dc, av, rc(x[4] + sc(CELL_LEFT), pill.top, x[4] + cw[4] - sc(CELL_RIGHT), pill.bottom), dim, DT_LEFT | DT_END_ELLIPSIS); }
    }
    SelectObject(dc, of);
    CDRF_SKIPDEFAULT as isize
}

pub(super) unsafe fn paint_viewport(list: HWND, dc: HDC, cr: RECT, drives: bool, header: i32, offset: i64, metrics: Metrics) -> bool {
    let count = SendMessageW(list, LVM_GETITEMCOUNT, 0, 0);
    let native = SendMessageW(list, LVM_GETTOPINDEX, 0, 0);
    let mut r = RECT { left: LVIR_BOUNDS as i32, ..RECT::default() };
    if native < 0 || native >= count || SendMessageW(list, LVM_GETITEMRECT, native as usize, &mut r as *mut _ as isize) == 0 { return false; }
    let pitch = r.bottom - r.top;
    if pitch <= 0 || cr.bottom <= header { return false; }
    let saved = SaveDC(dc);
    if saved == 0 { return false; }
    IntersectClipRect(dc, 0, header, cr.right, cr.bottom);
    let mut i = (offset / pitch as i64) as usize;
    r.top -= (offset % pitch as i64) as i32;
    while i < count as usize && r.top < cr.bottom {
        r.bottom = r.top + pitch;
        if detail_row(list, dc, cr, drives, i, r, metrics) == CDRF_DODEFAULT as isize {
            paint::fill_flat(dc, rc(0, r.top, cr.right, r.bottom), listbg(), 0);
        }
        r.top = r.bottom;
        i += 1;
    }
    if r.top < cr.bottom { paint::fill_flat(dc, rc(0, r.top, cr.right, cr.bottom), listbg(), 0); }
    RestoreDC(dc, saved);
    true
}
