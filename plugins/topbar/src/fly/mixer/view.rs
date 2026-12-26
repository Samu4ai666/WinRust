use super::*;

const ROW: i32 = 66;
const TOP: i32 = 57;
const FOOT: i32 = 45;
pub(super) fn capacity(h: i32) -> usize { ((h - FOOT - TOP) / ROW).max(1) as usize }
fn slider(w: i32, y: i32) -> RECT { r(56, y + 24, w - 24, y + 59) }
pub(super) fn bounds(w: i32) -> (i32, i32) { slider_drag::bounds(slider(w,0), false) }
fn mute(y: i32) -> RECT { r(21, y+11, 55, y+49) }
fn back() -> RECT { r(14, 11, 50, 47) }
fn legacy(w: i32) -> RECT { r(w-53, 11, w-15, 47) }
fn prev(h: i32) -> RECT { r(15,h-43,53,h-7) }
fn next(w:i32,h:i32) -> RECT { r(w-53,h-43,w-15,h-7) }

pub(super) fn hit(p: &Page, w: i32, h: i32, x: i32, y: i32) -> Option<Hit> {
    let inside = |a: RECT| x>=a.left && x<a.right && y>=a.top && y<a.bottom;
    if inside(back()) { return Some(Hit::Back); }
    if inside(legacy(w)) { return Some(Hit::Legacy); }
    if p.scroll>0 && inside(prev(h)) { return Some(Hit::Prev); }
    if p.scroll+capacity(h)<p.rows.len() && inside(next(w,h)) { return Some(Hit::Next); }
    for (j,i) in (p.scroll..p.rows.len()).take(capacity(h)).enumerate() {
        let top = TOP + j as i32 * ROW;
        if inside(mute(top)) { return Some(Hit::Mute(i)); }
        let rc = slider(w,top);
        if inside(rc) && x < rc.right - sc(SL_PCT_W) { return Some(Hit::Slider(i)); }
    }
    None
}

pub(in crate::fly) unsafe fn paint(dc:HDC,w:i32,h:i32,txt:HFONT,small:HFONT,glyph:HFONT,semi:HFONT) {
    PAGE.with_borrow(|slot| {
        let Some(p) = slot else { return };
        let bg = card();
        let ink = pal().text;
        let button = |rc:RECT, a:Hit, face:&str, color:u32| {
            glow(dc, 7_000_000 + rc.top*4096 + rc.left, p.hot==Some(a), rc, bg, mix(bg,ink,0.12),sc(16));
            SelectObject(dc, glyph);
            text(dc,face,rc,color,DT_CENTER);
        };
        button(back(),Hit::Back,"\u{E72B}",ink);
        button(legacy(w),Hit::Legacy,"\u{E8A7}",pal().dim);
        SelectObject(dc,semi);
        text(dc,t!("Микшер громкости", "Volume mixer", ja: "音量ミキサー", pt: "Mixer de volume", zh: "音量合成器", cs: "Směšovač hlasitosti", es: "Mezclador de volumen", de: "Lautstärkemixer", fr: "Mélangeur de volume", tr: "Ses düzeyi karıştırıcısı", tw: "音量混音器", ko: "볼륨 믹서", uk: "Мікшер гучності"),r(56,8,w-56,50),ink,DT_LEFT);
        let count = capacity(h);
        if p.rows.is_empty() {
            let label = if p.failed {
                t!("Звук недоступен", "Audio unavailable", ja: "音声なし", pt: "Áudio indisponível", zh: "音频不可用", cs: "Zvuk není dostupný", es: "Audio no disponible", de: "Audio nicht verfügbar", fr: "Audio indisponible", tr: "Ses kullanılamıyor", tw: "音訊無法使用", ko: "오디오 사용 불가", uk: "Звук недоступний")
            } else if p.waiting { "…" } else {
                t!("Нет приложений со звуком", "No apps playing audio", ja: "再生中のアプリなし", pt: "Nenhum app com áudio", zh: "没有应用播放音频", cs: "Žádné aplikace se zvukem", es: "Sin aplicaciones con audio", de: "Keine Apps mit Ton", fr: "Aucune application audio", tr: "Ses çalan uygulama yok", tw: "沒有正在播放音訊的應用程式", ko: "재생 중인 앱 없음", uk: "Немає програм зі звуком")
            };
            SelectObject(dc,txt);
            text(dc,label,r(16,TOP,w-16,h-FOOT),pal().dim,DT_CENTER);
        }
        for (j,(i,row)) in p.rows.iter().enumerate().skip(p.scroll).take(count).enumerate() {
            let y = TOP + j as i32 * ROW;
            let rc = r(14,y,w-14,y+ROW-6);
            draw::surface(dc,rc,bg,sc(17));
            let hot = p.hot == Some(Hit::Slider(i)) || p.focus == Some(i);
            glow(dc, 8_000_000 + j as i32, hot, rc, bg, mix(bg,pal().accent,0.09),sc(17));
            button(mute(y),Hit::Mute(i),if row.muted { "\u{E74F}" } else { "\u{E767}" }, if row.muted { BAD } else { ink });
            SelectObject(dc,txt);
            text(dc,&row.name,r(64,y+3,w-32,y+28),ink,DT_LEFT);
            draw::track(dc,slider(w,y),row.level);
            SelectObject(dc,small);
            let level_ink = i18n::style::atmos::current().filter(|_| row.muted).map_or(pal().dim, |t| t.bad);
            text(dc,&format!("{}%",(row.level*100.).round() as i32),r(w-70,y+24,w-27,y+59),level_ink,DT_RIGHT);
        }
        if p.scroll>0 { button(prev(h), Hit::Prev,"\u{E70E}",ink); }
        if p.scroll+count<p.rows.len() { button(next(w,h), Hit::Next,"\u{E70D}",ink); }
        SelectObject(dc,small);
        let n = p.rows.len();
        if n>count {
            text(dc,&format!("{}–{}  /  {}",p.scroll+1,(p.scroll+count).min(n),n),r(54,h-44,w-54,h-6),pal().dim,DT_CENTER);
        } else {
            OUTPUT_NAME.with_borrow(|s| text(dc,s,r(24,h-44,w-24,h-6),pal().dim,DT_CENTER));
        }
    });
}

pub(super) unsafe fn drag_frame(hw: HWND, w: i32, h: i32) -> bool {
    PAGE.with_borrow(|slot| {
        let Some(p) = slot else { return false; };
        let Some(i) = p.drag else { return false; };
        if !(p.scroll..p.scroll + capacity(h)).contains(&i) || p.focus != Some(i) { return false; }
        let row = &p.rows[i];
        let ink = i18n::style::atmos::current().filter(|_| row.muted).map_or(pal().dim, |t| t.bad);
        let rc = slider(w, TOP + (i - p.scroll) as i32 * ROW);
        draw::redraw_track(hw, rc, row.level, (row.level * 100.).round() as i32, ink, true)
    })
}
