//! Quick settings visibility. The saved order always includes hidden tiles, so
//! showing one again restores its place even after the visible ones are moved.
use super::*;

thread_local! {
    static HIDDEN: Cell<Option<u16>> = const { Cell::new(None) };
}

fn path() -> std::path::PathBuf {
    order_file().with_file_name("tiles-hidden.txt")
}

fn parse(text: &str) -> u16 {
    text.trim_start_matches('\u{feff}').split_whitespace()
        .filter_map(|s| s.parse::<u8>().ok()).filter(|&id| id < TILES)
        .fold(0, |mask, id| mask | (1 << id))
}

fn encode(mask: u16) -> String {
    (0..TILES).filter(|&id| mask & (1 << id) != 0).map(|id| id.to_string()).collect::<Vec<_>>().join(" ")
}

fn hidden() -> u16 {
    if let Some(mask) = HIDDEN.get() { return mask; }
    let mask = std::fs::read_to_string(path()).map_or(0, |text| parse(&text));
    HIDDEN.set(Some(mask));
    mask
}

fn save(mask: u16) -> std::io::Result<()> {
    winrust_common::style::write_atomic_bytes(&path(), encode(mask).as_bytes())?;
    HIDDEN.set(Some(mask));
    TILE_T.set(0);
    Ok(())
}

pub(crate) fn toggle(id: u8) -> std::io::Result<()> {
    debug_assert!(id < TILES);
    save(hidden() ^ (1 << id))
}

pub(crate) fn reset() -> std::io::Result<()> {
    if hidden() == 0 { return Ok(()); }
    save(0)
}

pub(crate) fn choices() -> Vec<(u8, bool)> {
    let mask = hidden();
    visible_order(order(), tile_caps()).into_iter().map(|id| (id, mask & (1 << id) == 0)).collect()
}

fn visible(mut ids: Vec<u8>, mask: u16) -> Vec<u8> {
    ids.retain(|&id| mask & (1 << id) == 0);
    ids
}

pub(in crate::fly) fn filtered(o: [u8; TILES as usize], caps: TileCaps) -> Vec<u8> {
    visible(visible_order(o, caps), hidden())
}

pub(super) fn glass_sliders(n: usize) -> i32 {
    if n <= 4 {
        QM + n.div_ceil(2) as i32 * (Q_WIDE.1 + 8)
    } else {
        Q_ROUND_Y + round_rows(n) * Q_ROUND.1 + 6
    }
}

/// Use the same names in the flyout, its settings page and settings search.
pub(crate) fn label(id: u8) -> &'static str {
    match id {
        0 => "Wi‑Fi",
        1 => t!("Bluetooth", "Bluetooth", ja: "Bluetooth", pt: "Bluetooth", zh: "蓝牙", es: "Bluetooth", tw: "藍牙", uk: "Bluetooth"),
        2 => t!("Авиарежим", "Airplane mode", ja: "機内モード", pt: "Modo avião", zh: "飞行模式", es: "Modo avión", de: "Flugzeugmodus", fr: "Mode avion", tr: "Uçak modu", tw: "飛航模式", uk: "Режим польоту"),
        3 => t!("Спец. возможности", "Accessibility", ja: "アクセシビリティ", pt: "Acessibilidade", zh: "辅助功能", es: "Accesibilidad", de: "Barrierefreiheit", fr: "Accessibilité", tr: "Erişilebilirlik", tw: "協助工具", uk: "Спец. можливості"),
        4 => t!("Экономия энергии", "Energy saver", ja: "省エネ", pt: "Economia de energia", zh: "节能模式", es: "Modo ahorro", de: "Energiesparmodus", fr: "Économiseur d’énergie", tr: "Enerji tasarrufu", tw: "省電模式", uk: "Енергозбереження"),
        5 => t!("Субтитры", "Live captions", ja: "ライブ キャプション", pt: "Legendas ao vivo", zh: "实时字幕", es: "Subtítulos", de: "Live-Untertitel", fr: "Sous-titres en direct", tr: "Canlı altyazılar", tw: "即時字幕", uk: "Субтитри наживо"),
        6 => t!("Точка доступа", "Mobile hotspot", ja: "モバイル ホットスポット", pt: "Hotspot móvel", zh: "移动热点", es: "Zona Wi-Fi", de: "Mobiler Hotspot", fr: "Point d’accès mobile", tr: "Mobil erişim noktası", tw: "行動熱點", uk: "Мобільна точка доступу"),
        7 => t!("Ночной свет", "Night light", ja: "夜間モード", pt: "Luz noturna", zh: "去蓝光模式", cs: "Noční osvětlení", es: "Luz nocturna", de: "Nachtlicht", fr: "Éclairage nocturne", tr: "Gece ışığı", tw: "夜間光線", ko: "야간 모드", uk: "Нічне світло"),
        8 => t!("Проецировать", "Project", ja: "表示", pt: "Projetar", zh: "投影", es: "Proyectar", de: "Projizieren", fr: "Projeter", tr: "Yansıt", tw: "投影", uk: "Проєктувати"),
        9 => "VPN",
        10 => t!("Режим Windows", "Windows mode", zh: "深浅色模式", tw: "深淺色模式", ja: "Windows のモード", pt: "Modo do Windows", cs: "Režim Windows", es: "Modo de Windows", de: "Windows-Modus", fr: "Mode Windows", tr: "Windows modu", ko: "Windows 모드", uk: "Режим Windows"),
        11 => t!("Не беспокоить", "Do not disturb", ja: "応答不可", pt: "Não incomodar", zh: "勿扰", cs: "Nerušit", es: "No molestar", de: "Nicht stören", fr: "Ne pas déranger", tr: "Rahatsız etmeyin", tw: "勿擾模式", ko: "방해 금지", uk: "Не турбувати"),
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_round_trips_and_ignores_unknown_ids() {
        assert_eq!(parse(""), 0);
        assert_eq!(encode(parse("\u{feff}5 3 3 bad -1 12 4 255")), "3 4 5");
        assert!((0..TILES).all(|id| !label(id).is_empty()));
        for mask in 0..(1 << TILES) {
            assert_eq!(parse(&encode(mask)), mask);
        }
    }

    #[test]
    fn hidden_tiles_keep_their_order_across_drags_and_reset() {
        let caps = TileCaps { wifi: false, bluetooth: false, airplane: false, hotspot: false, vpn: false };
        let o = parse_order("");
        let hidden = parse("3 4 5");
        let shown = visible(visible_order(o, caps), hidden);
        assert_eq!(shown, [7, 8, 10, 11]);
        assert_eq!(tile_rows_for(shown.len()), 2);
        let reordered = moved(o, 10, 7);
        assert_eq!(visible(visible_order(reordered, caps), hidden), [10, 7, 8, 11]);
        assert_eq!(visible(visible_order(reordered, caps), 0), [3, 4, 5, 10, 7, 8, 11]);
        assert!(visible(visible_order(o, caps), u16::MAX).is_empty());
        assert_eq!(tile_rows_for(0), 0);
    }

    #[test]
    fn glass_reserves_room_only_for_visible_rows() {
        assert_eq!(glass_sliders(0), QM);
        assert_eq!(glass_sliders(1), glass_sliders(2));
        assert!(glass_sliders(3) > glass_sliders(2));
        assert!(glass_sliders(5) > glass_sliders(4));
        assert_eq!(glass_sliders(9), Q_ROUND_Y + Q_ROUND.1 + 6);
        assert!(glass_sliders(10) > glass_sliders(9));
    }
}
