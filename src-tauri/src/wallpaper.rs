//! The desktop wallpaper, for the dock's "breathe with the wallpaper" effect.
//! Rust only finds and reads the picture (or the solid colour); the dock
//! shrinks it to a few pixels itself and takes the average colour, so no
//! image decoder is needed here. `stamp` changes when the wallpaper does, so
//! the dock asks again cheaply and only gets the picture when it changed.

use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wallpaper {
    /// Changes when the wallpaper changes.
    pub stamp: String,
    /// The picture as a data URL, when there is one and it changed.
    pub data: Option<String>,
    /// A solid colour background, as #rrggbb.
    pub color: Option<String>,
}

#[cfg(windows)]
pub use imp::read;

#[cfg(not(windows))]
pub fn read(_since: &str) -> Option<Wallpaper> {
    None
}

#[cfg(windows)]
mod imp {
    use super::Wallpaper;
    use base64::Engine;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

    /// Pictures bigger than this are skipped (the dock would decode them).
    const MAX_BYTES: u64 = 24 * 1024 * 1024;

    fn wallpaper_path() -> Option<PathBuf> {
        let mut buf = [0u16; 520];
        unsafe {
            SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr().cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path = String::from_utf16_lossy(&buf[..len]);
        if !path.trim().is_empty() {
            let p = PathBuf::from(path);
            if p.is_file() {
                return Some(p);
            }
        }
        // Slideshows and Spotlight leave the current picture here.
        let appdata = std::env::var_os("APPDATA")?;
        let p = PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        p.is_file().then_some(p)
    }

    /// HKCU\Control Panel\Colors\Background: "r g b".
    fn solid_color() -> Option<String> {
        let mut buf = [0u16; 64];
        let mut size = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Colors"),
                w!("Background"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        let rgb: Vec<u8> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        (rgb.len() == 3).then(|| format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
    }

    fn mime(bytes: &[u8]) -> &'static str {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [b'G', b'I', b'F', ..] => "image/gif",
            [b'B', b'M', ..] => "image/bmp",
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
            _ => "image/jpeg",
        }
    }

    pub fn read(since: &str) -> Option<Wallpaper> {
        if let Some(path) = wallpaper_path() {
            let meta = std::fs::metadata(&path).ok()?;
            let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            let stamp = format!("{}|{}|{}", path.display(), meta.len(), modified);
            if stamp == since {
                return Some(Wallpaper { stamp, data: None, color: None });
            }
            if meta.len() > MAX_BYTES {
                return Some(Wallpaper { stamp, data: None, color: solid_color() });
            }
            let bytes = std::fs::read(&path).ok()?;
            let data = format!("data:{};base64,{}", mime(&bytes), base64::engine::general_purpose::STANDARD.encode(&bytes));
            return Some(Wallpaper { stamp, data: Some(data), color: None });
        }
        let color = solid_color()?;
        Some(Wallpaper { stamp: color.clone(), data: None, color: Some(color) })
    }
}
