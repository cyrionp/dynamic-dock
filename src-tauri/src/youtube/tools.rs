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
    if legacy() {
        cmd.arg("--legacy-server-connect");
    }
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
        for f in ["yt-dlp.exe", "deno.exe", "yt-dlp.stamp", "legacy-tls", "deno.zip", "yt-dlp.exe.part"] {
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

/* ---------------- old TLS servers ---------------- */

// Some antivirus programs (Trend Micro, for one) and company proxies look
// into HTTPS traffic through a proxy that still uses TLS renegotiation,
// which Python's OpenSSL refuses (UNSAFE_LEGACY_RENEGOTIATION_DISABLED).
// When yt-dlp says so, it is run with --legacy-server-connect from then on
// (remembered in a small marker file next to it).

fn legacy_marker() -> Option<PathBuf> {
    dir().map(|d| d.join("legacy-tls"))
}

fn legacy() -> bool {
    legacy_marker().is_some_and(|p| p.is_file())
}

fn needs_legacy(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    text.contains("UNSAFE_LEGACY_RENEGOTIATION_DISABLED") || text.contains("--legacy-server-connect")
}

/// True when this is the first time the error showed up: retry then.
fn switch_to_legacy(stderr: &[u8]) -> bool {
    if legacy() || !needs_legacy(stderr) {
        return false;
    }
    crate::log::write("youtube: the connection needs legacy TLS renegotiation (an antivirus or proxy looks into HTTPS); using --legacy-server-connect");
    legacy_marker().is_some_and(|p| std::fs::write(p, b"").is_ok())
}

/// yt-dlp with the JavaScript runtime and, when needed, old TLS allowed.
fn ytdlp_command(exe: &Path) -> Command {
    let mut cmd = hidden(Command::new(exe));
    cmd.arg("--js-runtimes").arg(format!("deno:{}", deno().unwrap_or_default().display()));
    if legacy() {
        cmd.arg("--legacy-server-connect");
    }
    cmd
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
pub fn resolve(url: &str) -> Result<Resolved, String> {
    let exe = ytdlp().filter(|p| p.is_file()).ok_or("yt-dlp isn't installed")?;
    let mut cmd = ytdlp_command(&exe);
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
    if !out.status.success() && switch_to_legacy(&out.stderr) {
        return resolve(url);
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or(err.lines().last().unwrap_or("")).trim();
        return Err(line.trim_start_matches("ERROR:").trim().chars().take(300).collect());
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

/// The last resort when Windows' player can't stream a video: yt-dlp
/// downloads the sound into a cache folder (only one file is kept) and it
/// plays from there.
pub fn download_audio(id: &str) -> Result<PathBuf, String> {
    let exe = ytdlp().filter(|p| p.is_file()).ok_or("yt-dlp isn't installed")?;
    let dir = cache_dir().ok_or("No LOCALAPPDATA folder")?;
    clear_cache();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut cmd = ytdlp_command(&exe);
    cmd.args(["--no-playlist", "--no-warnings", "--no-progress", "--no-part", "-f", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio", "-P"])
        .arg(&dir)
        .args(["-o", "%(id)s.%(ext)s", "-O", "after_move:filepath", "--no-simulate", "--"])
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = cmd.spawn().map_err(|e| format!("yt-dlp: {e}"))?;
    let out = wait_with_timeout(child, Duration::from_secs(15 * 60))?;
    if !out.status.success() && switch_to_legacy(&out.stderr) {
        return download_audio(id);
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
    fn spots_the_legacy_tls_error() {
        assert!(needs_legacy(b"ERROR: [youtube] x: Unable to download API page: [SSL: UNSAFE_LEGACY_RENEGOTIATION_DISABLED] unsafe legacy renegotiation disabled (_ssl.c:1000) (caused by ...); Try using --legacy-server-connect"));
        assert!(!needs_legacy(b"ERROR: [youtube] x: Video unavailable"));
    }

    #[test]
    fn finds_a_hash_in_any_layout() {
        let h = "a".repeat(64);
        assert_eq!(first_sha256(&format!("{h}  deno.zip")).as_deref(), Some(h.as_str()));
        assert_eq!(first_sha256(&format!("Algorithm Hash Path\n--------- ----\nSHA256 {}  C:\\deno.zip", h.to_uppercase())).as_deref(), Some(h.as_str()));
        assert_eq!(first_sha256("no hash here"), None);
    }
}
