//! Bar settings: per-section reset logic.

use super::*;

pub(super) const RESET_PAGE: usize = 8;

pub(super) fn section_reset_visible(s: usize, query: &str) -> bool {
    query.is_empty() && matches!(s, 0..=7 | 9..=11)
}

pub(super) unsafe fn reset_section(h: HWND, s: usize) {
    use i18n::style::{self as st, Style};
    if !section_reset_visible(s, "") || (bar_settings_locked() && s != 7) {
        RESET_ARMED.set(false);
        InvalidateRect(h, null(), 0);
        return; // the policy forbids changing bar settings: their reset too, as in `activate`
    }
    macro_rules! off {
        ($($o:expr),*) => {{ $(crate::set_opt($o, 0));* }};
    }
    match s {
        0 => {
            if st::atmos::current().is_some() {
                st::set_bar_opacity(100); // the custom palette is hidden, keep it intact
            } else {
                st::Theme { name: String::new(), style: Style::Normal, colors: [u32::MAX; 7], opacity: 100 }.apply();
            }
            off!(Opt::PreviewGlass, Opt::DimIdle, Opt::DimStrength, Opt::DimDelay);
            relook(false);
        }
        1 => {
            st::save_themes(&[]);
            let _ = st::set_windows_looks(&Default::default());
            relook(true);
        }
        2 => {
            st::reset_side();
            st::set_bar_size(1);
            st::set_icon_size(60);
            st::set_autohide_mode(st::AutoHide::Off);
            st::set_floating(false);
            off!(Opt::HideDelay, Opt::FitContent, Opt::AppIconPx, Opt::NoIconContrast, Opt::IndicatorStyle, Opt::Attention, Opt::FontPct, Opt::FloatDock, Opt::DockSpace, Opt::Spacing, Opt::TrayIconPx, Opt::NoChargeAnim, Opt::SideTitles);
            reload_icons();
            refresh_buttons();
            second::invalidate();
            relook(true);
        }
        3 => {
            st::set_align_left(!i18n::win11());
            st::set_start_left(false);
            st::set_tray_all(false);
            off!(Opt::StartProgram, Opt::StartFirst, Opt::NeverCombine, Opt::NoSearch, Opt::SearchPill, Opt::NoTaskView, Opt::StartGrid, Opt::StartAll, Opt::NoDiscordCount, Opt::Keyboard, Opt::NoLang, Opt::NoNet, Opt::NoGear, Opt::NoStartPins, Opt::RecycleBin, Opt::PowerOrder, Opt::CpuWidget, Opt::MemWidget, Opt::GpuWidget, Opt::NetWidget, Opt::CompactStats);
            start_controls::reset_active();
            crate::set_power_shown(true);
            refresh_buttons();
            second::invalidate();
            relook(true);
        }
        4 => {
            crate::set_stick(false);
            st::set_alttab_per_monitor(false);
            off!(Opt::OwnMonitor, Opt::MenuClick, Opt::PreviewDelay, Opt::GroupClick, Opt::MidNew, Opt::WheelWindow, Opt::NoDragSnap, Opt::NoKill, Opt::BigAltTab, Opt::NoAltHover, Opt::NoToasts, Opt::NoLowBattery, Opt::SecondNoStart, Opt::SecondNoPins, Opt::SecondNoTray, Opt::SecondNoClock);
            crate::barmon::set_chosen("");
            second::set_enabled(true);
            second::invalidate();
            crate::refresh_windows();
            relook(false);
        }
        5 => {
            off!(Opt::Island, Opt::IslandNotch, Opt::IslandStats, Opt::IslandSpeed, Opt::IslandDelay, Opt::IslandQuiet, Opt::IslandAlertSize, Opt::IslandFullscreen);
            island::update();
        }
        6 => {
            crate::clip::toolbar::reset();
            off!(Opt::NoSnip, Opt::ShotAlways, Opt::PrtScRegion, Opt::PrtScWindows, Opt::ShotNoClip, Opt::ShotNoFile, Opt::ShotFormat, Opt::ShotQuality, Opt::ShotUpload, Opt::ShotKey, Opt::ShotLens, Opt::ColorRgb, Opt::ShotHint);
        }
        7 => {
            // the default is Windows' own display language: the choice file goes away, the reload follows Windows
            if let Some(f) = std::env::var_os("ProgramData").map(|p| std::path::PathBuf::from(p).join("WinRust").join("lang.txt")) {
                _ = std::fs::remove_file(f);
            }
            i18n::reload_lang();
            InvalidateRect(BAR.load(Relaxed) as HWND, null(), 0);
        }
        // the Bar menu section: its order, lock and hints, nothing else
        9 => {
            _ = std::fs::remove_file(crate::barmenu::file());
            _ = std::fs::remove_file(crate::arrange::lock_file());
            crate::arrange::LOCK.store(0xFF, Relaxed);
            off!(Opt::NoMenuHints);
        }
        10 => clock_format::reset(),
        11 => check_tile_save(fly::tiles::visibility::reset()),
        _ => return,
    }
    RESET_ARMED.set(false);
    InvalidateRect(h, null(), 0);
}

// A search result navigates here. Only the actual row can request a full
// reset, and the message box has an explicit, default-safe cancel choice.
pub(super) unsafe fn confirm_reset_all(h: HWND) {
    let allowed = || WIN.get() == h && IsWindow(h) != 0 && SEC.get() == RESET_PAGE
        && Q.with_borrow(|q| q.trim().is_empty()) && !bar_settings_locked();
    if !allowed() { return; }
    let question = t!(
        "Сбросить настройки панели, включая вид, кнопки, часы, значки трея, плитки и порядок меню? Расположение будет разблокировано, история недавних приложений «Пуска» очищена. Сохранённые виды и снимки настроек останутся.",
        "Reset bar settings, including appearance, buttons, clock, tray icons, tiles and menu order? This unlocks the layout and clears Start’s recent app history. Saved looks and snapshots are kept.",
        ja: "外観、ボタン、時計、トレイアイコン、タイル、メニューの順序を含むバーの設定をリセットしますか？配置のロックが解除され、スタートの最近のアプリ履歴が消去されます。保存した外観とスナップショットは残ります。",
        pt: "Redefinir a barra, incluindo aparência, botões, relógio, ícones da bandeja, blocos e ordem do menu? O layout será desbloqueado e o histórico de aplicativos recentes do Iniciar será apagado. Os visuais e instantâneos salvos serão mantidos.",
        zh: "重置栏设置，包括外观、按钮、时钟、托盘图标、磁贴和菜单顺序？布局将解锁，开始菜单的最近应用历史将清空。已保存的外观和快照将保留。",
        cs: "Obnovit nastavení panelu včetně vzhledu, tlačítek, hodin, ikon oznamovací oblasti, dlaždic a pořadí nabídky? Rozložení se odemkne a historie nedávných aplikací v nabídce Start se smaže. Uložené vzhledy a snímky zůstanou.",
        es: "¿Restablecer la barra, incluidos el aspecto, los botones, el reloj, los iconos de la bandeja, los mosaicos y el orden del menú? Se desbloqueará el diseño y se borrará el historial de aplicaciones recientes de Inicio. Se conservarán los aspectos y las instantáneas guardados.",
        de: "Leisteneinstellungen einschließlich Design, Schaltflächen, Uhr, Infobereich, Kacheln und Menüreihenfolge zurücksetzen? Die Anordnung wird entsperrt und der Verlauf der zuletzt verwendeten Apps im Startmenü gelöscht. Gespeicherte Designs und Momentaufnahmen bleiben erhalten.",
        fr: "Réinitialiser la barre, y compris l’apparence, les boutons, l’horloge, les icônes de notification, les vignettes et l’ordre du menu ? La disposition sera déverrouillée et l’historique des applications récentes du menu Démarrer effacé. Les apparences et instantanés enregistrés seront conservés.",
        tr: "Görünüm, düğmeler, saat, tepsi simgeleri, kutucuklar ve menü sırası dahil çubuk ayarları sıfırlansın mı? Düzen kilidi açılır ve Başlat’taki son uygulamaların geçmişi silinir. Kayıtlı görünümler ve anlık görüntüler korunur.",
        tw: "重設列設定，包括外觀、按鈕、時鐘、系統匣圖示、磚和選單順序？配置將解鎖，開始功能表的最近應用程式記錄將清空。已儲存的外觀與快照會保留。",
        ko: "모양, 단추, 시계, 트레이 아이콘, 타일과 메뉴 순서를 포함한 표시줄 설정을 초기화할까요? 배치 잠금이 해제되고 시작 메뉴의 최근 앱 기록이 지워집니다. 저장된 모양과 스냅숏은 유지됩니다.",
        uk: "Скинути параметри панелі, зокрема вигляд, кнопки, годинник, піктограми трея, плитки й порядок меню? Розташування буде розблоковано, а історію нещодавніх програм меню «Пуск» очищено. Збережені вигляди й знімки налаштувань залишаться."
    );
    let answer = MessageBoxW(h, wide(question).as_ptr(), wide(title()).as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2);
    if answer != IDYES || !allowed() { return; }
    clock_format::reset();
    check_tile_save(fly::tiles::visibility::reset());
    if crate::mac() { start_controls::reset_active(); }
    i18n::style::reset_all();
    crate::OPTS.iter().for_each(|o| crate::set_opt(o.0, 0));
    crate::barmon::set_chosen("");
    crate::set_power_shown(true);
    crate::set_stick(false);
    _ = std::fs::remove_file(crate::barmenu::file()); // the menu's order and the lock go back to their own defaults too
    _ = std::fs::remove_file(crate::arrange::lock_file());
    crate::arrange::LOCK.store(0xFF, Relaxed);
    second::set_enabled(true);
    second::invalidate();
    reset_shown();
    crate::refresh_windows();
    relook(true);
}
