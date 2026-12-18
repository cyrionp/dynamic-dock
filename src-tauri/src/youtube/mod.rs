//! YouTube audio: a YouTube link plays as sound only, from the dock, with
//! no browser tab.
//!
//! Two engines, picked in Settings:
//!
//! - **light** (default): yt-dlp finds the video's audio stream and Windows'
//!   own media player plays it (`native.rs`). About 20 MB while playing,
//!   nothing at all while idle. YouTube's ads are part of its player, so
//!   none play here.
//! - **official**: YouTube's own web player in a hidden window, signed in
//!   with the user's account (`web.rs`). Heavier, but it is YouTube itself:
//!   Premium, history and Watch Later work as usual.
//!
//! Everything runs on one worker thread that sleeps on a channel while
//! nothing plays. The dock hears `youtube://state` (everything) and
//! `youtube://timeline` (only the position moved).
//!
//! Where each video was left is kept in `youtube-history.json`, so a long
//! podcast continues where it stopped.

mod native;
pub mod tools;
mod web;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub const STATE_EVENT: &str = "youtube://state";
pub const TIMELINE_EVENT: &str = "youtube://timeline";

/// Streams from yt-dlp stop working after about six hours; past this a
/// paused video is looked up again before it continues.
const STREAM_LIFETIME: Duration = Duration::from_secs(5 * 3600);
/// How often the place is saved while playing.
const SAVE_EVERY: Duration = Duration::from_secs(15);
/// How often the hidden YouTube page is asked how it is doing.
const WEB_POLL: Duration = Duration::from_secs(1);
const MAX_RECENT: usize = 30;
const MAX_QUEUE: usize = 300;
/// Near the end counts as finished: start over next time.
const DONE_MARGIN_MS: u64 = 30_000;

/* ---------------- settings ---------------- */

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    /// "light" or "official".
    pub engine: String,
    /// Continue each video where it was left.
    pub resume: bool,
    /// Playback speed, 0.5–2.
    pub rate: f64,
    /// When YouTube asks to confirm you're not a bot, sign in with:
    /// "official" (the YouTube window's sign-in), "firefox", or "none".
    pub cookies: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, engine: "light".into(), resume: true, rate: 1.0, cookies: "official".into() }
    }
}

fn settings() -> Settings {
    let mut s: Settings = crate::config::section("youtube");
    if s.engine != "official" {
        s.engine = "light".into();
    }
    if !(0.25..=3.0).contains(&s.rate) {
        s.rate = 1.0;
    }
    if !matches!(s.cookies.as_str(), "official" | "firefox" | "none") {
        s.cookies = "official".into();
    }
    s
}

pub fn enabled() -> bool {
    settings().enabled
}

/* ---------------- what the dock sees ---------------- */

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub installed: bool,
    /// Downloading right now.
    pub busy: bool,
    /// "ytdlp" or "deno" while busy.
    pub step: String,
    pub percent: u8,
    pub version: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration_ms: u64,
    pub chapters: Vec<tools::Chapter>,
    pub live: bool,
}

/// A video played before, and where it was left.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Recent {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub available: bool,
    pub enabled: bool,
    pub engine: String,
    pub tools: Tools,
    /// Looking the link up (yt-dlp) or opening the stream.
    pub loading: bool,
    /// A short message for the user (translated by the dock)…
    pub error: String,
    /// …and what yt-dlp or Windows said, to copy.
    pub error_detail: String,
    pub track: Option<Meta>,
    pub timeline: Timeline,
    pub rate: f64,
    /// Official engine: an ad is playing (no Premium).
    pub ad: bool,
    /// Official engine: the page shows a signed-in account. None: unknown.
    pub signed_in: Option<bool>,
    pub recent: Vec<Recent>,
    /// What plays next, in order.
    pub queue: Vec<tools::Video>,
}

/// The engine's view of playback.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

/* ---------------- messages to the worker ---------------- */

#[derive(Clone, Debug)]
pub enum EngineEvent {
    Opened,
    Changed,
    Ended,
    Failed(String),
    Page(web::PageState),
    WindowClosed,
}

pub enum Msg {
    Play(String),
    /// A video from search results or the queue, with what is known of it.
    PlayVideo(tools::Video),
    /// Adds to the queue (at the front with `next`).
    Enqueue { videos: Vec<tools::Video>, next: bool },
    Dequeue(String),
    MoveInQueue { id: String, to: usize },
    ClearQueue,
    Control(String),
    Seek(u64),
    Skip(i64),
    Rate(f64),
    Install,
    RemoveTools,
    SignIn,
    Forget(String),
    Settings,
    Shutdown,
    Resolved { generation: u64, result: Result<tools::Resolved, String>, start_ms: u64, play: bool },
    ToolsProgress(String, u8),
    ToolsDone(Result<String, String>),
    Engine(EngineEvent),
}

static TX: OnceLock<Sender<Msg>> = OnceLock::new();
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn send(msg: Msg) -> Result<(), String> {
    TX.get().ok_or("YouTube audio isn't running")?.send(msg).map_err(|e| e.to_string())
}

pub fn snapshot() -> State {
    STATE.lock().ok().and_then(|s| s.clone()).unwrap_or_default()
}

pub fn play(url: &str) -> Result<(), String> {
    send(Msg::Play(url.trim().to_string()))
}

pub fn control(action: &str) -> Result<(), String> {
    send(Msg::Control(action.to_string()))
}

pub fn seek(ms: u64) -> Result<(), String> {
    send(Msg::Seek(ms))
}

pub fn skip(seconds: i64) -> Result<(), String> {
    send(Msg::Skip(seconds))
}

pub fn set_rate(rate: f64) -> Result<(), String> {
    send(Msg::Rate(rate))
}

pub fn install() -> Result<(), String> {
    send(Msg::Install)
}

pub fn remove_tools() -> Result<(), String> {
    send(Msg::RemoveTools)
}

pub fn sign_in() -> Result<(), String> {
    send(Msg::SignIn)
}

pub fn play_video(video: tools::Video) -> Result<(), String> {
    send(Msg::PlayVideo(video))
}

pub fn enqueue(videos: Vec<tools::Video>, next: bool) -> Result<(), String> {
    send(Msg::Enqueue { videos, next })
}

/// Adds a link to the queue: a video (its title from YouTube's oEmbed, a
/// quick request with no bot check) or every video of a playlist.
pub fn enqueue_link(app: &AppHandle, text: &str, next: bool) -> Result<(), String> {
    let text = text.trim().to_string();
    if let Some(list) = playlist_url(&text) {
        let videos = with_ytdlp(app, |a| tools::playlist(&list, a))?;
        if videos.is_empty() {
            return Err("This playlist has no videos to play".into());
        }
        return enqueue(videos, next);
    }
    let id = video_id(&text).ok_or("That isn't a YouTube link")?;
    let mut video = tools::Video { thumbnail: thumb(&id), id: id.clone(), ..Default::default() };
    if let Ok((title, channel)) = oembed(&id) {
        video.title = title;
        video.channel = channel;
    }
    enqueue(vec![video], next)
}

/// A playlist link: its first video plays now, the rest go first in line.
pub fn play_link(app: &AppHandle, text: &str) -> Result<(), String> {
    let Some(list) = playlist_url(text) else { return play(text) };
    let mut videos = with_ytdlp(app, |a| tools::playlist(&list, a))?;
    if videos.is_empty() {
        return Err("This playlist has no videos to play".into());
    }
    let first = videos.remove(0);
    // In this order: once the first is loaded, the rest only queue up.
    play_video(first)?;
    enqueue(videos, true)
}

pub fn dequeue(id: &str) -> Result<(), String> {
    send(Msg::Dequeue(id.to_string()))
}

pub fn move_in_queue(id: &str, to: usize) -> Result<(), String> {
    send(Msg::MoveInQueue { id: id.to_string(), to })
}

pub fn clear_queue() -> Result<(), String> {
    send(Msg::ClearQueue)
}

/// Searches YouTube for `words` (yt-dlp, no API key). Blocking: call it
/// off the main thread.
pub fn search(app: &AppHandle, words: &str) -> Result<Vec<tools::Video>, String> {
    let words = words.trim();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    with_ytdlp(app, |a| tools::search(words, a))
}

/// Runs a yt-dlp job through the bot-check ladder; gets the helpers first
/// when they aren't there.
fn with_ytdlp<T>(app: &AppHandle, f: impl Fn(&tools::Attempt) -> Result<T, String>) -> Result<T, String> {
    if !settings().enabled {
        return Err("Turn YouTube audio on in Settings first".into());
    }
    if !tools::installed() {
        let _ = send(Msg::Install);
        return Err("Getting yt-dlp ready first, try again in a minute".into());
    }
    let tx = TX.get().ok_or("YouTube audio isn't running")?.clone();
    ladder(app, &tx, &settings().cookies, f).map_err(|e| {
        crate::log::write(&format!("youtube: {e}"));
        if tools::is_bot_check(&e) {
            "YouTube asked to confirm you're not a bot. Sign in once in Settings → YouTube audio, then try again.".to_string()
        } else {
            e
        }
    })
}

/// A video's title and channel from YouTube's oEmbed endpoint.
fn oembed(id: &str) -> Result<(String, String), String> {
    #[derive(Deserialize)]
    struct O {
        title: String,
        author_name: String,
    }
    let url = format!("https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3D{id}");
    tauri::async_runtime::block_on(async {
        let r = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| e.to_string())?
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let o: O = r.error_for_status().map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
        Ok((o.title, o.author_name))
    })
}

pub fn forget(id: &str) -> Result<(), String> {
    send(Msg::Forget(id.to_string()))
}

/// The settings were saved: the worker re-reads them.
pub fn apply_settings() {
    let _ = send(Msg::Settings);
}

/// Saves where the video was, before the dock quits.
pub fn shutdown() {
    let _ = send(Msg::Shutdown);
    // The worker writes the file; give it a moment.
    std::thread::sleep(Duration::from_millis(150));
}

/* ---------------- links ---------------- */

/// The 11-character video id in any YouTube link (watch, youtu.be, shorts,
/// live, embed, music), or a bare id.
pub fn video_id(text: &str) -> Option<String> {
    let text = text.trim();
    let valid = |s: &str| s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if valid(text) {
        return Some(text.to_string());
    }
    let url = text.parse::<tauri::Url>().ok().or_else(|| format!("https://{text}").parse::<tauri::Url>().ok())?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    let id = match host {
        "youtu.be" => url.path_segments()?.next()?.to_string(),
        "youtube.com" | "youtube-nocookie.com" => {
            let mut parts = url.path_segments()?;
            match parts.next()? {
                "watch" => url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
                "shorts" | "live" | "embed" | "v" => parts.next()?.to_string(),
                _ => return None,
            }
        }
        _ => return None,
    };
    valid(&id).then_some(id)
}

/// A YouTube link in `text`, if it holds one (typed in the launcher).
pub fn find_link(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > 2000 {
        return None;
    }
    text.split_whitespace()
        .find(|w| (w.contains("youtube.com/") || w.contains("youtu.be/")) && video_id(w).is_some())
        .map(str::to_string)
}

/// A link to a whole playlist (`/playlist?list=…`, or a `list=` with no
/// video in it), as a clean playlist URL. A watch link that also names a
/// playlist plays just its video.
pub fn playlist_url(text: &str) -> Option<String> {
    let url = text.trim().parse::<tauri::Url>().ok().or_else(|| format!("https://{}", text.trim()).parse::<tauri::Url>().ok())?;
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    if host != "youtube.com" {
        return None;
    }
    let list = url.query_pairs().find(|(k, _)| k == "list")?.1.into_owned();
    let has_video = url.query_pairs().any(|(k, _)| k == "v");
    let valid = !list.is_empty() && list.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    // Mixes (RD…) are endless and made per viewer: not a list to queue.
    (valid && !has_video && !list.starts_with("RD")).then(|| format!("https://www.youtube.com/playlist?list={list}"))
}

/* ---------------- the worker ---------------- */

pub fn init(app: &AppHandle) {
    let (tx, rx) = channel();
    if TX.set(tx.clone()).is_err() {
        return;
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("youtube".into())
        .spawn(move || Worker::new(app, tx).run(rx))
        .ok();
}

enum Engine {
    None,
    Native(native::Player),
    Web,
}

struct Worker {
    app: AppHandle,
    tx: Sender<Msg>,
    settings: Settings,
    state: State,
    engine: Engine,
    /// The light engine's stream and when it was found.
    stream: Option<(String, Instant)>,
    /// Drops answers from yt-dlp for a link that is no longer wanted.
    generation: u64,
    /// The stream already failed once and was looked up again.
    retried: bool,
    /// Streaming failed twice: the sound was downloaded instead.
    downloaded: bool,
    /// A link to play once the helpers are installed.
    after_install: Option<String>,
    last_save: Instant,
    saved: Vec<Recent>,
    saved_queue: Vec<tools::Video>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Worker {
    fn new(app: AppHandle, tx: Sender<Msg>) -> Self {
        let settings = settings();
        let recent = load_recent(&app);
        let queue = load_queue(&app);
        let state = State {
            available: cfg!(windows),
            enabled: settings.enabled,
            engine: settings.engine.clone(),
            tools: Tools { installed: tools::installed(), ..Tools::default() },
            rate: settings.rate,
            recent: recent.clone(),
            queue: queue.clone(),
            ..State::default()
        };
        Self {
            app,
            tx,
            settings,
            state,
            engine: Engine::None,
            stream: None,
            generation: 0,
            retried: false,
            downloaded: false,
            after_install: None,
            last_save: Instant::now(),
            saved: recent,
            saved_queue: queue,
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        self.publish();
        if self.state.tools.installed {
            // The version, off the start-up path.
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(20));
                let _ = tx.send(Msg::ToolsDone(Ok(tools::version())));
            });
        }
        loop {
            let wait = match self.engine {
                Engine::Web => Some(WEB_POLL),
                Engine::Native(_) if self.state.timeline.playing => Some(SAVE_EVERY),
                _ => None,
            };
            let msg = match wait {
                Some(d) => match rx.recv_timeout(d) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
            };
            match msg {
                Some(Msg::Shutdown) => {
                    self.remember(true);
                    if let Engine::Native(p) = &mut self.engine {
                        p.stop();
                    }
                    web::close(&self.app);
                    return;
                }
                Some(m) => self.handle(m),
                None => self.tick(),
            }
        }
    }

    /// Nothing arrived for a while: save the place, ask the page.
    fn tick(&mut self) {
        match &self.engine {
            Engine::Web => web::poll(&self.app, &self.tx),
            Engine::Native(p) => {
                let snap = p.snapshot();
                self.set_timeline(snap);
            }
            Engine::None => {}
        }
        if self.last_save.elapsed() >= SAVE_EVERY {
            self.remember(true);
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Play(text) => self.play(&text, None),
            Msg::PlayVideo(v) => {
                self.state.queue.retain(|q| q.id != v.id);
                self.queue_changed();
                let id = v.id.clone();
                self.play(&id, Some(v));
            }
            Msg::Enqueue { videos, next } => {
                let current = self.state.track.as_ref().map(|t| t.id.clone());
                let mut add: Vec<_> = videos.into_iter().filter(|v| video_id(&v.id).as_deref() == Some(v.id.as_str())).collect();
                // Nothing loaded, or the last video has finished: the first
                // one plays now.
                let t = &self.state.timeline;
                let finished = !t.playing && !self.state.loading && t.duration_ms > 0 && t.position_ms + 1500 >= t.duration_ms;
                let first = if (current.is_none() || finished) && !add.is_empty() { Some(add.remove(0)) } else { None };
                for v in &add {
                    self.state.queue.retain(|q| q.id != v.id);
                }
                if next {
                    self.state.queue.splice(0..0, add);
                } else {
                    self.state.queue.extend(add);
                }
                self.state.queue.truncate(MAX_QUEUE);
                self.queue_changed();
                if let Some(v) = first {
                    let id = v.id.clone();
                    self.play(&id, Some(v));
                }
            }
            Msg::Dequeue(id) => {
                self.state.queue.retain(|q| q.id != id);
                self.queue_changed();
            }
            Msg::MoveInQueue { id, to } => {
                if let Some(from) = self.state.queue.iter().position(|q| q.id == id) {
                    let v = self.state.queue.remove(from);
                    let to = to.min(self.state.queue.len());
                    self.state.queue.insert(to, v);
                    self.queue_changed();
                }
            }
            Msg::ClearQueue => {
                self.state.queue.clear();
                self.queue_changed();
            }
            Msg::Control(action) => self.control(&action),
            Msg::Seek(ms) => self.seek(ms),
            Msg::Skip(s) => {
                let t = &self.state.timeline;
                let mut target = t.position_ms as i64 + s * 1000;
                if t.duration_ms > 0 {
                    target = target.min(t.duration_ms as i64 - 500);
                }
                self.seek(target.max(0) as u64);
            }
            Msg::Rate(rate) => {
                let rate = rate.clamp(0.5, 2.0);
                self.state.rate = rate;
                match &mut self.engine {
                    Engine::Native(p) => p.set_rate(rate),
                    Engine::Web => web::set_rate(&self.app, rate),
                    Engine::None => {}
                }
                self.publish();
            }
            Msg::Install => self.start_install(),
            Msg::RemoveTools => {
                if matches!(self.engine, Engine::Native(_)) {
                    self.stop();
                }
                tools::uninstall();
                self.state.tools = Tools::default();
                self.publish();
            }
            Msg::SignIn => {
                self.stop();
                if let Err(e) = web::sign_in(&self.app, &self.tx) {
                    self.fail(e);
                }
            }
            Msg::Forget(id) => {
                self.state.recent.retain(|r| r.id != id);
                self.save_recent();
                self.publish();
            }
            Msg::Settings => {
                let s = settings();
                if s == self.settings {
                    return;
                }
                let engine_changed = s.engine != self.settings.engine;
                let rate_changed = s.rate != self.settings.rate;
                self.settings = s.clone();
                self.state.enabled = s.enabled;
                self.state.engine = s.engine.clone();
                if !s.enabled || engine_changed {
                    self.stop();
                }
                if rate_changed {
                    let _ = self.tx.send(Msg::Rate(s.rate));
                }
                self.publish();
            }
            Msg::Shutdown => {}
            Msg::Resolved { generation, result, start_ms, play } => {
                if generation != self.generation {
                    return;
                }
                match result {
                    Ok(r) => self.start_native(r, start_ms, play),
                    Err(e) => self.fail(e),
                }
            }
            Msg::ToolsProgress(step, percent) => {
                self.state.tools.busy = true;
                self.state.tools.step = step;
                self.state.tools.percent = percent;
                self.publish();
            }
            Msg::ToolsDone(result) => {
                self.state.tools.busy = false;
                self.state.tools.step.clear();
                self.state.tools.installed = tools::installed();
                match result {
                    Ok(version) => {
                        self.state.tools.error.clear();
                        if !version.is_empty() {
                            self.state.tools.version = version;
                        }
                        if let Some(url) = self.after_install.take() {
                            self.play(&url, None);
                        }
                    }
                    Err(e) => {
                        crate::log::write(&format!("youtube: installing the helpers failed: {e}"));
                        self.state.tools.error = e;
                        if self.after_install.take().is_some() {
                            self.state.loading = false;
                        }
                    }
                }
                self.publish();
            }
            Msg::Engine(e) => self.engine_event(e),
        }
    }

    fn play(&mut self, text: &str, hint: Option<tools::Video>) {
        if !self.settings.enabled {
            return self.fail("Turn YouTube audio on in Settings first".into());
        }
        let Some(id) = video_id(text) else {
            return self.fail("That isn't a YouTube link".into());
        };
        self.remember(true);
        self.generation += 1;
        self.retried = false;
        self.downloaded = false;
        self.state.error.clear();
        self.state.error_detail.clear();
        self.state.ad = false;
        let known = self.state.recent.iter().find(|r| r.id == id).cloned();
        let start_ms = match &known {
            Some(r) if self.settings.resume && (r.duration_ms == 0 || r.position_ms + DONE_MARGIN_MS < r.duration_ms) => r.position_ms,
            _ => 0,
        };
        // Show what is coming at once, from history when it was played before.
        self.state.track = Some(match known {
            Some(r) => Meta { id: id.clone(), title: r.title, channel: r.channel, thumbnail: r.thumbnail, duration_ms: r.duration_ms, ..Meta::default() },
            None => match hint {
                Some(v) => Meta { id: id.clone(), title: v.title, channel: v.channel, thumbnail: v.thumbnail, duration_ms: v.duration_ms, ..Meta::default() },
                None => Meta { id: id.clone(), thumbnail: thumb(&id), ..Meta::default() },
            },
        });
        self.state.timeline = Timeline { position_ms: start_ms, duration_ms: self.state.track.as_ref().map_or(0, |t| t.duration_ms), ..Timeline::default() };
        self.state.loading = true;

        if self.settings.engine == "official" {
            if let Engine::Native(p) = &mut self.engine {
                p.stop();
            }
            self.stream = None;
            match web::open(&self.app, &id, start_ms, &self.tx) {
                Ok(()) => self.engine = Engine::Web,
                Err(e) => return self.fail(e),
            }
            self.publish();
            return;
        }

        if web::exists(&self.app) {
            web::close(&self.app);
        }
        if let Engine::Native(p) = &self.engine {
            p.pause();
        }
        if !tools::installed() {
            self.after_install = Some(id);
            self.publish();
            return self.start_install();
        }
        self.publish();
        self.resolve(id, start_ms, true);
    }

    /// yt-dlp takes a second or two: off the worker thread.
    fn resolve(&mut self, id: String, start_ms: u64, play: bool) {
        let tx = self.tx.clone();
        let generation = self.generation;
        let app = self.app.clone();
        let cookies = self.settings.cookies.clone();
        std::thread::Builder::new()
            .name("yt-dlp".into())
            .spawn(move || {
                let url = format!("https://www.youtube.com/watch?v={id}");
                let result = ladder(&app, &tx, &cookies, |a| tools::resolve(&url, a));
                let failed = result.is_err();
                let _ = tx.send(Msg::Resolved { generation, result, start_ms, play });
                if !failed {
                    // Once a day, after the sound has started.
                    tools::update(false);
                }
            })
            .ok();
    }

    fn download(&mut self, id: String) {
        self.generation += 1;
        self.state.loading = true;
        self.publish();
        let tx = self.tx.clone();
        let generation = self.generation;
        let start_ms = self.state.timeline.position_ms;
        let meta = self.state.track.clone().unwrap_or_default();
        let app = self.app.clone();
        let cookies = self.settings.cookies.clone();
        std::thread::Builder::new()
            .name("yt-dlp".into())
            .spawn(move || {
                let result = ladder(&app, &tx, &cookies, |a| tools::download_audio(&id, a)).map(|path| tools::Resolved {
                    id: meta.id,
                    title: meta.title,
                    channel: meta.channel,
                    thumbnail: meta.thumbnail,
                    duration_ms: meta.duration_ms,
                    chapters: meta.chapters,
                    stream: path.to_string_lossy().into_owned(),
                    live: false,
                });
                let _ = tx.send(Msg::Resolved { generation, result, start_ms, play: true });
            })
            .ok();
    }

    fn start_native(&mut self, r: tools::Resolved, start_ms: u64, play: bool) {
        if !matches!(self.engine, Engine::Native(_)) {
            match native::Player::new(self.tx.clone()) {
                Ok(p) => self.engine = Engine::Native(p),
                Err(e) => return self.fail(e),
            }
        }
        let meta = Meta {
            id: r.id.clone(),
            title: r.title,
            channel: r.channel,
            thumbnail: if r.thumbnail.is_empty() { thumb(&r.id) } else { r.thumbnail },
            duration_ms: r.duration_ms,
            chapters: r.chapters,
            live: r.live,
        };
        let start_ms = if r.live { 0 } else { start_ms };
        let Engine::Native(p) = &mut self.engine else { return };
        p.set_rate(if r.live { 1.0 } else { self.state.rate });
        if let Err(e) = p.load(&r.stream, &meta, start_ms, play) {
            return self.fail(e);
        }
        p.set_next(!self.state.queue.is_empty());
        self.stream = Some((r.stream, Instant::now()));
        self.state.timeline = Timeline { position_ms: start_ms, duration_ms: meta.duration_ms, buffering: true, playing: false };
        self.state.track = Some(meta);
        self.remember(true);
        self.publish();
    }

    fn control(&mut self, action: &str) {
        let playing = self.state.timeline.playing;
        let action = match action {
            "toggle" if playing => "pause",
            "toggle" => "play",
            a => a,
        };
        match action {
            "stop" => self.stop(),
            "next" => self.next(),
            "pause" => {
                match &self.engine {
                    Engine::Native(p) => p.pause(),
                    Engine::Web => web::pause(&self.app),
                    Engine::None => {}
                }
                self.remember(true);
            }
            "play" => match &self.engine {
                Engine::Native(p) => {
                    let stale = self.stream.as_ref().map_or(true, |(s, at)| s.starts_with("http") && at.elapsed() > STREAM_LIFETIME);
                    if stale {
                        if let Some(id) = self.state.track.as_ref().map(|t| t.id.clone()) {
                            self.generation += 1;
                            self.state.loading = true;
                            self.publish();
                            self.resolve(id, self.state.timeline.position_ms, true);
                        }
                    } else {
                        p.play();
                    }
                }
                Engine::Web => web::play(&self.app),
                Engine::None => {
                    // After a restart: pick the last video up again.
                    let last = self.state.track.as_ref().map(|t| t.id.clone()).or_else(|| self.state.recent.first().map(|r| r.id.clone()));
                    if let Some(id) = last {
                        self.play(&id, None);
                    }
                }
            },
            _ => {}
        }
    }

    fn seek(&mut self, ms: u64) {
        match &self.engine {
            Engine::Native(p) => p.seek(ms),
            Engine::Web => web::seek(&self.app, ms),
            Engine::None => return,
        }
        self.state.timeline.position_ms = ms;
        self.emit_timeline();
    }

    fn stop(&mut self) {
        self.remember(true);
        self.generation += 1;
        if let Engine::Native(p) = &mut self.engine {
            p.stop();
        }
        if web::exists(&self.app) {
            web::close(&self.app);
        }
        self.engine = Engine::None;
        self.stream = None;
        tools::clear_cache();
        self.after_install = None;
        self.state.track = None;
        self.state.loading = false;
        self.state.ad = false;
        self.state.timeline = Timeline::default();
        self.publish();
    }

    fn fail(&mut self, error: String) {
        crate::log::write(&format!("youtube: {error}"));
        self.state.loading = false;
        // A plain sentence for the known cases, yt-dlp's words to copy.
        let (short, detail) = if tools::is_bot_check(&error) {
            let hint = match self.settings.cookies.as_str() {
                "official" => "YouTube asked to confirm you're not a bot. Sign in once in Settings → YouTube audio, then try again.",
                "firefox" => "YouTube asked to confirm you're not a bot. Sign in to YouTube in Firefox, then try again.",
                _ => "YouTube asked to confirm you're not a bot. Let the dock use your YouTube sign-in in Settings → YouTube audio, or switch to the official engine.",
            };
            (hint.to_string(), error)
        } else if error.contains("Failed to decrypt") || error.contains("could not find firefox cookies") {
            ("Your browser's YouTube sign-in couldn't be read.".to_string(), error)
        } else if error.len() > 160 {
            ("YouTube couldn't play this link.".to_string(), error)
        } else {
            (error, String::new())
        };
        self.state.error = short;
        self.state.error_detail = detail;
        self.publish();
    }

    fn engine_event(&mut self, e: EngineEvent) {
        match e {
            EngineEvent::Opened => {
                if let Engine::Native(p) = &mut self.engine {
                    p.opened();
                    self.state.loading = false;
                    let snap = p.snapshot();
                    self.set_timeline(snap);
                    self.publish();
                }
            }
            EngineEvent::Changed => {
                if let Engine::Native(p) = &self.engine {
                    let snap = p.snapshot();
                    let was = self.state.timeline.playing;
                    self.set_timeline(snap);
                    if was != snap.playing {
                        if !snap.playing {
                            self.remember(true);
                        }
                        self.publish();
                    }
                }
            }
            EngineEvent::Ended => {
                let t = &mut self.state.timeline;
                t.playing = false;
                t.position_ms = t.duration_ms;
                self.remember(true);
                self.publish();
                self.next();
            }
            EngineEvent::Failed(msg) => {
                // Usually an expired or refused stream: look it up once more.
                let id = self.state.track.as_ref().map(|t| t.id.clone());
                if let (false, Some(id)) = (self.retried, id.clone()) {
                    self.retried = true;
                    self.generation += 1;
                    self.state.loading = true;
                    self.publish();
                    self.resolve(id, self.state.timeline.position_ms, true);
                } else if let (false, Some(id)) = (self.downloaded, id) {
                    // Streaming doesn't work for this one: download the sound.
                    crate::log::write(&format!("youtube: streaming failed ({msg}), downloading instead"));
                    self.downloaded = true;
                    self.download(id);
                } else {
                    self.fail(if msg.is_empty() { "The sound couldn't be played".into() } else { msg });
                }
            }
            EngineEvent::Page(page) => self.page(page),
            EngineEvent::WindowClosed => {
                // Closing the sign-in window, or a rebuilt window replacing it.
                if !web::exists(&self.app) && matches!(self.engine, Engine::Web) {
                    self.remember(true);
                    self.engine = Engine::None;
                    self.state.track = None;
                    self.state.loading = false;
                    self.state.timeline = Timeline::default();
                    self.publish();
                }
            }
        }
    }

    /// The hidden YouTube page reported.
    fn page(&mut self, page: web::PageState) {
        if !matches!(self.engine, Engine::Web) {
            // The sign-in window: only whether it worked matters.
            if page.signed_in || !page.id.is_empty() {
                let s = Some(page.signed_in);
                if self.state.signed_in != s {
                    self.state.signed_in = s;
                    self.publish();
                }
            }
            return;
        }
        let mut changed = false;
        if let Some(track) = self.state.track.as_mut() {
            if !page.id.is_empty() && page.id == track.id {
                if !page.title.is_empty() && page.title != track.title {
                    track.title = page.title.clone();
                    changed = true;
                }
                if !page.channel.is_empty() && page.channel != track.channel {
                    track.channel = page.channel.clone();
                    changed = true;
                }
                if page.duration_ms > 0 && !page.ad && page.duration_ms != track.duration_ms {
                    track.duration_ms = page.duration_ms;
                    changed = true;
                }
            }
        }
        let loading = page.id.is_empty() || (page.buffering && !page.playing && page.position_ms == 0);
        if self.state.loading != loading || self.state.ad != page.ad || self.state.signed_in != Some(page.signed_in) {
            self.state.loading = loading;
            self.state.ad = page.ad;
            self.state.signed_in = Some(page.signed_in);
            changed = true;
        }
        if page.ad {
            // The ad's own timeline isn't the video's.
            if changed {
                self.publish();
            }
            return;
        }
        let was_playing = self.state.timeline.playing;
        if self.state.rate != 1.0 && page.playing && !was_playing {
            web::set_rate(&self.app, self.state.rate);
        }
        self.set_timeline(page.snapshot());
        if page.ended && was_playing {
            self.remember(true);
            web::pause(&self.app);
            if !self.state.queue.is_empty() {
                return self.next();
            }
            changed = true;
        }
        if was_playing != page.playing {
            if !page.playing {
                self.remember(true);
            }
            changed = true;
        }
        if changed {
            self.publish();
        }
    }

    fn set_timeline(&mut self, s: Snapshot) {
        let t = Timeline {
            playing: s.playing,
            buffering: s.buffering,
            position_ms: s.position_ms,
            duration_ms: if s.duration_ms > 0 { s.duration_ms } else { self.state.timeline.duration_ms },
        };
        if t != self.state.timeline {
            self.state.timeline = t;
            self.emit_timeline();
        }
        if s.playing && self.state.loading {
            self.state.loading = false;
            self.publish();
        }
    }

    /// Notes where the current video is, in the list of recent ones.
    fn remember(&mut self, save: bool) {
        let Some(track) = self.state.track.as_ref() else { return };
        // Nothing to remember before yt-dlp or the page gave a title.
        if track.id.is_empty() || track.live || track.title.is_empty() {
            return;
        }
        let entry = Recent {
            id: track.id.clone(),
            title: track.title.clone(),
            channel: track.channel.clone(),
            thumbnail: track.thumbnail.clone(),
            duration_ms: track.duration_ms.max(self.state.timeline.duration_ms),
            position_ms: self.state.timeline.position_ms,
            at: now_secs(),
        };
        self.state.recent.retain(|r| r.id != entry.id);
        self.state.recent.insert(0, entry);
        self.state.recent.truncate(MAX_RECENT);
        if save {
            self.save_recent();
        }
    }

    fn save_recent(&mut self) {
        self.last_save = Instant::now();
        if self.saved == self.state.recent {
            return;
        }
        self.saved = self.state.recent.clone();
        if let Some(path) = recent_path(&self.app) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(text) = serde_json::to_string(&self.state.recent) {
                let tmp = path.with_extension("json.tmp");
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            }
        }
    }

    fn start_install(&mut self) {
        if self.state.tools.busy {
            return;
        }
        self.state.tools.busy = true;
        self.state.tools.error.clear();
        self.publish();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("youtube-tools".into())
            .spawn(move || {
                let progress = |step: &str, p: u8| {
                    let _ = tx.send(Msg::ToolsProgress(step.to_string(), p));
                };
                // Already there: "Check again" asks yt-dlp for an update.
                let result = if tools::installed() {
                    tools::update(true);
                    Ok(tools::version())
                } else {
                    tools::install(&progress).map(|()| tools::version())
                };
                let _ = tx.send(Msg::ToolsDone(result));
            })
            .ok();
    }

    /// Plays the first queued video; nothing queued, nothing happens.
    fn next(&mut self) {
        if self.state.queue.is_empty() {
            return;
        }
        let v = self.state.queue.remove(0);
        self.queue_changed();
        let id = v.id.clone();
        self.play(&id, Some(v));
    }

    fn queue_changed(&mut self) {
        if let Engine::Native(p) = &self.engine {
            p.set_next(!self.state.queue.is_empty());
        }
        if self.saved_queue != self.state.queue {
            self.saved_queue = self.state.queue.clone();
            if let Some(path) = queue_path(&self.app) {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Ok(text) = serde_json::to_string(&self.state.queue) {
                    let tmp = path.with_extension("json.tmp");
                    if std::fs::write(&tmp, text).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
            }
        }
        self.publish();
    }

    fn publish(&self) {
        if let Ok(mut s) = STATE.lock() {
            *s = Some(self.state.clone());
        }
        let _ = self.app.emit(STATE_EVENT, &self.state);
    }

    fn emit_timeline(&self) {
        if let Ok(mut s) = STATE.lock() {
            if let Some(s) = s.as_mut() {
                s.timeline = self.state.timeline.clone();
            }
        }
        let _ = self.app.emit(TIMELINE_EVENT, &self.state.timeline);
    }
}

/// Runs `f` (yt-dlp) and, while YouTube answers with its bot check, again:
/// after updating yt-dlp, with other player clients over IPv4, and last
/// with a sign-in if the user allows it. Cookies are only used when the
/// check comes up, and their file is deleted right after.
fn ladder<T>(app: &AppHandle, tx: &Sender<Msg>, cookies: &str, f: impl Fn(&tools::Attempt) -> Result<T, String>) -> Result<T, String> {
    let bot = |r: &Result<T, String>| r.as_ref().err().is_some_and(|e| tools::is_bot_check(e));
    let plain = tools::Attempt::default();
    let mut result = f(&plain);
    if result.is_err() && tools::update(true) {
        // YouTube changed something and yt-dlp had a fix ready.
        result = f(&plain);
    }
    let others = tools::Attempt { other_clients: true, ..Default::default() };
    if bot(&result) {
        crate::log::write("youtube: bot check; trying other player clients");
        result = f(&others);
    }
    if !bot(&result) {
        return result;
    }
    match cookies {
        "official" => {
            let Some(file) = tools::dir().map(|d| d.join("cookies.txt")) else { return result };
            match web::export_cookies(app, tx, &file) {
                Ok(()) => {
                    crate::log::write("youtube: bot check; using the YouTube window's sign-in");
                    result = f(&tools::Attempt { cookies: Some(file.clone()), ..Default::default() });
                    let _ = std::fs::remove_file(&file);
                }
                // Not signed in: keep YouTube's own message.
                Err(e) => crate::log::write(&format!("youtube: no sign-in to use: {e}")),
            }
        }
        "firefox" => {
            crate::log::write("youtube: bot check; using Firefox's sign-in");
            result = f(&tools::Attempt { browser: Some("firefox".into()), ..Default::default() });
        }
        _ => {}
    }
    result
}

fn thumb(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
}

fn recent_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("youtube-history.json"))
}

fn queue_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("youtube-queue.json"))
}

fn load_queue(app: &AppHandle) -> Vec<tools::Video> {
    queue_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Vec<tools::Video>>(&b).ok())
        .map(|mut v| {
            v.retain(|x| video_id(&x.id).as_deref() == Some(x.id.as_str()));
            v.truncate(MAX_QUEUE);
            v
        })
        .unwrap_or_default()
}

fn load_recent(app: &AppHandle) -> Vec<Recent> {
    recent_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Vec<Recent>>(&b).ok())
        .map(|mut v| {
            v.retain(|r| video_id(&r.id).as_deref() == Some(r.id.as_str()) && !r.title.is_empty());
            v.truncate(MAX_RECENT);
            v
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_video_in_any_link() {
        let id = Some("dQw4w9WgXcQ".to_string());
        for link in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PL123&index=2&t=42s",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "youtu.be/dQw4w9WgXcQ",
            "https://m.youtube.com/watch?feature=share&v=dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ?feature=shared",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "dQw4w9WgXcQ",
        ] {
            assert_eq!(video_id(link), id, "{link}");
        }
        for not in ["https://www.youtube.com/@channel", "https://example.com/watch?v=dQw4w9WgXcQ", "hello world", "javascript:alert(1)"] {
            assert_eq!(video_id(not), None, "{not}");
        }
    }

    #[test]
    fn knows_a_playlist_link() {
        let want = Some("https://www.youtube.com/playlist?list=PLabc_123-x".to_string());
        assert_eq!(playlist_url("https://www.youtube.com/playlist?list=PLabc_123-x"), want);
        assert_eq!(playlist_url("https://music.youtube.com/playlist?list=PLabc_123-x&si=x"), want);
        assert_eq!(playlist_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLabc_123-x"), None);
        assert_eq!(playlist_url("https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ"), None);
        assert_eq!(playlist_url("https://example.com/playlist?list=PLabc"), None);
    }

    #[test]
    fn finds_a_link_in_text() {
        assert_eq!(find_link("look https://youtu.be/dQw4w9WgXcQ now").as_deref(), Some("https://youtu.be/dQw4w9WgXcQ"));
        assert_eq!(find_link("dQw4w9WgXcQ"), None);
        assert_eq!(find_link("https://github.com/x"), None);
    }
}
