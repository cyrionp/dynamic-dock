//! Clipboard history for the launcher ("c " in the box, or its own
//! hotkey). Text and pictures you copy are kept, newest first; Enter puts
//! one back on the clipboard and pastes it into the app you were in.
//!
//! - Event driven: a hidden message window gets `WM_CLIPBOARDUPDATE` from
//!   Windows. Nothing polls.
//! - Private things stay out: copies marked by password managers and the
//!   like (`ExcludeClipboardContentFromMonitorProcessing`,
//!   `CanIncludeInClipboardHistory` = 0, `Clipboard Viewer Ignore`), and
//!   copies from apps on the user's ignore list.
//! - Kept on disk only if the user wants (on by default), encrypted with
//!   Windows' own per-user encryption (DPAPI): only this Windows account
//!   can read the file.
//! - At most `max` entries (pinned ones never drop out), at most
//!   `MAX_IMAGES` pictures, nothing over `MAX_TEXT` characters.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};

use super::fuzzy;
use crate::log;

const MAX_TEXT: usize = 200_000;
const MAX_IMAGES: usize = 12;
/// Pictures bigger than this many pixels are not kept.
const MAX_PIXELS: usize = 4096 * 4096;
const THUMB_W: u32 = 160;
const THUMB_H: u32 = 100;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Clip {
    pub id: u64,
    /// Seconds since 1970.
    pub at: u64,
    pub text: String,
    /// The picture as PNG, base64.
    pub image: String,
    /// A small PNG for the list, as a data URL.
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    pub pinned: bool,
    /// The program it was copied from ("Code.exe").
    pub app: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub enabled: bool,
    pub persist: bool,
    pub max: usize,
    /// Program names to ignore, lower case ("keepass.exe").
    pub ignore: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self { enabled: true, persist: true, max: 200, ignore: Vec::new() }
    }
}

#[derive(Default)]
struct Store {
    clips: Vec<Clip>,
    next_id: u64,
    path: Option<PathBuf>,
    options: Options,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static SAVE_PENDING: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
/// The clipboard's sequence number right after we set it ourselves.
static OWN_SEQ: AtomicU32 = AtomicU32::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut g = STORE.lock().ok()?;
    Some(f(g.get_or_insert_with(Store::default)))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Loads what was kept and starts listening (once).
pub fn start(path: Option<PathBuf>, options: Options) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return configure(options);
    }
    let saved = if options.persist { path.as_ref().and_then(load) } else { None };
    if !options.persist {
        if let Some(p) = &path {
            let _ = std::fs::remove_file(p);
        }
    }
    with(|s| {
        s.clips = saved.unwrap_or_default();
        s.next_id = s.clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        s.path = path;
        s.options = options;
    });
    listen();
}

/// New settings: keeping on disk turned off deletes the file at once.
pub fn configure(options: Options) {
    let Some((was_persist, path)) = with(|s| {
        let was = s.options.persist;
        s.options = options.clone();
        prune(s);
        (was, s.path.clone())
    }) else {
        return;
    };
    if !options.persist {
        if let Some(p) = path {
            let _ = std::fs::remove_file(p);
        }
    } else if !was_persist {
        schedule_save();
    }
}

/* ---------------- adding ---------------- */

fn add(mut clip: Clip) {
    with(|s| {
        if !s.options.enabled {
            return;
        }
        // The same text again moves up instead of showing twice.
        let pinned = if !clip.text.is_empty() {
            let old = s.clips.iter().position(|c| c.text == clip.text);
            old.map(|i| s.clips.remove(i).pinned).unwrap_or(false)
        } else {
            false
        };
        clip.id = s.next_id;
        clip.pinned = pinned;
        s.next_id += 1;
        s.clips.insert(0, clip);
        prune(s);
    });
    schedule_save();
}

fn prune(s: &mut Store) {
    let max = s.options.max.max(10);
    let mut kept = 0;
    let mut images = 0;
    s.clips.retain(|c| {
        if c.pinned {
            return true;
        }
        if !c.image.is_empty() {
            images += 1;
            if images > MAX_IMAGES {
                return false;
            }
        }
        kept += 1;
        kept <= max
    });
}

pub fn add_text(text: String, app: String) {
    if text.trim().is_empty() || text.chars().count() > MAX_TEXT {
        return;
    }
    add(Clip { at: now(), text, app, ..Default::default() });
}

/// A picture as RGBA rows, top to bottom.
pub fn add_image(rgba: &[u8], width: u32, height: u32, app: String) {
    if width == 0 || height == 0 || (width as usize * height as usize) > MAX_PIXELS {
        return;
    }
    let Some(png) = encode_png(rgba, width, height) else { return };
    let (tw, th, small) = thumbnail(rgba, width, height);
    let thumb = encode_png(&small, tw, th).map(|p| format!("data:image/png;base64,{}", b64(&p))).unwrap_or_default();
    // The same picture copied twice in a row shows once.
    let image = b64(&png);
    if with(|s| s.clips.first().is_some_and(|c| c.image == image)).unwrap_or(false) {
        return;
    }
    add(Clip { at: now(), image, thumb, width, height, app, ..Default::default() });
}

/* ---------------- the launcher's side ---------------- */

/// Entries matching `q` (folded; empty: all), pinned first, then newest.
pub fn search(q: &str, limit: usize) -> Vec<Clip> {
    with(|s| {
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut out: Vec<Clip> = s
            .clips
            .iter()
            .filter(|c| {
                if words.is_empty() {
                    return true;
                }
                let hay = if c.text.is_empty() { fuzzy::fold(&format!("image {} {}x{}", c.app, c.width, c.height)) } else { fuzzy::fold(&c.text.chars().take(4000).collect::<String>()) };
                words.iter().all(|w| hay.contains(w))
            })
            .cloned()
            .collect();
        out.sort_by_key(|c| !c.pinned);
        out.truncate(limit);
        // The list doesn't need the full pictures.
        for c in &mut out {
            c.image.clear();
            if c.text.chars().count() > 600 {
                c.text = c.text.chars().take(600).collect();
            }
        }
        out
    })
    .unwrap_or_default()
}

/// The text on the clipboard right now (history on or off).
pub fn current_text() -> Option<String> {
    imp::get_text()
}

pub fn pin(id: u64) {
    with(|s| {
        if let Some(c) = s.clips.iter_mut().find(|c| c.id == id) {
            c.pinned = !c.pinned;
        }
    });
    schedule_save();
}

pub fn remove(id: u64) {
    with(|s| s.clips.retain(|c| c.id != id));
    schedule_save();
}

/// Forgets everything but the pinned entries.
pub fn clear() {
    with(|s| s.clips.retain(|c| c.pinned));
    schedule_save();
}

/// Puts entry `id` back on the clipboard (and at the top of the list).
pub fn restore(id: u64) -> Result<(), String> {
    let clip = with(|s| {
        let i = s.clips.iter().position(|c| c.id == id)?;
        let c = s.clips.remove(i);
        s.clips.insert(0, c.clone());
        Some(c)
    })
    .flatten()
    .ok_or("That entry is gone")?;
    schedule_save();
    if !clip.text.is_empty() {
        imp::set_text(&clip.text)
    } else {
        let png = base64::engine::general_purpose::STANDARD.decode(&clip.image).map_err(|e| e.to_string())?;
        let (rgba, w, h) = decode_png(&png).ok_or("The picture can't be read")?;
        imp::set_dib(&rgba_to_dib(&rgba, w, h))
    }
}

/* ---------------- on disk ---------------- */

fn schedule_save() {
    if SAVE_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(1500));
        SAVE_PENDING.store(false, Ordering::SeqCst);
        let Some((json, path, persist)) = with(|s| (serde_json::to_vec(&s.clips).ok(), s.path.clone(), s.options.persist)) else { return };
        let (Some(json), Some(path), true) = (json, path, persist) else { return };
        let Some(sealed) = imp::protect(&json) else {
            log::write("clipboard: the history can't be encrypted, not saved");
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, sealed).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
}

fn load(path: &PathBuf) -> Option<Vec<Clip>> {
    let sealed = std::fs::read(path).ok()?;
    let json = imp::unprotect(&sealed)?;
    serde_json::from_slice(&json).ok()
}

/* ---------------- pictures ---------------- */

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn encode_png(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
        png::ColorType::Rgb => buf[..(w * h * 3) as usize].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Some((rgba, w, h))
}

/// A small copy for the list (box-averaged).
fn thumbnail(rgba: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let scale = (THUMB_W as f64 / w as f64).min(THUMB_H as f64 / h as f64).min(1.0);
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let y0 = (ty as u64 * h as u64 / th as u64) as u32;
        let y1 = (((ty + 1) as u64 * h as u64 / th as u64) as u32).max(y0 + 1);
        for tx in 0..tw {
            let x0 = (tx as u64 * w as u64 / tw as u64) as u32;
            let x1 = (((tx + 1) as u64 * w as u64 / tw as u64) as u32).max(x0 + 1);
            let mut acc = [0u64; 4];
            let mut n = 0u64;
            // At most 8×8 samples per output pixel keeps big pictures quick.
            let sy = ((y1 - y0) / 8).max(1);
            let sx = ((x1 - x0) / 8).max(1);
            for y in (y0..y1).step_by(sy as usize) {
                for x in (x0..x1).step_by(sx as usize) {
                    let i = ((y * w + x) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += rgba[i + c] as u64;
                    }
                    n += 1;
                }
            }
            let o = ((ty * tw + tx) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    (tw, th, out)
}

/// A clipboard DIB (BITMAPINFOHEADER + pixels) as RGBA rows, top to
/// bottom. 24 and 32 bits per pixel; others are skipped.
pub fn dib_to_rgba(dib: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let rd = |o: usize| -> Option<u32> { Some(u32::from_le_bytes(dib.get(o..o + 4)?.try_into().ok()?)) };
    let header = rd(0)? as usize;
    let width = rd(4)? as i32;
    let height = rd(8)? as i32;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = rd(16)?;
    let colors = rd(32)? as usize;
    if width <= 0 || height == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) {
        return None;
    }
    let (w, h) = (width as u32, height.unsigned_abs());
    if w as usize * h as usize > MAX_PIXELS {
        return None;
    }
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let offset = header + masks + colors * 4;
    let stride = (w as usize * bits as usize).div_ceil(32) * 4;
    let bpp = bits as usize / 8;
    let top_down = height < 0;
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let mut any_alpha = false;
    for y in 0..h as usize {
        let src_row = if top_down { y } else { h as usize - 1 - y };
        let row = dib.get(offset + src_row * stride..offset + src_row * stride + w as usize * bpp)?;
        for x in 0..w as usize {
            let p = &row[x * bpp..x * bpp + bpp];
            let o = (y * w as usize + x) * 4;
            out[o] = p[2];
            out[o + 1] = p[1];
            out[o + 2] = p[0];
            out[o + 3] = if bpp == 4 { p[3] } else { 255 };
            any_alpha |= bpp == 4 && p[3] != 0;
        }
    }
    // Most 32-bit clipboard pictures leave alpha at 0: they are opaque.
    if bits == 32 && !any_alpha {
        for p in out.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    Some((out, w, h))
}

/// RGBA rows (top to bottom) as a 32-bit bottom-up DIB.
pub fn rgba_to_dib(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(40 + rgba.len());
    let put = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
    put(&mut out, 40);
    put(&mut out, w);
    put(&mut out, h); // positive: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    put(&mut out, 0); // BI_RGB
    put(&mut out, w * h * 4);
    put(&mut out, 2835);
    put(&mut out, 2835);
    put(&mut out, 0);
    put(&mut out, 0);
    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    out
}

/* ---------------- Windows ---------------- */

fn listen() {
    std::thread::Builder::new().name("clipboard".into()).spawn(imp::run).ok();
}

#[cfg(windows)]
mod imp {
    use super::{add_image, add_text, dib_to_rgba, with, OWN_SEQ, WINDOW};
    use std::sync::atomic::Ordering;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LocalFree, HANDLE, HGLOBAL, HLOCAL, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
    use windows::Win32::System::DataExchange::{
        AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
        GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, RegisterClassW, HWND_MESSAGE,
        MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
    };

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;

    pub fn run() {
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else { return };
            let class = w!("DynamicDockClipboard");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None) else {
                return;
            };
            WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
            if AddClipboardFormatListener(hwnd).is_err() {
                crate::log::write("clipboard: can't listen to the clipboard");
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_CLIPBOARDUPDATE {
            changed(hwnd);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, w, l)
    }

    fn format(name: PCWSTR) -> u32 {
        unsafe { RegisterClipboardFormatW(name) }
    }

    unsafe fn open(hwnd: HWND) -> bool {
        // Another app may still hold it for a moment.
        for _ in 0..8 {
            if OpenClipboard(Some(hwnd)).is_ok() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        false
    }

    unsafe fn bytes_of(fmt: u32) -> Option<Vec<u8>> {
        let h = GetClipboardData(fmt).ok()?;
        let g = HGLOBAL(h.0);
        let size = GlobalSize(g);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }

    fn changed(hwnd: HWND) {
        let (enabled, ignore) = with(|s| (s.options.enabled, s.options.ignore.clone())).unwrap_or((false, Vec::new()));
        if !enabled {
            return;
        }
        unsafe {
            let seq = GetClipboardSequenceNumber();
            if seq == OWN_SEQ.load(Ordering::Relaxed) {
                return;
            }
            // Marked private by the app that copied it.
            if IsClipboardFormatAvailable(format(w!("ExcludeClipboardContentFromMonitorProcessing"))).is_ok()
                || IsClipboardFormatAvailable(format(w!("Clipboard Viewer Ignore"))).is_ok()
            {
                return;
            }
            let app = GetClipboardOwner()
                .ok()
                .map(|owner| {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(owner, Some(&mut pid));
                    pid
                })
                .filter(|pid| *pid != 0)
                .and_then(crate::tasks::exe_of_pid)
                .map(|exe| exe.rsplit('\\').next().unwrap_or(&exe).to_string())
                .unwrap_or_default();
            if !app.is_empty() && ignore.iter().any(|i| i.eq_ignore_ascii_case(&app)) {
                return;
            }
            if !open(hwnd) {
                return;
            }
            let history = format(w!("CanIncludeInClipboardHistory"));
            let refused = IsClipboardFormatAvailable(history).is_ok() && bytes_of(history).is_some_and(|b| b.len() >= 4 && b[..4] == [0, 0, 0, 0]);
            let text = if refused || IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                None
            } else {
                bytes_of(CF_UNICODETEXT).map(|b| {
                    let wide: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    String::from_utf16_lossy(&wide)
                })
            };
            let dib = if refused || text.is_some() || IsClipboardFormatAvailable(CF_DIB).is_err() { None } else { bytes_of(CF_DIB) };
            let _ = CloseClipboard();
            if let Some(text) = text {
                add_text(text, app);
            } else if let Some((rgba, w, h)) = dib.as_deref().and_then(dib_to_rgba) {
                add_image(&rgba, w, h, app);
            }
        }
    }

    unsafe fn put(fmt: u32, data: &[u8]) -> Result<(), String> {
        let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as _);
        if !open(hwnd) {
            return Err("The clipboard is busy".into());
        }
        let result = (|| {
            EmptyClipboard().map_err(|e| e.message())?;
            let g = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| e.message())?;
            let p = GlobalLock(g) as *mut u8;
            if p.is_null() {
                return Err("Out of memory".to_string());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(fmt, Some(HANDLE(g.0))).map_err(|e| e.message())?;
            Ok(())
        })();
        let _ = CloseClipboard();
        OWN_SEQ.store(GetClipboardSequenceNumber(), Ordering::Relaxed);
        result
    }

    /// The text on the clipboard now, if any.
    pub fn get_text() -> Option<String> {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() || !open(HWND(WINDOW.load(Ordering::Relaxed) as _)) {
                return None;
            }
            let text = bytes_of(CF_UNICODETEXT).map(|b| {
                let wide: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                String::from_utf16_lossy(&wide)
            });
            let _ = CloseClipboard();
            text
        }
    }

    pub fn set_text(text: &str) -> Result<(), String> {
        let bytes: Vec<u8> = text.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect();
        unsafe { put(CF_UNICODETEXT, &bytes) }
    }

    pub fn set_dib(dib: &[u8]) -> Result<(), String> {
        unsafe { put(CF_DIB, dib) }
    }

    unsafe fn crypt(data: &[u8], seal: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let ok = if seal {
            CryptProtectData(&input, w!("Dynamic Dock clipboard"), None, None, None, 0, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut output)
        };
        ok.ok()?;
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Some(v)
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe { crypt(data, true) }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe { crypt(data, false) }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn run() {}
    pub fn get_text() -> Option<String> {
        None
    }
    pub fn set_text(_text: &str) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn set_dib(_dib: &[u8]) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn protect(_data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_round_trip() {
        let rgba: Vec<u8> = (0..3 * 2).flat_map(|i| [i as u8 * 10, 100, 200, 255]).collect();
        let dib = rgba_to_dib(&rgba, 3, 2);
        let (back, w, h) = dib_to_rgba(&dib).unwrap();
        assert_eq!((w, h), (3, 2));
        assert_eq!(back, rgba);
    }

    #[test]
    fn history_rules() {
        with(|s| {
            *s = Store::default();
            s.options = Options { max: 10, ..Options::default() };
        });
        for i in 0..15 {
            add_text(format!("item {i}"), "a.exe".into());
        }
        add_text("item 3".into(), String::new());
        let all = search("", 100);
        assert_eq!(all.len(), 10);
        assert_eq!(all[0].text, "item 3");
        assert_eq!(search(&fuzzy::fold("İTEM 1"), 100).iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["item 14", "item 13", "item 12", "item 11", "item 10"]);
        let id = all[5].id;
        pin(id);
        assert!(search("", 1)[0].pinned);
        clear();
        assert_eq!(search("", 100).len(), 1);
        add_text("   ".into(), String::new());
        assert_eq!(search("", 100).len(), 1);
    }

    #[test]
    fn thumbnails_fit() {
        let rgba = vec![128u8; 800 * 400 * 4];
        let (w, h, px) = thumbnail(&rgba, 800, 400);
        assert_eq!((w, h), (160, 80));
        assert_eq!(px.len(), (160 * 80 * 4) as usize);
        assert_eq!(px[0], 128);
    }
}
