//! What's new: a small window with the notes of an update, once after it.
//!
//! The notes and the rule for when to show them live in the frontend
//! (`src/lib/release-notes.js`). Rust remembers which version last showed
//! them and which notes were seen, in a file of its own next to the
//! settings, so resetting or importing settings doesn't bring them back.
//! The window exists only while it is open.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::{config, log};

const LABEL: &str = "whatsnew";
const WIDTH: f64 = 460.0;
const MIN_HEIGHT: f64 = 240.0;
const MAX_HEIGHT: f64 = 600.0;

/// Whether this start found no settings file: a new install, not an update.
static FRESH_INSTALL: AtomicBool = AtomicBool::new(false);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    version: String,
    seen: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    version: String,
    /// The version that ran last time; empty when there is no record.
    last_version: String,
    seen: Vec<String>,
    fresh_install: bool,
}

/// Call once, right after the settings are read and before anything saves
/// them.
pub fn init() {
    FRESH_INSTALL.store(config::get().is_null(), Ordering::SeqCst);
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join("whats-new.json"))
}

fn version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

pub fn state(app: &AppHandle) -> State {
    let record: Record = path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    State {
        version: version(app),
        last_version: record.version,
        seen: record.seen,
        fresh_install: FRESH_INSTALL.load(Ordering::SeqCst),
    }
}

/// This version's notes count as seen from now on.
pub fn remember(app: &AppHandle, seen: Vec<String>) -> Result<(), String> {
    let path = path(app).ok_or("no config folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Record { version: version(app), seen }).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Opens the window, or brings it forward. On a thread of its own, for the
/// same reason as the settings window.
pub fn open(app: &AppHandle, title: String) {
    static OPENING: AtomicBool = AtomicBool::new(false);
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        if OPENING.swap(true, Ordering::SeqCst) {
            return;
        }
        log::write("opening what's new");
        let built = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("whatsnew.html".into()))
            .title(title)
            .inner_size(WIDTH, MAX_HEIGHT)
            .resizable(false)
            .maximizable(false)
            .center()
            .visible(false)
            .build();
        if let Err(e) = &built {
            log::write(&format!("what's new can't be opened: {e}"));
        }
        OPENING.store(false, Ordering::SeqCst);
    });
}

/// The page has painted: fit the window to its notes and show it.
pub fn ready(app: &AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.set_size(LogicalSize::new(WIDTH, height.clamp(MIN_HEIGHT, MAX_HEIGHT)));
        let _ = w.center();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.close();
    }
}
