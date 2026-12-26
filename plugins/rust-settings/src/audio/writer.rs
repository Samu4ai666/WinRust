//! A single short-lived worker keeps Core Audio off the mouse and paint paths.
//! While an endpoint is busy, keep just its newest target, even on release.
use super::{Src, app_volumes, endpoint, IAudioEndpointVolume, ISimpleAudioVolume};
use std::ptr::null;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

#[derive(Default)]
struct Queue {
    jobs: Vec<(Src, f32)>,
    running: bool,
}

impl Queue {
    fn offer(&mut self, src: Src, value: f32) -> bool {
        if let Some((_, v)) = self.jobs.iter_mut().find(|job| job.0 == src) {
            *v = value;
        } else {
            self.jobs.push((src, value));
        }
        !std::mem::replace(&mut self.running, true)
    }

    fn done(&mut self, job: (Src, f32)) {
        // A later position may have arrived while COM was writing this one.
        if self.jobs.first() == Some(&job) { self.jobs.remove(0); }
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { jobs: Vec::new(), running: false });
static WAKE: Condvar = Condvar::new();

pub(super) fn pending(src: Src) -> Option<f32> {
    QUEUE.lock().ok()?.jobs.iter().find(|job| job.0 == src).map(|job| job.1)
}

pub fn set_volume(src: Src, value: f32) {
    if !value.is_finite() { return; }
    let start = QUEUE.lock().is_ok_and(|mut q| q.offer(src, value.clamp(0.0, 1.0)));
    if start {
        std::thread::spawn(run);
    } else {
        WAKE.notify_one();
    }
}

// These interfaces never cross apartments. Reuse them for a short burst of
// changes rather than enumerating every audio session on every mouse sample.
enum Target {
    Device(IAudioEndpointVolume),
    App(Vec<ISimpleAudioVolume>),
}

impl Target {
    fn open(src: Src) -> Option<Self> {
        match src {
            Src::App(pid) => {
                let apps = app_volumes(pid);
                (!apps.is_empty()).then_some(Self::App(apps))
            }
            Src::Out | Src::Mic => endpoint(src == Src::Mic).map(Self::Device),
        }
    }

    fn set(&self, value: f32) -> bool {
        unsafe {
            match self {
                Self::Device(e) => e.SetMasterVolumeLevelScalar(value, null()).is_ok(),
                Self::App(apps) => {
                    let mut ok = true;
                    for app in apps { ok &= app.SetMasterVolume(value, null()).is_ok(); }
                    ok
                }
            }
        }
    }
}

fn run() {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com.is_err() {
        if let Ok(mut q) = QUEUE.lock() { *q = Queue::default(); }
        return;
    }
    let mut cached: Option<(Src, Instant, Target)> = None;
    loop {
        let job = {
            let Ok(q) = QUEUE.lock() else { break };
            let Ok((mut q, _)) = WAKE.wait_timeout_while(q, Duration::from_millis(180), |q| q.jobs.is_empty()) else { break };
            let Some(job) = q.jobs.first().copied() else {
                q.running = false;
                break;
            };
            job
        };
        let (src, value) = job;
        let written = cached.as_ref().is_some_and(|(prev, opened, target)| {
            *prev == src && opened.elapsed() < Duration::from_millis(100) && target.set(value)
        });
        if !written {
            cached = Target::open(src).filter(|target| target.set(value)).map(|target| (src, Instant::now(), target));
        }
        let Ok(mut q) = QUEUE.lock() else { break };
        q.done(job);
    }
    drop(cached);
    unsafe { CoUninitialize() };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_position_survives_slow_write_and_other_sources() {
        let mut q = Queue::default();
        assert!(q.offer(Src::Out, 0.1));
        let writing = q.jobs[0];
        for i in 1..=90 { assert!(!q.offer(Src::Out, i as f32 / 100.0)); }
        assert!(!q.offer(Src::App(42), 0.7));
        q.done(writing);
        assert_eq!(q.jobs, [(Src::Out, 0.9), (Src::App(42), 0.7)]);
        q.done((Src::Out, 0.9));
        q.done((Src::App(42), 0.7));
        assert!(q.jobs.is_empty());
    }
}
