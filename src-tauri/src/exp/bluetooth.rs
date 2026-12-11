//! Experimental: connected Bluetooth devices (mice, keyboards, game pads,
//! headphones…) and their batteries.
//!
//! Two device watchers, one for classic Bluetooth and one for Bluetooth LE,
//! each filtered to connected devices, say when something changes; the list
//! is then read again (after a 500 ms pause, since waking from sleep brings
//! a burst) and sent as `bluetooth://state`. Connecting and disconnecting,
//! and a battery dropping under 15 %, are sent as `bluetooth://change` for
//! the dock's pill; a wake-up that changes many devices at once sends none.
//!
//! Batteries are read the way the sound panel reads a headset's
//! (`crate::bt`), only what Windows already knows (no GATT reads, which
//! can wake a device up). They are read when a device connects and then
//! every 90 seconds, but only while a Bluetooth widget is on the dock.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub const STATE_EVENT: &str = "bluetooth://state";
pub const CHANGE_EVENT: &str = "bluetooth://change";

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    /// "headphones", "mouse", "keyboard", "gamepad", "phone" or "other".
    pub kind: String,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BtState {
    /// False when the computer has no Bluetooth (the widget hides).
    pub available: bool,
    pub devices: Vec<BtDevice>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BtChange {
    /// "connected", "disconnected" or "low".
    pub change: String,
    pub name: String,
    pub kind: String,
    pub battery: Option<u8>,
}

static STATE: Mutex<Option<BtState>> = Mutex::new(None);
static WORKER: super::Worker = super::Worker::new();
/// A Bluetooth widget is on the dock: keep the batteries fresh.
static WATCHED: AtomicBool = AtomicBool::new(false);

pub fn snapshot() -> BtState {
    if !WORKER.running() {
        return BtState::default();
    }
    STATE.lock().ok().and_then(|s| s.clone()).unwrap_or_default()
}

pub fn set_watched(on: bool) {
    WATCHED.store(on, Ordering::Relaxed);
}

pub fn set_enabled(app: &tauri::AppHandle, on: bool) {
    let app = app.clone();
    WORKER.set(on, "exp-bluetooth", move |stop| {
        imp::run(&app, &stop);
        // Turned straight back on: the new worker owns the state now.
        if !WORKER.running() {
            if let Ok(mut s) = STATE.lock() {
                *s = None;
            }
        }
    });
}

/// The device's kind from its Bluetooth class (classic) or appearance
/// (LE), else from its name.
#[cfg_attr(not(windows), allow(dead_code))]
fn kind(name: &str, cod_major: Option<u32>, cod_minor: Option<u32>, le_category: Option<u32>, le_sub: Option<u32>) -> &'static str {
    match (cod_major, cod_minor) {
        // Peripheral: the minor class's top bits say keyboard or pointer,
        // its low bits joystick or game pad.
        (Some(5), Some(minor)) if matches!(minor & 0x0F, 1 | 2) => return "gamepad",
        (Some(5), Some(minor)) if minor & 0x20 != 0 => return "mouse",
        (Some(5), Some(minor)) if minor & 0x10 != 0 => return "keyboard",
        (Some(4), _) => return "headphones",
        (Some(2), _) => return "phone",
        _ => {}
    }
    match (le_category, le_sub) {
        // Human interface device.
        (Some(15), Some(1)) => return "keyboard",
        (Some(15), Some(2)) => return "mouse",
        (Some(15), Some(3 | 4)) => return "gamepad",
        (Some(1), _) => return "phone",
        // Audio sink, headset, earbuds… (newer appearance values).
        (Some(33..=37), _) => return "headphones",
        _ => {}
    }
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["controller", "gamepad", "joy-con", "dualsense", "dualshock"]) {
        "gamepad"
    } else if has(&["mouse", "mx master", "trackpad", "fare"]) {
        "mouse"
    } else if has(&["keyboard", "keys", "klavye"]) {
        "keyboard"
    } else if has(&["buds", "airpods", "headphone", "headset", "earbuds", "wh-", "wf-", "kulaklık"]) {
        "headphones"
    } else if has(&["phone", "iphone", "galaxy", "pixel"]) {
        "phone"
    } else {
        "other"
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::AtomicBool;
    pub fn run(_app: &tauri::AppHandle, _stop: &AtomicBool) {}
}

#[cfg(windows)]
mod imp {
    use super::{kind, BtChange, BtDevice, BtState, CHANGE_EVENT, STATE, STATE_EVENT, WATCHED};
    use crate::bt::{lookup, props, read_container};
    use crate::exp::stopped;
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter};
    use windows::core::{GUID, HSTRING};
    use windows::Devices::Bluetooth::{BluetoothAdapter, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
    use windows::Devices::Enumeration::{DeviceInformation, DeviceWatcher};
    use windows::Foundation::TypedEventHandler;

    const SETTLE: Duration = Duration::from_millis(500);
    const BATTERY_REFRESH: Duration = Duration::from_secs(90);
    const LOW: u8 = 15;
    /// Warned again only once the battery is back above this.
    const RESET: u8 = 20;
    /// More changes than this at once (waking from sleep): no pills.
    const STORM: usize = 3;

    const CONTAINER: &str = "System.Devices.Aep.ContainerId";
    const COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
    const COD_MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
    const LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";
    const LE_SUBCATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Subcategory";

    fn selectors() -> Vec<HSTRING> {
        [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn watch(selector: &HSTRING, tx: &Sender<()>) -> windows::core::Result<DeviceWatcher> {
        let watcher = DeviceInformation::CreateWatcherAqsFilter(selector)?;
        let added = tx.clone();
        watcher.Added(&TypedEventHandler::new(move |_, _| {
            let _ = added.send(());
            Ok(())
        }))?;
        let updated = tx.clone();
        watcher.Updated(&TypedEventHandler::new(move |_, _| {
            let _ = updated.send(());
            Ok(())
        }))?;
        let removed = tx.clone();
        watcher.Removed(&TypedEventHandler::new(move |_, _| {
            let _ = removed.send(());
            Ok(())
        }))?;
        watcher.Start()?;
        Ok(watcher)
    }

    struct Found {
        id: String,
        name: String,
        kind: &'static str,
        container: Option<GUID>,
    }

    fn connected(selectors: &[HSTRING]) -> Vec<Found> {
        let keys = [CONTAINER, COD_MAJOR, COD_MINOR, LE_CATEGORY, LE_SUBCATEGORY];
        let mut out: Vec<Found> = Vec::new();
        let mut containers = HashSet::new();
        for selector in selectors {
            let Ok(all) = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(selector, &props(&keys)).and_then(|op| op.join()) else {
                continue;
            };
            for info in all {
                let Ok(id) = info.Id().map(|s| s.to_string()) else { continue };
                let name = info.Name().map(|s| s.to_string()).unwrap_or_default();
                let container = lookup::<GUID>(&info, CONTAINER);
                // A dual-mode device shows up in both lists.
                if let Some(c) = container {
                    if !containers.insert(c) {
                        continue;
                    }
                }
                let num = |key: &str| lookup::<u32>(&info, key).or_else(|| lookup::<u16>(&info, key).map(u32::from)).or_else(|| lookup::<u8>(&info, key).map(u32::from));
                let kind = kind(&name, num(COD_MAJOR), num(COD_MINOR), num(LE_CATEGORY), num(LE_SUBCATEGORY));
                out.push(Found { id, name, kind, container });
            }
        }
        out.sort_by_key(|d| d.name.to_lowercase());
        out
    }

    fn adapter() -> bool {
        BluetoothAdapter::GetDefaultAsync().and_then(|op| op.join()).is_ok()
    }

    pub fn run(app: &AppHandle, stop: &AtomicBool) {
        let (tx, rx) = channel::<()>();
        let selectors = selectors();
        // Kept alive for as long as the worker runs.
        let watchers: Vec<DeviceWatcher> = selectors.iter().filter_map(|s| watch(s, &tx).ok()).collect();

        let mut batteries: HashMap<String, Option<u8>> = HashMap::new();
        let mut warned: HashSet<String> = HashSet::new();
        let mut previous: Option<Vec<BtDevice>> = None;
        let mut battery_at = Instant::now();
        let mut dirty = true;

        while !stopped(stop) {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(()) => {
                    std::thread::sleep(SETTLE);
                    while rx.try_recv().is_ok() {}
                    dirty = true;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let refresh_batteries = WATCHED.load(Ordering::Relaxed) && battery_at.elapsed() >= BATTERY_REFRESH;
            if !dirty && !refresh_batteries {
                continue;
            }
            dirty = false;
            if refresh_batteries {
                battery_at = Instant::now();
                batteries.clear();
            }

            let found = connected(&selectors);
            let devices: Vec<BtDevice> = found
                .into_iter()
                .map(|f| {
                    let battery = *batteries
                        .entry(f.id.clone())
                        .or_insert_with(|| f.container.map(read_container).and_then(|(_, b)| b));
                    BtDevice {
                        id: f.id,
                        name: f.name,
                        kind: f.kind.into(),
                        battery,
                    }
                })
                .collect();
            batteries.retain(|id, _| devices.iter().any(|d| &d.id == id));

            let mut changes = Vec::new();
            if let Some(prev) = &previous {
                for d in &devices {
                    if !prev.iter().any(|p| p.id == d.id) {
                        changes.push(change("connected", d));
                    }
                }
                for p in prev {
                    if !devices.iter().any(|d| d.id == p.id) {
                        changes.push(change("disconnected", p));
                        warned.remove(&p.id);
                    }
                }
            }
            for d in &devices {
                match d.battery {
                    Some(b) if b < LOW && warned.insert(d.id.clone()) => changes.push(change("low", d)),
                    Some(b) if b >= RESET => {
                        warned.remove(&d.id);
                    }
                    _ => {}
                }
            }
            if changes.len() <= STORM {
                for c in changes {
                    let _ = app.emit(CHANGE_EVENT, c);
                }
            }

            let next = BtState {
                available: adapter() || !devices.is_empty(),
                devices: devices.clone(),
            };
            previous = Some(devices);
            let changed = STATE
                .lock()
                .map(|mut s| {
                    let changed = s.as_ref() != Some(&next);
                    *s = Some(next.clone());
                    changed
                })
                .unwrap_or(false);
            if changed {
                let _ = app.emit(STATE_EVENT, next);
            }
        }

        for w in watchers {
            let _ = w.Stop();
        }
    }

    fn change(what: &str, d: &BtDevice) -> BtChange {
        BtChange {
            change: what.into(),
            name: d.name.clone(),
            kind: d.kind.clone(),
            battery: d.battery,
        }
    }
}
