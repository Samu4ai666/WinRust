//! Wake the existing audio worker for device controls which do not send a
//! keyboard message. COM calls and window work stay out of the callback.
use super::*;
use std::sync::{Weak, mpsc::SyncSender};
use windows::Win32::Media::Audio::{AUDIO_VOLUME_NOTIFICATION_DATA, Endpoints::{IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl}};

#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct Notify { wake: Weak<SyncSender<u32>> }

impl IAudioEndpointVolumeCallback_Impl for Notify_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if FULLSCREEN.load(Relaxed)
            && let Some(tx) = self.wake.upgrade() {
            let _ = tx.try_send(TURN.load(Relaxed));
        }
        Ok(())
    }
}

struct Subscription {
    endpoint: IAudioEndpointVolume,
    notify: IAudioEndpointVolumeCallback,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        unsafe { let _ = self.endpoint.UnregisterControlChangeNotify(&self.notify); }
    }
}

pub(super) struct Watch {
    wake: Weak<SyncSender<u32>>,
    active: Option<Subscription>,
}

impl Watch {
    pub(super) fn new(wake: Weak<SyncSender<u32>>) -> Self {
        Self { wake, active: None }
    }

    /// The periodic device check already handles unplug, route changes and audio
    /// service restarts. Keep at most one subscription, on the worker's endpoint.
    pub(super) unsafe fn sync(&mut self) {
        EP.with_borrow(|current| {
            if self.active.as_ref().map(|s| &s.endpoint) == current.as_ref() { return; }
            self.active = None;
            if let Some(ep) = current {
                let notify: IAudioEndpointVolumeCallback = Notify { wake: self.wake.clone() }.into();
                if ep.RegisterControlChangeNotify(&notify).is_ok() {
                    self.active = Some(Subscription { endpoint: ep.clone(), notify });
                }
            }
        });
    }
}

#[cfg(test)]
#[test]
#[ignore = "read-only check against a real Windows audio endpoint; run separately"]
fn endpoint_callback_check() {
    use std::sync::{Arc,mpsc::sync_channel};
    unsafe {
        CoInitializeEx(None,windows::Win32::System::Com::COINIT_MULTITHREADED).unwrap();
        let (tx,rx)=sync_channel(1);
        let tx=Arc::new(tx);
        let mut watch=Watch::new(Arc::downgrade(&tx));
        read_volume_here();
        assert!(VOL.get().0>=0);
        watch.sync();
        let first=watch.active.as_ref().unwrap().notify.clone();
        watch.sync();
        assert!(watch.active.as_ref().unwrap().notify==first);
        let mut data=AUDIO_VOLUME_NOTIFICATION_DATA::default();
        FULLSCREEN.store(false,Relaxed);
        first.OnNotify(&mut data).unwrap();
        assert!(rx.try_recv().is_err());
        FULLSCREEN.store(true,Relaxed);
        for _ in 0..32 { first.OnNotify(&mut data).unwrap(); }
        assert_eq!(rx.try_recv().unwrap(),TURN.load(Relaxed));
        assert!(rx.try_recv().is_err());
        EP.set(None);
        watch.sync();
        assert!(watch.active.is_none());
        drop(tx);
        first.OnNotify(&mut data).unwrap();
        assert!(rx.try_recv().is_err());
        FULLSCREEN.store(false,Relaxed);
    }
}
