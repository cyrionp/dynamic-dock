//! The official engine: YouTube's own web player, in a window of its own
//! that stays hidden. It is signed in with the user's account (Premium:
//! no ads, history and Watch Later as usual) and needs no helper programs,
//! but a whole web page costs a few hundred MB while it plays, so the
//! window only exists while something is loaded and is destroyed on stop.
//!
//! The page has no access to the dock's commands (remote pages get no
//! capability). The dock drives it with small scripts (`eval`) and reads
//! its state the same way, once a second while it plays.

use super::{EngineEvent, Msg, Snapshot};
use serde::Deserialize;
use std::sync::mpsc::Sender;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "youtube";

const SIGN_IN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F";

/// Runs in every YouTube page the window loads. Only plain DOM calls:
/// YouTube enforces Trusted Types, so nothing here writes HTML.
const SCRIPT: &str = r##"
(() => {
  if (window.__ddyt) return;
  const player = () => document.getElementById("movie_player");
  const video = () => document.querySelector("video.html5-main-video") || document.querySelector("video");
  let ended = false;
  let tuned = "";
  document.addEventListener("ended", (e) => { if (e.target === video()) ended = true; }, true);
  document.addEventListener("playing", () => { ended = false; }, true);
  // Sound only: ask for the smallest picture, so decoding costs little.
  const tune = () => {
    const p = player();
    const id = new URLSearchParams(location.search).get("v") || "";
    if (!p || tuned === id) return;
    try { p.setPlaybackQualityRange && p.setPlaybackQualityRange("tiny", "tiny"); } catch {}
    try { p.setPlaybackQuality && p.setPlaybackQuality("tiny"); } catch {}
    // No autoplaying the next video: the dock decides what comes next.
    const auto = document.querySelector(".ytp-autonav-toggle-button[aria-checked='true']");
    if (auto) auto.click();
    tuned = id;
  };
  window.__ddyt = {
    state() {
      tune();
      // "Video paused. Continue watching?" would stop a long podcast.
      const ask = document.querySelector("yt-confirm-dialog-renderer #confirm-button button, ytd-popup-container yt-confirm-dialog-renderer #confirm-button");
      if (ask && ask.offsetParent !== null) ask.click();
      const v = video();
      const owner = document.querySelector("ytd-watch-metadata #owner #channel-name a, #owner #channel-name a, ytd-channel-name a");
      const meta = document.querySelector("meta[name='title']");
      return JSON.stringify({
        id: new URLSearchParams(location.search).get("v") || "",
        title: (meta && meta.content) || document.title.replace(/^\(\d+\)\s*/, "").replace(/ - YouTube$/, ""),
        channel: owner ? owner.textContent.trim() : "",
        playing: !!v && !v.paused && !v.ended,
        buffering: !!v && v.readyState < 3 && !v.paused,
        positionMs: v ? Math.round(v.currentTime * 1000) : 0,
        durationMs: v && isFinite(v.duration) ? Math.round(v.duration * 1000) : 0,
        ended: ended || (!!v && v.ended),
        ad: !!document.querySelector("#movie_player.ad-showing"),
        signedIn: !!document.querySelector("#avatar-btn, ytd-topbar-menu-button-renderer #avatar-btn"),
      });
    },
    play() { const v = video(); if (v) v.play().catch(() => {}); },
    pause() { const v = video(); if (v) v.pause(); },
    seek(ms) { const v = video(); if (v) v.currentTime = ms / 1000; ended = false; },
    rate(r) { const v = video(); if (v) v.playbackRate = r; },
  };
})();
"##;

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct PageState {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub ended: bool,
    pub ad: bool,
    pub signed_in: bool,
}

impl PageState {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            playing: self.playing,
            buffering: self.buffering,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
        }
    }
}

pub fn watch_url(id: &str, start_ms: u64) -> String {
    let mut url = format!("https://www.youtube.com/watch?v={id}");
    if start_ms >= 1000 {
        url.push_str(&format!("&t={}s", start_ms / 1000));
    }
    url
}

/// Only YouTube and Google's sign-in pages may load in the window.
fn allowed(url: &tauri::Url) -> bool {
    if url.scheme() == "about" {
        return true;
    }
    if url.scheme() != "https" {
        return false;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let under = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    under("youtube.com") || under("google.com") || under("gstatic.com") || under("googleusercontent.com") || host.starts_with("accounts.google.")
}

fn build(app: &AppHandle, url: &str, visible: bool, tx: &Sender<Msg>) -> Result<(), String> {
    let data = crate::log::dir().ok_or("No LOCALAPPDATA folder")?.join("youtube-web");
    let url = tauri::Url::parse(url).map_err(|e| e.to_string())?;
    let closed = tx.clone();
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title(if visible { "YouTube · Dynamic Dock" } else { "YouTube" })
        .inner_size(if visible { 520.0 } else { 640.0 }, if visible { 720.0 } else { 360.0 })
        .center()
        .skip_taskbar(!visible)
        .visible(visible)
        .focused(visible)
        // Cookies of its own, apart from the dock's pages.
        .data_directory(data)
        // Its own browser process, so it may start the sound without a
        // click. The rest are Tauri's defaults on Windows.
        .additional_browser_args("--autoplay-policy=no-user-gesture-required --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection")
        .initialization_script(SCRIPT)
        .on_navigation(allowed);
    // Windows can only be made off the main thread without risking a
    // WebView2 deadlock; the caller is the YouTube worker thread.
    let window = builder.build().map_err(|e| e.to_string())?;
    window.on_window_event(move |e| {
        if let tauri::WindowEvent::Destroyed = e {
            let _ = closed.send(Msg::Engine(EngineEvent::WindowClosed));
        }
    });
    Ok(())
}

/// Shows Google's sign-in page in a normal window. Closing it when done
/// keeps the sign-in (the cookies stay in the window's own folder).
pub fn sign_in(app: &AppHandle, tx: &Sender<Msg>) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
    }
    build(app, SIGN_IN_URL, true, tx)
}

/// Loads a video in the hidden window (making the window when needed).
pub fn open(app: &AppHandle, id: &str, start_ms: u64, tx: &Sender<Msg>) -> Result<(), String> {
    let url = watch_url(id, start_ms);
    if let Some(w) = app.get_webview_window(LABEL) {
        let js = format!("location.replace({})", serde_json::to_string(&url).unwrap_or_default());
        return w.eval(js).map_err(|e| e.to_string());
    }
    build(app, &url, false, tx)
}

pub fn exists(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

fn call(app: &AppHandle, js: &str) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.eval(format!("window.__ddyt && window.__ddyt.{js}"));
    }
}

pub fn play(app: &AppHandle) {
    call(app, "play()");
}

pub fn pause(app: &AppHandle) {
    call(app, "pause()");
}

pub fn seek(app: &AppHandle, ms: u64) {
    call(app, &format!("seek({ms})"));
}

pub fn set_rate(app: &AppHandle, rate: f64) {
    call(app, &format!("rate({rate})"));
}

/// Asks the page how it is doing; the answer arrives as a message.
pub fn poll(app: &AppHandle, tx: &Sender<Msg>) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let tx = tx.clone();
    let _ = w.eval_with_callback("window.__ddyt ? window.__ddyt.state() : \"null\"", move |json| {
        // The result comes JSON-encoded: a string holding our JSON.
        let inner: String = serde_json::from_str(&json).unwrap_or_default();
        if let Ok(state) = serde_json::from_str::<PageState>(&inner) {
            let _ = tx.send(Msg::Engine(EngineEvent::Page(state)));
        }
    });
}

/// Writes the YouTube sign-in of this window's profile (made by "Sign in"
/// in Settings) as a cookies.txt file for yt-dlp, when YouTube's bot check
/// asks for one. The window is made hidden on a blank page just for this
/// when it doesn't exist. Only youtube.com and google.com cookies are
/// written, and the caller deletes the file right after use.
pub fn export_cookies(app: &AppHandle, tx: &Sender<Msg>, path: &std::path::Path) -> Result<(), String> {
    let made = if exists(app) {
        false
    } else {
        build(app, "about:blank", false, tx)?;
        true
    };
    let cookies = app.get_webview_window(LABEL).ok_or("The YouTube window isn't there")?.cookies();
    if made {
        close(app);
    }
    let cookies = cookies.map_err(|e| e.to_string())?;
    let wanted = |d: &str| {
        let d = d.trim_start_matches('.').to_ascii_lowercase();
        d == "youtube.com" || d.ends_with(".youtube.com") || d == "google.com" || d.ends_with(".google.com")
    };
    let mut lines = vec!["# Netscape HTTP Cookie File".to_string()];
    let mut signed_in = false;
    for c in &cookies {
        let Some(domain) = c.domain().filter(|d| wanted(d)) else { continue };
        if matches!(c.name(), "SID" | "__Secure-3PSID" | "LOGIN_INFO") {
            signed_in = true;
        }
        let expires = c.expires_datetime().map(|t| t.unix_timestamp().max(0)).unwrap_or(0);
        lines.push(format!(
            "{}{}\t{}\t{}\t{}\t{}\t{}\t{}",
            if c.http_only().unwrap_or(false) { "#HttpOnly_" } else { "" },
            domain,
            if domain.starts_with('.') { "TRUE" } else { "FALSE" },
            c.path().unwrap_or("/"),
            if c.secure().unwrap_or(false) { "TRUE" } else { "FALSE" },
            expires,
            c.name(),
            c.value()
        ));
    }
    if !signed_in {
        return Err("Not signed in to YouTube".into());
    }
    std::fs::write(path, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

/// Frees the page and its browser process.
pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_youtube_and_google_load() {
        let ok = |u: &str| allowed(&u.parse().unwrap());
        assert!(ok("https://www.youtube.com/watch?v=x"));
        assert!(ok("https://accounts.google.com/ServiceLogin"));
        assert!(ok("https://consent.youtube.com/"));
        assert!(!ok("http://www.youtube.com/"));
        assert!(!ok("https://evil.example/youtube.com"));
        assert!(!ok("https://youtube.com.evil.example/"));
    }

    #[test]
    fn watch_url_starts_where_left() {
        assert_eq!(watch_url("abc", 0), "https://www.youtube.com/watch?v=abc");
        assert_eq!(watch_url("abc", 61_500), "https://www.youtube.com/watch?v=abc&t=61s");
    }
}
