//! Real clicks on background (tray) apps.
//!
//! A notification-area icon belongs to a window of its app: when the icon is
//! clicked, Windows sends that window the app's own "callback" message, and
//! the app answers by opening its window or its menu (Open, Settings, Quit…).
//! Those details (window, icon id, callback message, protocol version) only
//! travel inside `Shell_NotifyIcon` calls, which Windows delivers as
//! `WM_COPYDATA` to the first window of class `Shell_TrayWnd`.
//!
//! So, like other taskbar replacements, the dock keeps a hidden window of
//! that class in front of Explorer's: every call is read and then handed on to
//! Explorer unchanged (its notification area keeps working), and the dock
//! remembers which window and message belong to each icon. Nothing is read
//! from or injected into another process. Clicking an app in the dock's
//! "Background apps" list then sends that app the very messages Explorer
//! would, so its own menu or window opens.

#[cfg(windows)]
pub use imp::{apply, click, explorer_tray};

#[cfg(not(windows))]
pub fn apply(_enabled: bool) {}

#[cfg(not(windows))]
pub fn click(_path: &str, _name: &str, _button: &str) -> bool {
    false
}

#[cfg(windows)]
mod imp {
    use crate::log::log;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::sync::Mutex;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        FindWindowExW, FindWindowW, GetCursorPos, GetMessageW, GetWindowRect, GetWindowThreadProcessId, InSendMessage,
        IsWindow, KillTimer, PostMessageW, RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW,
        SendNotifyMessageW, SetTimer, SetWindowPos, TranslateMessage, HWND_BROADCAST, HWND_TOPMOST, MSG,
        MSGFLT_ALLOW, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
        DestroyWindow, PostQuitMessage, WINDOW_EX_STYLE, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_CONTEXTMENU, WM_COPYDATA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN,
        WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    /// `WM_COPYDATA`'s payload (declared here to keep the crate's features lean).
    #[repr(C)]
    struct CopyData {
        kind: usize,
        size: u32,
        data: *const u8,
    }

    /// `COPYDATASTRUCT.dwData` of a `Shell_NotifyIcon` call.
    const TRAY_DATA: usize = 1;
    /// The signature in front of every tray call.
    const TRAY_SIGNATURE: u32 = 0x3475_3423;
    const NIM_ADD: u32 = 0;
    const NIM_MODIFY: u32 = 1;
    const NIM_DELETE: u32 = 2;
    const NIM_SETVERSION: u32 = 4;
    const NIF_MESSAGE: u32 = 0x01;
    const NIF_TIP: u32 = 0x04;
    const NIF_STATE: u32 = 0x08;
    const NIF_GUID: u32 = 0x20;
    const NIS_HIDDEN: u32 = 0x01;
    /// "The icon was picked" (left click or Enter), for version 3 and later.
    const NIN_SELECT: u32 = WM_USER;

    /// Offsets inside the call's `NOTIFYICONDATA`, which Windows always passes
    /// in its 32-bit layout (handles as 32-bit values).
    mod at {
        pub const HWND: usize = 4;
        pub const UID: usize = 8;
        pub const FLAGS: usize = 12;
        pub const CALLBACK: usize = 16;
        pub const TIP: usize = 24;
        pub const STATE: usize = 280;
        pub const STATE_MASK: usize = 284;
        pub const VERSION: usize = 800;
        pub const GUID: usize = 936;
    }

    const KEEP_FIRST_TIMER: usize = 1;
    const ANNOUNCE_TIMER: usize = 2;

    #[derive(Clone, Debug)]
    struct Icon {
        hwnd: isize,
        uid: u32,
        guid: Option<[u8; 16]>,
        callback: u32,
        version: u32,
        tip: String,
        hidden: bool,
    }

    static ICONS: Mutex<Vec<Icon>> = Mutex::new(Vec::new());
    static OURS: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    /// When the dock last asked apps to re-add their icons (tick count).
    static ANNOUNCED_AT: AtomicU64 = AtomicU64::new(0);
    static WARNED_ORDER: AtomicBool = AtomicBool::new(false);
    static LOGGED_CLICKS: AtomicU32 = AtomicU32::new(0);

    fn pid_of(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    }

    /// Explorer's own taskbar window (not the dock's stand-in).
    pub fn explorer_tray() -> Option<HWND> {
        let me = std::process::id();
        let mut after: Option<HWND> = None;
        for _ in 0..16 {
            let hwnd = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
            if hwnd.is_invalid() {
                return None;
            }
            if pid_of(hwnd) != me {
                return Some(hwnd);
            }
            after = Some(hwnd);
        }
        None
    }

    fn u32_at(b: &[u8], off: usize) -> Option<u32> {
        b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn text_at(b: &[u8], off: usize, chars: usize) -> Option<String> {
        let raw = b.get(off..off + chars * 2)?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..len]))
    }

    /// Notes what one `Shell_NotifyIcon` call says about its icon.
    fn record(data: &[u8]) {
        if u32_at(data, 0) != Some(TRAY_SIGNATURE) {
            return;
        }
        let (Some(message), Some(nid)) = (u32_at(data, 4), data.get(8..)) else { return };
        let (Some(hwnd), Some(uid), Some(flags)) = (u32_at(nid, at::HWND), u32_at(nid, at::UID), u32_at(nid, at::FLAGS))
        else {
            return;
        };
        // Window handles are sign-extended from their 32-bit form.
        let hwnd = hwnd as i32 as isize;
        let guid: Option<[u8; 16]> = if flags & NIF_GUID != 0 {
            nid.get(at::GUID..at::GUID + 16).and_then(|g| g.try_into().ok())
        } else {
            None
        };
        let Ok(mut icons) = ICONS.lock() else { return };
        let found = icons.iter().position(|i| match (guid, i.guid) {
            (Some(a), Some(b)) => a == b,
            _ => i.hwnd == hwnd && i.uid == uid,
        });
        match message {
            NIM_ADD | NIM_MODIFY => {
                let index = found.unwrap_or_else(|| {
                    icons.push(Icon { hwnd, uid, guid, callback: 0, version: 0, tip: String::new(), hidden: false });
                    icons.len() - 1
                });
                let icon = &mut icons[index];
                if hwnd != 0 {
                    icon.hwnd = hwnd;
                    icon.uid = uid;
                }
                if flags & NIF_MESSAGE != 0 {
                    icon.callback = u32_at(nid, at::CALLBACK).unwrap_or(icon.callback);
                }
                if flags & NIF_TIP != 0 {
                    if let Some(tip) = text_at(nid, at::TIP, 128) {
                        icon.tip = tip;
                    }
                }
                if flags & NIF_STATE != 0 {
                    let (state, mask) = (u32_at(nid, at::STATE).unwrap_or(0), u32_at(nid, at::STATE_MASK).unwrap_or(0));
                    if mask & NIS_HIDDEN != 0 {
                        icon.hidden = state & NIS_HIDDEN != 0;
                    }
                }
            }
            NIM_DELETE => {
                if let Some(index) = found {
                    icons.remove(index);
                }
            }
            NIM_SETVERSION => {
                if let (Some(index), Some(version)) = (found, u32_at(nid, at::VERSION)) {
                    icons[index].version = version;
                }
            }
            _ => {}
        }
    }

    /// Keeps our window the one `Shell_NotifyIcon` finds first, and gives it
    /// Explorer's taskbar rectangle for programs that measure "the taskbar".
    unsafe fn keep_first(ours: HWND) {
        let first = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok();
        if first != Some(ours) {
            let _ = SetWindowPos(
                ours,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
            let now = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok();
            if now != Some(ours) && !WARNED_ORDER.swap(true, Ordering::Relaxed) {
                log!("tray host: Explorer's taskbar stays in front; tray clicks may fall back");
            }
        }
        if let Some(tray) = explorer_tray() {
            let (mut theirs, mut mine) = (RECT::default(), RECT::default());
            if GetWindowRect(tray, &mut theirs).is_ok() && GetWindowRect(ours, &mut mine).is_ok() && theirs != mine {
                let _ = SetWindowPos(
                    ours,
                    None,
                    theirs.left,
                    theirs.top,
                    theirs.right - theirs.left,
                    theirs.bottom - theirs.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    /// Asks every app to add its tray icons again (what Explorer does after it
    /// restarts), so they now come through our window.
    unsafe fn announce() {
        let msg = TASKBAR_CREATED.load(Ordering::Relaxed);
        if msg != 0 {
            ANNOUNCED_AT.store(GetTickCount64(), Ordering::Relaxed);
            let _ = SendNotifyMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
        }
    }

    fn prune() {
        if let Ok(mut icons) = ICONS.lock() {
            icons.retain(|i| unsafe { IsWindow(Some(HWND(i.hwnd as _))).as_bool() });
        }
    }

    static STARTING: AtomicBool = AtomicBool::new(false);

    /// Starts or stops the stand-in window (Settings → Dock → Background
    /// apps' own menus). Stopped, nothing of the dock sits between apps
    /// and Explorer's taskbar, and tray clicks open apps the old way.
    pub fn apply(enabled: bool) {
        let ours = OURS.load(Ordering::SeqCst);
        if !enabled {
            if ours != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(ours as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            return;
        }
        if ours == 0 && !STARTING.swap(true, Ordering::SeqCst) {
            start();
        }
    }

    fn start() {
        std::thread::Builder::new()
            .name("tray-host".into())
            .spawn(|| unsafe {
                let instance = GetModuleHandleW(None).unwrap_or_default();
                let class = w!("Shell_TrayWnd");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance.into(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
                let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0),
                    class,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                ) else {
                    log!("tray host: can't create the window; tray apps open the old way");
                    STARTING.store(false, Ordering::SeqCst);
                    return;
                };
                // Apps running as administrator still reach us.
                let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
                let _ = ChangeWindowMessageFilterEx(hwnd, TASKBAR_CREATED.load(Ordering::Relaxed), MSGFLT_ALLOW, None);
                OURS.store(hwnd.0 as isize, Ordering::SeqCst);
                STARTING.store(false, Ordering::SeqCst);
                keep_first(hwnd);
                announce();
                log!("tray host: listening for tray icons");
                SetTimer(Some(hwnd), KEEP_FIRST_TIMER, 3000, None);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                log!("tray host: stopped");
            })
            .map_err(|_| STARTING.store(false, Ordering::SeqCst))
            .ok();
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_COPYDATA => {
                let kind = (lparam.0 as *const CopyData).as_ref().map(|c| {
                    if c.kind == TRAY_DATA && !c.data.is_null() {
                        record(std::slice::from_raw_parts(c.data, c.size as usize));
                    }
                    c.kind
                });
                // Explorer answers every call (tray, app bars, icon rectangles).
                let fallback = LRESULT(if kind == Some(TRAY_DATA) { 1 } else { 0 });
                let Some(tray) = explorer_tray() else { return fallback };
                let mut result = 0usize;
                let sent = SendMessageTimeoutW(tray, WM_COPYDATA, wparam, lparam, SMTO_ABORTIFHUNG, 4000, Some(&mut result));
                if sent.0 == 0 {
                    fallback
                } else {
                    LRESULT(result as isize)
                }
            }
            WM_TIMER => {
                if wparam.0 == ANNOUNCE_TIMER {
                    let _ = KillTimer(Some(hwnd), ANNOUNCE_TIMER);
                    keep_first(hwnd);
                    announce();
                } else {
                    keep_first(hwnd);
                    prune();
                }
                LRESULT(0)
            }
            // Explorer restarted (not our own announcement): get in front of
            // its new taskbar and have the apps add their icons once more.
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                if GetTickCount64().saturating_sub(ANNOUNCED_AT.load(Ordering::Relaxed)) > 5000 {
                    keep_first(hwnd);
                    SetTimer(Some(hwnd), ANNOUNCE_TIMER, 1500, None);
                }
                LRESULT(0)
            }
            // Anything else meant for "the taskbar" goes on to Explorer's.
            m if m == WM_COMMAND || (WM_USER..0x8000).contains(&m) => {
                let Some(tray) = explorer_tray() else { return LRESULT(0) };
                if InSendMessage().as_bool() {
                    let mut result = 0usize;
                    let _ = SendMessageTimeoutW(tray, msg, wparam, lparam, SMTO_ABORTIFHUNG, 2000, Some(&mut result));
                    LRESULT(result as isize)
                } else {
                    let _ = PostMessageW(Some(tray), msg, wparam, lparam);
                    LRESULT(0)
                }
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                OURS.store(0, Ordering::SeqCst);
                if let Ok(mut icons) = ICONS.lock() {
                    icons.clear();
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    /// Clicks the tray icon of the app at `path` (`button`: "left" or
    /// "right"), the way Explorer's notification area does. Returns false
    /// when the dock doesn't know that app's icon (the caller falls back).
    pub fn click(path: &str, name: &str, button: &str) -> bool {
        let target = path.to_lowercase();
        let file_name = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        let icons = ICONS.lock().map(|i| i.clone()).unwrap_or_default();
        let mut matches: Vec<(Icon, bool)> = icons
            .into_iter()
            .filter(|i| i.callback != 0 && unsafe { IsWindow(Some(HWND(i.hwnd as _))).as_bool() })
            .filter_map(|i| {
                let exe = crate::tasks::exe_of_pid(pid_of(HWND(i.hwnd as _)))?.to_lowercase();
                if exe == target {
                    Some((i, true))
                } else if file_name(&exe) == file_name(&target) {
                    Some((i, false))
                } else {
                    None
                }
            })
            .collect();
        // Best first: same program file, shown (not hidden), tooltip that
        // matches the name the list shows.
        let name = name.to_lowercase();
        matches.sort_by_key(|(i, exact)| (!exact, i.hidden, !i.tip.to_lowercase().starts_with(&name)));
        let Some((icon, _)) = matches.into_iter().next() else {
            return false;
        };
        let hwnd = HWND(icon.hwnd as _);
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            // The dock just got the click, so it may let the app come forward
            // (its menu needs that to close properly).
            let _ = AllowSetForegroundWindow(pid_of(hwnd));
        }
        let send = |event: u32| {
            let (wp, lp) = if icon.version >= 4 {
                let xy = (pt.x as u16 as u32) | ((pt.y as u16 as u32) << 16);
                let what = (event & 0xffff) | ((icon.uid & 0xffff) << 16);
                (xy as usize, what as isize)
            } else {
                (icon.uid as usize, event as isize)
            };
            unsafe {
                let _ = SendNotifyMessageW(hwnd, icon.callback, WPARAM(wp), LPARAM(lp));
            }
        };
        if button == "right" {
            send(WM_RBUTTONDOWN);
            send(WM_RBUTTONUP);
            if icon.version >= 4 {
                send(WM_CONTEXTMENU);
            }
        } else {
            send(WM_LBUTTONDOWN);
            send(WM_LBUTTONUP);
            if icon.version >= 3 {
                send(NIN_SELECT);
            }
        }
        if LOGGED_CLICKS.fetch_add(1, Ordering::Relaxed) < 20 {
            log!("tray host: {button} click on {path} (icon {}, version {})", icon.uid, icon.version);
        }
        true
    }
}
