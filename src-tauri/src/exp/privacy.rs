//! Experimental: which apps use the microphone or the camera right now.
//!
//! Windows keeps a record of every app that used them, for the privacy
//! page of its settings, under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{microphone,webcam}`:
//! Store apps as direct subkeys, desktop programs under `NonPackaged` with
//! their exe path (`\` written as `#`). An app whose `LastUsedTimeStart`
//! is set and whose `LastUsedTimeStop` is 0 is using it now. This is not a
//! documented API, only what the settings page reads, so it is only read,
//! never written.
//!
//! The keys are watched with `RegNotifyChangeKeyValue`; after a change the
//! worker waits 300 ms for the burst to settle and sends `privacy://state`
//! only when the list changed. A program that crashed may leave its stop
//! time at 0, so desktop programs that aren't running are left out.

use serde::Serialize;
use std::sync::Mutex;

pub const EVENT: &str = "privacy://state";

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyApp {
    /// A short name: the exe's or the Store package's.
    pub name: String,
    /// The program's path (for its icon), empty for Store apps.
    pub path: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyState {
    pub microphone: Vec<PrivacyApp>,
    pub camera: Vec<PrivacyApp>,
}

static STATE: Mutex<Option<PrivacyState>> = Mutex::new(None);
static WORKER: super::Worker = super::Worker::new();

pub fn snapshot() -> PrivacyState {
    if !WORKER.running() {
        return PrivacyState::default();
    }
    STATE.lock().ok().and_then(|s| s.clone()).unwrap_or_default()
}

pub fn set_enabled(app: &tauri::AppHandle, on: bool) {
    let app = app.clone();
    WORKER.set(on, "exp-privacy", move |stop| {
        imp::run(&app, &stop);
        // Turned straight back on: the new worker owns the state now.
        if !WORKER.running() {
            if let Ok(mut s) = STATE.lock() {
                *s = None;
            }
        }
    });
}

fn publish(app: &tauri::AppHandle, next: PrivacyState) {
    use tauri::Emitter;
    let changed = STATE
        .lock()
        .map(|mut s| {
            let changed = s.as_ref() != Some(&next);
            *s = Some(next.clone());
            changed
        })
        .unwrap_or(false);
    if changed {
        let _ = app.emit(EVENT, next);
    }
}

/// `Microsoft.WindowsCamera_8wekyb3d8bbwe` → `WindowsCamera`.
#[cfg_attr(not(windows), allow(dead_code))]
fn package_name(family: &str) -> String {
    let name = family.split('_').next().unwrap_or(family);
    name.rsplit('.').next().unwrap_or(name).to_string()
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::AtomicBool;
    pub fn run(app: &tauri::AppHandle, _stop: &AtomicBool) {
        super::publish(app, super::PrivacyState::default());
    }
}

#[cfg(windows)]
mod imp {
    use super::{package_name, publish, PrivacyApp, PrivacyState};
    use crate::exp::stopped;
    use std::collections::HashSet;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_ITEMS, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, WaitForSingleObject};

    const ROOT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\";
    const SETTLE: Duration = Duration::from_millis(300);
    /// While something is in use, look again this often, in case its
    /// program ended without saying so.
    const RECHECK: Duration = Duration::from_secs(5);

    struct Watched {
        key: HKEY,
        event: HANDLE,
    }

    impl Watched {
        fn open(name: &str) -> Option<Self> {
            unsafe {
                let mut key = HKEY::default();
                if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(format!("{ROOT}{name}")), None, KEY_READ, &mut key).is_err() {
                    return None;
                }
                let Ok(event) = CreateEventW(None, false, false, None) else {
                    let _ = RegCloseKey(key);
                    return None;
                };
                let w = Self { key, event };
                w.arm();
                Some(w)
            }
        }

        /// A registration fires once; arm it again after every change.
        fn arm(&self) {
            unsafe {
                let _ = RegNotifyChangeKeyValue(self.key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(self.event), true);
            }
        }
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.key);
                let _ = CloseHandle(self.event);
            }
        }
    }

    pub fn run(app: &tauri::AppHandle, stop: &AtomicBool) {
        let mic = Watched::open("microphone");
        let cam = Watched::open("webcam");
        let watched: Vec<&Watched> = [mic.as_ref(), cam.as_ref()].into_iter().flatten().collect();
        let events: Vec<HANDLE> = watched.iter().map(|w| w.event).collect();

        let mut state = read(mic.as_ref(), cam.as_ref());
        publish(app, state.clone());
        let mut last_read = Instant::now();
        while !stopped(stop) {
            let fired = if events.is_empty() {
                std::thread::sleep(Duration::from_secs(1));
                None
            } else {
                let r = unsafe { WaitForMultipleObjects(&events, false, 1000) };
                let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
                if r == WAIT_TIMEOUT {
                    None
                } else if i < events.len() {
                    Some(i)
                } else {
                    // A failed wait: don't spin.
                    std::thread::sleep(Duration::from_secs(1));
                    None
                }
            };
            let busy = !state.microphone.is_empty() || !state.camera.is_empty();
            match fired {
                Some(first) => {
                    std::thread::sleep(SETTLE);
                    for (i, w) in watched.iter().enumerate() {
                        // The one that woke us was reset by the wait; the
                        // others may have fired while we settled.
                        if i == first || unsafe { WaitForSingleObject(w.event, 0) } == WAIT_OBJECT_0 {
                            w.arm();
                        }
                    }
                }
                _ if busy && last_read.elapsed() >= RECHECK => {}
                _ => continue,
            }
            state = read(mic.as_ref(), cam.as_ref());
            last_read = Instant::now();
            publish(app, state.clone());
        }
    }

    fn read(mic: Option<&Watched>, cam: Option<&Watched>) -> PrivacyState {
        let running = running_exes();
        PrivacyState {
            microphone: mic.map(|w| in_use(w.key, &running)).unwrap_or_default(),
            camera: cam.map(|w| in_use(w.key, &running)).unwrap_or_default(),
        }
    }

    fn subkeys(key: HKEY) -> Vec<String> {
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            let err = unsafe { RegEnumKeyExW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
            if err == ERROR_NO_MORE_ITEMS || err.is_err() {
                break;
            }
            index += 1;
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        out
    }

    fn qword(key: HKEY, sub: &str, value: &str) -> Option<u64> {
        let mut v = 0u64;
        let mut size = std::mem::size_of::<u64>() as u32;
        unsafe {
            RegGetValueW(key, &HSTRING::from(sub), &HSTRING::from(value), RRF_RT_REG_QWORD, None, Some(&mut v as *mut u64 as *mut _), Some(&mut size))
                .ok()
                .ok()?;
        }
        Some(v)
    }

    fn active(key: HKEY, sub: &str) -> bool {
        qword(key, sub, "LastUsedTimeStart").unwrap_or(0) != 0 && qword(key, sub, "LastUsedTimeStop") == Some(0)
    }

    fn in_use(key: HKEY, running: &HashSet<String>) -> Vec<PrivacyApp> {
        let mut out = Vec::new();
        for sub in subkeys(key) {
            if sub.eq_ignore_ascii_case("NonPackaged") {
                let mut nonpackaged = HKEY::default();
                if unsafe { RegOpenKeyExW(key, &HSTRING::from(sub.as_str()), None, KEY_READ, &mut nonpackaged) }.is_err() {
                    continue;
                }
                for exe in subkeys(nonpackaged) {
                    if !active(nonpackaged, &exe) {
                        continue;
                    }
                    let path = exe.replace('#', "\\");
                    let file = path.rsplit('\\').next().unwrap_or(&path).to_lowercase();
                    if !running.contains(&file) {
                        continue;
                    }
                    let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(file);
                    out.push(PrivacyApp { name, path });
                }
                unsafe {
                    let _ = RegCloseKey(nonpackaged);
                }
            } else if active(key, &sub) {
                out.push(PrivacyApp {
                    name: package_name(&sub),
                    path: String::new(),
                });
            }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        out.dedup();
        out
    }

    /// File names (lower case) of the programs running now.
    fn running_exes() -> HashSet<String> {
        let mut out = HashSet::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snap, &mut entry).is_ok();
            while ok {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.insert(String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase());
                ok = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        out
    }
}
