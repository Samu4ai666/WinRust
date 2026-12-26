use super::*;
mod events;
use std::sync::{Arc, mpsc::{SyncSender, sync_channel}};

#[derive(Clone, Copy)]
enum Change { Set(i32), Step(i32), Toggle }

impl Change {
    fn apply(self, (level, muted): (i32, bool)) -> (i32, bool) {
        let v = match self {
            Self::Set(v) => v.clamp(0, 100),
            Self::Step(delta) => level.max(0).saturating_add(delta).clamp(0, 100),
            Self::Toggle => return (level, !muted),
        };
        (v, v == 0)
    }
}

#[derive(Default)]
struct Pending {
    turn: u32,
    edits: Vec<Change>,
}
impl Pending {
    fn push(&mut self, turn: u32, change: Change) {
        self.turn = turn;
        // An absolute drag position supersedes every older uncommitted
        // change. Preserve relative wheel steps and mute toggles in order.
        if matches!(change, Change::Set(_)) { self.edits.clear(); }
        self.edits.push(change);
    }
    fn target(&self, actual: (i32, bool)) -> (i32, bool) {
        self.edits.iter().fold(actual, |state, change| change.apply(state))
    }
}
struct Worker {
    tx: Arc<SyncSender<u32>>,
    pending: Arc<Mutex<Pending>>,
}
thread_local!(static ASK: RefCell<Option<Worker>> = const { RefCell::new(None) });

pub(crate) unsafe fn endpoint() -> Option<IAudioEndpointVolume> {
    let en = AUDIO_EN.with_borrow_mut(|en| {
        if en.is_none() {
            *en = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
        }
        en.clone()
    })?;
    let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
        AUDIO_EN.set(None); // audio service restarted: a new enumerator next time
        EP.set(None);
        OUTPUT_NAME.set(String::new());
        return None;
    };
    let id = winrust_common::audio::dev_id(&dev)?;
    if EP_ID.with_borrow(|cur| *cur != id) || EP.with_borrow(Option::is_none) {
        EP.set(dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok());
        OUTPUT_NAME.set(winrust_common::audio::dev_name(&dev));
        EP_ID.set(id);
    }
    EP.with_borrow(Clone::clone)
}

pub(crate) unsafe fn read_volume() {
    read_volume_here();
    TURN.fetch_add(1, Relaxed);
}

/// The volume into this thread's own `VOL` and `OUTPUT_NAME`.
unsafe fn read_volume_here() {
    let v = endpoint().and_then(|e| Some(((e.GetMasterVolumeLevelScalar().ok()? * 100.0).round() as i32, e.GetMute().ok()?.as_bool())));
    if v.is_none() {
        EP.set(None); // device gone: look the endpoint up again next time
    }
    VOL.set(v.unwrap_or((-1, false)));
}

/// Moves on with every volume this thread read or set itself: an answer asked for before that is out of date.
static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
type Answer = (u32, (i32, bool), String); // the turn it was asked in, the volume, the output device
static ANSWER: std::sync::Mutex<Option<Answer>> = std::sync::Mutex::new(None);

/// Asks the sound device once a second on a thread that stays (its endpoint is kept like the bar's own): the answer takes
/// about 5 ms, a dropped frame, and never comes while the audio service hangs. `take_volume` takes it.
/// The first reading is waited for: the bar must not start with a crossed-out symbol.
pub(crate) unsafe fn poll_volume() {
    if ASK.with_borrow(Option::is_none) {
        read_volume();
        let (tx, rx) = sync_channel::<u32>(1);
        let tx = Arc::new(tx);
        let wake = Arc::downgrade(&tx);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let requests = pending.clone();
        let started = crate::shared::spawn(move || {
            _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let mut watch = events::Watch::new(wake);
            let mut last = None;
            while let Ok(mut turn) = rx.recv() {
                // A poll or callback may already fill the one-slot wake channel.
                // Always drain the newest edits before reading back, never hold
                // the mailbox lock across a driver call.
                let batch = std::mem::take(&mut *requests.lock().unwrap());
                if !batch.edits.is_empty() {
                    turn = batch.turn;
                    apply_changes(&batch);
                }
                if turn != TURN.load(Relaxed) { continue; }
                read_volume_here();
                watch.sync();
                if turn != TURN.load(Relaxed) { continue; }
                let now = (turn, VOL.get(), OUTPUT_NAME.with_borrow(Clone::clone));
                if last.as_ref() != Some(&now) {
                    *ANSWER.lock().unwrap() = Some(now.clone());
                    last = Some(now);
                    PostMessageW(BAR.load(Relaxed) as HWND, VOLUME_READ, 0, 0);
                }
            }
        });
        if started {
            ASK.set(Some(Worker { tx, pending }));
        }
        return;
    }
    ASK.with_borrow(|a| a.as_ref().map(|w| w.tx.try_send(TURN.load(Relaxed)))); // full: still at the last question
}

fn changed_in_place(old: (i32,bool), new: (i32,bool), old_name: &str, name: &str) -> bool {
    old.0 >= 0 && new.0 >= 0 && old != new && old_name == name
}

pub(crate) fn take_volume() -> Option<(i32,bool)> {
    if let Some((turn, vol, name)) = ANSWER.lock().unwrap().take() {
        if turn == TURN.load(Relaxed) {
            let old = VOL.replace(vol);
            let changed = OUTPUT_NAME.with_borrow(|previous| changed_in_place(old, vol, previous, &name));
            let renamed = OUTPUT_NAME.with_borrow(|old| *old != name);
            OUTPUT_NAME.set(name);
            if (old != vol || renamed) && crate::fly::is_open(crate::fly::Kind::Quick) {
                unsafe { crate::fly::invalidate(); }
            }
            return changed.then_some(old);
        }
    }
    None
}

#[cfg(test)]
#[test]
fn headset_changes_ignore_startup_echo_and_output_switches() {
    let v = (40,false);
    assert!(!changed_in_place((-1,false),v,"","A"));
    assert!(!changed_in_place(v,v,"A","A"));
    assert!(!changed_in_place(v,(64,false),"A","B"));
    assert!(changed_in_place(v,(44,false),"A","A"));
    assert!(changed_in_place(v,(40,true),"A","A"));
}

// The device, including a changed default endpoint, is resolved on the COM
// worker. Relative steps start from the real device, not a stale UI estimate.
unsafe fn apply_changes(batch: &Pending) {
    let Some(e) = endpoint() else { return };
    let (Ok(level), Ok(mute)) = (e.GetMasterVolumeLevelScalar(), e.GetMute()) else { return };
    let actual = ((level * 100.).round() as i32, mute.as_bool());
    let (v, muted) = batch.target(actual);
    if v != actual.0 && e.SetMasterVolumeLevelScalar(v as f32 / 100., null()).is_err() { return; }
    if muted != actual.1 { let _ = e.SetMute(muted, null()); }
}

unsafe fn submit(change: Change) {
    if crate::fly::PREVIEW.load(Relaxed) { return; }
    if ASK.with_borrow(Option::is_none) { poll_volume(); }
    ASK.with_borrow(|worker| {
        let Some(w) = worker else { return };
        // A hardware callback may observe the new turn immediately. Keep
        // the mailbox locked until the matching assignment is visible.
        let mut pending = w.pending.lock().unwrap();
        let turn = TURN.fetch_add(1, Relaxed).wrapping_add(1);
        pending.push(turn, change);
        drop(pending);
        // Full is success: the queued wake also drains this assignment.
        if !matches!(w.tx.try_send(turn), Err(std::sync::mpsc::TrySendError::Disconnected(_))) {
            VOL.set(change.apply(VOL.get()));
        }
    });
}

pub(crate) unsafe fn set_volume(v: i32) { submit(Change::Set(v)); }
pub(crate) unsafe fn add_volume(delta: i32) { submit(Change::Step(delta)); }
pub(crate) unsafe fn toggle_mute() { submit(Change::Toggle); }

#[cfg(test)]
#[test]
fn a_slow_driver_receives_the_release_and_keeps_relative_input_order() {
    let mut q = Pending::default();
    for n in 1..=90 { q.push(n, Change::Set(n as i32)); }
    q.push(91, Change::Set(0));
    assert_eq!((q.turn, q.edits.len(), q.target((65, false))), (91, 1, (0, true)));
    q.push(92, Change::Step(2));
    q.push(93, Change::Toggle);
    assert_eq!(q.target((65, false)), (2, true));
    let mut wheel = Pending::default();
    wheel.push(1, Change::Step(4));
    wheel.push(2, Change::Step(-4));
    assert_eq!(wheel.target((99, false)), (96, false));
}
