//! Dynamic Dock: a dock that takes the Windows 11 taskbar's place.
//!
//! Rust does the system work (see the modules below); the dock and its
//! settings are two small web pages. Only the dock window lives all the
//! time; the settings window is created when opened and destroyed when
//! closed, so it costs nothing in between.

mod apps;
mod backgrounds;
mod badges;
mod audio;
#[cfg(windows)]
mod bt;
mod config;
mod exp;
mod fps;
mod icons;
mod locks;
mod log;
mod media;
mod palette;
mod previews;
mod shell;
mod system;
mod taskband;
mod tasks;
mod tray_host;
mod volume;
mod wallpaper;
mod whatsnew;
mod youtube;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, Wry,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

const SETTINGS: &str = "settings";

/// Runs in the helper process started by the dock (see `main.rs`).
pub fn watchdog(pid: u32) {
    shell::watchdog(pid);
}

/// `--join-performance-log-users <user>`: the elevated helper the FPS
/// counter's "game capture" switch starts (see `fps::enable_game_capture`).
pub fn join_performance_log_users(user: &str) {
    match fps::join_performance_log_users(user) {
        Ok(()) => log::write("fps: joined Performance Log Users"),
        Err(e) => log::write(&format!("fps: couldn't join Performance Log Users: {e}")),
    }
}

/// `--restore-taskbar`: put the Windows taskbar back and quit.
pub fn restore_taskbar_now() {
    shell::restore_command();
}

/// The dock page says it is drawn and running, once a second.
#[tauri::command]
fn dock_alive(window: tauri::WebviewWindow) {
    shell::heartbeat(window.label());
}

/// An error from one of the pages, for the log file.
#[tauri::command]
fn log_message(message: String) {
    let message: String = message.chars().take(2000).collect();
    log::write(&format!("page: {message}"));
}

/* ---------------- click-through ---------------- */

/// A painted area of the dock page, in CSS pixels. Outside every one of
/// them, clicks fall through to whatever is under the dock window.
#[derive(Clone, Copy, Default, serde::Deserialize)]
struct HitRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl HitRect {
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

/// Painted areas of each dock page, by window label.
static HIT_RECTS: Mutex<Option<HashMap<String, Vec<HitRect>>>> = Mutex::new(None);
/// Docks with a pop-up open: tell them about clicks outside.
static WATCH_OUTSIDE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// How often the pointer is checked while it is near the dock, and while
/// it is far away.
const HIT_NEAR: Duration = Duration::from_millis(30);
const HIT_FAR: Duration = Duration::from_millis(120);

fn spawn_click_through(app: &AppHandle) {
    let app = app.clone();
    std::thread::Builder::new()
        .name("hit-test".into())
        .spawn(move || {
            let mut ignoring: HashMap<String, bool> = HashMap::new();
            let mut was_down = false;
            loop {
                let Ok(cursor) = app.cursor_position() else {
                    std::thread::sleep(HIT_FAR);
                    continue;
                };
                let down = mouse_down();
                let mut near = false;
                let docks: Vec<_> = app.webview_windows().into_iter().filter(|(l, _)| shell::is_dock(l)).collect();
                ignoring.retain(|l, _| docks.iter().any(|(d, _)| d == l));
                for (label, window) in docks {
                    let (Ok(origin), Ok(size), Ok(scale)) = (window.outer_position(), window.outer_size(), window.scale_factor()) else {
                        continue;
                    };
                    let x = (cursor.x - origin.x as f64) / scale;
                    let y = (cursor.y - origin.y as f64) / scale;
                    let in_window = cursor.x >= origin.x as f64
                        && cursor.y >= origin.y as f64
                        && cursor.x < origin.x as f64 + size.width as f64
                        && cursor.y < origin.y as f64 + size.height as f64;
                    near |= in_window;
                    let inside = in_window
                        && HIT_RECTS
                            .lock()
                            .map(|r| r.as_ref().and_then(|r| r.get(&label)).is_some_and(|rects| rects.iter().any(|r| r.contains(x, y))))
                            .unwrap_or(false);
                    let ignore = !inside;
                    let before = ignoring.get(&label).copied();
                    if before != Some(ignore) && window.set_ignore_cursor_events(ignore).is_ok() {
                        if ignore && before == Some(false) {
                            let _ = window.emit_to(label.as_str(), "pointer://leave", ());
                        }
                        ignoring.insert(label.clone(), ignore);
                    }
                    let watching = WATCH_OUTSIDE.lock().map(|w| w.as_ref().is_some_and(|w| w.contains(&label))).unwrap_or(false);
                    if watching && down && !was_down && !inside {
                        let _ = window.emit_to(label.as_str(), "pointer://outside", ());
                    }
                }
                was_down = down;
                std::thread::sleep(if near { HIT_NEAR } else { HIT_FAR });
            }
        })
        .ok();
}

#[cfg(windows)]
fn mouse_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 }
}

#[cfg(not(windows))]
fn mouse_down() -> bool {
    false
}

/* ---------------- the dock window's styles ---------------- */

/// Takes the keyboard focus only while a pop-up needs typing (notes,
/// timers). Through Tauri, so the window library's own style bookkeeping
/// stays right (it re-applies its styles on every click-through change).
#[cfg(windows)]
fn set_dock_focusable(window: &tauri::WebviewWindow, focusable: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    let _ = window.set_focusable(focusable);
    if focusable {
        if let Ok(raw) = window.hwnd() {
            unsafe {
                let _ = SetForegroundWindow(HWND(raw.0 as _));
            }
        }
        let _ = window.set_focus();
    }
}

#[cfg(not(windows))]
fn set_dock_focusable(_window: &tauri::WebviewWindow, _focusable: bool) {}

/// Signing out or shutting down ends the process without an exit event;
/// catch the session end on the dock window and put the taskbar back.
#[cfg(windows)]
fn watch_session_end(app: &AppHandle) {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, _data: usize) -> LRESULT {
        if msg == WM_ENDSESSION && w.0 != 0 {
            exp::osd::shutdown();
            shell::shutdown();
        }
        DefSubclassProc(hwnd, msg, w, l)
    }

    let Some(window) = app.get_webview_window(shell::DOCK) else { return };
    let Ok(raw) = window.hwnd() else { return };
    let hwnd = raw.0 as isize;
    let _ = app.run_on_main_thread(move || unsafe {
        let _ = SetWindowSubclass(HWND(hwnd as _), Some(proc), 0xD0C, 0);
    });
}

#[cfg(not(windows))]
fn watch_session_end(_app: &AppHandle) {}

/* ---------------- settings window ---------------- */

/// Opens the settings window, or brings it forward.
///
/// Always on a thread of its own: creating a window from the main thread
/// (a tray click, a single-instance wake) or from a synchronous command
/// can deadlock WebView2, which froze the whole app on some PCs.
fn open_settings_window(app: &AppHandle) {
    static OPENING: AtomicBool = AtomicBool::new(false);
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(SETTINGS) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        // Two quick clicks must not build it twice.
        if OPENING.swap(true, Ordering::SeqCst) {
            return;
        }
        log::write("opening the settings window");
        let built = WebviewWindowBuilder::new(&app, SETTINGS, WebviewUrl::App("settings.html".into()))
            .title("Dynamic Dock")
            .inner_size(1060.0, 740.0)
            .min_inner_size(820.0, 560.0)
            // Pictures and bar items are dragged by the page itself (HTML
            // drag and drop), which Windows only allows without Tauri's own
            // file-drop handling.
            .disable_drag_drop_handler()
            .center()
            .visible(false)
            .build();
        if let Err(e) = &built {
            log::write(&format!("the settings window can't be opened: {e}"));
        }
        OPENING.store(false, Ordering::SeqCst);
    });
}

/* ---------------- hotkeys ---------------- */

static HOTKEYS: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());
static HOTKEY_CONFIG: Mutex<Option<(config::Hotkeys, bool)>> = Mutex::new(None);

/// Registers the hotkeys from the settings (again, when they changed).
fn apply_hotkeys(app: &AppHandle) {
    let launcher = palette::settings().enabled;
    let wanted = (config::hotkeys(), launcher);
    {
        let Ok(mut last) = HOTKEY_CONFIG.lock() else { return };
        if last.as_ref() == Some(&wanted) {
            return;
        }
        *last = Some(wanted.clone());
    }
    let wanted = wanted.0;
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut map = Vec::new();
    for (accel, action) in [
        (&wanted.next_bar, "nextBar"),
        (&wanted.previous_bar, "previousBar"),
        (&wanted.bar1, "bar1"),
        (&wanted.bar2, "bar2"),
        (&wanted.bar3, "bar3"),
        (&wanted.toggle_dock, "toggleDock"),
        (&wanted.toggle_cat, "toggleCat"),
        (&wanted.toggle_fps, "toggleFps"),
        (&wanted.toggle_fps_overlay, "toggleFpsOverlay"),
        (&wanted.open_launcher, "openLauncher"),
    ] {
        if accel.trim().is_empty() || (action == "openLauncher" && !launcher) {
            continue;
        }
        let ok = match accel.parse::<Shortcut>() {
            Ok(shortcut) if gs.register(shortcut).is_ok() => {
                map.push((shortcut.id(), action));
                true
            }
            _ => false,
        };
        if action == "openLauncher" {
            palette::set_hotkey_ok(app, ok);
        }
    }
    if !launcher || wanted.open_launcher.trim().is_empty() {
        palette::set_hotkey_ok(app, true);
    }
    if let Ok(mut h) = HOTKEYS.lock() {
        *h = map;
    }
}

/* ---------------- commands ---------------- */

#[tauri::command]
fn get_config() -> Value {
    config::get()
}

#[tauri::command]
fn save_config(value: Value, app: AppHandle) -> Result<(), String> {
    config::set(&app, value)?;
    apply_hotkeys(&app);
    palette::apply_settings(&app);
    youtube::apply_settings();
    apply_explorer_hooks();
    exp::apply(&app);
    locks::apply(&app);
    Ok(())
}

/// The two places the dock stands between apps and Explorer's taskbar,
/// each only while its setting is on.
fn apply_explorer_hooks() {
    let shell = config::shell();
    taskband::apply(shell.app_badges);
    tray_host::apply(shell.tray_menus);
}

#[tauri::command]
fn shell_env(window: tauri::WebviewWindow) -> shell::Env {
    shell::env(window.label())
}

#[tauri::command]
fn tasks_list() -> Vec<tasks::TaskWindow> {
    tasks::snapshot()
}

#[tauri::command]
async fn task_action(hwnd: i64, action: String) -> Result<(), String> {
    tasks::act(hwnd, &action)
}

#[tauri::command]
async fn get_icons(keys: Vec<String>) -> HashMap<String, Option<String>> {
    icons::get_many(keys)
}

#[tauri::command]
async fn installed_apps() -> Vec<apps::InstalledApp> {
    apps::installed_apps()
}

/// Previews of windows (None where there is none, e.g. minimised), each at
/// most `width`×`height` physical pixels.
#[tauri::command]
async fn window_previews(hwnds: Vec<i64>, width: u32, height: u32) -> Vec<Option<String>> {
    hwnds.into_iter().take(16).map(|h| previews::capture(h, width.min(800), height.min(600))).collect()
}

#[tauri::command]
async fn overlays_list() -> taskband::Overlays {
    taskband::snapshot()
}

#[tauri::command]
async fn badges_list() -> badges::Badges {
    badges::snapshot()
}

#[tauri::command]
async fn notifications_count() -> u32 {
    badges::count()
}

#[tauri::command]
async fn taskbar_pins() -> Vec<apps::TaskbarPin> {
    apps::taskbar_pins()
}

#[tauri::command]
async fn launch(target: String, args: Option<String>, admin: Option<bool>) -> Result<(), String> {
    apps::launch(&target, args.as_deref().unwrap_or(""), admin.unwrap_or(false))
}

#[tauri::command]
async fn launch_app(id: String) -> Result<(), String> {
    apps::launch_app(&id)
}

#[tauri::command]
async fn shortcut(name: String) -> Result<(), String> {
    apps::shortcut(&name)
}

#[tauri::command]
async fn tray_apps() -> Vec<apps::TrayApp> {
    apps::tray_apps()
}

/// Clicks a background app's own tray icon (its menu on a right click).
/// False when the dock doesn't know the icon; the dock then falls back.
#[tauri::command]
async fn tray_click(path: String, name: Option<String>, button: Option<String>) -> bool {
    tray_host::click(&path, name.as_deref().unwrap_or(""), button.as_deref().unwrap_or("left"))
}

#[tauri::command]
async fn recycle_bin() -> apps::RecycleBin {
    apps::recycle_bin()
}

#[tauri::command]
async fn empty_recycle_bin() -> Result<(), String> {
    apps::empty_recycle_bin()
}

#[tauri::command]
async fn power(action: String) -> Result<(), String> {
    apps::power(&action)
}

#[tauri::command]
fn set_stats_interval(ms: u32) {
    system::set_interval(ms);
}

/// The wallpaper for the dock's effects; the picture only when it changed
/// since `since`.
#[tauri::command]
async fn wallpaper_image(since: Option<String>) -> Option<wallpaper::Wallpaper> {
    wallpaper::read(since.as_deref().unwrap_or(""))
}

/// Saves one of the user's background pictures (base64 WebP, already
/// shrunk by the settings window).
#[tauri::command]
async fn background_save(app: AppHandle, id: String, data: String) -> Result<(), String> {
    backgrounds::save(&app, &id, &data)
}

/// A background picture's bytes, sent raw (no base64) to the dock.
#[tauri::command]
async fn background_load(app: AppHandle, id: String) -> Result<tauri::ipc::Response, String> {
    backgrounds::load(&app, &id).map(tauri::ipc::Response::new)
}

/// Deletes the background pictures the settings no longer list.
#[tauri::command]
async fn background_prune(app: AppHandle, keep: Vec<String>) -> Result<(), String> {
    backgrounds::prune(&app, &keep)
}

#[tauri::command]
fn media_state() -> media::MediaState {
    media::snapshot()
}

#[tauri::command]
async fn media_control(action: String) -> Result<(), String> {
    media::control(&action)
}

#[tauri::command]
async fn media_seek(position_ms: u64) -> Result<(), String> {
    media::seek(position_ms)
}

#[tauri::command]
fn audio_devices() -> audio::AudioState {
    audio::snapshot()
}

#[tauri::command]
async fn audio_set_default(id: String) -> Result<(), String> {
    audio::set_default(&id)
}

#[tauri::command]
async fn volume_get() -> Result<volume::Volume, String> {
    volume::get()
}

#[tauri::command]
async fn volume_change(level: Option<f32>, delta: Option<f32>, mute: Option<bool>) -> Result<volume::Volume, String> {
    volume::change(level, delta, mute)
}

#[tauri::command]
fn fps_state() -> fps::FpsState {
    fps::snapshot()
}

#[tauri::command]
fn fps_set_running(on: bool) {
    fps::set_running(on);
}

#[tauri::command]
fn fps_set_overlay(on: bool) {
    fps::set_overlay(on);
}

#[tauri::command]
fn fps_set_moving(on: bool) {
    fps::set_moving(on);
}

#[tauri::command]
async fn fps_enable_game_capture() -> Result<(), String> {
    fps::enable_game_capture()
}

#[tauri::command]
fn set_hit_rects(rects: Vec<HitRect>, window: tauri::WebviewWindow) {
    if let Ok(mut r) = HIT_RECTS.lock() {
        r.get_or_insert_with(HashMap::new).insert(window.label().to_string(), rects);
    }
}

#[tauri::command]
fn set_watch_outside(on: bool, window: tauri::WebviewWindow) {
    if let Ok(mut w) = WATCH_OUTSIDE.lock() {
        let w = w.get_or_insert_with(HashSet::new);
        if on {
            w.insert(window.label().to_string());
        } else {
            w.remove(window.label());
        }
    }
}

#[tauri::command]
fn dock_focus(focus: bool, window: tauri::WebviewWindow) {
    set_dock_focusable(&window, focus);
}

#[tauri::command]
async fn open_settings(app: AppHandle) {
    open_settings_window(&app);
}

/// The settings page shows its window once it has painted, so it never
/// flashes white.
#[tauri::command]
fn settings_ready(app: AppHandle) {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// What's new after an update (see `whatsnew`).
#[tauri::command]
fn whats_new_state(app: AppHandle) -> whatsnew::State {
    whatsnew::state(&app)
}

#[tauri::command]
fn whats_new_remember(seen: Vec<String>, app: AppHandle) -> Result<(), String> {
    whatsnew::remember(&app, seen)
}

#[tauri::command]
async fn whats_new_open(title: String, app: AppHandle) {
    whatsnew::open(&app, title);
}

/// The page has painted: show it and note down what it showed.
#[tauri::command]
fn whats_new_ready(seen: Vec<String>, height: f64, app: AppHandle) -> Result<(), String> {
    whatsnew::ready(&app, height);
    whatsnew::remember(&app, seen)
}

#[tauri::command]
fn whats_new_close(app: AppHandle) {
    whatsnew::close(&app);
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    shell::shutdown();
    app.exit(0);
}

/// "Show the Windows taskbar for now" (tray), not saved in the settings.
#[tauri::command]
fn set_taskbar_paused(paused: bool, app: AppHandle) {
    shell::set_paused(paused);
    if let Some(item) = app.try_state::<TrayPauseItem>() {
        let _ = item.0.set_checked(paused);
    }
}

/* ---------------- YouTube audio ---------------- */

#[tauri::command]
fn youtube_state() -> youtube::State {
    youtube::snapshot()
}

#[tauri::command]
async fn youtube_play(url: String, app: AppHandle) -> Result<(), String> {
    // A playlist link: its first video now, the rest next in the queue.
    if youtube::playlist_url(&url).is_some() {
        return tauri::async_runtime::spawn_blocking(move || youtube::play_link(&app, &url)).await.map_err(|e| e.to_string())?;
    }
    youtube::play(&url)
}

/// A video from search results, the queue or the recent list.
#[tauri::command]
fn youtube_play_video(video: youtube::tools::Video) -> Result<(), String> {
    youtube::play_video(video)
}

#[tauri::command]
fn youtube_enqueue(videos: Vec<youtube::tools::Video>, next: Option<bool>) -> Result<(), String> {
    youtube::enqueue(videos, next.unwrap_or(false))
}

/// A pasted link (a video or a whole playlist) into the queue.
#[tauri::command]
async fn youtube_enqueue_link(url: String, next: Option<bool>, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || youtube::enqueue_link(&app, &url, next.unwrap_or(false)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn youtube_dequeue(id: String) -> Result<(), String> {
    youtube::dequeue(&id)
}

#[tauri::command]
fn youtube_queue_move(id: String, to: usize) -> Result<(), String> {
    youtube::move_in_queue(&id, to)
}

#[tauri::command]
fn youtube_queue_clear() -> Result<(), String> {
    youtube::clear_queue()
}

/// Searches YouTube (yt-dlp reads the results page; no API key).
#[tauri::command]
async fn youtube_search(query: String, app: AppHandle) -> Result<Vec<youtube::tools::Video>, String> {
    tauri::async_runtime::spawn_blocking(move || youtube::search(&app, &query))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn youtube_control(action: String) -> Result<(), String> {
    youtube::control(&action)
}

#[tauri::command]
fn youtube_seek(position_ms: u64) -> Result<(), String> {
    youtube::seek(position_ms)
}

#[tauri::command]
fn youtube_skip(seconds: i64) -> Result<(), String> {
    youtube::skip(seconds)
}

#[tauri::command]
fn youtube_rate(rate: f64) -> Result<(), String> {
    youtube::set_rate(rate)
}

#[tauri::command]
fn youtube_install() -> Result<(), String> {
    youtube::install()
}

#[tauri::command]
fn youtube_remove_tools() -> Result<(), String> {
    youtube::remove_tools()
}

#[tauri::command]
fn youtube_sign_in() -> Result<(), String> {
    youtube::sign_in()
}

#[tauri::command]
fn youtube_forget(id: String) -> Result<(), String> {
    youtube::forget(&id)
}

/// Caps Lock, Num Lock and Scroll Lock right now.
#[tauri::command]
fn lock_keys() -> locks::Locks {
    locks::read()
}

/* ---------------- experimental features ---------------- */

#[tauri::command]
fn privacy_state() -> exp::privacy::PrivacyState {
    exp::privacy::snapshot()
}

#[tauri::command]
fn bluetooth_state() -> exp::bluetooth::BtState {
    exp::bluetooth::snapshot()
}

/// A Bluetooth widget is (or no longer is) on the dock.
#[tauri::command]
fn bluetooth_watch(on: bool) {
    exp::bluetooth::set_watched(on);
}

#[tauri::command]
async fn shelf_list(app: AppHandle) -> Result<Vec<exp::shelf::ShelfItem>, String> {
    exp::shelf::list(&app)
}

#[tauri::command]
async fn shelf_add(paths: Vec<String>, app: AppHandle) -> Result<Vec<exp::shelf::ShelfItem>, String> {
    exp::shelf::add(&app, paths)
}

#[tauri::command]
async fn shelf_remove(paths: Vec<String>, app: AppHandle) -> Result<Vec<exp::shelf::ShelfItem>, String> {
    exp::shelf::remove(&app, paths)
}

#[tauri::command]
async fn shelf_open(path: String, app: AppHandle) -> Result<(), String> {
    exp::shelf::open(&app, &path)
}

#[tauri::command]
async fn shelf_reveal(path: String, app: AppHandle) -> Result<(), String> {
    exp::shelf::reveal(&app, &path)
}

#[tauri::command]
async fn shelf_zip(paths: Vec<String>, app: AppHandle) -> Result<Vec<exp::shelf::ShelfItem>, String> {
    exp::shelf::zip(&app, paths)
}

#[tauri::command]
async fn shelf_resize(path: String, max: u32, format: String, app: AppHandle) -> Result<Vec<exp::shelf::ShelfItem>, String> {
    exp::shelf::resize(&app, path, max, format)
}

/* ---------------- Dynamic Launcher ---------------- */

#[tauri::command]
async fn palette_query(text: String, lang: Option<String>, app: AppHandle) -> Vec<palette::Hit> {
    palette::query(&app, &text, lang.as_deref().unwrap_or("en"))
}

#[tauri::command]
async fn palette_run(hit: palette::Hit, action: Option<String>, query: Option<String>, app: AppHandle) -> Result<(), String> {
    palette::run(&app, hit, action.as_deref().unwrap_or("open"), query.as_deref().unwrap_or(""))
}

/// The dock's button: open the launcher, growing out of the button at
/// (`x`, `y`) in the dock page.
#[tauri::command]
fn palette_toggle(x: Option<f64>, y: Option<f64>, window: tauri::WebviewWindow, app: AppHandle) {
    let origin = match (x, y, window.outer_position(), window.scale_factor()) {
        (Some(x), Some(y), Ok(p), Ok(s)) => Some((p.x as f64 + x * s, p.y as f64 + y * s)),
        _ => None,
    };
    palette::toggle(&app, origin);
}

#[tauri::command]
fn palette_hide(restore: Option<bool>, app: AppHandle) {
    palette::hide(&app, restore.unwrap_or(false));
}

#[tauri::command]
fn palette_ready(app: AppHandle) {
    palette::page_ready(&app);
}

#[tauri::command]
fn palette_status() -> palette::Status {
    palette::status()
}

/// Windows' light or dark mode and accent colour, as the dock sees them.
#[tauri::command]
fn palette_env() -> shell::Env {
    shell::env(shell::DOCK)
}

#[tauri::command]
async fn palette_forget_all(app: AppHandle) {
    palette::forget_all(&app);
}

/* ---------------- tray ---------------- */

struct TrayPauseItem(CheckMenuItem<Wry>);

struct TrayItems {
    settings: MenuItem<Wry>,
    restart: MenuItem<Wry>,
    exit: MenuItem<Wry>,
}

/// Relabels the tray menu in the language picked in Settings.
#[tauri::command]
fn set_tray_labels(labels: HashMap<String, String>, app: AppHandle) {
    for (id, text) in &labels {
        let _ = match id.as_str() {
            "settings" => app.try_state::<TrayItems>().map(|i| i.settings.set_text(text)),
            "restart" => app.try_state::<TrayItems>().map(|i| i.restart.set_text(text)),
            "exit" => app.try_state::<TrayItems>().map(|i| i.exit.set_text(text)),
            "pause" => app.try_state::<TrayPauseItem>().map(|i| i.0.set_text(text)),
            _ => None,
        };
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "pause", "Show the Windows taskbar for now", true, false, None::<&str>)?;
    let restart = MenuItem::with_id(app, "restart", "Restart Dynamic Dock", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&settings, &pause, &sep, &restart, &exit])?;
    app.manage(TrayPauseItem(pause));
    app.manage(TrayItems { settings, restart, exit });

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Dynamic Dock")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "settings" => open_settings_window(app),
            "pause" => {
                if let Some(item) = app.try_state::<TrayPauseItem>() {
                    // The item has already flipped its own tick.
                    let paused = item.0.is_checked().unwrap_or(false);
                    shell::set_paused(paused);
                }
            }
            "restart" => {
                shell::shutdown();
                app.restart();
            }
            "exit" => {
                shell::shutdown();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_settings_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/* ---------------- start ---------------- */

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Whatever goes wrong, the user gets their taskbar back.
    log::init();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::write(&format!("panic: {info}"));
        shell::shutdown();
        default_hook(info);
    }));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_settings_window(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // Dragging files out of the experimental file shelf.
        .plugin(tauri_plugin_drag::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let action = HOTKEYS
                        .lock()
                        .ok()
                        .and_then(|h| h.iter().find(|(id, _)| *id == shortcut.id()).map(|(_, a)| *a));
                    // The FPS counter is run from Rust, so its hotkeys work
                    // even while the dock steps aside for a full-screen game.
                    match action {
                        Some("toggleFps") => return fps::toggle(),
                        Some("toggleFpsOverlay") => return fps::toggle_overlay(),
                        Some("openLauncher") => return palette::toggle(app, None),
                        _ => {}
                    }
                    if let Some(action) = action {
                        for (label, _) in app.webview_windows() {
                            if shell::is_dock(&label) {
                                let _ = app.emit_to(label.as_str(), "hotkey://action", action);
                            }
                        }
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            shell_env,
            tasks_list,
            task_action,
            get_icons,
            installed_apps,
            taskbar_pins,
            badges_list,
            notifications_count,
            overlays_list,
            window_previews,
            launch,
            launch_app,
            shortcut,
            tray_apps,
            tray_click,
            recycle_bin,
            empty_recycle_bin,
            power,
            set_stats_interval,
            wallpaper_image,
            background_save,
            background_load,
            background_prune,
            media_state,
            media_control,
            media_seek,
            audio_devices,
            audio_set_default,
            volume_get,
            volume_change,
            fps_state,
            fps_set_running,
            fps_set_overlay,
            fps_set_moving,
            fps_enable_game_capture,
            set_hit_rects,
            set_watch_outside,
            dock_focus,
            open_settings,
            settings_ready,
            whats_new_state,
            whats_new_remember,
            whats_new_open,
            whats_new_ready,
            whats_new_close,
            quit_app,
            set_taskbar_paused,
            set_tray_labels,
            dock_alive,
            log_message,
            palette_query,
            palette_run,
            palette_toggle,
            palette_hide,
            palette_ready,
            palette_status,
            palette_env,
            palette_forget_all,
            youtube_state,
            youtube_play,
            youtube_control,
            youtube_seek,
            youtube_skip,
            youtube_rate,
            youtube_install,
            youtube_remove_tools,
            youtube_sign_in,
            youtube_forget,
            youtube_play_video,
            youtube_enqueue,
            youtube_enqueue_link,
            youtube_dequeue,
            youtube_queue_move,
            youtube_queue_clear,
            youtube_search,
            lock_keys,
            privacy_state,
            bluetooth_state,
            bluetooth_watch,
            shelf_list,
            shelf_add,
            shelf_remove,
            shelf_open,
            shelf_reveal,
            shelf_zip,
            shelf_resize
        ])
        .setup(|app| {
            let handle = app.handle();
            config::load(handle);
            whatsnew::init();
            build_tray(handle)?;
            watch_session_end(handle);
            spawn_click_through(handle);
            shell::init(handle);
            tasks::init(handle);
            badges::init(handle);
            taskband::init(handle);
            apply_explorer_hooks();
            media::init(handle);
            audio::init(handle);
            system::init(handle);
            fps::init(handle);
            youtube::init(handle);
            apply_hotkeys(handle);
            // Experimental features: only those switched on start anything.
            exp::apply(handle);
            locks::apply(handle);
            // The launcher's window is made once the dock is up, so it
            // never slows the start down.
            let later = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                palette::apply_settings(&later);
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Dynamic Dock");

    app.run(|_app, event| {
        if let RunEvent::Exit = event {
            log::write("exiting");
            youtube::shutdown();
            exp::osd::shutdown();
            shell::shutdown();
        }
    });
}
