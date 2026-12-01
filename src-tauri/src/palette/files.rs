//! File search for the launcher: Desktop, Downloads, the folders the user
//! adds, and Windows' list of recently opened files.
//!
//! Each folder is walked once into a compact in-memory list (names folded
//! for matching, parent folders shared), the first time the launcher needs
//! it. Then Windows tells us about changes (`ReadDirectoryChangesW`, one
//! blocked thread per folder, no polling) and a changed folder is walked
//! again the next time the launcher searches, in the background.
//!
//! Hidden and system folders and the usual heavy ones (node_modules,
//! .git, target…) are skipped, and the whole index stops at `MAX_ENTRIES`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use super::fuzzy;

const MAX_ENTRIES: usize = 150_000;
const MAX_DEPTH: usize = 10;
const SKIP: [&str; 11] = [
    "node_modules",
    "target",
    "__pycache__",
    "$recycle.bin",
    "system volume information",
    "appdata",
    "bin",
    "obj",
    "venv",
    ".venv",
    "dist",
];

/// A folder to search. `recent`: Windows' Recent folder, whose shortcuts
/// stand for the files themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub path: PathBuf,
    pub recent: bool,
}

struct Entry {
    name: String,
    folded: String,
    dir: u32,
    is_dir: bool,
    root: u16,
}

#[derive(Default)]
struct Index {
    roots: Vec<Root>,
    dirty: Vec<bool>,
    dirs: Vec<String>,
    entries: Vec<Entry>,
}

static INDEX: OnceLock<Mutex<Index>> = OnceLock::new();
static SCANNING: AtomicBool = AtomicBool::new(false);
static WATCHED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn index() -> &'static Mutex<Index> {
    INDEX.get_or_init(|| Mutex::new(Index::default()))
}

/// Sets the folders to search. New ones are walked on the next search.
pub fn configure(roots: Vec<Root>) {
    let Ok(mut ix) = index().lock() else { return };
    if ix.roots == roots {
        return;
    }
    ix.dirty = vec![true; roots.len()];
    ix.roots = roots.clone();
    ix.entries.clear();
    ix.dirs.clear();
    drop(ix);
    for r in roots.iter().filter(|r| !r.recent) {
        watch(&r.path);
    }
}

/// Walks the folders that changed, on a thread of its own.
pub fn refresh() {
    let todo: Vec<(usize, Root)> = match index().lock() {
        Ok(ix) => ix.roots.iter().enumerate().filter(|(i, _)| ix.dirty.get(*i).copied().unwrap_or(false)).map(|(i, r)| (i, r.clone())).collect(),
        Err(_) => return,
    };
    if todo.is_empty() || SCANNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        for (i, root) in todo {
            if let Ok(mut ix) = index().lock() {
                if let Some(d) = ix.dirty.get_mut(i) {
                    *d = false;
                }
            }
            let mut found: Vec<(String, PathBuf, bool)> = Vec::new();
            if root.recent {
                recent(&root.path, &mut found);
            } else {
                walk(&root.path, 0, &mut found);
            }
            let Ok(mut ix) = index().lock() else { break };
            if ix.roots.get(i) != Some(&root) {
                continue; // the folders changed meanwhile
            }
            let Index { entries, dirs, .. } = &mut *ix;
            entries.retain(|e| e.root as usize != i);
            let room = MAX_ENTRIES.saturating_sub(entries.len());
            let mut last_dir: Option<(PathBuf, u32)> = None;
            for (name, parent, is_dir) in found.into_iter().take(room) {
                let dir = match &last_dir {
                    Some((p, id)) if *p == parent => *id,
                    _ => {
                        dirs.push(parent.to_string_lossy().to_string());
                        let id = (dirs.len() - 1) as u32;
                        last_dir = Some((parent, id));
                        id
                    }
                };
                entries.push(Entry { folded: fuzzy::fold(&name), name, dir, is_dir, root: i as u16 });
            }
        }
        SCANNING.store(false, Ordering::SeqCst);
        crate::log::write(&format!("launcher: {} files and folders indexed", count()));
    });
}

fn skip_dir(name: &str, path: &Path) -> bool {
    let lower = name.to_lowercase();
    name.starts_with('.') || name.starts_with('$') || SKIP.contains(&lower.as_str()) || hidden(path)
}

#[cfg(windows)]
fn hidden(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    // Hidden or system.
    std::fs::symlink_metadata(path).map(|m| m.file_attributes() & 0x6 != 0).unwrap_or(true)
}

#[cfg(not(windows))]
fn hidden(_path: &Path) -> bool {
    false
}

/// Files and folders under `dir`, as (name, parent, is folder). Folder
/// links (junctions) are listed but not entered.
fn walk(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf, bool)>) {
    if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut subdirs = Vec::new();
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if kind.is_dir() {
            if skip_dir(&name, &path) {
                continue;
            }
            out.push((name, dir.to_path_buf(), true));
            subdirs.push(path);
        } else {
            if name.starts_with('~') || name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db") {
                continue;
            }
            out.push((name, dir.to_path_buf(), false));
        }
        if out.len() >= MAX_ENTRIES {
            return;
        }
    }
    for sub in subdirs {
        walk(&sub, depth + 1, out);
    }
}

/// Windows' Recent folder: shortcuts named after the files they open.
fn recent(dir: &Path, out: &mut Vec<(String, PathBuf, bool)>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<(std::time::SystemTime, String)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.to_lowercase().ends_with(".lnk").then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), name))
        })
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.0));
    for (_, name) in items.into_iter().take(300) {
        out.push((name, dir.to_path_buf(), false));
    }
}

/// A match.
pub struct Found {
    pub path: String,
    /// The name shown ("report.pdf"; shortcuts without ".lnk").
    pub name: String,
    pub folder: String,
    pub is_dir: bool,
    pub recent: bool,
    pub score: i32,
}

/// The best `limit` matches for `q` (folded).
pub fn search(q: &str, limit: usize) -> Vec<Found> {
    let Ok(ix) = index().lock() else { return Vec::new() };
    let n = q.chars().count();
    let mut best: Vec<(i32, usize)> = Vec::new();
    for (i, e) in ix.entries.iter().enumerate() {
        let Some(mut s) = fuzzy::score(q, &e.name, &e.folded) else { continue };
        if (n <= 2 && s < 700) || (n <= 4 && s < 400) {
            continue;
        }
        let recent = ix.roots.get(e.root as usize).is_some_and(|r| r.recent);
        if recent {
            s += 40;
        }
        if e.is_dir {
            s += 10;
        }
        best.push((s, i));
    }
    best.sort_by_key(|b| std::cmp::Reverse(b.0));
    let mut seen = HashSet::new();
    best.into_iter()
        .filter_map(|(score, i)| {
            let e = &ix.entries[i];
            let folder = ix.dirs.get(e.dir as usize).cloned().unwrap_or_default();
            let recent = ix.roots.get(e.root as usize).is_some_and(|r| r.recent);
            let path = Path::new(&folder).join(&e.name).to_string_lossy().to_string();
            let name = if recent || e.name.to_lowercase().ends_with(".lnk") { e.name[..e.name.len() - 4].to_string() } else { e.name.clone() };
            // A recent file that is also in an indexed folder shows once.
            seen.insert(name.to_lowercase()).then_some(Found { path, name, folder, is_dir: e.is_dir, recent, score })
        })
        .take(limit)
        .collect()
}

/// How many things are indexed, for the log.
pub fn count() -> usize {
    index().lock().map(|ix| ix.entries.len()).unwrap_or(0)
}

/// Marks the root holding `path` as changed.
fn mark_dirty(path: &Path) {
    if let Ok(mut ix) = index().lock() {
        let hits: Vec<usize> = ix.roots.iter().enumerate().filter(|(_, r)| r.path == path).map(|(i, _)| i).collect();
        for i in hits {
            if let Some(d) = ix.dirty.get_mut(i) {
                *d = true;
            }
        }
    }
}

/// Listens for changes under `path`, once per folder for the app's life.
fn watch(path: &Path) {
    let Ok(mut w) = WATCHED.lock() else { return };
    let set = w.get_or_insert_with(HashSet::new);
    if !set.insert(path.to_path_buf()) {
        return;
    }
    let path = path.to_path_buf();
    std::thread::Builder::new().name("file-watch".into()).spawn(move || watch_loop(&path)).ok();
}

#[cfg(windows)]
fn watch_loop(path: &Path) {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let Ok(handle) = (unsafe {
        CreateFileW(
            &HSTRING::from(path.as_os_str()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }) else {
        return;
    };
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let mut returned = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                Some(&mut returned),
                None,
                None,
            )
        };
        if ok.is_err() {
            break;
        }
        mark_dirty(path);
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
}

#[cfg(not(windows))]
fn watch_loop(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_and_finds() {
        let dir = std::env::temp_dir().join(format!("dd-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Projects/dock/node_modules/x")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("Projects/Yıllık Rapor.pdf"), b"").unwrap();
        std::fs::write(dir.join("Projects/dock/main.rs"), b"").unwrap();
        std::fs::write(dir.join("Projects/dock/node_modules/x/index.js"), b"").unwrap();
        configure(vec![Root { path: dir.clone(), recent: false }]);
        refresh();
        while SCANNING.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let names = |q: &str| search(&fuzzy::fold(q), 10).into_iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names("yillik"), vec!["Yıllık Rapor.pdf"]);
        assert_eq!(names("main.rs"), vec!["main.rs"]);
        assert!(names("index").is_empty(), "node_modules is skipped");
        assert_eq!(names("dock"), vec!["dock"]);
        assert_eq!(count(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
