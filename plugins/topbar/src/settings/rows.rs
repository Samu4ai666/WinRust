//! Bar settings: section row dispatch and policy lock banner.

use super::*;

pub(super) unsafe fn rows(s: usize) -> Vec<Row> {
    let mut v = match s {
        0 => rows_look::theme_rows(),
        1 => rows_look::saved_looks_rows(),
        2 => rows_bar::position_rows(),
        3 => rows_bar::buttons_rows(),
        4 => rows_extra::windows_rows(),
        5 => rows_extra::island_rows(),
        6 => shot_rows(),
        7 => rows_extra::language_rows(),
        9 => rows_extra::barmenu_rows(),
        10 => clock_format::rows(),
        11 => fly::tiles::visibility::choices().into_iter().map(|(id, shown)| {
            toggle(fly::tiles::visibility::label(id), shown, move || {
                check_tile_save(fly::tiles::visibility::toggle(id));
            })
        }).collect(),
        RESET_PAGE => rows_extra::reset_rows(),
        _ => return Vec::new(),
    };
    if s == RESET_PAGE { v.splice(..0, snapshot::rows()); }
    if bar_settings_locked() && s != 7 {
        v.insert(0, Row::new(t!("Настройки панели заблокированы политикой (NoSetTaskbar)", "Bar settings are locked by policy (NoSetTaskbar)", ja: "ポリシー (NoSetTaskbar) によりバー設定はロックされています", pt: "Configurações da barra bloqueadas pela política (NoSetTaskbar)", zh: "任务栏设置已被策略 (NoSetTaskbar) 锁定", es: "La configuración de la barra está bloqueada por directiva (NoSetTaskbar)", tw: "工作列設定已由原則 (NoSetTaskbar) 鎖定", uk: "Налаштування панелі заблоковано політикою (NoSetTaskbar)"), Kind::Note, |_| {}));
    }
    v
}

pub(super) fn check_tile_save(result: std::io::Result<()>) {
    if let Err(e) = result {
        let msg = t!("Не удалось сохранить видимость плиток", "Could not save tile visibility", ja: "タイルの表示設定を保存できません", pt: "Não foi possível salvar a visibilidade dos blocos", zh: "无法保存磁贴可见性", es: "No se pudo guardar la visibilidad de los mosaicos", de: "Kachelsichtbarkeit konnte nicht gespeichert werden", fr: "Impossible d’enregistrer la visibilité des tuiles", tr: "Kutucuk görünürlüğü kaydedilemedi", tw: "無法儲存磚的顯示設定", uk: "Не вдалося зберегти видимість плиток", cs: "Nelze uložit viditelnost dlaždic", ko: "타일 표시 설정을 저장할 수 없습니다");
        unsafe { MessageBoxW(WIN.get(), wide(&format!("{msg}\n{e}")).as_ptr(), wide(title()).as_ptr(), MB_ICONERROR); }
    }
}
