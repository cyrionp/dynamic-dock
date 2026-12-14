//! Caps Lock, Num Lock and Scroll Lock: whether each is on, for the Lock
//! keys widget and the experimental pill (`exp::hud`).
//!
//! One thread reads the three toggles with `GetKeyState` every 200 ms and
//! sends `locks://change` only when one of them changed. It doesn't watch
//! the keyboard (no hook, no raw input): it never sees a key being typed.
//! Three reads five times a second cost next to nothing, and the thread
//! runs only while something uses it: a Lock keys widget on one of the
//! bars, or the pill with its lock-key switch on.

use serde::Serialize;
use serde_json::Value;
use std::sync::Mutex;

use crate::config;

pub const EVENT: &str = "locks://change";

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Locks {
    pub caps: bool,
    pub num: bool,
    pub scroll: bool,
}

#[derive(Clone, Debug, Serialize)]
struct Change {
    #[serde(flatten)]
    state: Locks,
    /// The keys that just went on or off: "caps", "num", "scroll".
    changed: Vec<&'static str>,
}

static WORKER: crate::exp::Worker = crate::exp::Worker::new();
static LAST: Mutex<Option<Locks>> = Mutex::new(None);

/// The keys right now.
pub fn read() -> Locks {
    imp::read()
}

/// Starts or stops the thread to match the settings. Called at start-up
/// and after every save.
pub fn apply(app: &tauri::AppHandle) {
    let app = app.clone();
    WORKER.set(wanted(), "locks", move |stop| imp::run(&app, &stop));
}

/// A Lock keys widget on some bar, or the pill showing lock keys.
fn wanted() -> bool {
    let e = config::experimental();
    if e.hud && e.hud_caps {
        return true;
    }
    let cfg = config::get();
    let Some(bars) = cfg.get("bars").and_then(Value::as_array) else { return false };
    bars.iter().any(|bar| {
        bar.get("items").and_then(Value::as_object).is_some_and(|zones| {
            zones.values().filter_map(Value::as_array).flatten().any(|item| item.get("type").and_then(Value::as_str) == Some("locks"))
        })
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn changed(app: &tauri::AppHandle, now: Locks) {
    use tauri::Emitter;
    let Ok(mut last) = LAST.lock() else { return };
    let before = last.replace(now);
    if before == Some(now) {
        return;
    }
    let mut keys = Vec::new();
    if let Some(b) = before {
        if b.caps != now.caps {
            keys.push("caps");
        }
        if b.num != now.num {
            keys.push("num");
        }
        if b.scroll != now.scroll {
            keys.push("scroll");
        }
    }
    // The first reading goes out too, with nothing marked as changed, so
    // the widgets start right.
    let _ = app.emit(EVENT, Change { state: now, changed: keys });
}

#[cfg(not(windows))]
mod imp {
    use super::Locks;
    use std::sync::atomic::AtomicBool;
    pub fn read() -> Locks {
        Locks::default()
    }
    pub fn run(_app: &tauri::AppHandle, _stop: &AtomicBool) {}
}

#[cfg(windows)]
mod imp {
    use super::{changed, Locks, LAST};
    use crate::exp::stopped;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};

    const TICK: Duration = Duration::from_millis(200);

    fn on(vk: VIRTUAL_KEY) -> bool {
        unsafe { GetKeyState(vk.0 as i32) & 1 != 0 }
    }

    pub fn read() -> Locks {
        Locks { caps: on(VK_CAPITAL), num: on(VK_NUMLOCK), scroll: on(VK_SCROLL) }
    }

    pub fn run(app: &tauri::AppHandle, stop: &AtomicBool) {
        if let Ok(mut last) = LAST.lock() {
            *last = None;
        }
        while !stopped(stop) {
            changed(app, read());
            std::thread::sleep(TICK);
        }
    }
}
