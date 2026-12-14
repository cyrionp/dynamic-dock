//! Experimental features. Each one lives in its own file and sits behind a
//! switch in the settings (`experimental` in the config file), off by
//! default. While a switch is off, nothing of that feature runs: no thread,
//! no watcher, no event. Turning it off stops what it started.
//!
//! None of them touches the clipboard, and none puts a window in front of
//! Explorer's taskbar.

pub mod bluetooth;
pub mod hud;
pub mod osd;
pub mod privacy;
pub mod shelf;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::AppHandle;

use crate::config;

/// Starts or stops each feature's worker to match the settings. Called at
/// start-up and after every save.
pub fn apply(app: &AppHandle) {
    let e = config::experimental();
    privacy::set_enabled(app, e.privacy);
    osd::set_enabled(e.hide_windows_volume);
    // The HUD worker also hears the volume changes that hiding Windows'
    // volume display waits for, so it runs for either.
    hud::set_enabled(
        app,
        e.hud || e.hide_windows_volume,
        hud::Show { volume: e.hud && e.hud_volume, lang: e.hud && e.hud_lang },
    );
    bluetooth::set_enabled(app, e.bluetooth);
}

/// One background thread that runs while its feature is on. The thread
/// gets a stop flag and must look at it at least once a second.
pub(crate) struct Worker(Mutex<Option<Arc<AtomicBool>>>);

impl Worker {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// Starts the thread (when `on` and not running) or tells it to stop.
    pub fn set(&self, on: bool, name: &str, run: impl FnOnce(Arc<AtomicBool>) + Send + 'static) {
        let Ok(mut slot) = self.0.lock() else { return };
        match (on, slot.as_ref()) {
            (true, None) => {
                let stop = Arc::new(AtomicBool::new(false));
                let flag = stop.clone();
                if std::thread::Builder::new().name(name.into()).spawn(move || run(flag)).is_ok() {
                    *slot = Some(stop);
                }
            }
            (false, Some(stop)) => {
                stop.store(true, Ordering::SeqCst);
                *slot = None;
            }
            _ => {}
        }
    }

    pub fn running(&self) -> bool {
        self.0.lock().map(|s| s.is_some()).unwrap_or(false)
    }
}

pub(crate) fn stopped(flag: &AtomicBool) -> bool {
    flag.load(Ordering::SeqCst)
}
