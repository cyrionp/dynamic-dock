//! Experimental: hides Windows' own volume display (the small flyout that
//! appears when the volume keys are pressed), so only the dock's pill
//! shows. Windows 11 has no setting for it.
//!
//! How: the flyout lives in an Explorer window of class
//! `XamlExplorerHostIslandWindow` (with a `DesktopWindowXamlSource` and an
//! input site inside it). Explorer only makes it the first time the volume
//! changes, so it is looked for right after a volume change, which the
//! HUD worker (`exp::hud`) already hears from Core Audio. Once found, it is
//! made see-through and click-through, moved far off the screen and
//! minimized; that is done again after each volume change in case Windows
//! puts it back. The same way FluentFlyout and HideVolumeOSD do it.
//!
//! Nothing here watches the keyboard, sends key presses or puts a window
//! in front of the taskbar. Turning the switch off, or leaving the dock,
//! gives the flyout back its own look. If the dock ended without that (a
//! crash), the next start notices the flyout still parked off screen and
//! gives it back while the switch is off.
//!
//! Brightness and the media flyout share that window on some PCs, so they
//! may be hidden too.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Called at start-up and after every save.
pub fn set_enabled(on: bool) {
    let was = ON.swap(on, Ordering::SeqCst);
    if on {
        // Found already if Windows showed it before; otherwise it is
        // looked for at the next volume change.
        imp::hide();
    } else if was {
        imp::restore();
    } else {
        imp::restore_leftover();
    }
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// After a volume change: Windows is about to show (or is showing) its
/// flyout. Cheap once the window is known: three calls.
pub fn volume_changed() {
    if enabled() {
        imp::hide();
    }
}

/// The dock is closing: give the flyout back.
pub fn shutdown() {
    if ON.swap(false, Ordering::SeqCst) {
        imp::restore();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn hide() {}
    pub fn restore() {}
    pub fn restore_leftover() {}
}

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowLongW, GetWindowRect, IsWindow, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WS_EX_LAYERED,
        WS_EX_TRANSPARENT,
    };

    /// Far enough off every screen.
    const PARK: i32 = -32000;

    struct Hidden {
        hwnd: isize,
        /// Its extended style before we touched it.
        ex_style: i32,
    }

    static HIDDEN: Mutex<Option<Hidden>> = Mutex::new(None);

    const ADDED: i32 = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as i32;

    fn hwnd(h: isize) -> HWND {
        HWND(h as _)
    }

    /// The island that holds the volume flyout: the one whose input site
    /// has a real place on the screen (others sit at 0,0,0,0).
    fn find(parked_only: bool) -> Option<HWND> {
        unsafe {
            let mut island = HWND::default();
            loop {
                island = FindWindowExW(None, Some(island), w!("XamlExplorerHostIslandWindow"), PCWSTR::null()).ok()?;
                let Ok(bridge) = FindWindowExW(
                    Some(island),
                    None,
                    w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                    w!("DesktopWindowXamlSource"),
                ) else {
                    continue;
                };
                if parked_only {
                    let mut r = RECT::default();
                    let ex = GetWindowLongW(island, GWL_EXSTYLE);
                    if GetWindowRect(island, &mut r).is_ok() && r.left <= PARK + 100 && ex & ADDED == ADDED {
                        return Some(island);
                    }
                    continue;
                }
                let Ok(input) = FindWindowExW(Some(bridge), None, w!("Windows.UI.Input.InputSite.WindowClass"), PCWSTR::null())
                else {
                    continue;
                };
                let mut r = RECT::default();
                if GetWindowRect(input, &mut r).is_ok() && (r.left, r.top, r.right, r.bottom) != (0, 0, 0, 0) {
                    return Some(island);
                }
            }
        }
    }

    fn park(h: HWND, ex_style: i32) {
        unsafe {
            SetWindowLongW(h, GWL_EXSTYLE, ex_style | ADDED);
            let _ = SetWindowPos(h, None, PARK, PARK, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
        }
    }

    fn unpark(h: HWND, ex_style: i32) {
        unsafe {
            SetWindowLongW(h, GWL_EXSTYLE, ex_style);
            // Windows places it again the next time it shows it.
            let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
    }

    pub fn hide() {
        let Ok(mut slot) = HIDDEN.lock() else { return };
        if let Some(h) = slot.as_ref() {
            if unsafe { IsWindow(Some(hwnd(h.hwnd))).as_bool() } {
                park(hwnd(h.hwnd), h.ex_style);
                return;
            }
            // Explorer restarted: a new window.
            *slot = None;
        }
        let Some(island) = find(false) else { return };
        let mut ex_style = unsafe { GetWindowLongW(island, GWL_EXSTYLE) };
        if find(true) == Some(island) {
            // Still parked from a run that ended without giving it back.
            ex_style &= !ADDED;
        }
        park(island, ex_style);
        *slot = Some(Hidden { hwnd: island.0 as isize, ex_style });
        crate::log::write("osd: Windows' volume flyout hidden");
    }

    pub fn restore() {
        let Ok(mut slot) = HIDDEN.lock() else { return };
        if let Some(h) = slot.take() {
            if unsafe { IsWindow(Some(hwnd(h.hwnd))).as_bool() } {
                unpark(hwnd(h.hwnd), h.ex_style);
                crate::log::write("osd: Windows' volume flyout restored");
            }
        }
    }

    /// The dock ended without giving the flyout back.
    pub fn restore_leftover() {
        if let Some(island) = find(true) {
            let ex_style = unsafe { GetWindowLongW(island, GWL_EXSTYLE) } & !ADDED;
            unpark(island, ex_style);
            crate::log::write("osd: Windows' volume flyout given back after an unclean exit");
        }
    }
}
