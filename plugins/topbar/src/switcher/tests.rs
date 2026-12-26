use std::cell::Cell;

fn filtered(
    wins: &[u32], foreground: Option<u32>, monitor_of: impl Fn(u32) -> Option<char>, pointer: impl FnOnce() -> Option<char>, on: bool,
) -> (Vec<u32>, Option<char>) {
    let mut ids = wins.to_vec();
    let target = super::per_monitor(&mut ids, foreground, monitor_of, pointer, on);
    (ids, target)
}

// windows are numbers, monitors letters: 'P' the primary, 'S' a secondary
fn on(wins: &[(u32, char)], foreground: Option<u32>, pointer: Option<char>) -> (Vec<u32>, Option<char>) {
    let ids: Vec<u32> = wins.iter().map(|w| w.0).collect();
    filtered(&ids, foreground, |w| wins.iter().find(|x| x.0 == w).map(|x| x.1), || pointer, true)
}

// the pointer must not be asked when the foreground window is listed
fn on_foreground(wins: &[(u32, char)], foreground: u32) -> (Vec<u32>, Option<char>) {
    let ids: Vec<u32> = wins.iter().map(|w| w.0).collect();
    let asked = Cell::new(false);
    let r = filtered(&ids, Some(foreground), |w| wins.iter().find(|x| x.0 == w).map(|x| x.1), || { asked.set(true); Some('P') }, true);
    assert!(!asked.get(), "the pointer was asked although the foreground window is listed");
    r
}

#[test]
fn off_lists_every_window_in_order_without_asking_for_monitors() {
    let wins = [3, 1, 4, 2];
    let r = filtered(&wins, Some(3), |_| -> Option<char> { panic!("monitor asked when off") }, || panic!("pointer asked when off"), false);
    assert_eq!(r, (vec![3, 1, 4, 2], None));
    let r = filtered(&[], None, |_| -> Option<char> { panic!("monitor asked when off") }, || panic!("pointer asked when off"), false);
    assert_eq!(r, (vec![], None));
}

#[test]
fn foreground_on_the_primary_keeps_its_windows_in_order() {
    let wins = [(1, 'P'), (2, 'S'), (3, 'P'), (4, 'S'), (5, 'P')];
    assert_eq!(on_foreground(&wins, 1), (vec![1, 3, 5], Some('P')));
}

#[test]
fn foreground_alone_on_the_primary_lists_only_itself() {
    let wins = [(1, 'P'), (2, 'S'), (3, 'S')];
    assert_eq!(on_foreground(&wins, 1), (vec![1], Some('P')));
}

#[test]
fn foreground_alone_on_a_secondary_lists_only_itself() {
    let wins = [(1, 'S'), (2, 'P'), (3, 'P')];
    assert_eq!(on_foreground(&wins, 1), (vec![1], Some('S')));
}

#[test]
fn foreground_on_a_secondary_keeps_its_windows_in_order() {
    let wins = [(1, 'S'), (2, 'P'), (3, 'S'), (4, 'P'), (5, 'S')];
    assert_eq!(on_foreground(&wins, 1), (vec![1, 3, 5], Some('S')));
}

#[test]
fn the_pointer_cannot_override_a_listed_foreground() {
    let wins = [(1, 'S'), (2, 'P'), (3, 'S')];
    assert_eq!(on(&wins, Some(1), Some('P')), (vec![1, 3], Some('S')));
    // also when the foreground is not first (no foreground tiering by the caller)
    assert_eq!(on(&wins, Some(3), Some('P')), (vec![1, 3], Some('S')));
}

#[test]
fn unlisted_foreground_takes_the_pointers_monitor_not_the_first_windows() {
    // the desktop or the bar (99) is active, the pointer is on the primary, the first window is on a secondary
    let wins = [(1, 'S'), (2, 'P'), (3, 'S'), (4, 'P')];
    assert_eq!(on(&wins, Some(99), Some('P')), (vec![2, 4], Some('P')));
    assert_eq!(on(&wins, None, Some('P')), (vec![2, 4], Some('P')));
}

#[test]
fn unlisted_foreground_with_nothing_on_the_pointers_monitor_lists_nothing() {
    let wins = [(1, 'S'), (2, 'S')];
    assert_eq!(on(&wins, Some(99), Some('P')), (vec![], Some('P')));
}

#[test]
fn no_windows_list_nothing() {
    assert_eq!(on(&[], Some(99), Some('P')), (vec![], Some('P')));
    assert_eq!(on(&[], None, None), (vec![], None));
}

#[test]
fn an_unknown_monitor_fails_closed() {
    let wins = [(1, 'S'), (2, 'P')];
    // no pointer monitor (cursor and bar monitor both failed)
    assert_eq!(on(&wins, Some(99), None), (vec![], None));
    // the foreground window's monitor is gone (window destroyed): the pointer does not stand in for it
    let ids = [1, 2, 3];
    let r = filtered(&ids, Some(1), |w| [(2, 'P'), (3, 'S')].iter().find(|x| x.0 == w).map(|x| x.1), || Some('P'), true);
    assert_eq!(r, (vec![], None));
    // a window without a monitor is never listed
    let r = filtered(&ids, Some(2), |w| [(1, 'P'), (2, 'P')].iter().find(|x| x.0 == w).map(|x| x.1), || None, true);
    assert_eq!(r, (vec![1, 2], Some('P')));
}

#[test]
fn the_alt_order_tiers_survive_the_filter() {
    // z-order: a topmost overlay (1) first; the foreground (3) on a secondary, as are 4 and the overlay
    let z = [(1, 'S'), (2, 'P'), (3, 'S'), (4, 'S')];
    let mut ids = z.map(|w| w.0).to_vec();
    let buffer = ids.as_ptr();
    let target = super::per_monitor(&mut ids, Some(3), |w| z.iter().find(|x| x.0 == w).map(|x| x.1), || Some('P'), true);
    assert_eq!(target, Some('S'));
    assert_eq!(ids.as_ptr(), buffer);
    assert_eq!(ids, [1, 3, 4]);
    let listed: Vec<_> = ids.iter().map(|&w| (w, w == 1)).collect();
    assert_eq!(super::super::alt_order::switcher_order(&listed, Some(3)), [3, 4, 1]);
}

#[test]
fn switcher_hands_off_before_hiding() {
    use super::{handoff,RefCell};
    let order = RefCell::new(Vec::new());
    handoff(Some(42), |w| order.borrow_mut().push(w), || order.borrow_mut().push(0));
    assert_eq!(order.take(), [42, 0]);
    handoff(None::<i32>, |_| unreachable!(), || order.borrow_mut().push(0));
    assert_eq!(order.take(), [0]);
}
