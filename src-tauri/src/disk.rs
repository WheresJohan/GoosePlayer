//! Which disk a played file came from.
//!
//! History rows, resume points and their playback sessions are stored under
//! the file's path. Windows can give a path to another disk, so on a disk that
//! `volume::id` can name they are stored under the path plus that name
//! (`source_on`). `|` cannot occur in a Windows path, so the two never mix.
//! Rows from before 0.8.2, network files and links keep the plain path.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;

use crate::resume::ResumeStore;
use crate::{engine::lock, history, paths, settings, volume};

const MARK: &str = "|disk:";

/// A position saved before disks were recorded, with the length of its video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Legacy {
    pub position: f64,
    pub duration: f64,
    /// Nothing has been saved yet for this path on this disk.
    pub only: bool,
}

struct Loaded {
    source: String,
    /// Whether an old row of the path may belong to this disk.
    legacy_ok: bool,
    legacy: Option<Legacy>,
}

/// What this window loaded, by path; the latest load of a path wins.
static LOADED: Mutex<Option<HashMap<String, Loaded>>> = Mutex::new(None);

/// The file that plays now, held open. When its disk goes away this handle
/// stops working for good, also if the disk is back before anybody looks.
static PLAYING: Mutex<Option<(String, Option<String>, File)>> = Mutex::new(None);

/// The disk a path leads to now: the file's, or that of the nearest folder
/// that exists. `None` for links, shares and drives without a lasting name.
pub fn of(path: &str) -> Option<String> {
    let path = path.trim();
    if path.contains("://") || !Path::new(path).is_absolute() {
        return None;
    }
    Path::new(path).ancestors().find_map(volume::id)
}

pub fn source_on(path: &str, disk: Option<&str>) -> String {
    match disk.filter(|disk| !disk.is_empty()) {
        Some(disk) => format!("{}{MARK}{disk}", path.trim()),
        None => path.to_string(),
    }
}

/// The disk named by a stored key; empty when there is none.
pub fn named_in(key: &str) -> &str {
    key.split_once(MARK).map_or("", |(_, disk)| disk)
}

/// The plain path of a source.
pub fn path_in(source: &str) -> &str {
    source.split_once(MARK).map_or(source, |(path, _)| path)
}

/// The keys of one path on any disk: from the first, up to the second.
pub fn key_range(path: &str) -> (String, String) {
    let key = history::source_key(path);
    (format!("{key}|disk:"), format!("{key}|disk;"))
}

/// The disk the library recorded for the tracked folder that holds `path`.
pub fn tracked(settings: &settings::Settings, path: &str) -> Option<String> {
    settings
        .library_sources
        .iter()
        .filter(|source| {
            history::covered_by(path, &history::folder_roots(std::slice::from_ref(*source)))
        })
        .find_map(|source| settings.volume_of(source).map(str::to_string))
}

/// The position an older version saved for the path of `source`.
fn legacy_point(conn: Option<&Connection>, store: &ResumeStore, source: &str) -> Option<Legacy> {
    let path = path_in(source);
    let only = !conn.is_some_and(|conn| history::has_row(conn, source));
    if let Some((position, duration)) = conn.and_then(|conn| history::point_of(conn, path)) {
        return Some(Legacy { position, duration, only });
    }
    // `resume.json`, from before the history database.
    store.entry(path).map(|(position, duration)| Legacy { position, duration, only })
}

/// A load starts: remember the file's disk and what was saved for its path.
/// Returns the source that sessions, history and resume points are kept under.
pub fn begin(path: &str, store: &ResumeStore) -> String {
    finish();
    if crate::links::is_stream_url(path) {
        return path.to_string();
    }
    let disk = of(path);
    let source = source_on(path, disk.as_deref());
    let file = paths::settings_file();
    let tracked = file.exists().then(|| tracked(&settings::load_from(&file), path)).flatten();
    let legacy_ok = tracked.is_none() || disk.is_none() || tracked == disk;
    let conn = history::open_default().ok();
    let legacy = legacy_ok.then(|| legacy_point(conn.as_ref(), store, &source)).flatten();
    lock(&LOADED).get_or_insert_with(HashMap::new).insert(
        history::source_key(path),
        Loaded { source: source.clone(), legacy_ok, legacy },
    );
    if let Ok(open) = File::open(path) {
        *lock(&PLAYING) = Some((history::source_key(path), disk, open));
    }
    source
}

/// Nothing plays: let go of the file.
pub fn finish() {
    *lock(&PLAYING) = None;
}

fn loaded<T>(path: &str, read: impl FnOnce(&Loaded) -> T) -> Option<T> {
    lock(&LOADED).as_ref()?.get(&history::source_key(path)).map(read)
}

/// The source this window's latest load of `path` is kept under.
pub fn playing(path: &str) -> String {
    loaded(path, |file| file.source.clone()).unwrap_or_else(|| path.to_string())
}

pub fn legacy_allowed(path: &str) -> bool {
    loaded(path, |file| file.legacy_ok).unwrap_or(false)
}

/// The source for a path that is about to be opened, or for a listed entry
/// whose disk is known (`Some("")` is an entry without one).
pub fn wanted(path: &str, disk: Option<&str>) -> String {
    match disk {
        Some(disk) => source_on(path, Some(disk)),
        None => source_on(path, of(path).as_deref()),
    }
}

/// The disk of the playing file was removed or replaced since the load.
pub fn lost(path: &str) -> bool {
    let playing = lock(&PLAYING);
    let Some((key, disk, file)) = playing.as_ref() else {
        return false;
    };
    *key == history::source_key(path)
        && (!readable(file) || (disk.is_some() && of(path) != *disk))
}

#[cfg(windows)]
fn readable(file: &File) -> bool {
    use std::os::windows::fs::FileExt;
    // A handle of a removed disk fails at the size already; the read catches
    // a share that stopped answering.
    file.metadata().is_ok_and(|meta| {
        meta.len() == 0 || file.seek_read(&mut [0u8; 16], meta.len().saturating_sub(16)).is_ok()
    })
}

#[cfg(not(windows))]
fn readable(_file: &File) -> bool {
    true
}

/// Whether progress may be saved. After the disk is gone the engine stops and
/// can report the end of the video, and a seek only moves the number; the last
/// position saved before that stays.
pub fn may_save(path: &str, position: f64, duration: f64) -> bool {
    // A share has no name and may answer slowly: ask only when the position
    // would mark the video as finished.
    let finished = duration > 0.0 && position / duration >= 1.0 - history::END_FRACTION;
    let named = lock(&PLAYING).as_ref().is_some_and(|(_, disk, _)| disk.is_some());
    !((finished || named) && lost(path))
}

/// The same video, as far as an old row can tell: its length.
pub fn same_length(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1.0
}

#[derive(serde::Serialize, Debug, PartialEq)]
pub struct LegacyResume {
    pub position: Option<f64>,
    /// The path now has a video of another length than the saved one.
    pub different: bool,
}

/// `asked` is a start from an old Recent entry; otherwise the old position
/// counts only until something was saved for this disk.
pub fn legacy_answer(legacy: Option<Legacy>, duration: f64, asked: bool) -> LegacyResume {
    let Some(old) = legacy.filter(|old| asked || old.only) else {
        return LegacyResume { position: None, different: false };
    };
    if old.duration > 0.0 && !same_length(old.duration, duration) {
        return LegacyResume { position: None, different: asked };
    }
    let unfinished = old.position < duration * (1.0 - history::END_FRACTION);
    LegacyResume { position: unfinished.then_some(old.position), different: false }
}

#[tauri::command]
pub async fn source_disks(paths: Vec<String>) -> Result<Vec<Option<String>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // A queue is mostly one folder.
        let mut folders: HashMap<String, Option<String>> = HashMap::new();
        paths
            .iter()
            .map(|path| {
                let folder = Path::new(path).parent().unwrap_or(Path::new(path));
                let folder = folder.to_string_lossy().to_string();
                folders.entry(folder).or_insert_with(|| of(path)).clone()
            })
            .collect()
    })
    .await
    .map_err(|error| format!("The disk could not be checked: {error}"))
}

#[tauri::command]
pub async fn source_lost(path: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || lost(&path))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn legacy_resume(path: String, duration: f64, asked: bool) -> LegacyResume {
    legacy_answer(loaded(&path, |file| file.legacy).flatten(), duration, asked)
}
