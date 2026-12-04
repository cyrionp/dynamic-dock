//! Dynamic Launcher: a search box over everything (Alt+Space).
//!
//! The box is its own small window (`launcher.html`), made once a few
//! seconds after start and then only shown and hidden, so it opens at
//! once. "Keep ready" can be turned off: the window is then made when
//! asked for and closed again afterwards, which frees its memory.
//!
//! All the searching happens here, in Rust: the page sends the typed text
//! and gets back the best few results, already scored and sorted. Sources:
//! Start's apps (re-read in the background when the box opens and the list
//! is a couple of minutes old), the open windows (from `tasks`), Windows
//! settings pages and tools, dock and computer commands (`catalog`), the
//! Shortcuts widget's entries, a calculator (`calc`), a unit converter
//! (`units`), commands for the dock's widgets (`intents`), the user's own
//! commands and search keywords, files (`files`), the clipboard history
//! (`clipboard`) and a web search.
//! What the user picks is remembered (`frecency`) and ranks higher next
//! time, especially for the same typed text.
//!
//! Nothing runs while the box is closed: no timers, no polling.

mod calc;
mod catalog;
pub mod clipboard;
mod files;
mod frecency;
mod fuzzy;
mod intents;
mod units;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use base64::Engine;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::{apps, config, fps, log, media, shell, tasks, volume};
use catalog::{Kind, BUILTINS};
use frecency::History;

pub const LABEL: &str = "launcher";
/// Sent to the launcher page: open (with where to grow from), close, the
/// app list was re-read.
const SHOW_EVENT: &str = "palette://show";
const CLOSE_EVENT: &str = "palette://close";
const INDEX_EVENT: &str = "palette://index";
/// Sent to every window when the hotkey could or couldn't be registered.
pub const STATUS_EVENT: &str = "palette://status";

/// The launcher window, in CSS pixels. The panel inside is narrower and
/// only as tall as its results; the rest is transparent.
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 580.0;
/// How far down the screen the box sits, as a share of its height.
const TOP: f64 = 0.16;
/// Start's app list is read again when the box opens after this long.
const APPS_STALE: Duration = Duration::from_secs(120);
const MAX_RESULTS: usize = 40;

/* ---------------- settings ---------------- */

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    /// Keep the window made and hidden, so it opens at once.
    pub keep_ready: bool,
    pub windows: bool,
    pub settings: bool,
    pub commands: bool,
    pub calc: bool,
    pub web: bool,
    pub web_engine: String,
    pub units: bool,
    pub clipboard: ClipSettings,
    pub files: FileSettings,
    /// The user's own commands.
    pub scripts: Vec<Script>,
    /// "yt cats" searches YouTube.
    pub keywords: Vec<Keyword>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_ready: true,
            windows: true,
            settings: true,
            commands: true,
            calc: true,
            web: true,
            web_engine: "google".into(),
            units: true,
            clipboard: ClipSettings::default(),
            files: FileSettings::default(),
            scripts: Vec::new(),
            keywords: default_keywords(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClipSettings {
    pub enabled: bool,
    /// Keep it across restarts, encrypted.
    pub persist: bool,
    /// Enter pastes into the app you were in (not only copies).
    pub paste: bool,
    pub max: usize,
    /// Program names to ignore, separated by commas.
    pub ignore: String,
}

impl Default for ClipSettings {
    fn default() -> Self {
        Self { enabled: true, persist: true, paste: true, max: 200, ignore: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileSettings {
    pub enabled: bool,
    /// Windows' recently opened files.
    pub recent: bool,
    /// Folders searched besides Desktop and Downloads.
    pub folders: Vec<String>,
}

impl Default for FileSettings {
    fn default() -> Self {
        Self { enabled: true, recent: true, folders: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Script {
    pub name: String,
    pub command: String,
    /// powershell, cmd or program.
    pub shell: String,
    /// Leave the console open afterwards, to read the output.
    pub keep_open: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Keyword {
    pub key: String,
    pub name: String,
    /// With {q} where the search goes.
    pub url: String,
}

fn default_keywords() -> Vec<Keyword> {
    [
        ("g", "Google", "https://www.google.com/search?q={q}"),
        ("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
        ("gh", "GitHub", "https://github.com/search?q={q}"),
        ("wiki", "Wikipedia", "https://en.wikipedia.org/w/index.php?search={q}"),
        ("maps", "Google Maps", "https://www.google.com/maps/search/{q}"),
        ("tr", "Google Translate", "https://translate.google.com/?sl=auto&tl=tr&text={q}"),
    ]
    .into_iter()
    .map(|(key, name, url)| Keyword { key: key.into(), name: name.into(), url: url.into() })
    .collect()
}

pub fn settings() -> Settings {
    config::section("palette")
}

/* ---------------- results ---------------- */

/// One row in the launcher. The page sends it back as is to run it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hit {
    /// Stable id, for learning: "app:<id>", "win:<app>", "set:<target>"…
    pub key: String,
    /// app, window, setting, command, shortcut, calc, web.
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    /// Key for `get_icons` (a path or `shell:AppsFolder\id`), or empty.
    pub icon: String,
    /// One of the dock's own icons, when there is no picture.
    pub glyph: String,
    pub target: String,
    pub args: String,
    /// The program's path, for "Open file location" and "Run as admin".
    pub path: String,
    /// A window to bring forward (open windows, running apps).
    pub hwnd: i64,
    pub running: bool,
    /// Ask for a second Enter first.
    pub confirm: bool,
    /// "suggested" or "windows" in the empty box's lists.
    pub group: String,
    pub score: i32,
    /// Clipboard entries: when copied (seconds since 1970).
    pub at: u64,
    /// Clipboard pictures: a small preview, as a data URL.
    pub image: String,
}

/// A searchable thing, with its texts folded once up front.
struct Entry {
    key: String,
    kind: &'static str,
    title: String,
    title_tr: String,
    icon: String,
    glyph: &'static str,
    target: String,
    args: String,
    path: String,
    confirm: bool,
    folded: String,
    folded_tr: String,
    words: String,
    bias: i32,
}

impl Entry {
    fn hit(&self, lang: &str, score: i32) -> Hit {
        let title = if lang == "tr" && !self.title_tr.is_empty() { &self.title_tr } else { &self.title };
        Hit {
            key: self.key.clone(),
            kind: self.kind.to_string(),
            title: title.clone(),
            icon: self.icon.clone(),
            glyph: self.glyph.to_string(),
            target: self.target.clone(),
            args: self.args.clone(),
            path: self.path.clone(),
            confirm: self.confirm,
            score,
            ..Default::default()
        }
    }

    /// How well `q` (folded) matches the names or the extra words.
    fn score(&self, q: &str) -> Option<i32> {
        let mut best = fuzzy::score(q, &self.title, &self.folded);
        if !self.title_tr.is_empty() {
            best = best.max(fuzzy::score(q, &self.title_tr, &self.folded_tr));
        }
        if best.is_none() && q.chars().count() >= 2 && fuzzy::word_start(&self.words, q).is_some() {
            best = Some(380);
        }
        let s = best?;
        // One or two letters: only starts of names and words, or initials,
        // not letters scattered through a long name.
        let n = q.chars().count();
        if (n == 1 && s < 700) || (n == 2 && s < 400) {
            return None;
        }
        Some(s + self.bias)
    }
}

fn entry(key: String, kind: &'static str, title: String, title_tr: String, words: &str) -> Entry {
    Entry {
        folded: fuzzy::fold(&title),
        folded_tr: fuzzy::fold(&title_tr),
        words: fuzzy::fold(words),
        key,
        kind,
        title,
        title_tr,
        icon: String::new(),
        glyph: "",
        target: String::new(),
        args: String::new(),
        path: String::new(),
        confirm: false,
        bias: 0,
    }
}

/* ---------------- state ---------------- */

#[derive(Default)]
struct State {
    apps: Vec<Entry>,
    apps_read: Option<Instant>,
    builtins: Vec<Entry>,
    history: Option<History>,
    history_path: Option<PathBuf>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static LOADING_APPS: AtomicBool = AtomicBool::new(false);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let m = STATE.get_or_init(|| Mutex::new(State::default()));
    m.lock().ok().map(|mut s| f(&mut s))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn builtins() -> Vec<Entry> {
    BUILTINS
        .iter()
        .map(|b| {
            let prefix = if b.kind == Kind::Setting { "set" } else { "cmd" };
            let mut e = entry(
                format!("{prefix}:{}{}", b.target, if b.args.is_empty() { String::new() } else { format!(" {}", b.args) }),
                if b.kind == Kind::Setting { "setting" } else { "command" },
                b.en.to_string(),
                b.tr.to_string(),
                b.words,
            );
            e.glyph = b.glyph;
            e.target = b.target.to_string();
            e.args = b.args.to_string();
            e.confirm = b.confirm;
            e
        })
        .collect()
}

/// Reads Start's app list again on a thread of its own, if it is old.
fn refresh_apps(app: &AppHandle, force: bool) {
    let stale = with_state(|s| s.apps_read.map_or(true, |t| t.elapsed() > APPS_STALE)).unwrap_or(true);
    if !(stale || force) || LOADING_APPS.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let list = apps::installed_apps();
        let entries: Vec<Entry> = list
            .into_iter()
            .map(|a| {
                let lower = a.name.to_lowercase();
                let mut e = entry(format!("app:{}", a.id.to_lowercase()), "app", a.name, String::new(), "");
                e.icon = format!("shell:AppsFolder\\{}", a.id);
                e.target = a.id;
                e.path = a.path;
                e.bias = 60;
                // Uninstallers and read-mes clutter Start's list.
                if lower.contains("uninstall") || lower.contains("kaldır") || lower.contains("readme") || lower.contains("release notes") {
                    e.bias = -300;
                }
                e
            })
            .collect();
        let n = entries.len();
        with_state(|s| {
            s.apps = entries;
            s.apps_read = Some(Instant::now());
        });
        LOADING_APPS.store(false, Ordering::SeqCst);
        log::write(&format!("launcher: {n} apps indexed"));
        let _ = app.emit_to(LABEL, INDEX_EVENT, ());
    });
}

/// The Shortcuts widget's entries, from every bar.
fn shortcut_entries() -> Vec<Entry> {
    let cfg = config::get();
    let mut out = Vec::new();
    let Some(bars) = cfg.get("bars").and_then(Value::as_array) else { return out };
    for bar in bars {
        let Some(items) = bar.get("items").and_then(Value::as_object) else { continue };
        for zone in items.values().filter_map(Value::as_array) {
            for item in zone.iter().filter(|i| i.get("type").and_then(Value::as_str) == Some("launcher")) {
                let Some(list) = item.pointer("/opts/entries").and_then(Value::as_array) else { continue };
                for e in list {
                    let target = e.get("target").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    if target.is_empty() {
                        continue;
                    }
                    let name = e.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    let name = if name.is_empty() { base_name(&target) } else { name };
                    let mut x = entry(format!("sc:{}", target.to_lowercase()), "shortcut", name, String::new(), "");
                    x.icon = if target.contains("://") { String::new() } else { target.clone() };
                    x.glyph = if target.contains("://") { "globe" } else { "rocket" };
                    x.args = e.get("args").and_then(Value::as_str).unwrap_or("").to_string();
                    x.path = target.clone();
                    x.target = target;
                    x.bias = 60;
                    out.push(x);
                }
            }
        }
    }
    out
}

fn base_name(path: &str) -> String {
    if let Some((_, rest)) = path.split_once("://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        return host.trim_start_matches("www.").to_string();
    }
    let name = path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 4 && !stem.is_empty() => stem.to_string(),
        _ => name.to_string(),
    }
}

/* ---------------- searching ---------------- */

/// Open windows by app: app id or program (lower case) → a window.
struct Running {
    windows: Vec<tasks::TaskWindow>,
    by_app: HashMap<String, i64>,
}

fn running() -> Running {
    let windows = tasks::snapshot();
    let mut by_app = HashMap::new();
    for w in &windows {
        by_app.entry(w.app_id.to_lowercase()).or_insert(w.hwnd);
        by_app.entry(w.exe.to_lowercase()).or_insert(w.hwnd);
    }
    Running { windows, by_app }
}

fn mark_running(hit: &mut Hit, run: &Running) {
    if hit.kind != "app" {
        return;
    }
    let id = hit.target.to_lowercase();
    let path = hit.path.to_lowercase();
    let found = run.by_app.get(&id).or_else(|| if path.is_empty() { None } else { run.by_app.get(&path) });
    if let Some(&hwnd) = found {
        hit.running = true;
        hit.hwnd = hwnd;
    }
}

fn window_hit(w: &tasks::TaskWindow) -> Hit {
    Hit {
        key: format!("win:{}", w.app_id.to_lowercase()),
        kind: "window".into(),
        title: if w.title.is_empty() { base_name(&w.exe) } else { w.title.clone() },
        subtitle: base_name(&w.exe),
        icon: w.icon.clone(),
        glyph: "window".into(),
        path: w.exe.clone(),
        hwnd: w.hwnd,
        running: true,
        ..Default::default()
    }
}

fn web_url(engine: &str, q: &str) -> String {
    let enc = encode(q);
    match engine {
        "bing" => format!("https://www.bing.com/search?q={enc}"),
        "duckduckgo" => format!("https://duckduckgo.com/?q={enc}"),
        "yandex" => format!("https://yandex.com.tr/search/?text={enc}"),
        _ => format!("https://www.google.com/search?q={enc}"),
    }
}

/// Percent-encoding for a query string.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The results for `text`, best first. `lang` picks the names shown for
/// built-in entries ("en" or "tr"); both always match.
pub fn query(app: &AppHandle, text: &str, lang: &str) -> Vec<Hit> {
    let started = Instant::now();
    refresh_apps(app, false);
    ensure_history(app);
    let opts = settings();
    let raw = text.trim();
    let run = running();

    // "=2+2" sums only, ">" commands and settings only, "w " open windows
    // only, "f " files only, "c " the clipboard history, "?" the web only.
    let (mode, body) = if let Some(rest) = raw.strip_prefix("c ") {
        ("clip", rest.trim())
    } else if let Some(rest) = raw.strip_prefix("f ") {
        ("files", rest.trim())
    } else if let Some(rest) = raw.strip_prefix('=') {
        ("calc", rest.trim())
    } else if let Some(rest) = raw.strip_prefix('>') {
        ("commands", rest.trim())
    } else if let Some(rest) = raw.strip_prefix("w ") {
        ("windows", rest.trim())
    } else if let Some(rest) = raw.strip_prefix('?') {
        ("web", rest.trim())
    } else {
        ("all", raw)
    };
    let q = fuzzy::fold(body);
    let mut hits: Vec<Hit> = Vec::new();

    if q.is_empty() && mode == "all" {
        return suggestions(lang, &opts, &run);
    }

    if mode == "clip" {
        if !opts.clipboard.enabled {
            return Vec::new();
        }
        return clipboard::search(&q, 60).into_iter().map(clip_hit).collect();
    }

    if mode == "all" {
        hits.extend(typed_hits(body, &q, &opts));
    }

    if opts.calc && (mode == "all" || mode == "calc") {
        let expr = if mode == "calc" { format!("={body}") } else { body.to_string() };
        if let Some(v) = calc::evaluate(&expr) {
            hits.push(Hit {
                key: "calc".into(),
                kind: "calc".into(),
                title: calc::format(v),
                subtitle: body.to_string(),
                glyph: "sparkle".into(),
                score: 5000,
                ..Default::default()
            });
        }
    }

    if mode == "all" || mode == "commands" {
        let now = now();
        with_state(|s| {
            if s.builtins.is_empty() {
                s.builtins = builtins();
            }
            let history = s.history.take().unwrap_or_default();
            let shortcuts = if mode == "all" { shortcut_entries() } else { Vec::new() };
            let apps: &[Entry] = if mode == "all" { &s.apps } else { &[] };
            for e in apps.iter().chain(s.builtins.iter()).chain(shortcuts.iter()) {
                if (e.kind == "setting" && !opts.settings) || (e.kind == "command" && !opts.commands) {
                    continue;
                }
                if let Some(score) = e.score(&q) {
                    let mut h = e.hit(lang, score + history.boost(&e.key, &q, now));
                    mark_running(&mut h, &run);
                    hits.push(h);
                }
            }
            s.history = Some(history);
        });
    }

    if opts.units && mode == "all" {
        for (i, c) in units::convert(body).into_iter().enumerate() {
            hits.push(Hit {
                key: "convert".into(),
                kind: "convert".into(),
                title: c.answer,
                subtitle: c.question,
                target: units::format_number(c.value),
                glyph: "sparkle".into(),
                score: 4900 - i as i32,
                ..Default::default()
            });
        }
    }

    if opts.files.enabled && ((mode == "all" && q.chars().count() >= 2) || (mode == "files" && !q.is_empty())) {
        files::refresh();
        let history = with_state(|s| s.history.take()).flatten().unwrap_or_default();
        let now = now();
        let limit = if mode == "files" { 40 } else { 6 };
        for f in files::search(&q, limit) {
            let key = format!("file:{}", f.path.to_lowercase());
            let boost = history.boost(&key, &q, now);
            hits.push(Hit {
                score: f.score - if mode == "all" { 80 } else { 0 } + boost,
                key,
                kind: "file".into(),
                title: f.name,
                subtitle: if f.recent { String::new() } else { f.folder },
                icon: f.path.clone(),
                glyph: if f.is_dir { "folder".into() } else { "file".into() },
                target: f.path.clone(),
                path: f.path,
                args: if f.recent { "recent".into() } else { String::new() },
                ..Default::default()
            });
        }
        with_state(|s| s.history = Some(history));
    }

    if (opts.windows && mode == "all") || mode == "windows" {
        let history = with_state(|s| s.history.take()).flatten().unwrap_or_default();
        let now = now();
        for w in &run.windows {
            let h = window_hit(w);
            let folded_title = fuzzy::fold(&h.title);
            let folded_app = fuzzy::fold(&h.subtitle);
            let s = fuzzy::score(&q, &h.title, &folded_title).max(fuzzy::score(&q, &h.subtitle, &folded_app).map(|s| s - 40));
            let s = if q.is_empty() { Some(500) } else { s };
            if let Some(s) = s {
                let n = q.chars().count();
                if (n == 1 && s < 700) || (n == 2 && s < 400) {
                    continue;
                }
                hits.push(Hit { score: s + 20 + history.boost(&h.key, &q, now), ..h });
            }
        }
        with_state(|s| s.history = Some(history));
    }

    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
    hits.truncate(MAX_RESULTS);

    if opts.web && !body.is_empty() && (mode == "all" || mode == "web") {
        hits.push(Hit {
            key: "web".into(),
            kind: "web".into(),
            title: body.to_string(),
            subtitle: opts.web_engine.clone(),
            glyph: "globe".into(),
            target: web_url(&opts.web_engine, body),
            ..Default::default()
        });
    }
    if mode == "files" {
        hits.retain(|h| h.kind == "file");
    }
    let took = started.elapsed();
    if took > Duration::from_millis(30) {
        log::write(&format!("launcher: slow search ({} ms for {:?})", took.as_millis(), raw));
    }
    hits
}

fn clip_hit(c: clipboard::Clip) -> Hit {
    let first = c.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(200).collect::<String>();
    let lines = c.text.lines().count();
    Hit {
        key: format!("clip:{}", c.id),
        kind: "clip".into(),
        title: if c.text.is_empty() { format!("{}×{}", c.width, c.height) } else { first },
        subtitle: c.app.trim_end_matches(".exe").trim_end_matches(".EXE").to_string(),
        glyph: if c.text.is_empty() { "palette".into() } else { "clipboard".into() },
        target: c.id.to_string(),
        args: if lines > 1 { lines.to_string() } else { String::new() },
        running: c.pinned,
        at: c.at,
        image: c.thumb,
        score: 0,
        ..Default::default()
    }
}

/// What the first words ask for: a search keyword ("yt cats"), one of the
/// user's commands ("deploy staging"), or a widget command ("timer 10m").
fn typed_hits(body: &str, q: &str, opts: &Settings) -> Vec<Hit> {
    let mut hits = Vec::new();
    let (head, rest) = match body.split_once(char::is_whitespace) {
        Some((h, r)) => (h, r.trim()),
        None => (body, ""),
    };
    let head_folded = fuzzy::fold(head);
    // A YouTube link: play it as sound only, from the dock.
    if let Some(link) = crate::youtube::find_link(body).filter(|_| crate::youtube::enabled()) {
        hits.push(Hit {
            key: "youtube".into(),
            kind: "youtube".into(),
            title: link.clone(),
            glyph: "youtube".into(),
            target: link,
            score: 6500,
            ..Default::default()
        });
    }
    for k in &opts.keywords {
        if !k.key.is_empty() && !rest.is_empty() && fuzzy::fold(&k.key) == head_folded && k.url.contains("{q}") {
            hits.push(Hit {
                key: format!("kw:{}", k.key),
                kind: "web".into(),
                title: rest.to_string(),
                subtitle: k.name.clone(),
                glyph: "globe".into(),
                target: k.url.replace("{q}", &encode(rest)),
                score: 6000,
                ..Default::default()
            });
        }
    }
    for sc in &opts.scripts {
        if sc.name.trim().is_empty() || sc.command.trim().is_empty() {
            continue;
        }
        let name = fuzzy::fold(sc.name.trim());
        let (score, arg) = if q.strip_prefix(&name).is_some_and(|a| a.starts_with(" ")) {
            // Typed past the name: the rest is its argument.
            (5500, body.chars().skip(sc.name.trim().chars().count()).collect::<String>().trim().to_string())
        } else if let Some(s) = fuzzy::score(q, sc.name.trim(), &name) {
            (s + 60, String::new())
        } else {
            continue;
        };
        hits.push(Hit {
            key: format!("script:{name}"),
            kind: "script".into(),
            title: sc.name.trim().to_string(),
            subtitle: sc.command.clone(),
            glyph: "terminal".into(),
            target: sc.command.clone(),
            args: arg,
            path: if sc.keep_open { format!("{}+", sc.shell) } else { sc.shell.clone() },
            score,
            ..Default::default()
        });
    }
    if opts.commands {
        if let Some(i) = intents::parse(body) {
            hits.push(Hit {
                key: format!("widget:{}", i.what),
                kind: "widget".into(),
                title: i.text,
                subtitle: i.what.to_string(),
                glyph: match i.what {
                    "timer" => "timer",
                    "note" => "note",
                    "todo" => "check",
                    "volume" => "volume",
                    "mute" => "mute",
                    _ => "music",
                }
                .into(),
                target: i.what.to_string(),
                args: i.value,
                score: 5800,
                ..Default::default()
            });
        }
    }
    hits
}

/// The empty box: what was used most lately, then the open windows.
fn suggestions(lang: &str, opts: &Settings, run: &Running) -> Vec<Hit> {
    let now = now();
    let mut hits = Vec::new();
    with_state(|s| {
        if s.builtins.is_empty() {
            s.builtins = builtins();
        }
        let Some(history) = s.history.as_ref() else { return };
        let shortcuts = shortcut_entries();
        for (key, _) in history.top(now, 24) {
            if hits.len() >= 8 {
                break;
            }
            let found = s.apps.iter().chain(s.builtins.iter()).chain(shortcuts.iter()).find(|e| e.key == key);
            if let Some(e) = found {
                let mut h = e.hit(lang, 0);
                h.group = "suggested".into();
                mark_running(&mut h, run);
                hits.push(h);
            }
        }
    });
    if opts.windows {
        for w in run.windows.iter().take(12) {
            hits.push(Hit { group: "windows".into(), ..window_hit(w) });
        }
    }
    hits
}

/* ---------------- running a result ---------------- */

/// Does what a row stands for. `action`: "open" (Enter), "new" (a new
/// window of a running app), "admin", "reveal" (open its folder) or
/// "forget" (drop it from what was learned).
pub fn run(app: &AppHandle, hit: Hit, action: &str, query: &str) -> Result<(), String> {
    ensure_history(app);
    if action == "forget" {
        with_state(|s| {
            if let Some(h) = s.history.as_mut() {
                h.forget(&hit.key);
            }
        });
        save_history();
        return Ok(());
    }
    if hit.kind == "clip" {
        let id: u64 = hit.target.parse().map_err(|_| "Unknown entry".to_string())?;
        return match action {
            "pin" => {
                clipboard::pin(id);
                Ok(())
            }
            "delete" => {
                clipboard::remove(id);
                Ok(())
            }
            _ => {
                clipboard::restore(id)?;
                if action == "open" && settings().clipboard.paste {
                    // The box hides and the app before it gets the focus back
                    // meanwhile; then paste into it.
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(220));
                        apps::paste();
                    });
                }
                Ok(())
            }
        };
    }
    let result = match (hit.kind.as_str(), action) {
        (_, "reveal") => {
            let path = if hit.path.is_empty() { &hit.target } else { &hit.path };
            if path.is_empty() || path.contains("://") {
                return Err("This has no file to show".into());
            }
            apps::launch("explorer.exe", &format!("/select,\"{path}\""), false)
        }
        ("app", "admin") => {
            if hit.path.to_lowercase().ends_with(".exe") {
                apps::launch(&hit.path, "", true)
            } else {
                apps::launch_app(&hit.target)
            }
        }
        ("app", "open") if hit.running && hit.hwnd != 0 => tasks::act(hit.hwnd, "focus").or_else(|_| apps::launch_app(&hit.target)),
        ("app", _) => apps::launch_app(&hit.target),
        ("window", _) => tasks::act(hit.hwnd, "focus"),
        ("setting", _) | ("shortcut", _) => apps::launch(&hit.target, &hit.args, action == "admin"),
        ("web", _) => apps::launch(&hit.target, "", false),
        ("file", _) => apps::launch(&hit.target, "", action == "admin"),
        ("script", _) => run_script(&hit, action == "admin"),
        ("widget", _) => match hit.target.as_str() {
            "volume" => volume::change(hit.args.parse::<f32>().ok().map(|v| v / 100.0), None, Some(false)).map(|_| ()),
            "mute" => volume::get().and_then(|v| volume::change(None, None, Some(!v.muted))).map(|_| ()),
            "media" => media::control(&hit.args),
            // Timers, notes and to-dos are added by the page itself.
            _ => Ok(()),
        },
        ("youtube", _) => crate::youtube::play(&hit.target),
        ("convert", _) => Ok(()),
        ("command", _) => run_command(app, &hit.target),
        ("calc", _) => Ok(()),
        (kind, _) => Err(format!("Unknown result: {kind}")),
    };
    if let Err(e) = &result {
        log::write(&format!("launcher: {} {:?} failed: {e}", hit.kind, hit.title));
    }
    if result.is_ok() && !matches!(hit.kind.as_str(), "calc" | "web" | "convert" | "widget" | "youtube") {
        let q = fuzzy::fold(query.trim().trim_start_matches(['>', '=', '?']).trim());
        let now = now();
        with_state(|s| s.history.get_or_insert_with(History::default).record(&hit.key, &q, now));
        save_history();
    }
    result
}

/// One of the user's commands, with what was typed after its name.
fn run_script(hit: &Hit, admin: bool) -> Result<(), String> {
    let keep = hit.path.ends_with('+');
    let shell = hit.path.trim_end_matches('+');
    let mut cmd = hit.target.clone();
    if cmd.contains("{q}") {
        cmd = cmd.replace("{q}", &hit.args);
    } else if !hit.args.is_empty() && shell != "program" {
        cmd = format!("{cmd} {}", hit.args);
    }
    match shell {
        "cmd" => apps::launch("cmd.exe", &format!("{} {cmd}", if keep { "/k" } else { "/c" }), admin),
        "program" => apps::launch(&cmd, &hit.args, admin),
        _ => {
            // -EncodedCommand: no quoting to get wrong.
            let utf16: Vec<u8> = cmd.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
            let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
            let args = format!("-NoProfile {}-EncodedCommand {encoded}", if keep { "-NoExit " } else { "" });
            apps::launch("powershell.exe", &args, admin)
        }
    }
}

fn run_command(app: &AppHandle, id: &str) -> Result<(), String> {
    let (group, name) = id.split_once(':').unwrap_or(("", id));
    match group {
        "sys" if name == "emptyBin" => apps::empty_recycle_bin(),
        "sys" => apps::power(name),
        "win" => {
            // Let the launcher's window go first, so the keys reach Windows.
            std::thread::sleep(Duration::from_millis(120));
            apps::shortcut(name)
        }
        "dock" => {
            match name {
                "settings" => crate::open_settings_window(app),
                "toggleFps" => fps::toggle(),
                "toggleFpsOverlay" => fps::toggle_overlay(),
                other => {
                    for (label, _) in app.webview_windows() {
                        if shell::is_dock(&label) {
                            let _ = app.emit_to(label.as_str(), "hotkey://action", other);
                        }
                    }
                }
            }
            Ok(())
        }
        _ => Err(format!("Unknown command: {id}")),
    }
}

/// Empties the clipboard history but its pinned entries.
pub fn clear_clipboard() {
    clipboard::clear();
}

/// Forgets everything learned (Settings → Launcher).
pub fn forget_all(app: &AppHandle) {
    ensure_history(app);
    with_state(|s| s.history = Some(History::default()));
    save_history();
}

/* ---------------- what it learned, on disk ---------------- */

fn ensure_history(app: &AppHandle) {
    let loaded = with_state(|s| s.history.is_some()).unwrap_or(true);
    if loaded {
        return;
    }
    let path = app.path().app_config_dir().ok().map(|d| d.join("launcher-history.json"));
    let history = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<History>(&t).ok())
        .unwrap_or_default();
    with_state(|s| {
        s.history.get_or_insert(history);
        s.history_path = path;
    });
}

fn save_history() {
    let Some((text, path)) = with_state(|s| {
        let text = serde_json::to_string(s.history.as_ref()?).ok()?;
        Some((text, s.history_path.clone()?))
    })
    .flatten() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/* ---------------- the window ---------------- */

/// The window that was in front before the box opened, to give the focus
/// back to when it closes without running anything.
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);
/// Asked to open while the window was still being made: where from.
static PENDING: Mutex<Option<Option<(f64, f64)>>> = Mutex::new(None);
static SHOWN_AT: Mutex<Option<Instant>> = Mutex::new(None);
static MAKING: AtomicBool = AtomicBool::new(false);
static HOTKEY_OK: AtomicBool = AtomicBool::new(true);
static START_TEXT: Mutex<Option<&'static str>> = Mutex::new(None);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub hotkey: String,
    pub hotkey_ok: bool,
}

pub fn status() -> Status {
    Status {
        enabled: settings().enabled,
        hotkey: config::hotkeys().open_launcher,
        hotkey_ok: HOTKEY_OK.load(Ordering::Relaxed),
    }
}

/// Called after the hotkeys were registered.
pub fn set_hotkey_ok(app: &AppHandle, ok: bool) {
    let before = HOTKEY_OK.swap(ok, Ordering::Relaxed);
    if !ok {
        log::write("launcher: its hotkey is taken by another app");
    }
    if before != ok {
        let _ = app.emit(STATUS_EVENT, status());
    }
}

/// Makes the hidden window ahead of time ("keep ready"), or closes it when
/// the launcher is off or shouldn't stay in memory.
/// The clipboard's text now (the YouTube widget's one-click play).
pub fn clipboard_text() -> Option<String> {
    clipboard::current_text()
}

pub fn apply_settings(app: &AppHandle) {
    let s = settings();
    clipboard::start(
        app.path().app_config_dir().ok().map(|d| d.join("clipboard.dat")),
        clipboard::Options {
            enabled: s.enabled && s.clipboard.enabled,
            persist: s.clipboard.persist,
            max: s.clipboard.max,
            ignore: s.clipboard.ignore.split([',', ';', '\n']).map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect(),
        },
    );
    files::configure(if s.enabled && s.files.enabled { file_roots(&s.files) } else { Vec::new() });
    let window = app.get_webview_window(LABEL);
    if s.enabled && s.keep_ready {
        if window.is_none() {
            make_window(app);
        }
    } else if let Some(w) = window {
        if !w.is_visible().unwrap_or(false) {
            let _ = w.destroy();
        }
    }
}

/// Desktop, Downloads, the user's folders and Windows' Recent list.
fn file_roots(f: &FileSettings) -> Vec<files::Root> {
    let known = |guid: &str| -> Option<PathBuf> {
        #[cfg(windows)]
        {
            apps::resolve_known_folder(&format!("{{{guid}}}")).map(PathBuf::from)
        }
        #[cfg(not(windows))]
        {
            let _ = guid;
            None
        }
    };
    let mut roots: Vec<files::Root> = Vec::new();
    let mut add = |path: PathBuf, recent: bool| {
        if path.is_dir() && !roots.iter().any(|r| r.path == path) {
            roots.push(files::Root { path, recent });
        }
    };
    if let Some(p) = known("B4BFCC3A-DB2C-424C-B029-7FE99A87C641") {
        add(p, false); // Desktop
    }
    if let Some(p) = known("374DE290-123F-4565-9164-39C4925E467B") {
        add(p, false); // Downloads
    }
    for folder in &f.folders {
        if !folder.trim().is_empty() {
            add(PathBuf::from(folder.trim()), false);
        }
    }
    if f.recent {
        if let Some(p) = known("AE50C081-EBD2-438A-8655-8A092E34987A") {
            add(p, true); // Recent
        }
    }
    roots
}

/// Builds the window on a thread of its own (building one from the main
/// thread can deadlock WebView2, see `open_settings_window`).
fn make_window(app: &AppHandle) {
    if MAKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let built = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("launcher.html".into()))
            .title("Dynamic Launcher")
            .inner_size(WIDTH, HEIGHT)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .shadow(false)
            .focused(false)
            .visible(false)
            .build();
        match built {
            Ok(w) => {
                let handle = app.clone();
                w.on_window_event(move |e| {
                    if let tauri::WindowEvent::Focused(false) = e {
                        // Clicking somewhere else closes the box; not in the
                        // first moments after it opened, while Windows is
                        // still handing over the focus.
                        let fresh = SHOWN_AT.lock().ok().and_then(|t| *t).is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                        if !fresh {
                            let _ = handle.emit_to(LABEL, CLOSE_EVENT, false);
                        }
                    }
                });
            }
            Err(e) => log::write(&format!("launcher: the window can't be made: {e}")),
        }
        MAKING.store(false, Ordering::SeqCst);
    });
}

/// The page has loaded: open it if that was asked for in the meantime.
pub fn page_ready(app: &AppHandle) {
    let pending = PENDING.lock().ok().and_then(|mut p| p.take());
    if let Some(origin) = pending {
        if let Some(w) = app.get_webview_window(LABEL) {
            show(app, &w, origin);
        }
    }
}

/// The hotkey or the dock's button: open the box, or close it when open.
/// `origin` is a point on the screen (physical pixels) to grow from.
pub fn toggle(app: &AppHandle, origin: Option<(f64, f64)>) {
    toggle_with(app, origin, None);
}

/// Like `toggle`, opening with `text` already typed ("c " for the
/// clipboard history's own hotkey).
pub fn toggle_with(app: &AppHandle, origin: Option<(f64, f64)>, text: Option<&'static str>) {
    if !settings().enabled {
        return;
    }
    if let Ok(mut t) = START_TEXT.lock() {
        *t = text;
    }
    match app.get_webview_window(LABEL) {
        Some(w) if w.is_visible().unwrap_or(false) => {
            let _ = app.emit_to(LABEL, CLOSE_EVENT, true);
        }
        Some(w) => show(app, &w, origin),
        None => {
            if let Ok(mut p) = PENDING.lock() {
                *p = Some(origin);
            }
            make_window(app);
        }
    }
}

fn show(app: &AppHandle, w: &WebviewWindow, origin: Option<(f64, f64)>) {
    remember_foreground(w);
    refresh_apps(app, false);
    // On the screen with the pointer, in the upper part of it.
    let cursor = app.cursor_position().ok();
    let monitors = w.available_monitors().unwrap_or_default();
    let monitor = cursor
        .and_then(|c| {
            monitors.iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                c.x >= p.x as f64 && c.y >= p.y as f64 && c.x < (p.x + s.width as i32) as f64 && c.y < (p.y + s.height as i32) as f64
            })
        })
        .cloned()
        .or_else(|| w.primary_monitor().ok().flatten());
    let mut from = None;
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let (mp, ms) = (m.position(), m.size());
        let width = (WIDTH * scale).round();
        let height = (HEIGHT * scale).round();
        let x = mp.x as f64 + (ms.width as f64 - width) / 2.0;
        let y = mp.y as f64 + ms.height as f64 * TOP;
        let _ = w.set_size(PhysicalSize::new(width as u32, height as u32));
        let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
        from = origin.map(|(ox, oy)| ((ox - x) / scale, (oy - y) / scale));
    }
    if let Ok(mut t) = SHOWN_AT.lock() {
        *t = Some(Instant::now());
    }
    let text = START_TEXT.lock().ok().and_then(|mut t| t.take());
    let _ = app.emit_to(LABEL, SHOW_EVENT, serde_json::json!({ "from": from.map(|(x, y)| serde_json::json!({ "x": x, "y": y })), "text": text }));
    let _ = w.show();
    let _ = w.set_focus();
    bring_forward(w);
}

/// Hides the box. `restore`: nothing was run, give the focus back to the
/// window that had it.
pub fn hide(app: &AppHandle, restore: bool) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let _ = w.hide();
    if restore {
        restore_foreground();
    }
    let s = settings();
    if !s.keep_ready || !s.enabled {
        let _ = w.destroy();
    }
}

#[cfg(windows)]
fn remember_foreground(w: &WebviewWindow) {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let fg = unsafe { GetForegroundWindow() }.0 as isize;
    let mine = w.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    if fg != mine {
        PREVIOUS.store(fg, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn restore_foreground() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};
    let prev = PREVIOUS.swap(0, Ordering::Relaxed);
    if prev == 0 {
        return;
    }
    let hwnd = HWND(prev as _);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// The hotkey gives this process the right to take the foreground; use it
/// so typing goes straight into the box.
#[cfg(windows)]
fn bring_forward(w: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if let Ok(raw) = w.hwnd() {
        unsafe {
            let _ = SetForegroundWindow(HWND(raw.0 as _));
        }
    }
}

#[cfg(not(windows))]
fn remember_foreground(_w: &WebviewWindow) {}
#[cfg(not(windows))]
fn restore_foreground() {}
#[cfg(not(windows))]
fn bring_forward(_w: &WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_queries_are_encoded() {
        assert_eq!(web_url("google", "çay & simit"), "https://www.google.com/search?q=%C3%A7ay+%26+simit");
        assert!(web_url("duckduckgo", "x").starts_with("https://duckduckgo.com/"));
    }

    #[test]
    fn names_from_paths() {
        assert_eq!(base_name(r"C:\Tools\deploy.ps1"), "deploy");
        assert_eq!(base_name(r"D:\Projects\"), "Projects");
        assert_eq!(base_name("https://www.github.com/x"), "github.com");
    }
}
