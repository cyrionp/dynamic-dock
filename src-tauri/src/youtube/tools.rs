//! yt-dlp and Deno: fetched from their official GitHub releases the first
//! time the user turns YouTube audio on (never shipped in the installer),
//! checked against the published SHA-256 sums, kept in
//! `%LOCALAPPDATA%\DynamicDock\tools` and updated once a day at most.
//!
//! yt-dlp reads a video page and gives back the address of its audio
//! stream; since late 2025 it needs a JavaScript runtime (Deno) to solve
//! YouTube's challenges. Both only run for the second or two a link takes
//! to resolve, then exit: nothing stays in memory.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const YTDLP_SUMS: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const DENO_SUM: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum";

/// How often yt-dlp is asked to update itself (YouTube changes often).
const UPDATE_EVERY: Duration = Duration::from_secs(24 * 3600);
/// A link that takes longer than this to resolve is given up on.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(45);

pub fn dir() -> Option<PathBuf> {
    crate::log::dir().map(|d| d.join("tools"))
}

fn ytdlp() -> Option<PathBuf> {
    dir().map(|d| d.join("yt-dlp.exe"))
}

fn deno() -> Option<PathBuf> {
    dir().map(|d| d.join("deno.exe"))
}

/// Both programs are on disk.
pub fn installed() -> bool {
    ytdlp().is_some_and(|p| p.is_file()) && deno().is_some_and(|p| p.is_file())
}

/// Downloads whatever is missing. `progress(step, percent)` is called as
/// it goes: step is "ytdlp" or "deno".
pub fn install(progress: &dyn Fn(&str, u8)) -> Result<(), String> {
    let dir = dir().ok_or("No LOCALAPPDATA folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if !ytdlp().is_some_and(|p| p.is_file()) {
        let sums = fetch_text(YTDLP_SUMS)?;
        let want = sums
            .lines()
            .find_map(|l| {
                let (hash, name) = l.split_once(char::is_whitespace)?;
                (name.trim().trim_start_matches('*') == "yt-dlp.exe").then(|| hash.to_lowercase())
            })
            .ok_or("yt-dlp's checksum list has no yt-dlp.exe")?;
        let tmp = dir.join("yt-dlp.exe.part");
        download(YTDLP_URL, &tmp, &want, &|p| progress("ytdlp", p))?;
        std::fs::rename(&tmp, dir.join("yt-dlp.exe")).map_err(|e| e.to_string())?;
        touch_update_stamp();
    }
    if !deno().is_some_and(|p| p.is_file()) {
        let sum = fetch_text(DENO_SUM)?;
        let want = first_sha256(&sum).ok_or("Deno's checksum file has no hash")?;
        let zip = dir.join("deno.zip");
        download(DENO_URL, &zip, &want, &|p| progress("deno", p))?;
        // Windows 10 1803+ ships bsdtar, which unpacks zip files: no zip
        // library has to be built into the dock for this one file.
        let out = hidden(Command::new(system32("tar.exe")))
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(&dir)
            .output()
            .map_err(|e| format!("tar: {e}"))?;
        let _ = std::fs::remove_file(&zip);
        if !out.status.success() || !dir.join("deno.exe").is_file() {
            return Err(format!("Couldn't unpack Deno: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
    }
    Ok(())
}

/// Lets yt-dlp update itself when the last check is a day old (or
/// `force`). Returns true when it changed.
pub fn update(force: bool) -> bool {
    let Some(exe) = ytdlp().filter(|p| p.is_file()) else { return false };
    if !force && !update_due() {
        return false;
    }
    touch_update_stamp();
    let mut cmd = hidden(Command::new(&exe));
    quirk_args(&mut cmd);
    let Ok(out) = cmd.args(["-U", "--update-to", "stable"]).output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    crate::log::write(&format!("youtube: yt-dlp update: {}", text.lines().last().unwrap_or("").trim()));
    text.contains("Updated yt-dlp to")
}

pub fn version() -> String {
    ytdlp()
        .filter(|p| p.is_file())
        .and_then(|exe| hidden(Command::new(exe)).arg("--version").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Removes both programs (Settings → "Remove the helpers").
pub fn uninstall() {
    if let Some(d) = dir() {
        for f in ["yt-dlp.exe", "deno.exe", "yt-dlp.stamp", "legacy-tls", "system-certs", "deno.zip", "yt-dlp.exe.part"] {
            let _ = std::fs::remove_file(d.join(f));
        }
    }
}

fn stamp() -> Option<PathBuf> {
    dir().map(|d| d.join("yt-dlp.stamp"))
}

fn touch_update_stamp() {
    if let Some(p) = stamp() {
        let _ = std::fs::write(p, b"");
    }
}

fn update_due() -> bool {
    stamp()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map_or(true, |age| age >= UPDATE_EVERY)
}

/* ---------------- HTTPS scanning (antivirus, company proxies) ---------------- */

// Some antivirus programs (Trend Micro, for one) and company proxies look
// into HTTPS traffic: they answer with their own certificate, signed by a
// root they add to Windows' certificate store, and sometimes still use TLS
// renegotiation. yt-dlp ships its own list of roots (certifi) and Python's
// OpenSSL refuses renegotiation, so it fails where browsers work. When
// yt-dlp reports one of these errors, it is run from then on with
//
// - `--compat-options no-certifi`: trust Windows' own certificate store
//   (certificates are still checked, against the roots Windows trusts);
// - `--legacy-server-connect`: allow the old renegotiation.
//
// Each is remembered in a small marker file next to yt-dlp.

#[derive(Clone, Copy)]
enum Quirk {
    LegacyTls,
    SystemCerts,
}

impl Quirk {
    const ALL: [Quirk; 2] = [Quirk::LegacyTls, Quirk::SystemCerts];

    fn marker(self) -> Option<PathBuf> {
        let name = match self {
            Quirk::LegacyTls => "legacy-tls",
            Quirk::SystemCerts => "system-certs",
        };
        dir().map(|d| d.join(name))
    }

    fn on(self) -> bool {
        self.marker().is_some_and(|p| p.is_file())
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Quirk::LegacyTls => &["--legacy-server-connect"],
            Quirk::SystemCerts => &["--compat-options", "no-certifi"],
        }
    }

    fn spotted(self, stderr: &str) -> bool {
        match self {
            Quirk::LegacyTls => stderr.contains("UNSAFE_LEGACY_RENEGOTIATION_DISABLED") || stderr.contains("--legacy-server-connect"),
            Quirk::SystemCerts => stderr.contains("CERTIFICATE_VERIFY_FAILED") && stderr.contains("unable to get local issuer certificate"),
        }
    }
}

/// True when the error asks for a setting that wasn't on yet: retry then.
fn adapt_to(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    let mut changed = false;
    for q in Quirk::ALL {
        if !q.on() && q.spotted(&text) {
            crate::log::write(&format!("youtube: HTTPS is being scanned (antivirus or proxy); yt-dlp now runs with {}", q.args().join(" ")));
            changed |= q.marker().is_some_and(|p| std::fs::write(p, b"").is_ok());
        }
    }
    changed
}

fn quirk_args(cmd: &mut Command) {
    for q in Quirk::ALL {
        if q.on() {
            cmd.args(q.args());
        }
    }
}

/// yt-dlp with the JavaScript runtime and whatever the network needs.
fn ytdlp_command(exe: &Path) -> Command {
    let mut cmd = hidden(Command::new(exe));
    cmd.arg("--js-runtimes").arg(format!("deno:{}", deno().unwrap_or_default().display()));
    quirk_args(&mut cmd);
    cmd
}

/* ---------------- YouTube's bot check ---------------- */

/// YouTube sometimes asks requests without a sign-in to "confirm you're
/// not a bot", even from home connections. The worker climbs a ladder:
/// plain, after a yt-dlp update, other player clients over IPv4, and last
/// (when the user allows it) with a signed-in session's cookies.
#[derive(Clone, Debug, Default)]
pub struct Attempt {
    /// Ask with other player clients, over IPv4.
    pub other_clients: bool,
    /// A cookies.txt file (Netscape format).
    pub cookies: Option<PathBuf>,
    /// A browser yt-dlp reads cookies from itself ("firefox").
    pub browser: Option<String>,
}

impl Attempt {
    fn apply(&self, cmd: &mut Command) {
        if self.other_clients {
            // Clients YouTube challenges less often; IPv6 ranges are
            // judged as a whole and get flagged more.
            cmd.args(["--extractor-args", "youtube:player_client=tv,web_safari,mweb", "--force-ipv4"]);
        }
        if let Some(f) = &self.cookies {
            cmd.arg("--cookies").arg(f);
        }
        if let Some(b) = &self.browser {
            cmd.args(["--cookies-from-browser", b]);
        }
    }
}

/// yt-dlp's error for YouTube's bot check.
pub fn is_bot_check(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("confirm you") && e.contains("bot")
}

/* ---------------- resolving a link ---------------- */

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Chapter {
    pub title: String,
    pub start_ms: u64,
}

/// What yt-dlp found for a link.
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration_ms: u64,
    pub chapters: Vec<Chapter>,
    /// The audio stream itself (expires after a few hours).
    pub stream: String,
    pub live: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    id: String,
    title: String,
    channel: Option<String>,
    uploader: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    url: Option<String>,
    chapters: Option<Vec<InfoChapter>>,
    is_live: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct InfoChapter {
    title: String,
    start_time: f64,
}

/// Asks yt-dlp for the best audio-only stream of `url`. AAC (m4a) first:
/// Windows plays it without any extra codec; Opus/WebM is the fallback.
pub fn resolve(url: &str, attempt: &Attempt) -> Result<Resolved, String> {
    let exe = ytdlp().filter(|p| p.is_file()).ok_or("yt-dlp isn't installed")?;
    let mut cmd = ytdlp_command(&exe);
    attempt.apply(&mut cmd);
    cmd.args([
        "-J",
        "--no-playlist",
        "--no-warnings",
        "--no-progress",
        "-f",
        "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio/best",
        "--",
        url,
    ])
    .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = cmd.spawn().map_err(|e| format!("yt-dlp: {e}"))?;
    let out = wait_with_timeout(child, RESOLVE_TIMEOUT)?;
    if !out.status.success() && adapt_to(&out.stderr) {
        return resolve(url, attempt);
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or(err.lines().last().unwrap_or("")).trim();
        return Err(line.trim_start_matches("ERROR:").trim().chars().take(2000).collect());
    }
    let info: Info = serde_json::from_slice(&out.stdout).map_err(|e| format!("yt-dlp's answer: {e}"))?;
    let stream = info.url.filter(|u| u.starts_with("http")).ok_or("No audio stream found")?;
    Ok(Resolved {
        id: info.id,
        title: info.title,
        channel: info.channel.or(info.uploader).unwrap_or_default(),
        thumbnail: info.thumbnail.unwrap_or_default(),
        duration_ms: info.duration.map(|d| (d * 1000.0) as u64).unwrap_or(0),
        chapters: info
            .chapters
            .unwrap_or_default()
            .into_iter()
            .map(|c| Chapter { title: c.title, start_ms: (c.start_time * 1000.0) as u64 })
            .collect(),
        stream,
        live: info.is_live.unwrap_or(false),
    })
}

/* ---------------- searching and playlists ---------------- */

/// A video in search results or a playlist.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration_ms: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FlatList {
    entries: Vec<FlatEntry>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FlatEntry {
    id: String,
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    duration: Option<f64>,
    live_status: Option<String>,
}

/// Lists without opening each video (`--flat-playlist`): a search
/// (`ytsearchN:words`) or a playlist link. Live streams and private or
/// deleted entries are left out.
fn flat(target: &str, limit: usize, attempt: &Attempt) -> Result<Vec<Video>, String> {
    let exe = ytdlp().filter(|p| p.is_file()).ok_or("yt-dlp isn't installed")?;
    let mut cmd = ytdlp_command(&exe);
    attempt.apply(&mut cmd);
    cmd.args(["-J", "--flat-playlist", "--no-warnings", "--playlist-end"])
        .arg(limit.to_string())
        .arg("--")
        .arg(target)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = cmd.spawn().map_err(|e| format!("yt-dlp: {e}"))?;
    let out = wait_with_timeout(child, RESOLVE_TIMEOUT)?;
    if !out.status.success() && adapt_to(&out.stderr) {
        return flat(target, limit, attempt);
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or(err.lines().last().unwrap_or("")).trim();
        return Err(line.trim_start_matches("ERROR:").trim().chars().take(2000).collect());
    }
    let list: FlatList = serde_json::from_slice(&out.stdout).map_err(|e| format!("yt-dlp's answer: {e}"))?;
    Ok(list
        .entries
        .into_iter()
        .filter(|e| e.id.len() == 11 && e.live_status.as_deref() != Some("is_live"))
        .filter(|e| !matches!(e.title.as_deref(), Some("[Private video]" | "[Deleted video]")))
        .map(|e| Video {
            thumbnail: format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", e.id),
            title: e.title.unwrap_or_default(),
            channel: e.channel.or(e.uploader).unwrap_or_default(),
            duration_ms: e.duration.map(|d| (d * 1000.0) as u64).unwrap_or(0),
            id: e.id,
        })
        .collect())
}

/// Searches YouTube: no API key, yt-dlp reads the results page.
pub fn search(words: &str, attempt: &Attempt) -> Result<Vec<Video>, String> {
    // Words starting with "-" would read as options; the `--` keeps them
    // apart anyway, and the prefix makes it a search.
    flat(&format!("ytsearch15:{}", words.trim()), 15, attempt)
}

/// The videos of a playlist link, at most 200.
pub fn playlist(url: &str, attempt: &Attempt) -> Result<Vec<Video>, String> {
    flat(url, 200, attempt)
}

/// The last resort when Windows' player can't stream a video: yt-dlp
/// downloads the sound into a cache folder (only one file is kept) and it
/// plays from there.
pub fn download_audio(id: &str, attempt: &Attempt) -> Result<PathBuf, String> {
    let exe = ytdlp().filter(|p| p.is_file()).ok_or("yt-dlp isn't installed")?;
    let dir = cache_dir().ok_or("No LOCALAPPDATA folder")?;
    clear_cache();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut cmd = ytdlp_command(&exe);
    attempt.apply(&mut cmd);
    cmd.args(["--no-playlist", "--no-warnings", "--no-progress", "--no-part", "-f", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio", "-P"])
        .arg(&dir)
        .args(["-o", "%(id)s.%(ext)s", "-O", "after_move:filepath", "--no-simulate", "--"])
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = cmd.spawn().map_err(|e| format!("yt-dlp: {e}"))?;
    let out = wait_with_timeout(child, Duration::from_secs(15 * 60))?;
    if !out.status.success() && adapt_to(&out.stderr) {
        return download_audio(id, attempt);
    }
    let path = String::from_utf8_lossy(&out.stdout).lines().map(str::trim).rfind(|l| !l.is_empty()).map(PathBuf::from);
    match path {
        Some(p) if out.status.success() && p.is_file() => Ok(p),
        _ => Err("The sound couldn't be downloaded".into()),
    }
}

fn cache_dir() -> Option<PathBuf> {
    crate::log::dir().map(|d| d.join("youtube-cache"))
}

/// Deletes the downloaded sound (on stop and before the next download).
pub fn clear_cache() {
    if let Some(entries) = cache_dir().and_then(|d| std::fs::read_dir(d).ok()) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Reads the child's output while waiting, so a full pipe never stalls it.
fn wait_with_timeout(mut child: std::process::Child, limit: Duration) -> Result<std::process::Output, String> {
    use std::io::Read;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_end(&mut v);
        }
        v
    });
    let err_reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(s) = stderr.as_mut() {
            let _ = s.read_to_end(&mut v);
        }
        v
    });
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if started.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("YouTube took too long to answer".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    };
    Ok(std::process::Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}

/* ---------------- helpers ---------------- */

fn hidden(mut cmd: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn system32(exe: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32").join(exe))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(exe))
}

fn first_sha256(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .find(|w| w.len() == 64)
        .map(|w| w.to_lowercase())
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("DynamicDock/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

fn fetch_text(url: &str) -> Result<String, String> {
    tauri::async_runtime::block_on(async {
        let r = client()?.get(url).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("{url}: HTTP {}", r.status()));
        }
        r.text().await.map_err(|e| e.to_string())
    })
}

/// Streams `url` into `path`, checking its SHA-256 on the way.
fn download(url: &str, path: &Path, sha256: &str, progress: &dyn Fn(u8)) -> Result<(), String> {
    let result = tauri::async_runtime::block_on(async {
        let mut r = client()?.get(url).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("Download failed: HTTP {}", r.status()));
        }
        let total = r.content_length().unwrap_or(0);
        let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut got = 0u64;
        let mut last = 255u8;
        while let Some(chunk) = r.chunk().await.map_err(|e| e.to_string())? {
            hasher.update(&chunk);
            file.write_all(&chunk).map_err(|e| e.to_string())?;
            got += chunk.len() as u64;
            if let Some(p) = (got * 100).checked_div(total) {
                let p = p.min(100) as u8;
                if p != last {
                    last = p;
                    progress(p);
                }
            }
        }
        file.flush().map_err(|e| e.to_string())?;
        let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if hash != sha256 {
            return Err("The download doesn't match its checksum".into());
        }
        Ok(())
    });
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_the_bot_check() {
        assert!(is_bot_check("[youtube] YS3z9gSDwmc: Sign in to confirm you're not a bot. Use --cookies-from-browser or --cookies for the authentication."));
        assert!(is_bot_check("Sign in to confirm you’re not a bot"));
        assert!(!is_bot_check("[youtube] x: Video unavailable"));
    }

    #[test]
    fn spots_https_scanning_errors() {
        let legacy = "ERROR: [youtube] x: Unable to download API page: [SSL: UNSAFE_LEGACY_RENEGOTIATION_DISABLED] unsafe legacy renegotiation disabled (_ssl.c:1000); Try using --legacy-server-connect";
        let cert = "ERROR: [youtube] x: Unable to download API page: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: unable to get local issuer certificate (_ssl.c:1085)";
        assert!(Quirk::LegacyTls.spotted(legacy) && !Quirk::SystemCerts.spotted(legacy));
        assert!(Quirk::SystemCerts.spotted(cert) && !Quirk::LegacyTls.spotted(cert));
        assert!(!Quirk::SystemCerts.spotted("ERROR: [youtube] x: Video unavailable"));
    }

    #[test]
    fn finds_a_hash_in_any_layout() {
        let h = "a".repeat(64);
        assert_eq!(first_sha256(&format!("{h}  deno.zip")).as_deref(), Some(h.as_str()));
        assert_eq!(first_sha256(&format!("Algorithm Hash Path\n--------- ----\nSHA256 {}  C:\\deno.zip", h.to_uppercase())).as_deref(), Some(h.as_str()));
        assert_eq!(first_sha256("no hash here"), None);
    }
}
