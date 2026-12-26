//! Windows Start and Oxid consume different preferences. Present only
//! the active pair and keep the other pair intact on a section reset.
use super::*;
use i18n::style::{self as st, GlassCfg};

fn update_oxid(edit: impl FnOnce(&mut GlassCfg)) {
    if !crate::mac() || bar_settings_locked() { return; }
    let mut cfg = st::glass_cfg();
    let before = (cfg.store, cfg.recent);
    edit(&mut cfg);
    if before == (cfg.store, cfg.recent) { return; }
    if let Err(e) = st::save_glass(&cfg) {
        unsafe { MessageBoxW(WIN.get(), wide(&e.to_string()).as_ptr(), wide(title()).as_ptr(), MB_ICONERROR); }
        return;
    }
    st::broadcast();
}

pub(super) fn reset_active() {
    if crate::mac() {
        update_oxid(|cfg| {
            cfg.store = st::GLASS_DEFAULT.store;
            cfg.recent = st::GLASS_DEFAULT.recent;
        });
    } else {
        crate::set_opt(Opt::NoStore, 0);
        crate::fly::set_windows_recent_layout(crate::StartRecentLayout::Off);
    }
}

pub(super) fn store_row() -> Row {
    let label = t!("Баннер магазина модов в Пуске", "Mod store banner in Start", ja: "スタートの MOD ストア バナー", pt: "Faixa da loja de mods no Iniciar", zh: "开始菜单里的模组商店横幅", es: "Banner de la tienda de mods en Inicio", de: "Mod-Store-Banner im Start", fr: "Bannière de la boutique de mods dans Démarrer", tr: "Başlat'ta mod mağazası afişi", tw: "「開始」功能表中的模組商店橫幅", ko: "시작 메뉴의 모드 스토어 배너", uk: "Банер крамниці модів у Пуску");
    if crate::mac() {
        toggle(label, st::glass_cfg().store, || update_oxid(|cfg| cfg.store = !cfg.store)).hint("Oxid")
    } else {
        toggle(label, crate::opt(Opt::NoStore) == 0, || {
            if !crate::mac() {
                flip(Opt::NoStore);
                unsafe { relook(true); }
            }
        })
    }
}

fn oxid_counts(current: u8) -> Vec<(u8, String)> {
    let off = t!("Выкл.", "Off", ja: "オフ", pt: "Desligado", zh: "关", cs: "Vyp.", es: "No", de: "Aus", fr: "Non", tr: "Kapalı", tw: "關閉", ko: "끔", uk: "Вимк.");
    // Match oxid-settings. Preserve and display a hand-edited valid count.
    let mut counts = vec![0, 4, 6, 8];
    if !counts.contains(&current) { counts.push(current); counts.sort_unstable(); }
    counts.into_iter().map(|n| (n, if n == 0 { off.to_string() } else { n.to_string() })).collect()
}

pub(super) fn recent_row() -> Row {
    let label = t!("Недавние приложения в Пуске", "Recent apps in Start", zh: "开始菜单的最近应用", es: "Aplicaciones recientes en Inicio", tw: "開始功能表的最近應用程式", uk: "Нещодавні програми в Пуску");
    if crate::mac() {
        let n = st::glass_cfg().recent;
        return choice(label, &oxid_counts(n), n, |v| update_oxid(|cfg| cfg.recent = v)).hint("Oxid");
    }
    choice(label, &[
            (crate::StartRecentLayout::Off, t!("Выкл", "Off", zh: "关闭", es: "Desactivado", tw: "關閉", uk: "Вимк").into()),
            (crate::StartRecentLayout::Horizontal, t!("Значки в ряд", "Horizontal icons", zh: "横排图标", es: "Iconos horizontales", tw: "橫排圖示", uk: "Значки в ряд").into()),
            (crate::StartRecentLayout::Vertical, t!("Список", "Vertical list", zh: "竖排列表", es: "Lista vertical", tw: "直向清單", uk: "Список").into()),
        ], crate::start_recent_layout(), |layout| {
            if !crate::mac() { crate::fly::set_windows_recent_layout(layout); }
        })
            .hint(t!("Только приложения из этого меню. История очищается при выключении настройки или выходе панели.", "Only apps opened from this Start menu. Off or exiting the bar clears this session's history.", zh: "仅记录从此开始菜单打开的应用。关闭此设置或退出任务栏会清空本次记录。", es: "Solo las aplicaciones abiertas desde este menú Inicio. Al desactivarlo o salir de la barra se borra el historial de esta sesión.", tw: "僅記錄從此開始功能表開啟的應用程式。關閉此設定或結束工作列會清除這次的記錄。", uk: "Лише програми з цього меню «Пуск». Історія очищується після вимкнення параметра або виходу з панелі."))
}

#[cfg(test)]
#[test]
fn oxid_choices_match_native_and_keep_nonstandard_counts() {
    for active in 0..=12 {
        let values = oxid_counts(active).into_iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(values.iter().filter(|&&v| v == active).count(), 1);
        assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
        if [0,4,6,8].contains(&active) { assert_eq!(values, [0,4,6,8]); }
    }
}
