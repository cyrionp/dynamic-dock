//! The user's own background pictures for the dock. The settings window
//! shrinks a picture and turns it into WebP before sending it here, so Rust
//! only keeps files: no image decoder is needed. Each one is named by a hash
//! of its bytes, so adding the same picture twice keeps one file.

use base64::Engine;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

/// Pictures arrive already shrunk (at most 1920 × 1080 WebP); anything far
/// bigger is not one of ours.
const MAX_BYTES: usize = 12 * 1024 * 1024;

/// 16 lowercase hex digits, so an id can never leave the folder.
fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("backgrounds");
    Ok(dir)
}

fn file(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("bad picture id".into());
    }
    Ok(dir(app)?.join(format!("{id}.webp")))
}

/// Saves a picture (base64 WebP) under `id`.
pub fn save(app: &AppHandle, id: &str, data: &str) -> Result<(), String> {
    let path = file(app, id)?;
    if path.is_file() {
        return Ok(());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("picture too big".into());
    }
    if !(bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP") {
        return Err("not a WebP picture".into());
    }
    std::fs::create_dir_all(dir(app)?).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// The picture's bytes.
pub fn load(app: &AppHandle, id: &str) -> Result<Vec<u8>, String> {
    std::fs::read(file(app, id)?).map_err(|e| e.to_string())
}

/// Deletes every saved picture not in `keep`.
pub fn prune(app: &AppHandle, keep: &[String]) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir(app)?) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        let ours = path.extension().is_some_and(|e| e == "webp" || e == "tmp");
        if ours && !keep.iter().any(|k| *k == stem) {
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_id;

    #[test]
    fn ids_stay_in_the_folder() {
        assert!(valid_id("0123456789abcdef"));
        assert!(!valid_id("0123456789ABCDEF"));
        assert!(!valid_id("../../etc/passwd"));
        assert!(!valid_id("0123456789abcde"));
        assert!(!valid_id("0123456789abcdeg"));
    }
}
