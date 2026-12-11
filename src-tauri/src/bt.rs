//! Bluetooth battery levels, shared by the sound panel (`audio`) and the
//! experimental Bluetooth widget (`exp::bluetooth`).
//!
//! Windows shows a Bluetooth device's battery in its settings when the
//! device reports one; it is kept as a property of one of the parts of the
//! physical device (its "container"), usually the hands-free part.

#![cfg(windows)]

use windows::core::{IInspectable, Interface, GUID, HSTRING};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::IReference;
use windows_collections::IIterable;

/// DEVPKEY_Bluetooth_Battery: what the Bluetooth settings page shows.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

pub fn props(keys: &[&str]) -> IIterable<HSTRING> {
    IIterable::from(keys.iter().map(|k| HSTRING::from(*k)).collect::<Vec<_>>())
}

pub fn lookup<T: windows::core::RuntimeType + 'static>(info: &DeviceInformation, key: &str) -> Option<T> {
    let value: IInspectable = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    value.cast::<IReference<T>>().ok()?.Value().ok()
}

/// Whether the physical device `container` is Bluetooth, and its battery
/// if one of its parts reports it.
pub fn read_container(container: GUID) -> (bool, Option<u8>) {
    let filter = HSTRING::from(format!("System.Devices.ContainerId:=\"{{{container:?}}}\""));
    let Ok(parts) = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &filter,
        &props(&[BATTERY]),
        DeviceInformationKind::Device,
    )
    .and_then(|op| op.join()) else {
        return (false, None);
    };

    let mut bluetooth = false;
    let mut battery = None;
    for part in parts {
        let id = part.Id().map(|s| s.to_string().to_ascii_uppercase()).unwrap_or_default();
        bluetooth |= id.starts_with("BTH");
        battery = battery.or(lookup::<u8>(&part, BATTERY).filter(|b| *b <= 100));
    }
    (bluetooth, battery)
}
