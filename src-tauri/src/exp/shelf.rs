//! Experimental: the file shelf. Files and folders dropped on the Shelf
//! widget are kept here (only their paths, at most 50, in `shelf.json` next
//! to the settings) until they are dragged out again or removed.
//!
//! Two quick jobs: zip the chosen items (with `tar.exe`, which comes with
//! Windows 10 and later) and shrink a picture to JPG or PNG (with Windows'
//! own imaging library, WIC). Both always write a new file; the originals
//! are never changed, moved or deleted.
//!
//! No thread of its own: everything runs when the dock asks, and only
//! while the switch is on.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

const MAX_ITEMS: usize = 50;
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "heic", "heif", "jxr"];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub path: String,
    pub name: String,
    /// False once the file was moved or deleted (shown faded).
    pub exists: bool,
    pub dir: bool,
    pub size: u64,
    /// A picture that can be shrunk.
    pub image: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    items: Vec<String>,
}

static LOCK: Mutex<()> = Mutex::new(());

fn enabled() -> Result<(), String> {
    if crate::config::experimental().shelf {
        Ok(())
    } else {
        Err("The file shelf is turned off".into())
    }
}

fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("shelf.json"))
}

fn load(app: &AppHandle) -> Vec<String> {
    file(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Saved>(&t).ok())
        .map(|s| s.items)
        .unwrap_or_default()
}

fn save(app: &AppHandle, items: &[String]) -> Result<(), String> {
    let path = file(app).ok_or("no settings folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&Saved { items: items.to_vec() }).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn describe(path: &str) -> ShelfItem {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).ok();
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ShelfItem {
        path: path.to_string(),
        name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string()),
        exists: meta.is_some(),
        dir: meta.as_ref().is_some_and(|m| m.is_dir()),
        size: meta.as_ref().filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0),
        image: meta.as_ref().is_some_and(|m| m.is_file()) && IMAGE_EXTS.contains(&ext.as_str()),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Only paths already on the shelf may be opened, zipped or shrunk.
fn on_shelf(items: &[String], path: &str) -> Result<(), String> {
    if items.iter().any(|i| same(i, path)) {
        Ok(())
    } else {
        Err("Not on the shelf".into())
    }
}

pub fn list(app: &AppHandle) -> Result<Vec<ShelfItem>, String> {
    enabled()?;
    let _g = LOCK.lock().map_err(|e| e.to_string())?;
    Ok(load(app).iter().map(|p| describe(p)).collect())
}

/// Newest first; the oldest fall off past 50.
fn push_front(items: &mut Vec<String>, paths: &[String]) {
    for p in paths.iter().rev() {
        if !Path::new(p).is_absolute() {
            continue;
        }
        items.retain(|i| !same(i, p));
        items.insert(0, p.clone());
    }
    items.truncate(MAX_ITEMS);
}

pub fn add(app: &AppHandle, paths: Vec<String>) -> Result<Vec<ShelfItem>, String> {
    enabled()?;
    {
        let _g = LOCK.lock().map_err(|e| e.to_string())?;
        let mut items = load(app);
        push_front(&mut items, &paths);
        save(app, &items)?;
    }
    list(app)
}

pub fn remove(app: &AppHandle, paths: Vec<String>) -> Result<Vec<ShelfItem>, String> {
    enabled()?;
    {
        let _g = LOCK.lock().map_err(|e| e.to_string())?;
        let mut items = load(app);
        items.retain(|i| !paths.iter().any(|p| same(i, p)));
        save(app, &items)?;
    }
    list(app)
}

pub fn open(app: &AppHandle, path: &str) -> Result<(), String> {
    enabled()?;
    on_shelf(&load(app), path)?;
    crate::apps::launch(path, "", false)
}

pub fn reveal(app: &AppHandle, path: &str) -> Result<(), String> {
    enabled()?;
    on_shelf(&load(app), path)?;
    imp::reveal(path)
}

/// A name in `dir` that isn't taken yet: "name.ext", "name 2.ext"…
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Where a new file goes: next to the first original, or in Downloads when
/// that folder can't be written.
fn targets(app: &AppHandle, first: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(parent) = Path::new(first).parent() {
        out.push(parent.to_path_buf());
    }
    if let Ok(d) = app.path().download_dir() {
        out.push(d);
    }
    out
}

pub fn zip(app: &AppHandle, paths: Vec<String>) -> Result<Vec<ShelfItem>, String> {
    enabled()?;
    let items = load(app);
    for p in &paths {
        on_shelf(&items, p)?;
        if !Path::new(p).exists() {
            return Err(format!("{p} is gone"));
        }
    }
    let first = paths.first().ok_or("Nothing to zip")?;
    let stem = if paths.len() == 1 {
        Path::new(first).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Shelf".into())
    } else {
        "Shelf".to_string()
    };
    let mut last = String::from("No folder to write to");
    for dir in targets(app, first) {
        let out = free_name(&dir, &stem, "zip");
        match imp::zip(&paths, &out) {
            Ok(()) => return add(app, vec![out.to_string_lossy().to_string()]),
            Err(e) => {
                let _ = std::fs::remove_file(&out);
                last = e;
            }
        }
    }
    Err(last)
}

/// Shrinks a picture so its longer side is at most `max` pixels, as
/// "jpg" or "png". Smaller pictures are only converted.
pub fn resize(app: &AppHandle, path: String, max: u32, format: String) -> Result<Vec<ShelfItem>, String> {
    enabled()?;
    on_shelf(&load(app), &path)?;
    let png = format.eq_ignore_ascii_case("png");
    let max = max.clamp(16, 16384);
    let stem = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "picture".into());
    let mut last = String::from("No folder to write to");
    for dir in targets(app, &path) {
        let out = free_name(&dir, &format!("{stem} ({max} px)"), if png { "png" } else { "jpg" });
        match imp::resize(&path, &out, max, png) {
            Ok(()) => return add(app, vec![out.to_string_lossy().to_string()]),
            Err(e) => {
                let _ = std::fs::remove_file(&out);
                last = e;
            }
        }
    }
    Err(last)
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;
    pub fn reveal(_path: &str) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn zip(_paths: &[String], _out: &Path) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn resize(_path: &str, _out: &Path, _max: u32, _png: bool) -> Result<(), String> {
        Err("Windows only".into())
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA,
        IWICBitmapFrameEncode, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
        WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeCustom, WICBitmapTransformOptions, WICBitmapTransformRotate180,
        WICBitmapTransformRotate270, WICBitmapTransformRotate90, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPVARIANT};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn reveal(path: &str) -> Result<(), String> {
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn tar() -> String {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        format!("{root}\\System32\\tar.exe")
    }

    /// `tar -a -c -f out.zip -C <folder> <name> …`: each item is stored
    /// under its own name, wherever it is.
    pub fn zip(paths: &[String], out: &Path) -> Result<(), String> {
        let run = |utf8: bool| -> Result<(), String> {
            let mut cmd = Command::new(tar());
            cmd.creation_flags(CREATE_NO_WINDOW).arg("-a").arg("-c").arg("-f").arg(out);
            if utf8 {
                // File names with ş, ğ, ü… stay readable in Explorer.
                cmd.arg("--options").arg("hdrcharset=UTF-8");
            }
            for p in paths {
                let p = Path::new(p);
                let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { continue };
                cmd.arg("-C").arg(dir).arg(name);
            }
            let output = cmd.output().map_err(|e| e.to_string())?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        };
        run(true).or_else(|_| {
            let _ = std::fs::remove_file(out);
            run(false)
        })
    }

    /// The EXIF orientation of a photo (1 when none), so phone pictures
    /// come out the right way up.
    fn orientation(frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode) -> u16 {
        unsafe {
            let Ok(reader) = frame.GetMetadataQueryReader() else { return 1 };
            for query in ["/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
                let mut value = PROPVARIANT::default();
                if reader.GetMetadataByName(&HSTRING::from(query), &mut value).is_ok() {
                    if let Ok(v) = u16::try_from(&value) {
                        return v;
                    }
                }
            }
            1
        }
    }

    pub fn resize(path: &str, out: &Path, max: u32, png: bool) -> Result<(), String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            (|| -> windows::core::Result<()> {
                let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let decoder = factory.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
                let frame = decoder.GetFrame(0)?;
                let (mut w, mut h) = (0u32, 0u32);
                frame.GetSize(&mut w, &mut h)?;
                let scale = (max as f64 / w.max(h).max(1) as f64).min(1.0);
                let (nw, nh) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));

                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(&frame, nw, nh, WICBitmapInterpolationModeHighQualityCubic)?;
                let mut source: IWICBitmapSource = scaler.into();
                let rotate: Option<WICBitmapTransformOptions> = match orientation(&frame) {
                    3 => Some(WICBitmapTransformRotate180),
                    6 => Some(WICBitmapTransformRotate90),
                    8 => Some(WICBitmapTransformRotate270),
                    _ => None,
                };
                if let Some(r) = rotate {
                    let rotator = factory.CreateBitmapFlipRotator()?;
                    rotator.Initialize(&source, r)?;
                    source = rotator.into();
                }
                let (ow, oh) = {
                    let (mut a, mut b) = (0u32, 0u32);
                    source.GetSize(&mut a, &mut b)?;
                    (a, b)
                };

                let pixel: GUID = if png { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR };
                let converter = factory.CreateFormatConverter()?;
                converter.Initialize(&source, &pixel, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;

                let stream = factory.CreateStream()?;
                stream.InitializeFromFilename(&HSTRING::from(out.as_os_str()), GENERIC_WRITE.0)?;
                let container = if png { GUID_ContainerFormatPng } else { GUID_ContainerFormatJpeg };
                let encoder = factory.CreateEncoder(&container, std::ptr::null())?;
                encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
                let mut target: Option<IWICBitmapFrameEncode> = None;
                let mut options: Option<IPropertyBag2> = None;
                encoder.CreateNewFrame(&mut target, &mut options)?;
                let target = target.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
                target.Initialize(options.as_ref())?;
                target.SetSize(ow, oh)?;
                let mut format = pixel;
                target.SetPixelFormat(&mut format)?;
                target.WriteSource(&converter, std::ptr::null())?;
                target.Commit()?;
                encoder.Commit()?;
                Ok(())
            })()
            .map_err(|e| e.message())
        }
    }
}
