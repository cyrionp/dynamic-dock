//! Experimental: a short pill over the dock when the volume changes or the
//! keyboard language changes (lock keys come from `crate::locks`). This side only
//! notices the changes and sends `hud://show`; the dock draws the pill
//! (`src/dock/hud.js`).
//!
//! - Volume: Core Audio calls us back (`IAudioEndpointVolumeCallback`) on
//!   the default playback device, registered again when the default
//!   device changes. Changes the dock makes itself carry
//!   `volume::DOCK_CONTEXT` and are skipped, so its own volume widget
//!   doesn't bring a second pill.
//! - Language: the foreground window's keyboard layout every 500 ms.
//!
//! - Each volume change is also passed to `exp::osd`, which hides Windows'
//!   own volume display when that switch is on.
//!
//! The worker only runs while the pill or the hiding of Windows' volume
//! display is on.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

pub const EVENT: &str = "hud://show";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Hud {
    #[serde(rename_all = "camelCase")]
    Volume { level: f32, muted: bool },
    /// `code`: "TR", "EN"…; `locale`: "tr-TR".
    #[serde(rename_all = "camelCase")]
    Lang { code: String, locale: String },
}

/// Which of the two are shown.
#[derive(Clone, Copy, Debug)]
pub struct Show {
    pub volume: bool,
    pub lang: bool,
}

static SHOW_VOLUME: AtomicBool = AtomicBool::new(true);
static SHOW_LANG: AtomicBool = AtomicBool::new(true);
static WORKER: super::Worker = super::Worker::new();

pub fn set_enabled(app: &tauri::AppHandle, on: bool, show: Show) {
    SHOW_VOLUME.store(show.volume, Ordering::Relaxed);
    SHOW_LANG.store(show.lang, Ordering::Relaxed);
    let app = app.clone();
    WORKER.set(on, "exp-hud", move |stop| imp::run(&app, &stop));
}

#[cfg_attr(not(windows), allow(dead_code))]
fn emit(app: &tauri::AppHandle, hud: Hud) {
    use tauri::Emitter;
    let _ = app.emit(EVENT, hud);
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::AtomicBool;
    pub fn run(_app: &tauri::AppHandle, _stop: &AtomicBool) {}
}

#[cfg(windows)]
mod imp {
    use super::{emit, Hud, SHOW_LANG, SHOW_VOLUME};
    use crate::exp::stopped;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
    use std::time::{Duration, Instant};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Devices::MediaDevice;
    use windows::Win32::Globalization::LCIDToLocaleName;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    use windows_core::implement;

    const TICK: Duration = Duration::from_millis(200);
    const LANG_EVERY: Duration = Duration::from_millis(500);
    const SETTLE: Duration = Duration::from_millis(300);
    const OSD_AGAIN: Duration = Duration::from_millis(600);
    const OSD_TICK: Duration = Duration::from_millis(50);

    enum Msg {
        Volume(f32, bool),
        /// The default playback device changed.
        Rebind,
    }

    /// Called by Core Audio on one of its own threads: only passes the
    /// news on.
    #[implement(IAudioEndpointVolumeCallback)]
    struct Callback(Sender<Msg>);

    impl IAudioEndpointVolumeCallback_Impl for Callback_Impl {
        fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
            if let Some(d) = unsafe { data.as_ref() } {
                if d.guidEventContext != crate::volume::DOCK_CONTEXT {
                    let _ = self.0.send(Msg::Volume(d.fMasterVolume, d.bMuted.as_bool()));
                }
            }
            Ok(())
        }
    }

    struct Bound {
        endpoint: IAudioEndpointVolume,
        callback: IAudioEndpointVolumeCallback,
    }

    impl Drop for Bound {
        fn drop(&mut self) {
            unsafe {
                let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
            }
        }
    }

    fn bind(tx: &Sender<Msg>) -> Option<Bound> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            let callback: IAudioEndpointVolumeCallback = Callback(tx.clone()).into();
            endpoint.RegisterControlChangeNotify(&callback).ok()?;
            Some(Bound { endpoint, callback })
        }
    }

    /// The foreground window's keyboard language, as ("TR", "tr-TR").
    fn lang() -> Option<(String, String)> {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                return None;
            }
            let thread = GetWindowThreadProcessId(fg, None);
            if thread == 0 {
                return None;
            }
            let langid = (GetKeyboardLayout(thread).0 as usize & 0xFFFF) as u32;
            let mut buf = [0u16; 85];
            let n = LCIDToLocaleName(langid, Some(&mut buf), 0);
            if n <= 1 {
                return None;
            }
            let locale = String::from_utf16_lossy(&buf[..(n as usize - 1)]);
            let code = locale.split('-').next().unwrap_or(&locale).to_uppercase();
            Some((code, locale))
        }
    }

    pub fn run(app: &tauri::AppHandle, stop: &AtomicBool) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let (tx, rx) = channel::<Msg>();
        let mut bound = bind(&tx);
        let rebind = tx.clone();
        let token = MediaDevice::DefaultAudioRenderDeviceChanged(&TypedEventHandler::new(move |_, _| {
            let _ = rebind.send(Msg::Rebind);
            Ok(())
        }))
        .ok();

        let mut last_volume: Option<(i32, bool)> = None;
        let mut last_lang = lang().map(|l| l.0);
        let mut lang_at = Instant::now();
        // Windows may show its flyout a moment after the change: hide it
        // again on the ticks that follow.
        let mut osd_until: Option<Instant> = None;

        while !stopped(stop) {
            match rx.recv_timeout(if osd_until.is_some() { OSD_TICK } else { TICK }) {
                Ok(Msg::Volume(level, muted)) => {
                    // Keep only the newest of a burst (a held volume key).
                    let mut newest = (level, muted);
                    let mut rebind_too = false;
                    while let Ok(m) = rx.try_recv() {
                        match m {
                            Msg::Volume(l, m) => newest = (l, m),
                            Msg::Rebind => rebind_too = true,
                        }
                    }
                    crate::exp::osd::volume_changed();
                    osd_until = Some(Instant::now() + OSD_AGAIN);
                    let key = ((newest.0 * 100.0).round() as i32, newest.1);
                    if last_volume != Some(key) && SHOW_VOLUME.load(Ordering::Relaxed) {
                        emit(app, Hud::Volume { level: newest.0, muted: newest.1 });
                    }
                    last_volume = Some(key);
                    if rebind_too {
                        drop(bound.take());
                        std::thread::sleep(SETTLE);
                        bound = bind(&tx);
                    }
                }
                Ok(Msg::Rebind) => {
                    std::thread::sleep(SETTLE);
                    while rx.try_recv().is_ok() {}
                    drop(bound.take());
                    bound = bind(&tx);
                    last_volume = None;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            if let Some(until) = osd_until {
                if Instant::now() < until {
                    crate::exp::osd::volume_changed();
                } else {
                    osd_until = None;
                }
            }

            if !SHOW_LANG.load(Ordering::Relaxed) {
                // Only hiding Windows' volume display: no language checks,
                // and no stale reading when they start again.
                last_lang = None;
            } else if lang_at.elapsed() >= LANG_EVERY {
                lang_at = Instant::now();
                if let Some((code, locale)) = lang() {
                    if last_lang.as_deref() != Some(code.as_str()) {
                        // The first reading is only remembered.
                        if last_lang.is_some() && SHOW_LANG.load(Ordering::Relaxed) {
                            emit(app, Hud::Lang { code: code.clone(), locale });
                        }
                        last_lang = Some(code);
                    }
                }
            }
        }

        drop(bound);
        if let Some(token) = token {
            let _ = MediaDevice::RemoveDefaultAudioRenderDeviceChanged(token);
        }
    }
}
