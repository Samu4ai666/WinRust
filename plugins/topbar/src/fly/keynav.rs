use super::*;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Focus {
    Search,
    Store,
    List,
    Power(u8),
    Cancel,
    Confirm,
}
use Focus::*;
thread_local! {static KEY:Cell<Focus>=const{Cell::new(Search)};}
pub(super) fn set(f: Focus) {
    KEY.set(f)
}
pub(super) fn get() -> Focus {
    KEY.get()
}
pub(super) fn selected() -> bool {
    get() == List || (get() == Search && QUERY.with_borrow(|q| !q.is_empty()))
}
pub(super) fn action() -> Option<Act> {
    match get() {
        Store => Some(Act::Store),
        Power(p) => Some(Act::Power(p)),
        Cancel if asks_power() => Some(Act::PowerNo),
        Confirm if asks_power() => Some(Act::PowerGo(CONFIRM.get() as u8)),
        _ => None,
    }
}
fn cycle(cur: Focus, back: bool, store: bool, apps: bool, buttons: &[u8]) -> Focus {
    let mut groups = vec![Search];
    if store {
        groups.push(Store)
    }
    if apps {
        groups.push(List)
    }
    if let Some(&p) = if back { buttons.last() } else { buttons.first() } {
        groups.push(Power(p))
    }
    let i = groups
        .iter()
        .position(|&x| x == cur || matches!((cur, x), (Power(_), Power(_))))
        .unwrap_or(0);
    groups[(i + if back { groups.len() - 1 } else { 1 }) % groups.len()]
}
fn choose_list() {
    set(List);
    SEL.set(0);
    SCROLL_Y.set(0);
}
pub(super) unsafe fn key(hw: HWND, key: u16) -> bool {
    if !matches!(key, VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT) {
        return false;
    }
    let back = GetKeyState(VK_SHIFT as i32) < 0;
    if asks_power() {
        set(if get() == Confirm {
            Cancel
        } else if get() == Cancel {
            Confirm
        } else {
            Cancel
        });
    } else if key == VK_TAB {
        let layout = start_layout(size(Kind::Start).0);
        let next = cycle(
            get(),
            back,
            store_on(),
            layout.pin_count + layout.app_count > 0,
            &power_order(),
        );
        if next == List { choose_list() } else { set(next) }
    } else if let Power(p) = get() {
        let buttons = power_order();
        if buttons.is_empty() {
            set(Search)
        } else {
            let i = buttons.iter().position(|&b| b == p).unwrap_or(0);
            let step = if matches!(key, VK_LEFT | VK_UP) {
                buttons.len() - 1
            } else {
                1
            };
            set(Power(buttons[(i + step) % buttons.len()]));
        }
    } else if get() == Store {
        if key == VK_DOWN { choose_list() } else { set(Search) }
    } else if get() == Search && QUERY.with_borrow(|q| q.is_empty()) {
        if key == VK_UP && store_on() {
            set(Store)
        } else {
            choose_list()
        }
    } else if get() == List || matches!(key, VK_DOWN | VK_UP) {
        set(List);
        move_start_sel(size(Kind::Start).0, key as usize);
    } else {
        return false;
    }
    InvalidateRect(hw, null(), 0);
    true
}
#[test]
fn tab_groups() {
    let buttons = [0, 1, 2, 3];
    for (a, b) in [(Search, Store), (Store, List), (List, Power(0)), (Power(2), Search)] {
        assert_eq!(cycle(a, false, true, true, &buttons), b);
    }
    assert_eq!(cycle(Search, true, true, true, &buttons), Power(3));
    assert_eq!(cycle(Search, false, false, false, &buttons), Power(0));
    assert_eq!(cycle(Search, true, false, false, &[]), Search);
}
#[test]
fn keyboard_power_cancel() {
    let old = CONFIRM.replace(3);
    set(Cancel);
    assert!(action() == Some(Act::PowerNo));
    set(Confirm);
    assert!(action() == Some(Act::PowerGo(3)));
    CONFIRM.set(-1);
    assert!(action().is_none());
    set(Search);
    CONFIRM.set(old);
}

#[test]
fn keyboard_dispatch_to_power_and_back() {
    if crate::mac() || power_order().is_empty() {
        return;
    }
    unsafe {
        let hw = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            200,
            100,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hw.is_null());
        let old = FH.replace(hw);
        let kind = FLY.replace(Some(Kind::Start));
        CONFIRM.set(-1);
        set(Search);
        assert!(!selected());
        proc_at(hw, WM_KEYDOWN, VK_DOWN as usize, 0);
        assert!(get() == List && SEL.get() == 0 && selected());
        set(Search);
        for _ in 0..4 {
            proc_at(hw, WM_KEYDOWN, VK_TAB as usize, 0);
            proc_at(hw, WM_CHAR, 9, 0);
            if matches!(get(), Power(_)) {
                break;
            }
        }
        assert!(matches!(get(), Power(_)));
        proc_at(hw, WM_KEYDOWN, VK_RIGHT as usize, 0);
        assert!(matches!(action(), Some(Act::Power(_))));
        proc_at(hw, WM_CHAR, 13, 0);
        assert!(asks_power() && action() == Some(Act::PowerNo));
        proc_at(hw, WM_KEYDOWN, VK_LEFT as usize, 0);
        assert!(matches!(action(), Some(Act::PowerGo(_))));
        proc_at(hw, WM_KEYDOWN, VK_ESCAPE as usize, 0);
        assert!(!asks_power() && get() == Search);
        FH.set(old);
        FLY.set(kind);
        DestroyWindow(hw);
    }
}
