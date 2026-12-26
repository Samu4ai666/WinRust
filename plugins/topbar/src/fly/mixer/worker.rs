//! COM interfaces live only on the worker, which exits with this page.
use super::*;
use std::sync::mpsc::{self, Receiver, Sender};
use windows::Win32::Media::Audio::{IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume, AudioSessionStateExpired};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoUninitialize};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target { pub(super) device: String, pub(super) pid: u32 }

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    pub id: Target,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

pub(super) enum Command { Refresh(u64), Level(Target, f32), Mute(Target, bool) }
pub(super) type Update = (u64, Option<Vec<Row>>);

pub(super) struct Link {
    pub tx: Sender<Command>,
    pub rx: Receiver<Update>,
}

pub(super) fn connect(hw: HWND) -> Option<Link> {
    let (tx, commands) = mpsc::channel();
    let (out, rx) = mpsc::channel();
    let target = hw as isize;
    crate::shared::spawn(move || unsafe {
        // Finish a closing page's last writes before a reopened page reads
        // its levels. Only mixer workers wait here, never the UI thread.
        static SESSION: Mutex<()> = Mutex::new(());
        let _session = SESSION.lock().unwrap_or_else(|error| error.into_inner());
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            let _ = out.send((0, None));
            PostMessageW(target as HWND, READY, 0, 0);
            return;
        }
        run(target as HWND, commands, out);
        CoUninitialize();
    }).then_some(Link { tx, rx })
}

struct Session { id: Target, volume: ISimpleAudioVolume }

// Do not replay old positions after a slow session call. A different app,
// mute or refresh is an ordering boundary and must never be swallowed.
fn next_command(commands: &Receiver<Command>, held: &mut Option<Command>) -> Option<Command> {
    let mut cmd = held.take().or_else(|| commands.recv().ok())?;
    if let Command::Level(id, value) = &mut cmd {
        while let Ok(next) = commands.try_recv() {
            match next {
                Command::Level(other, level) if other == *id => *value = level,
                other => { *held = Some(other); break; }
            }
        }
    }
    Some(cmd)
}

unsafe fn run(hw: HWND, commands: Receiver<Command>, out: Sender<Update>) {
    let mut sessions = Vec::new();
    let mut held = None;
    while let Some(command) = next_command(&commands, &mut held) {
        let mut matched = false;
        let mut failed = false;
        match command {
            Command::Refresh(serial) => {
                sessions.clear();
                let rows = read(&mut sessions);
                // Closing the page drops the update receiver; still drain a
                // final level sent immediately before the page went away.
                if out.send((serial, rows)).is_ok() { PostMessageW(hw, READY, 0, 0); }
                continue;
            }
            Command::Level(id, value) => {
                for s in sessions.iter().filter(|s| s.id == id) {
                    matched = true;
                    failed |= s.volume.SetMasterVolume(value.clamp(0., 1.), null()).is_err();
                }
            }
            Command::Mute(id, muted) => {
                for s in sessions.iter().filter(|s| s.id == id) {
                    matched = true;
                    failed |= s.volume.SetMute(muted, null()).is_err();
                }
            }
        }
        if failed || !matched { PostMessageW(hw, RETRY, 0, 0); }
    }
}

unsafe fn read(sessions: &mut Vec<Session>) -> Option<Vec<Row>> {
    let dev = winrust_common::audio::default_device(false)?;
    let device = winrust_common::audio::dev_id(&dev)?;
    let manager = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).ok()?;
    let list = manager.GetSessionEnumerator().ok()?;
    let mut rows: Vec<Row> = vec![];
    for i in 0..list.GetCount().ok()? {
        let Ok(control) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
        if control.GetState().ok() == Some(AudioSessionStateExpired) { continue; }
        let system = control.IsSystemSoundsSession().0 == 0;
        let pid = if system { 0 } else {
            let Ok(pid) = control.GetProcessId() else { continue };
            if pid == 0 { continue; }
            pid
        };
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
        let (Ok(level), Ok(mute)) = (volume.GetMasterVolume(), volume.GetMute()) else { continue };
        let id = Target { device: device.clone(), pid };
        if let Some(row) = rows.iter_mut().find(|r| r.id == id) {
            row.muted &= mute.as_bool();
            row.level = row.level.max(level);
        } else {
            let name = if system { t!("Системные звуки", "System sounds", ja: "システム サウンド", pt: "Sons do sistema", zh: "系统声音", cs: "Systémové zvuky", es: "Sonidos del sistema", de: "Systemklänge", fr: "Sons système", tr: "Sistem sesleri", tw: "系統聲音", ko: "시스템 소리", uk: "Системні звуки").to_string() }
                else { process_name(pid).unwrap_or_else(|| format!("PID {pid}")) };
            rows.push(Row { id: id.clone(), name, level, muted: mute.as_bool() });
        }
        sessions.push(Session { id, volume });
    }
    rows.sort_by_cached_key(|r| (r.id.pid != 0, r.name.to_lowercase(), r.id.pid));
    label_duplicates(&mut rows);
    Some(rows)
}

// Identically named processes can carry different streams (voice vs. media).
// Keep independent controls and distinguish the instances shown to the user.
fn label_duplicates(rows: &mut [Row]) {
    for group in rows.chunk_by_mut(|a,b| a.name.eq_ignore_ascii_case(&b.name)) {
        if group.len() > 1 {
            for r in group { r.name = format!("{} · {}", r.name, r.id.pid); }
        }
    }
}

#[cfg(test)]
#[test]
fn separate_same_name_processes() {
    let row = |pid, name: &str| Row { id: Target { device: "test".into(), pid }, name: name.into(), muted: false, level: 0.6 };
    let mut rows = [row(3, "Chat"), row(6, "chat"), row(8, "Music")];
    label_duplicates(&mut rows);
    assert_eq!([&rows[0].name, &rows[1].name, &rows[2].name].map(String::as_str), ["Chat · 3", "chat · 6", "Music"]);
}

fn process_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return None; }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(h);
        if ok == 0 { return None; }
        let s = String::from_utf16_lossy(&buf[..n as usize]);
        Some(s.rsplit('\\').next()?.trim_end_matches(".exe").to_string())
    }
}

#[cfg(test)]
#[test]
fn keep_release_and_respect_mute_device_and_refresh_boundaries() {
    let (tx, rx) = mpsc::channel();
    let mut held = None;
    let a = Target { device: "a".into(), pid: 7 };
    let b = Target { device: "b".into(), pid: 7 };
    for cmd in [Command::Level(a.clone(), 0.1), Command::Level(a.clone(), 0.6),
        Command::Mute(a.clone(), true), Command::Level(a.clone(), 0.3),
        Command::Level(b.clone(), 0.7), Command::Refresh(4)] {
        tx.send(cmd).unwrap();
    }
    drop(tx);
    let mut next = || next_command(&rx, &mut held);
    assert!(matches!(next(), Some(Command::Level(id, v)) if id == a && v == 0.6));
    assert!(matches!(next(), Some(Command::Mute(id, true)) if id == a));
    assert!(matches!(next(), Some(Command::Level(id, v)) if id == a && v == 0.3));
    assert!(matches!(next(), Some(Command::Level(id, v)) if id == b && v == 0.7));
    assert!(matches!(next(), Some(Command::Refresh(4))));
    assert!(next().is_none());
}
