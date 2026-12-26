use super::*;

/// The screen's brightness as the panel's driver gives it, None when there is no such panel (a desktop monitor).
/// Never WMI: the island asks twice a second.
pub(crate) fn brightness_fast() -> Option<i32> {
    winrust_common::brightness::panel().map(i32::from)
}

pub(in crate::fly) fn read_brightness() -> i32 {
    brightness_fast().or_else(|| {
        // no answer from the driver: WMI (some panels only show up there)
        crate::wmi::int(r"root\WMI", "SELECT CurrentBrightness FROM WmiMonitorBrightness", "CurrentBrightness")
    }).unwrap_or(-1)
}

/// One short-lived writer for an entire drag. The UI never queues more than
/// one pending level, even while a WMI provider is still applying the last one.
#[derive(Default)]
struct Writer {
    running: bool,
    next: Option<u8>,
}

impl Writer {
    fn request(&mut self, level: i32) -> bool {
        self.next = Some(level.clamp(1, 100) as u8);
        !std::mem::replace(&mut self.running, true)
    }
}

static WRITER: Mutex<Writer> = Mutex::new(Writer { running: false, next: None });
static CHANGED: Condvar = Condvar::new();

pub(in crate::fly) fn set_brightness(v: i32) {
    let mut writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if writer.request(v) {
        if !crate::shared::spawn(write_levels) {
            *writer = Writer::default();
            drop(writer);
            wake_reads(BRIGHTNESS_CHANGED);
        }
    } else {
        CHANGED.notify_one();
    }
}

fn write_levels() {
    loop {
        let state = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let (mut writer, _) = CHANGED.wait_timeout_while(state, std::time::Duration::from_millis(180),
            |w| w.next.is_none()).unwrap_or_else(|e| e.into_inner());
        let Some(b) = writer.next.take() else {
            // Release ownership under the same lock as request(), so no final
            // level can arrive between checking the queue and retirement.
            writer.running = false;
            drop(writer);
            wake_reads(BRIGHTNESS_CHANGED);
            return;
        };
        drop(writer);
        if !winrust_common::brightness::set_panel(b) {
            crate::wmi::set_brightness(b);
        }
    }
}

#[cfg(test)]
#[test]
fn backlogged_panel_keeps_the_last_value_and_one_writer() {
    let mut writer = Writer::default();
    assert!(writer.request(30));
    assert_eq!(writer.next.take(), Some(30));
    assert!(!writer.request(70));
    assert!(!writer.request(1));
    assert_eq!(writer.next.take(), Some(1));
    writer.running = false;
    assert!(writer.request(0));
    assert_eq!(writer.next, Some(1));
}
