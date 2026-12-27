#[cfg(test)]
mod acl_check;
#[cfg(test)]
mod version_check;
mod volume;
mod browse;
mod dlna;
mod engine;
mod export;
mod file_lock;
mod guard;
mod history;
mod hook;
mod instance;
mod jump_list;
mod keys;
mod library;
mod library_scan;
mod linktype;
mod links;
mod load_order;
mod completion;
mod media_sessions;
mod mpv_guard;
mod ocr;
mod paths;
mod disk;
mod picture_subs;
mod recent_hidden;
mod resume;
mod screenshot;
mod settings;
mod secrets;
mod opensubtitles;
mod sleep;
mod smtc;
mod stats;
mod streams;
mod sync;
mod thumbs;
mod timing;
mod tmdb;
mod update;
mod upscale;
mod windowing;
mod youtube;
mod ytdlp;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, State};
use tauri_plugin_libmpv::MpvExt;

use engine::{lock, set_ambient_glow, set_upscale_preset, WindowInfo};
use resume::ResumeStore;
use settings::Settings;
use tauri_plugin_updater::UpdaterExt;

pub use guard::enforce_debug_port_guard as guard_debug_port;
pub use guard::test_run_only as guard_test_run_only;

/// H3: hand the process arguments to the one hook dispatcher. `None` means
/// "not a hook, start the app".
pub fn run_hook(args: &[String]) -> Option<i32> {
    hook::run(args, guard::is_test_run(), &paths::data_dir())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    settings: settings::Settings,
    args: Vec<String>,
    version: String,
    data_dir: String,
    screenshot_dir: String,
}

#[tauri::command]
fn bootstrap(app: AppHandle, state: State<'_, Mutex<Settings>>) -> Bootstrap {
    let settings = {
        let guard = lock(&state);
        guard.clone()
    };
    let args = instance::bootstrap_args(&settings);
    Bootstrap {
        args,
        version: app.package_info().version.to_string(),
        data_dir: paths::data_dir().to_string_lossy().to_string(),
        screenshot_dir: paths::resolve_screenshot_dir(&settings.screenshot_dir)
            .to_string_lossy()
            .to_string(),
        settings,
    }
}

#[tauri::command]
fn get_settings(state: State<'_, Mutex<Settings>>) -> settings::Settings {
    lock(&state).clone()
}

/// H6/G4/J2/H7: fields that Rust's own commands write and that a stale page
/// snapshot must never replace. The page owns the ordinary preferences; these
/// come from the latest backend state held under the settings lock.
fn settings_with_current_native_fields(mut settings: Settings, current: &Settings) -> Settings {
    settings.link_type_enabled = current.link_type_enabled;
    settings.shares = current.shares.clone();
    settings.media_servers = current.media_servers.clone();
    settings.library_sources = current.library_sources.clone();
    settings.library_volumes = current.library_volumes.clone();
    settings.library_scan_stamps = current.library_scan_stamps.clone();
    settings.last_update_check = current.last_update_check;
    // Shortcuts are rebound through rebind_shortcut/reset_shortcuts, not by
    // sending an old keymap back with an ordinary preference change.
    settings.keymap = current.keymap.clone();
    settings
}

/// Serialize a read/modify/save of settings: the mutex stays held from the
/// clone through validation and the atomic file write, so a concurrent native
/// change cannot land between a merge and its replacement. Callers keep this
/// lock away from dialogs, downloads and mpv calls.
pub(crate) fn with_settings_locked<T>(
    path: &std::path::Path,
    state: &Mutex<Settings>,
    change: impl FnOnce(&mut Settings) -> Result<T, String>,
) -> Result<(Settings, T), String> {
    let mut guard = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let fallback = guard.clone();
    let (next, value) = file_lock::with_file_lock(path, || {
        // Another process may have written the shared profile since this one
        // loaded its state. Always apply the change to the latest persisted
        // object inside the cross-process critical section.
        let mut next = if path.exists() {
            settings::load_from(path)
        } else {
            fallback.clone()
        };
        let value = change(&mut next)?;
        next.validate();
        settings::save_to(path, &next)?;
        Ok((next, value))
    })?;
    *guard = next.clone();
    Ok((next, value))
}

fn save_settings_payload(
    path: &std::path::Path,
    state: &Mutex<Settings>,
    page: Settings,
) -> Result<Settings, String> {
    let (saved, ()) = with_settings_locked(path, state, move |current| {
        let merged = settings_with_current_native_fields(page, current);
        *current = merged;
        Ok(())
    })?;
    Ok(saved)
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, Mutex<Settings>>,
    settings: settings::Settings,
) -> Result<settings::Settings, String> {
    let settings = save_settings_payload(&paths::settings_file(), state.inner(), settings)?;
    if let Some(window) = app.get_window("main") {
        set_window_borderless(&window, settings.borderless);
        if settings.always_on_top == "always" {
            let _ = window.set_always_on_top(true);
        } else if settings.always_on_top == "off" {
            let _ = window.set_always_on_top(false);
        }
    }
    // F5: the language rules are mpv options; set them now, so the next file
    // sees them (mpv applies a track choice at load time).
    engine::apply_language_rules(&app, &settings);
    // D3: the upscaling preset, also at once.
    engine::apply_upscale(&app, &settings);
    Ok(settings)
}

#[tauri::command]
fn rebind_shortcut(
    state: State<'_, Mutex<Settings>>,
    action: String,
    chord: String,
) -> Result<settings::Settings, String> {
    let (next, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        keys::rebind(&mut next.keymap, &action, &chord)
    })?;
    Ok(next)
}

#[tauri::command]
fn reset_shortcuts(state: State<'_, Mutex<Settings>>) -> Result<settings::Settings, String> {
    let (next, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        next.keymap = keys::reset_keymap();
        Ok(())
    })?;
    Ok(next)
}

#[tauri::command]
fn plan_open(path: String) -> Result<library::OpenPlan, String> {
    let text = path.trim();
    if text.is_empty() {
        return Err("No file was given.".into());
    }
    if links::is_stream_url(text) {
        return Ok(library::OpenPlan {
            kind: "url".into(),
            queue: Vec::new(),
            index: 0,
            folder: None,
        });
    }
    let target = PathBuf::from(text);
    if !target.exists() {
        return Err(format!("No file found at {text}"));
    }
    let _ = jump_list::add_recent(text);
    if library::is_playlist(&target) {
        return Ok(library::OpenPlan {
            kind: "playlist".into(),
            queue: vec![library::QueueItem {
                path: target.to_string_lossy().to_string(),
                name: target
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| text.to_string()),
                duration: None,
            }],
            index: 0,
            folder: target
                .parent()
                .map(|p| p.to_string_lossy().to_string()),
        });
    }
    Ok(library::plan_for_path(&target))
}

#[tauri::command]
fn plan_paths(paths: Vec<String>) -> Result<library::OpenPlan, String> {
    let list: Vec<PathBuf> = paths
        .iter()
        .map(|p| PathBuf::from(p.trim()))
        .filter(|p| p.exists())
        .collect();
    if list.is_empty() {
        return Err("None of those files could be found.".into());
    }
    Ok(library::plan_for_paths(&list))
}

/// G3.4: the "Recent folders" list of this session, newest first, at most 10.
#[derive(Default)]
pub struct RecentFolders(pub Vec<String>);

fn remember_folder(recent: &mut RecentFolders, path: &str) {
    let text = path.trim();
    if text.is_empty() {
        return;
    }
    recent.0.retain(|kept| !kept.eq_ignore_ascii_case(text));
    recent.0.insert(0, text.to_string());
    recent.0.truncate(10);
}

/// G3.6: the side list, on its own so the page can refresh it after a change.
#[tauri::command]
fn browse_places(state: State<'_, Mutex<Settings>>) -> Vec<browse::Place> {
    let settings = lock(&state).clone();
    browse::places(&settings.shares, &settings.media_servers)
}

#[tauri::command]
fn browse_recent(recent: State<'_, Mutex<RecentFolders>>) -> Vec<String> {
    lock(&recent).0.clone()
}

/// The shares the browser may open: the ones the owner added, and the library
/// folders that sit on a share.
fn browsable_shares(settings: &Settings) -> Vec<settings::Share> {
    let mut shares = settings.shares.clone();
    shares.extend(settings.library_sources.iter().map(|path| settings::Share {
        name: String::new(),
        path: path.clone(),
    }));
    shares
}

/// G3.2: list one folder. `None` or an empty text gives the drive list, which
/// is where the browser starts when no file was opened yet.
///
/// The read runs off the main thread: a share that does not answer can take as
/// long as Windows takes to give up, and the window must stay usable.
#[tauri::command]
async fn browse_list(
    state: State<'_, Mutex<Settings>>,
    recent: State<'_, Mutex<RecentFolders>>,
    path: Option<String>,
) -> Result<browse::BrowseListing, String> {
    let settings = lock(&state).clone();
    let wanted = path.unwrap_or_default();
    let shares = settings.shares.clone();
    let servers = settings.media_servers.clone();
    let places = browse::places(&shares, &servers);
    if wanted.trim().is_empty() {
        return Ok(browse::BrowseListing {
            path: String::new(),
            parent: None,
            entries: Vec::new(),
            more: 0,
            drives: true,
            places,
        });
    }
    let shares = browsable_shares(&settings);
    let folder = browse::checked_folder(&wanted, &shares)?;
    let shown = folder.to_string_lossy().to_string();
    let (entries, more) = tauri::async_runtime::spawn_blocking(move || {
        browse::list_folder(&folder, browse::MAX_ENTRIES)
    })
    .await
    .map_err(|error| format!("The folder could not be read: {error}"))??;
    {
        let mut guard = lock(&recent);
        remember_folder(&mut guard, &shown);
    }
    Ok(browse::BrowseListing {
        parent: PathBuf::from(&shown)
            .parent()
            .map(|parent| parent.to_string_lossy().to_string())
            .filter(|parent| !parent.is_empty())
            // Above a tracked folder on a share is a place the browser refuses.
            .filter(|parent| !parent.starts_with("\\\\") || browse::inside_a_share(parent, &shares)),
        path: shown,
        entries,
        more,
        drives: false,
        places,
    })
}

/// J2.1: "Add a share…". A path only; no user name and no password, ever.
fn add_share_to(settings: &mut Settings, name: &str, path: &str) -> Result<(), String> {
    let cleaned = settings::clean_share_path(path)
        .ok_or_else(|| "A share's path looks like \\\\server\\share.".to_string())?;
    if settings
        .shares
        .iter()
        .any(|share| share.path.eq_ignore_ascii_case(&cleaned))
    {
        return Err("That share is already in the list.".into());
    }
    settings.shares.push(settings::Share {
        name: name.trim().to_string(),
        path: cleaned,
    });
    settings.validate();
    Ok(())
}

#[tauri::command]
fn add_share(
    state: State<'_, Mutex<Settings>>,
    name: String,
    path: String,
) -> Result<Vec<browse::Place>, String> {
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        add_share_to(next, &name, &path)
    })?;
    Ok(browse::places(&saved.shares, &saved.media_servers))
}

#[tauri::command]
fn remove_share(
    state: State<'_, Mutex<Settings>>,
    path: String,
) -> Result<Vec<browse::Place>, String> {
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        next.shares
            .retain(|share| !share.path.eq_ignore_ascii_case(path.trim()));
        Ok(())
    })?;
    Ok(browse::places(&saved.shares, &saved.media_servers))
}

#[tauri::command]
fn add_server(
    state: State<'_, Mutex<Settings>>,
    name: String,
    description: String,
) -> Result<Vec<browse::Place>, String> {
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        add_server_to(next, &name, &description)
    })?;
    Ok(browse::places(&saved.shares, &saved.media_servers))
}

#[tauri::command]
fn remove_server(
    state: State<'_, Mutex<Settings>>,
    description: String,
) -> Result<Vec<browse::Place>, String> {
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        next.media_servers
            .retain(|server| server.description != description.trim());
        Ok(())
    })?;
    Ok(browse::places(&saved.shares, &saved.media_servers))
}

fn add_server_to(settings: &mut Settings, name: &str, description: &str) -> Result<(), String> {
    let text = description.trim();
    if !(text.starts_with("http://") || text.starts_with("https://")) {
        return Err("That media server has no usable address.".into());
    }
    if settings
        .media_servers
        .iter()
        .any(|server| server.description == text)
    {
        return Err("That media server is already in the list.".into());
    }
    settings.media_servers.push(settings::MediaServer {
        name: name.trim().to_string(),
        description: text.to_string(),
    });
    settings.validate();
    Ok(())
}

/// J2.5: one search for media servers, on the owner's click only. In a test
/// run `GOOSEPLAYER_TEST_DLNA_DESC` takes the place of the search; a real run
/// ignores it and logs one line.
#[tauri::command]
fn dlna_discover() -> Result<Vec<dlna::FoundServer>, String> {
    let test_run = guard::is_test_run();
    match dlna::test_description(test_run) {
        Some(address) => {
            let description = dlna::open_description(&address)?;
            Ok(vec![dlna::FoundServer {
                name: description.name,
                description: address,
            }])
        }
        None => dlna::discover(dlna::SEARCH_SECONDS),
    }
}

/// J2.5: one container of a saved server, in pages of 200.
#[tauri::command]
fn dlna_browse(
    description: String,
    object_id: String,
    start: Option<u64>,
) -> Result<dlna::DlnaListing, String> {
    let opened = dlna::open_description(&description)?;
    let start = start.unwrap_or(0);
    let mut listing = dlna::browse(
        &opened.control_url,
        &opened.host,
        &object_id,
        start,
        dlna::PAGE as u64,
    )?;
    listing.start = start;
    Ok(listing)
}

// ---------------------------------------------------------------------------
// G4: the video library
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanSummary {
    scanned: usize,
    matched: usize,
    posters: usize,
    removed: usize,
    message: String,
}

/// Review #13: bumped whenever the library sources change *in this
/// process*, so a long enumeration here can abandon its stale source list
/// early. This counter cannot see another gooseplayer.exe process, so it
/// is only a shortcut: the binding cross-process fence is the persisted
/// source revision + scan epoch in the shared database (see
/// `history::library_commit_scan`), validated inside the commit
/// transaction.
static LIBRARY_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn library_generation() -> u64 {
    LIBRARY_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

fn bump_library_generation() {
    LIBRARY_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

fn library_sources_of(settings: &Settings) -> Vec<String> {
    settings.library_sources.clone()
}

/// The library sources as the shared settings file last saved them —
/// another process's add/remove lands there before it bumps the database
/// revision, so a scan reads the list from the file and pairs it with a
/// revision read around the load (see `library_scan`). Falls back to this
/// process's in-memory copy when the file is not there.
fn shared_library_sources(fallback: &[String]) -> Vec<String> {
    let file = paths::settings_file();
    if file.exists() {
        settings::load_from(&file).library_sources
    } else {
        fallback.to_vec()
    }
}

fn library_sources_shared(state: &Mutex<Settings>) -> Vec<String> {
    let current = library_sources_of(&lock(state));
    shared_library_sources(&current)
}

#[tauri::command]
fn library_sources(state: State<'_, Mutex<Settings>>) -> Vec<String> {
    // Another window may have added or removed a folder.
    library_sources_shared(&state)
}

/// The tracked folders that cannot be read now, or whose path leads to another
/// disk than the one that was tracked. They stay tracked: this only
/// tells the page which ones to mark. Every folder gets its own thread, because
/// a share that does not answer takes as long as Windows takes to give up.
#[tauri::command]
async fn library_offline_sources(
    state: State<'_, Mutex<Settings>>,
    path: Option<String>,
) -> Result<Vec<String>, String> {
    let settings = lock(&state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = paths::settings_file();
        let mut settings = if file.exists() { settings::load_from(&file) } else { settings };
        if let Some(path) = path {
            keep_sources_holding(&mut settings, &path);
        }
        away_sources(&settings, volume::id)
    })
        .await
        .map_err(|error| format!("The folders could not be checked: {error}"))
}

/// Before one file starts: only its own folders, so that a share elsewhere that
/// does not answer cannot hold it up.
fn keep_sources_holding(settings: &mut Settings, path: &str) {
    settings.library_sources.retain(|source| {
        history::covered_by(path, &history::folder_roots(std::slice::from_ref(source)))
    });
}

#[cfg(test)]
fn offline_sources(sources: Vec<String>) -> Vec<String> {
    away_sources(&Settings { library_sources: sources, ..Settings::default() }, volume::id)
}

fn away_sources(
    settings: &Settings,
    volume: fn(&std::path::Path) -> Option<String>,
) -> Vec<String> {
    let checks: Vec<_> = settings
        .library_sources
        .iter()
        .cloned()
        .map(|source| {
            let expected = settings.volume_of(&source).map(str::to_string);
            std::thread::spawn(move || {
                let away = std::fs::read_dir(&source).is_err()
                    || expected.is_some_and(|disk| volume(source.as_ref()) != Some(disk));
                away.then_some(source)
            })
        })
        .collect();
    checks
        .into_iter()
        .filter_map(|check| check.join().ok().flatten())
        .collect()
}

/// G4.1: "when the Library opens and the time of a source folder has changed
/// since the last scan". Answers now and remembers the new stamps.
#[tauri::command]
async fn library_open_scan_due(state: State<'_, Mutex<Settings>>) -> Result<bool, String> {
    // Do not claim the new stamps here: they are recorded only after a complete
    // scan, so an incomplete scan remains due at the next open.
    let next = lock(&state).clone();
    // Off the main thread: a disconnected share can take long to answer.
    tauri::async_runtime::spawn_blocking(move || {
        library_scan::due(&next.library_scan_stamps, &next.library_sources).0
    })
    .await
    .map_err(|error| format!("The library folders could not be checked: {error}"))
}

/// One scan pass over the selected sources. Only a complete enumeration (no
/// traversal errors, not capped, and the sources/stamps still unchanged) may
/// prune rows from the library table.
#[allow(dead_code)]
struct ScanPass {
    scanned: usize,
    removed: usize,
    incomplete: bool,
}

#[derive(Clone)]
struct ScanSnapshot {
    sources: Vec<String>,
    stamps: Vec<Option<String>>,
}

fn capture_scan_snapshot(settings: &Settings) -> ScanSnapshot {
    let sources = settings.library_sources.clone();
    let stamps = sources
        .iter()
        .map(|source| library_scan::folder_stamp(std::path::Path::new(source)))
        .collect();
    ScanSnapshot { sources, stamps }
}

/// True only when the configured source list and every captured folder stamp
/// are still exactly what the enumeration started from.
fn scan_snapshot_fresh(settings: &Settings, snapshot: &ScanSnapshot) -> bool {
    if settings.library_sources != snapshot.sources {
        return false;
    }
    if snapshot.sources.len() != snapshot.stamps.len() {
        return false;
    }
    snapshot
        .sources
        .iter()
        .zip(snapshot.stamps.iter())
        .all(|(source, before)| {
            library_scan::folder_stamp(std::path::Path::new(source)) == *before
        })
}

fn read_scan_settings_fresh(
    path: &std::path::Path,
    fallback: &Settings,
    snapshot: &ScanSnapshot,
) -> bool {
    crate::file_lock::with_file_lock(path, || {
        let latest = if path.exists() {
            settings::load_from(path)
        } else {
            fallback.clone()
        };
        Ok(scan_snapshot_fresh(&latest, snapshot))
    })
    .unwrap_or(false)
}

#[allow(dead_code)]
struct RawScan {
    scanned: Vec<library_scan::Scanned>,
    incomplete: bool,
}

#[allow(dead_code)]
fn scan_raw_sources(sources: &[String], limit: usize) -> RawScan {
    let mut scanned: Vec<library_scan::Scanned> = Vec::new();
    let mut incomplete = false;
    for source in sources {
        if scanned.len() >= limit {
            incomplete = true;
            break;
        }
        let room = limit - scanned.len();
        let result = library_scan::scan_folder(std::path::Path::new(source), room);
        if result.status.incomplete() {
            incomplete = true;
        }
        scanned.extend(result.files);
    }
    if scanned.len() >= limit {
        incomplete = true;
    }
    RawScan { scanned, incomplete }
}

#[allow(dead_code)]
fn apply_scan(
    conn: &rusqlite::Connection,
    raw: &RawScan,
    fresh_before: bool,
    mut still_fresh: impl FnMut() -> bool,
) -> Result<ScanPass, String> {
    let mut incomplete = raw.incomplete || !fresh_before;
    let mut keep = std::collections::HashSet::new();
    for file in &raw.scanned {
        history::library_upsert(
            conn,
            &file.path,
            &file.title,
            &file.kind,
            file.year,
            file.size,
            file.file_time,
        )?;
        keep.insert(file.path.clone());
    }
    let removed = if incomplete {
        0
    } else {
        let (removed, fresh_after) =
            history::library_prune_checked(conn, &keep, &mut still_fresh)?;
        if !fresh_after {
            incomplete = true;
        }
        removed
    };
    Ok(ScanPass {
        scanned: raw.scanned.len(),
        removed,
        incomplete,
    })
}

#[cfg(test)]
fn scan_library_sources_with_limit(
    conn: &rusqlite::Connection,
    sources: &[String],
    limit: usize,
) -> Result<ScanPass, String> {
    let raw = scan_raw_sources(sources, limit);
    apply_scan(conn, &raw, true, || true)
}

#[cfg(test)]
fn scan_library_sources(
    conn: &rusqlite::Connection,
    sources: &[String],
) -> Result<ScanPass, String> {
    scan_library_sources_with_limit(conn, sources, library_scan::SCAN_LIMIT)
}

/// What one pass over the tracked folders found.
#[derive(Default)]
struct SourcesRead {
    files: Vec<library_scan::Scanned>,
    /// Read to the end: a missing file there may leave the library.
    read: Vec<String>,
    /// Not read, or only in part: every entry there stays.
    unread: Vec<String>,
    /// The part of `unread` whose path leads to a disk that is not, or may not
    /// be, the tracked one. Nothing of it was taken over.
    refused: Vec<String>,
    /// Disks to remember for folders that have none yet.
    volumes: Vec<(String, String)>,
}

/// Read every tracked folder that is on its own disk. `volume` is `volume::id`,
/// and `current` turns false when the folder list changed (then: `None`).
fn read_library_sources(
    conn: &rusqlite::Connection,
    settings: &Settings,
    volume: impl Fn(&std::path::Path) -> Option<String>,
    current: impl Fn() -> bool,
) -> Result<Option<SourcesRead>, String> {
    let mut out = SourcesRead::default();
    for source in &settings.library_sources {
        let folder = std::path::Path::new(source);
        let expected = settings.volume_of(source);
        let before = volume(folder);
        if expected.is_some() && before.as_deref() != expected {
            if std::fs::read_dir(folder).is_ok() {
                out.refused.push(source.clone());
            }
            out.unread.push(source.clone());
            continue;
        }
        let outcome = library_scan::scan_folder_full(folder);
        if !current() {
            return Ok(None);
        }
        // The disk can be changed while it is being read.
        let same_disk = volume(folder) == before;
        let recognised = expected.is_some()
            || before.is_none()
            || history::library_recognises(
                conn,
                source,
                outcome.files.iter().map(|file| (file.path.as_str(), file.size)),
            )?;
        if !same_disk || !recognised {
            // A folder that is not there now is offline, not another disk.
            if folder.is_dir() {
                out.refused.push(source.clone());
            }
            out.unread.push(source.clone());
            continue;
        }
        if let (None, Some(disk)) = (expected, before) {
            out.volumes.push((source.clone(), disk));
        }
        if outcome.complete { &mut out.read } else { &mut out.unread }.push(source.clone());
        out.files.extend(outcome.files);
    }
    // A tracked folder can lie inside another one.
    let refused = history::folder_roots(&out.refused);
    out.files.retain(|file| !history::covered_by(&file.path, &refused));
    out.volumes.retain(|(source, _)| !history::covered_by(source, &refused));
    Ok(Some(out))
}

fn append_message(message: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if !message.is_empty() {
        message.push(' ');
    }
    message.push_str(text);
}

/// Record the source stamps only after a complete, still-fresh scan. A failed,
/// capped or stale scan clears them, leaving the next open due so the scan is
/// retried.
fn record_scan_stamps_after(
    state: &Mutex<Settings>,
    complete: bool,
    path: &std::path::Path,
    snapshot: Option<&ScanSnapshot>,
) -> Result<(), String> {
    with_settings_locked(path, state, |next| {
        let fresh = snapshot
            .map(|snapshot| scan_snapshot_fresh(next, snapshot))
            .unwrap_or(true);
        let complete = complete && fresh;
        let (_due, stamps) = library_scan::due(&next.library_scan_stamps, &next.library_sources);
        next.library_scan_stamps = if complete { stamps } else { Vec::new() };
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
fn record_scan_stamps(
    state: &Mutex<Settings>,
    complete: bool,
    path: &std::path::Path,
) -> Result<(), String> {
    record_scan_stamps_after(state, complete, path, None)
}

/// G4.1: Windows' folder dialog, opened from Rust; the page names no path.
#[tauri::command]
async fn library_add_source(
    app: AppHandle,
    state: State<'_, Mutex<Settings>>,
) -> Result<Vec<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let parent = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        parent.dialog().file().blocking_pick_folder()
    })
    .await
    .map_err(|error| format!("The folder dialog failed: {error}"))?;
    let Some(folder) = picked else {
        return Ok(library_sources_of(&lock(&state)));
    };
    track_library_source(&state, &folder.to_string())
}

/// The folder browser's "Add to library": the folder that is open there, held
/// to the same rule as opening it.
#[tauri::command]
fn library_track_folder(
    state: State<'_, Mutex<Settings>>,
    path: String,
) -> Result<Vec<String>, String> {
    let shares = browsable_shares(&lock(&state));
    let folder = browse::checked_folder(&path, &shares)?;
    // `C:\Films\..\Films` and `C:/Films` are the folder `C:\Films`.
    let folder = std::path::absolute(&folder).map_err(|error| error.to_string())?;
    std::fs::read_dir(&folder).map_err(|error| browse::folder_error(&folder, &error))?;
    track_library_source(&state, &folder.to_string_lossy())
}

fn track_library_source(state: &Mutex<Settings>, path: &str) -> Result<Vec<String>, String> {
    // Before the lock: a share can take long to answer.
    let disk = volume::id(path.as_ref());
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state, |next| {
        add_new_library_source(next, path)?;
        if let Some(disk) = disk {
            next.remember_volume(path, disk);
        }
        Ok(())
    })?;
    bump_library_generation();
    // Persist the change in the shared database too: a scan in another
    // process that started before this add sees the new revision at
    // commit, writes nothing, and retries with the saved source list.
    let conn = history::open_default()?;
    history::library_bump_source_revision(&conn)?;
    Ok(library_sources_of(&saved))
}

/// Adds a folder, or says why the list did not change.
fn add_new_library_source(settings: &mut Settings, path: &str) -> Result<(), String> {
    let tracked = |settings: &Settings| {
        settings
            .library_sources
            .iter()
            .any(|kept| settings::same_source(kept, path))
    };
    if tracked(settings) {
        return Err("That folder is already in the library.".into());
    }
    if settings.library_sources.len() >= settings::MAX_SOURCES {
        return Err(format!(
            "The library holds {} folders at most. Untrack one first.",
            settings::MAX_SOURCES
        ));
    }
    add_library_source_to(settings, path)?;
    if !tracked(settings) {
        return Err("GoosePlayer cannot keep that folder in the library.".into());
    }
    Ok(())
}

fn add_library_source_to(settings: &mut Settings, path: &str) -> Result<(), String> {
    let text = path.trim();
    if text.is_empty() {
        return Err("No folder was chosen.".into());
    }
    if settings
        .library_sources
        .iter()
        .any(|kept| settings::same_source(kept, text))
    {
        return Ok(());
    }
    settings.library_sources.push(text.to_string());
    settings.validate();
    Ok(())
}

#[tauri::command]
fn library_remove_source(
    state: State<'_, Mutex<Settings>>,
    path: String,
) -> Result<Vec<String>, String> {
    let (saved, ()) = with_settings_locked(&paths::settings_file(), state.inner(), |next| {
        next.library_sources
            .retain(|kept| !settings::same_source(kept, &path));
        Ok(())
    })?;
    bump_library_generation();
    // Review #13: rows only the removed folder covered leave the table
    // now, so the grid the page refreshes next is already correct -- even
    // when this was the last source. The revision bump and the prune are
    // one transaction in the shared database: a scan in another process
    // either committed before it (and its rows are pruned here) or
    // commits after it (and sees the new revision, writes nothing).
    let conn = history::open_default()?;
    history::library_source_removed(&conn, &saved.library_sources)?;
    Ok(library_sources_of(&saved))
}

/// G4.1/G4.5: one scan of every source folder, then a TMDB lookup for the
/// files without a match and a poster for each new match.
///
/// Review #12: the pass enumerates every source completely (no 5,000-file
/// cap starving later folders) and prunes only after a complete pass;
/// an unreadable subtree keeps the existing rows. Review #13: if the
/// sources change mid-scan the pass aborts before writing and retries
/// with the current list, so a removed folder cannot come back.
///
/// Cross-process (two gooseplayer.exe windows): each attempt first takes
/// a scan epoch and the persisted source revision from the shared
/// database, then loads the source list another process last saved to
/// the settings file, and re-checks the revision. Enumeration runs with
/// no database lock held; the writes land in `library_commit_scan`, one
/// `BEGIN IMMEDIATE` transaction that re-validates the revision and the
/// epoch before upserting and pruning. A source removal in the other
/// process (bump + prune, also one immediate transaction) therefore
/// serialises strictly before the commit — the commit sees the new
/// revision and writes nothing — or strictly after it — the removal
/// prunes whatever the scan just wrote. The in-process generation check
/// below only abandons a doomed enumeration early.
#[tauri::command]
async fn library_scan(state: State<'_, Mutex<Settings>>) -> Result<ScanSummary, String> {
    // A scan is a pure function of the sources; retry a few times when
    // they change underneath it (in this process or another).
    for _attempt in 0..3 {
        let generation = library_generation();
        // Read the settings under the cross-process file lock so the source
        // list and stamps snapshot is one consistent view (r2).
        let fallback_settings = lock(&state).clone();
        let settings_path = paths::settings_file();
        let settings = crate::file_lock::with_file_lock(&settings_path, || {
            Ok(if settings_path.exists() {
                settings::load_from(&settings_path)
            } else {
                fallback_settings.clone()
            })
        })?;
        let sources = settings.library_sources.clone();
        if sources.is_empty() {
            let conn = history::open_default()?;
            let (_epoch, revision) = history::library_allocate_scan(&conn)?;
            if history::library_prune_uncovered_at_revision(&conn, &sources, revision)? {
                return Ok(ScanSummary {
                    scanned: 0,
                    matched: 0,
                    posters: 0,
                    removed: 0,
                    message: "No folder is in the library yet. Add one first.".into(),
                });
            }
            continue;
        }
        // Capture the sources and their stamps BEFORE enumerating. A file
        // added or a source changed during the scan makes this snapshot
        // stale below (r2), and the persisted revision/epoch fence in the
        // shared database catches the same race across processes.
        let snapshot = capture_scan_snapshot(&settings);
        let snapshot_for_scan = snapshot.clone();
        let fallback_for_scan = settings.clone();
        let settings_path_for_scan = settings_path.clone();
        let test_run = guard::is_test_run();
        let key = secrets::tmdb_load();
        let base = tmdb::base_url(test_run);
        let result = tauri::async_runtime::spawn_blocking(move || {
            let conn = history::open_default()?;
            let (epoch, revision) = history::library_allocate_scan(&conn)?;
            // Pair the source list with the revision: re-read the saved list
            // under the file lock and require the revision to be unchanged.
            // A mismatch means another process added/removed a source while
            // this attempt was starting; the outer loop retries fresh.
            let latest_sources = crate::file_lock::with_file_lock(&settings_path_for_scan, || {
                Ok(if settings_path_for_scan.exists() {
                    settings::load_from(&settings_path_for_scan).library_sources
                } else {
                    fallback_for_scan.library_sources.clone()
                })
            })?;
            if latest_sources != snapshot_for_scan.sources
                || history::library_source_revision(&conn)? != revision
            {
                return Ok(None);
            }
            // Enumerate every source completely (no file-count cap starving
            // later folders); an unreadable subtree marks the pass
            // incomplete so nothing is pruned (candidate Review #12, r2
            // traversal status).
            let Some(SourcesRead { files: mut scanned, read, unread, refused, volumes }) =
                read_library_sources(&conn, &fallback_for_scan, volume::id, || {
                    library_generation() == generation
                })?
            else {
                return Ok(None);
            };
            // Overlapping roots must not index the same file twice.
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            scanned.retain(|file| {
                seen.insert(library::same_file_key(std::path::Path::new(&file.path)))
            });
            if library_generation() != generation {
                return Ok(None);
            }
            let fresh_before = read_scan_settings_fresh(
                &settings_path_for_scan,
                &fallback_for_scan,
                &snapshot_for_scan,
            );
            let effective_complete = unread.is_empty() && fresh_before;
            // One transaction validates the epoch + source revision and
            // applies every upsert and the prune atomically (see
            // `library_commit_scan`). Nothing was written before this
            // point, so a stale scan leaves no partial rows and prunes
            // nothing; the outer loop retries it fresh.
            let commit_files: Vec<history::LibraryScanFile> = scanned
                .iter()
                .map(|file| history::LibraryScanFile {
                    path: file.path.clone(),
                    title: file.title.clone(),
                    kind: file.kind.clone(),
                    year: file.year,
                    size: file.size,
                    file_time: file.file_time,
                })
                .collect();
            let removed = match history::library_commit_folder_scan(
                &conn,
                epoch,
                revision,
                &commit_files,
                fresh_before.then_some((&read[..], &unread[..])),
            )? {
                Some(removed) => removed,
                None => return Ok(None),
            };
            let mut matched = 0usize;
            let mut posters = 0usize;
            let mut message = if effective_complete {
                String::new()
            } else if fresh_before && unread.len() == refused.len() {
                String::new()
            } else if fresh_before {
                "Some folders could not be read, so their entries were kept.".to_string()
            } else {
                "Some folders could not be read, changed during the scan, or the scan was incomplete, so nothing was removed from the library.".to_string()
            };
            if !refused.is_empty() {
                append_message(
                    &mut message,
                    &format!(
                        "{} does not look like the disk that was tracked, so its entries were kept and nothing was added. Connect that disk again, or untrack the folder and add it again to use what is there now.",
                        refused.join(", ")
                    ),
                );
            }
            if !key.trim().is_empty() {
                let mut limiter = tmdb::Limiter::new();
                let refresh_before = now_ms() - history::TMDB_REFRESH_MS;
                let waiting = history::library_needing_match(
                    &conn,
                    tmdb::CALLS_PER_SCAN as i64,
                    refresh_before,
                )?;
                for (id, title, kind) in waiting {
                    if limiter.exhausted() {
                        append_message(&mut message, &tmdb::Failure::LimitReached.message());
                        break;
                    }
                    match tmdb::search(&mut limiter, &base, &key, &kind, &title, None) {
                        Ok(Some(found)) => {
                            let mut poster = String::new();
                            if let Some(path) = &found.poster_path {
                                match tmdb::checked_poster_url(&tmdb::image_base(test_run), path, test_run)
                                    .and_then(|url| tmdb::download_poster(&url))
                                {
                                    Ok(bytes) => {
                                        let file = tmdb::poster_file(found.id);
                                        if std::fs::write(&file, &bytes).is_ok() {
                                            poster = file
                                                .file_name()
                                                .map(|name| name.to_string_lossy().to_string())
                                                .unwrap_or_default();
                                            posters += 1;
                                        }
                                    }
                                    Err(error) => {
                                        append_message(&mut message, &error);
                                    }
                                }
                            }
                            history::library_set_match(&conn, id, found.id, &poster, None, None)?;
                            matched += 1;
                        }
                        Ok(None) => {}
                        Err(failure) => {
                            append_message(&mut message, &failure.message());
                            break;
                        }
                    }
                }
            } else if !scanned.is_empty() {
                append_message(&mut message, &tmdb::Failure::NoKey.message());
            }
            let fresh_final = read_scan_settings_fresh(
                &settings_path_for_scan,
                &fallback_for_scan,
                &snapshot_for_scan,
            );
            if !fresh_final {
                append_message(
                    &mut message,
                    "The folders changed during the scan; the library will be rescanned next time.",
                );
            }
            let summary = ScanSummary {
                scanned: scanned.len(),
                matched,
                posters,
                removed,
                message,
            };
            Ok::<_, String>(Some((summary, effective_complete && fresh_final, volumes)))
        })
        .await
        .map_err(|error| format!("The scan failed: {error}"))??;
        match result {
            Some((summary, complete, volumes)) => {
                if !volumes.is_empty() {
                    with_settings_locked(&settings_path, &state, |next| {
                        for (source, disk) in volumes {
                            next.remember_volume(&source, disk);
                        }
                        Ok(())
                    })?;
                }
                // Record the stamps only after a complete, still-fresh
                // committed scan (r2); an incomplete scan stays due.
                record_scan_stamps_after(&state, complete, &settings_path, Some(&snapshot))?;
                return Ok(summary);
            }
            None => continue,
        }
    }
    // The folders kept changing under the scan: reconcile against the
    // current list so nothing a removed folder covered stays behind.
    let sources = library_sources_shared(&state);
    let conn = history::open_default()?;
    history::library_prune_uncovered(&conn, &sources)?;
    Ok(ScanSummary {
        scanned: 0,
        matched: 0,
        posters: 0,
        removed: 0,
        message: "The library folders changed while scanning. Scan again to finish.".into(),
    })
}

/// G4.7: one page of the grid.
#[tauri::command]
fn library_list(
    query: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    state: State<'_, Mutex<Settings>>,
) -> Result<serde_json::Value, String> {
    let conn = history::open_default()?;
    let settings = lock(&state).clone();
    let (rows, total) = history::library_rows_on(
        &conn,
        &query.unwrap_or_default(),
        &sort.unwrap_or_else(|| "title".into()),
        limit.unwrap_or(60),
        offset.unwrap_or(0),
        |path| disk::tracked(&settings, path),
    )?;
    Ok(serde_json::json!({ "rows": rows, "total": total }))
}

/// G4.6: a poster as a base64 data URL, the way thumbnails work, so the CSP
/// stays as it is.
#[tauri::command]
fn library_poster(id: i64) -> Option<String> {
    let conn = history::open_default().ok()?;
    let row = history::library_get(&conn, id)?;
    if row.poster.is_empty() {
        return None;
    }
    let file = paths::posters_dir().join(&row.poster);
    let bytes = std::fs::read(file).ok()?;
    Some(format!("data:image/jpeg;base64,{}", thumbs::base64(&bytes)))
}

/// G4.7: "Fix match": search by title and year, then pick from the list.
#[tauri::command]
fn library_find_match(
    title: String,
    year: Option<i64>,
    kind: Option<String>,
) -> Result<Vec<tmdb::Match>, String> {
    let test_run = guard::is_test_run();
    let key = secrets::tmdb_load();
    if key.trim().is_empty() {
        return Err(tmdb::Failure::NoKey.message());
    }
    let base = tmdb::base_url(test_run);
    let mut limiter = tmdb::Limiter::new();
    let kind = kind.unwrap_or_else(|| "film".into());
    let mut found = tmdb::search_all(&mut limiter, &base, &key, &kind, &title, year)
        .map_err(|failure| failure.message())?;
    for item in &mut found {
        item.year = item.year.or(year);
    }
    Ok(found)
}

#[tauri::command]
fn library_set_match_choice(
    id: i64,
    tmdb_id: i64,
    poster_path: Option<String>,
    title: Option<String>,
    year: Option<i64>,
) -> Result<(), String> {
    let test_run = guard::is_test_run();
    let mut poster = String::new();
    if let Some(path) = poster_path {
        let url = tmdb::checked_poster_url(&tmdb::image_base(test_run), &path, test_run)?;
        let bytes = tmdb::download_poster(&url)?;
        let file = tmdb::poster_file(tmdb_id);
        std::fs::write(&file, &bytes).map_err(|error| format!("The poster could not be saved: {error}"))?;
        poster = file
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
    }
    let conn = history::open_default()?;
    // Review #14: never write a correction onto a different film. The
    // entry the editor opened must still be there; if it was removed,
    // the page asks the user to reopen Fix match instead of guessing.
    if history::library_get(&conn, id).is_none() {
        return Err("That library entry is gone. Close this and reopen Fix match.".into());
    }
    history::library_set_match(
        &conn,
        id,
        tmdb_id,
        &poster,
        title.as_deref().map(str::trim).filter(|text| !text.is_empty()),
        year,
    )
}

fn tmdb_state() -> serde_json::Value {
    let key = secrets::tmdb_load();
    serde_json::json!({ "keySet": !key.trim().is_empty() })
}

#[tauri::command]
fn tmdb_status() -> serde_json::Value {
    tmdb_state()
}

/// G4.4: the page sends the key once; it never comes back.
#[tauri::command]
fn tmdb_save(key: String) -> Result<serde_json::Value, String> {
    secrets::tmdb_save(&key)?;
    Ok(tmdb_state())
}

#[tauri::command]
fn tmdb_remove() -> Result<serde_json::Value, String> {
    secrets::tmdb_clear()?;
    Ok(tmdb_state())
}

#[tauri::command]
fn tmdb_test() -> Result<serde_json::Value, String> {
    let test_run = guard::is_test_run();
    let key = secrets::tmdb_load();
    let base = tmdb::base_url(test_run);
    tmdb::test_connection(&base, &key).map_err(|failure| failure.message())?;
    Ok(serde_json::json!({ "message": "TMDB answered. The key works." }))
}

// ---------------------------------------------------------------------------
// H7: the updater
// ---------------------------------------------------------------------------

/// H7.2: the one place the page can reach, and what a download leaves behind.
#[derive(Default)]
pub struct UpdateState {
    pub pending: Mutex<Option<tauri_plugin_updater::Update>>,
    pub bytes: Mutex<Option<Vec<u8>>>,
}

/// The updater's own settings block from `tauri.conf.json`.
fn updater_config(app: &AppHandle) -> (String, String) {
    let plugins = &app.config().plugins.0;
    let Some(block) = plugins.get("updater") else {
        return (String::new(), String::new());
    };
    let endpoint = block
        .get("endpoints")
        .and_then(|value| value.as_array())
        .and_then(|list| list.first())
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    let pubkey = block
        .get("pubkey")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    (endpoint, pubkey)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// H7.3: one check, on a click or once a day at a start.
#[tauri::command]
async fn update_check(
    app: AppHandle,
    state: State<'_, Mutex<Settings>>,
    update_state: State<'_, UpdateState>,
    automatic: bool,
) -> Result<Option<update::UpdateInfo>, String> {
    let test_run = guard::is_test_run();
    let settings = lock(&state).clone();
    let (configured_endpoint, configured_key) = updater_config(&app);
    let (test_base, test_key) = update::test_settings(test_run);
    // H7.5: a test run's address is the loopback plain-http stand-in and
    // nothing else; a real run always uses the plugin's own https check.
    let test_base = match test_base {
        Some(base) => Some(update::checked_test_base(&base)?),
        None => None,
    };
    let endpoint = test_base.clone().unwrap_or(configured_endpoint);
    let pubkey = test_key.clone().unwrap_or(configured_key);
    let verdict = update::decision(
        automatic,
        settings.check_updates_at_start,
        &endpoint,
        &pubkey,
        settings.last_update_check,
        now_ms(),
    );
    match verdict {
        update::Decision::NotSetUp => return Err(update::message(verdict).into()),
        update::Decision::Off | update::Decision::TooSoon => return Ok(None),
        update::Decision::Ready => {}
    }
    if automatic {
        let stamp = now_ms();
        with_settings_locked(&paths::settings_file(), state.inner(), |next| {
            next.last_update_check = stamp;
            Ok(())
        })?;
    }

    let found = if let Some(base) = test_base {
        // H7.5: the loopback stand-in's manifest, then the plugin's own
        // target selection, version compare and signed-version check.
        let manifest_url = format!("{base}/latest.json");
        let (text, size) = tauri::async_runtime::spawn_blocking(move || {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| error.to_string())?;
            let text = client
                .get(&manifest_url)
                .send()
                .map_err(|error| {
                    paths::log_web("update", error);
                    "Could not reach the update server. Check the connection, or try again later."
                })?
                .text()
                .map_err(|error| format!("The update file could not be read: {error}"))?;
            // The plugin's Update carries no size; the package's own header has it.
            let size = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|value| value.get("url").and_then(|url| url.as_str()).map(|url| url.to_string()))
                .map(|url| {
                    let answer = client
                        .get(&url)
                        .header("Range", "bytes=0-0")
                        .send();
                    match &answer {
                        Ok(response) => response
                            .headers()
                            .get("content-range")
                            .and_then(|value| value.to_str().ok())
                            .and_then(|text| text.rsplit('/').next())
                            .and_then(|total| total.trim().parse::<u64>().ok())
                            .or_else(|| response.content_length())
                            .unwrap_or(0),
                        Err(error) => {
                            crate::paths::log(&format!("update: the package size could not be read: {error}"));
                            0
                        }
                    }
                })
                .unwrap_or(0);
            crate::paths::log(&format!("update: the package is {size} bytes"));
            Ok::<(String, u64), String>((text, size))
        })
        .await
        .map_err(|error| error.to_string())??;
        let json = update::read_manifest(&text)?;
        let updater = app
            .updater_builder()
            .pubkey(pubkey.clone())
            .build()
            .map_err(|error| format!("The updater could not start: {error}"))?;
        let update = updater
            .restore_update(json)
            .map_err(|error| format!("The update could not be verified: {error}"))?;
        match update {
            Some(update) => {
                let info = update::UpdateInfo {
                    version: update.version.clone(),
                    date: update
                        .date
                        .map(|date| date.date().to_string())
                        .unwrap_or_default(),
                    size,
                    notes: update::clean_notes(update.body.as_deref().unwrap_or("")),
                };
                *lock(&update_state.pending) = Some(update);
                *lock(&update_state.bytes) = None;
                Some(info)
            }
            None => None,
        }
    } else {
        // The owner's own run: the plugin fetches its configured endpoint.
        let updater = app
            .updater_builder()
            .pubkey(pubkey.clone())
            .build()
            .map_err(|error| format!("The updater could not start: {error}"))?;
        let update = updater
            .check()
            .await
            .map_err(|error| {
                paths::log(&format!("update: {error}"));
                "Could not reach the update server. Check the connection, or try again later."
            })?;
        match update {
            Some(update) => {
                let info = update::UpdateInfo {
                    version: update.version.clone(),
                    date: update.date.map(|date| date.date().to_string()).unwrap_or_default(),
                    size: 0,
                    notes: update::clean_notes(update.body.as_deref().unwrap_or("")),
                };
                *lock(&update_state.pending) = Some(update);
                *lock(&update_state.bytes) = None;
                Some(info)
            }
            None => None,
        }
    };
    Ok(found)
}

/// H7.4: the download goes to `<data folder>\updates\` under a name the app
/// builds; the plugin checks the signature before the bytes are kept.
#[tauri::command]
async fn update_download(update_state: State<'_, UpdateState>) -> Result<String, String> {
    let update = lock(&update_state.pending)
        .clone()
        .ok_or_else(|| "There is no update to download.".to_string())?;
    paths::log(&format!("update: downloading {}", update.version));
    let bytes = update
        .download(|_chunk, _total| {}, || {})
        .await
        .map_err(|error| {
            paths::log(&format!("update: the download failed: {error}"));
            match error {
                // H7.8: a package that does not match its signature never installs.
                tauri_plugin_updater::Error::Minisign(_)
                | tauri_plugin_updater::Error::SignatureUtf8(_)
                | tauri_plugin_updater::Error::Base64(_)
                | tauri_plugin_updater::Error::MissingSignedVersion
                | tauri_plugin_updater::Error::SignedVersionMismatch { .. } => {
                    "The update could not be verified.".to_string()
                }
                _ => "The download failed. Check the connection, or try again later.".to_string(),
            }
        })?;
    let name = update::package_name(&update.version);
    let file = paths::updates_dir().join(&name);
    std::fs::write(&file, &bytes).map_err(|error| format!("The download failed: {error}"))?;
    *lock(&update_state.bytes) = Some(bytes);
    Ok(name)
}

/// H7.4/H7.5: the install, and the refusal in a test run.
#[tauri::command]
fn update_install(
    app: AppHandle,
    update_state: State<'_, UpdateState>,
    state: State<'_, Mutex<Settings>>,
) -> Result<(), String> {
    if guard::is_test_run() {
        paths::log("update: refused to install in a test run");
        return Err("A test run installs nothing.".into());
    }
    let update = lock(&update_state.pending)
        .clone()
        .ok_or_else(|| "There is no update to install.".to_string())?;
    let bytes = lock(&update_state.bytes)
        .clone()
        .ok_or_else(|| "The download failed.".to_string())?;
    // H7.4: the same saves as "Quit" — the settings, the resume positions and
    // the window state — before the app exits for the installer.
    with_settings_locked(&paths::settings_file(), state.inner(), |_next| Ok(()))?;
    engine::save_resume_now(&app);
    engine::save_window_state(&app);
    *lock(&update_state.pending) = None;
    *lock(&update_state.bytes) = None;
    update
        .install(&bytes)
        .map_err(|error| format!("The update could not be installed: {error}"))?;
    Ok(())
}

/// H7.6: what the About block may say before a click.
#[tauri::command]
fn update_status(app: AppHandle) -> serde_json::Value {
    let test_run = guard::is_test_run();
    let (endpoint, key) = updater_config(&app);
    let (test_base, test_key) = update::test_settings(test_run);
    let endpoint = test_base.unwrap_or(endpoint);
    let key = test_key.unwrap_or(key);
    serde_json::json!({
        "setUp": !endpoint.trim().is_empty() && !key.trim().is_empty(),
        "endpointIsHttps": endpoint.trim().starts_with("https://"),
    })
}

#[tauri::command]
fn get_resume(
    state: State<'_, Mutex<ResumeStore>>,
    path: String,
    enabled: bool,
) -> Option<f64> {
    if !enabled {
        return None;
    }
    let source = disk::wanted(&path, None);
    let store = lock(&state);
    store.point_for(&source)
}

#[tauri::command]
fn save_resume(
    state: State<'_, Mutex<ResumeStore>>,
    path: String,
    position: f64,
    duration: f64,
    session: Option<u64>,
) {
    if position > resume::MIN_POSITION && !disk::may_save(&path, position, duration) {
        return;
    }
    let path = disk::playing(&path);
    let mut store = lock(&state);
    let resume_path = store.path().to_path_buf();
    let _ = crate::file_lock::with_file_lock(&resume_path, || {
        if position <= resume::MIN_POSITION {
            // Only the explicit Start over action, bound to its originating
            // playback session, releases the cleared-source suppression.
            let _ = store.restart_session(&path, session);
            return Ok(());
        }
        if !store.progress_allowed_for(&path, session) {
            return Ok(());
        }
        if store.record_for_session(&path, position, duration) {
            store.prune();
            let _ = store.save();
        }
        Ok(())
    });
}

#[tauri::command]
fn clear_resume(
    state: State<'_, Mutex<ResumeStore>>,
    path: String,
    session: Option<u64>,
) {
    let path = disk::playing(&path);
    let mut store = lock(&state);
    let resume_path = store.path().to_path_buf();
    let _ = crate::file_lock::with_file_lock(&resume_path, || {
        // Playback completion may remove its own fallback only while the
        // originating session is still current; deliberate history deletion
        // continues through history_clear_one / history_clear.
        if store.complete_session(&path, session) {
            let _ = store.save();
        }
        Ok(())
    });
}

#[tauri::command]
fn flush_resume(app: AppHandle) {
    engine::save_resume_now(&app);
}

#[tauri::command]
async fn resolve_link(url: String) -> Result<links::LinkResolution, String> {
    tauri::async_runtime::spawn_blocking(move || links::resolve(&url))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn wait_mpv(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_libmpv::MpvExt;
    for _ in 0..120 {
        if engine::init_failed() {
            return Err("The player engine could not start: its start options could not be read.".into());
        }
        let ready = {
            let mpv = app.mpv();
            match mpv.instances.lock() {
                Ok(guard) => guard.contains_key("main"),
                Err(poisoned) => poisoned.into_inner().contains_key("main"),
            }
        };
        if ready {
            return Ok(());
        }
        tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(50)))
            .await
            .map_err(|e| e.to_string())?;
    }
    Err("The player engine did not start.".into())
}

#[tauri::command]
fn start_engine(app: AppHandle) {
    engine::start(app);
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ShotResult {
    path: Option<String>,
    copied: bool,
    name: String,
}

#[tauri::command]
async fn take_screenshot(
    app: AppHandle,
    mode: String,
    include_subs: bool,
    stamp: String,
) -> Result<ShotResult, String> {
    let dir = {
        let state = app.state::<Mutex<Settings>>();
        let settings = lock(&state);
        paths::resolve_screenshot_dir(&settings.screenshot_dir)
    };

    let title = current_title(&app);
    let clipboard = mode == "clipboard";
    let target_dir = if clipboard { paths::temp_dir() } else { dir };
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("Could not make the screenshot folder: {e}"))?;
    let target = screenshot::target_path(&target_dir, &title, &stamp);
    let flag = if include_subs { "subtitles" } else { "video" };
    let args = vec![
        serde_json::Value::String(target.to_string_lossy().to_string()),
        serde_json::Value::String(flag.to_string()),
    ];

    let shot_target = target.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<ShotResult, String> {
        app.mpv()
            .command("screenshot-to-file", &args, "main")
            .map_err(|e| format!("The player could not take a screenshot: {e}"))?;
        let mut written = false;
        for _ in 0..80 {
            if shot_target.exists() {
                written = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !written {
            return Err("The screenshot was not written.".into());
        }
        let name = shot_target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if clipboard {
            screenshot::copy_png_to_clipboard(&shot_target)?;
            let _ = std::fs::remove_file(&shot_target);
            Ok(ShotResult { path: None, copied: true, name })
        } else {
            Ok(ShotResult {
                path: Some(shot_target.to_string_lossy().to_string()),
                copied: false,
                name,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

static OCR_COPY: Mutex<String> = Mutex::new(String::new());
static OCR_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// F10.1 code-delta #3: one unique temp picture per call, removed on every way
/// out, including a screenshot error. A late write from a timed-out mpv call
/// cannot collide with a later call.
struct TempPicture(std::path::PathBuf);

impl Drop for TempPicture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn sweep_old_ocr_pictures(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("goose-ocr-") && name.ends_with(".png") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[tauri::command]
async fn ocr_languages() -> Result<Vec<ocr::OcrLanguage>, String> {
    tauri::async_runtime::spawn_blocking(ocr::languages)
        .await
        .map_err(|e| e.to_string())
}

/// F10.1: pause, take this frame as shown (subtitles included) into the app's
/// temp folder, read it with Windows' offline OCR, then remove the picture.
#[tauri::command]
async fn ocr_picture(app: AppHandle, language: Option<String>) -> Result<ocr::OcrText, String> {
    let _ = app
        .mpv()
        .set_property("pause", &serde_json::json!(true), "main");
    let dir = paths::temp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("The temp folder could not be made: {e}"))?;
    // A timed-out screenshot call can land after its command returned; a sweep
    // at the start of the next read leaves no orphan behind.
    sweep_old_ocr_pictures(&dir);
    let seq = OCR_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let target = dir.join(format!("goose-ocr-{}-{seq}.png", std::process::id()));
    let _guard = TempPicture(target.clone());
    let args = vec![
        serde_json::Value::String(target.to_string_lossy().to_string()),
        serde_json::Value::String("subtitles".into()),
    ];
    let shot = target.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        app2.mpv()
            .command("screenshot-to-file", &args, "main")
            .map_err(|e| format!("The picture could not be taken: {e}"))?;
        for _ in 0..80 {
            if shot.exists() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("The picture was not written.".into())
    })
    .await
    .map_err(|e| e.to_string())??;
    let ocr_target = target.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        ocr::recognize(&ocr_target, language.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?;
    match &result {
        Ok(text) => paths::log(&format!(
            "ocr: {} lines, {} characters; the picture was removed",
            text.lines.len(),
            text.text.chars().count()
        )),
        Err(error) => paths::log(&format!("ocr: failed: {error}")),
    }
    result
}

/// F10.1: the whole test-run gate as one function. `write` is the real
/// clipboard in the app; a unit test gives a writer that must never run.
fn copy_ocr_text_with(
    text: String,
    test_run: bool,
    write: impl FnOnce(String) -> Result<(), String>,
) -> Result<String, String> {
    let count = text.chars().count();
    if test_run {
        *OCR_COPY.lock().unwrap_or_else(|p| p.into_inner()) = text;
        let line = format!("copy: {count} characters (test run)");
        paths::log(&line);
        return Ok(line);
    }
    write(text)?;
    Ok(format!("Copied {count} characters."))
}

#[tauri::command]
async fn copy_ocr_text(text: String) -> Result<String, String> {
    copy_ocr_text_with(text, crate::guard::is_test_run(), |text| {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| format!("Could not open the clipboard: {e}"))?;
        clipboard
            .set_text(text)
            .map_err(|e| format!("Could not copy the text: {e}"))
    })
}

#[tauri::command]
async fn ocr_last_copy() -> Result<String, String> {
    Ok(OCR_COPY.lock().unwrap_or_else(|p| p.into_inner()).clone())
}

fn window_info(app: &AppHandle) -> Result<WindowInfo, String> {
    let window = app
        .get_window("main")
        .ok_or_else(|| "No player window.".to_string())?;
    let size = window.inner_size().map_err(|e| e.to_string())?;
    Ok(WindowInfo {
        width: size.width,
        height: size.height,
        maximized: window.is_maximized().unwrap_or(false),
        fullscreen: window.is_fullscreen().unwrap_or(false),
    })
}

#[tauri::command]
fn window_info_get(app: AppHandle) -> Result<WindowInfo, String> {
    window_info(&app)
}

/// Read-back for the mini-player proof: Windows' always-on-top flag as Tauri sees it.
#[tauri::command]
fn window_always_on_top(app: AppHandle) -> Result<bool, String> {
    let window = app
        .get_window("main")
        .ok_or_else(|| "The main window is not open.".to_string())?;
    window.is_always_on_top().map_err(|e| e.to_string())
}

/// Round 7: Home. Stops the engine's file so the view shows the start screen.
#[tauri::command]
async fn close_file(app: AppHandle) -> Result<(), String> {
    let token = load_order::LOADS.note();
    tauri::async_runtime::spawn_blocking(move || {
        load_order::LOADS.home(token, || stop_playback(&app)).unwrap_or(Ok(()))
    })
    .await
    .map_err(|e| e.to_string())?
}

// Only under the main load lock. Never call mpv with the resume lock held.
fn stop_playback(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<Mutex<ResumeStore>>();
    lock(&state).end_session();
    disk::finish();
    app.mpv().command("stop", &Vec::new(), "main").map(|_| ()).map_err(|_| {
        paths::log("playback: stop failed");
        "Could not stop playback.".to_string()
    })
}

fn load_playback(app: &AppHandle, args: &Vec<serde_json::Value>, token: u64, session: Option<u64>, attempt: u64)
    -> Result<Option<completion::Owner>, String> {
    if let Err(error) = app.mpv().command("loadfile", args, "main") {
        let _ = stop_playback(app);
        return Err(error.to_string());
    }
    Ok(completion::capture(app, token, session, attempt, args.first().and_then(|v| v.as_str())))
}

#[tauri::command]
fn save_window_state(app: AppHandle) {
    engine::save_window_state(&app);
}

#[tauri::command]
fn fit_window_to_video(app: AppHandle) -> Result<WindowInfo, String> {
    resize_to_video(&app, None)
}

#[tauri::command]
fn resize_window(app: AppHandle, percent: f64) -> Result<WindowInfo, String> {
    resize_to_video(&app, Some(percent))
}

fn video_dimensions(app: &AppHandle) -> Option<(u32, u32)> {
    let width = app
        .mpv()
        .get_property("width".into(), "int64".into(), "main".into())
        .ok()
        .and_then(|v| v.as_u64())
        .or_else(|| {
            app.mpv()
                .get_property("video-params/w".into(), "int64".into(), "main".into())
                .ok()
                .and_then(|v| v.as_u64())
        })?;
    let height = app
        .mpv()
        .get_property("height".into(), "int64".into(), "main".into())
        .ok()
        .and_then(|v| v.as_u64())
        .or_else(|| {
            app.mpv()
                .get_property("video-params/h".into(), "int64".into(), "main".into())
                .ok()
                .and_then(|v| v.as_u64())
        })?;
    if width == 0 || height == 0 {
        None
    } else {
        Some((width as u32, height as u32))
    }
}

fn resize_to_video(app: &AppHandle, percent: Option<f64>) -> Result<WindowInfo, String> {
    let (video_w, video_h) = video_dimensions(app).ok_or_else(|| "No video is playing.".to_string())?;
    let window = app
        .get_window("main")
        .ok_or_else(|| "No player window.".to_string())?;
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .ok_or_else(|| "No monitor found.".to_string())?;
    let monitor_w = monitor.size().width as f64;
    let monitor_h = monitor.size().height as f64;
    let fraction = match percent {
        Some(value) => (value / 100.0).clamp(0.25, 4.0),
        None => (monitor_w * 0.92 / video_w as f64)
            .min(monitor_h * 0.92 / video_h as f64)
            .min(1.0),
    };
    let width = (video_w as f64 * fraction).round().clamp(320.0, monitor_w * 0.96) as u32;
    let height = (video_h as f64 * fraction).round().clamp(180.0, monitor_h * 0.96) as u32;
    let x = monitor.position().x + ((monitor.size().width as i32 - width as i32) / 2);
    let y = monitor.position().y + ((monitor.size().height as i32 - height as i32) / 2);
    let _ = window.unmaximize();
    let _ = window.set_fullscreen(false);
    window
        .set_size(PhysicalSize::new(width, height))
        .map_err(|e| e.to_string())?;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;
    window_info(app)
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, on: bool) {
    if let Some(window) = app.get_window("main") {
        let _ = window.set_always_on_top(on);
    }
}

/// Tauri gives Windows only the largest frame of the icon, so the taskbar and
/// Alt+Tab would show that one shrunk. Load the frames made for the small and
/// large size of this screen from the exe instead.
#[cfg(target_os = "windows")]
fn use_native_icon_sizes(window: &tauri::Window) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowLongPtrW, LoadImageW, SendMessageW, GWLP_HINSTANCE, ICON_BIG,
        ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    let Ok(hwnd) = window.hwnd() else { return };
    let hwnd = HWND(hwnd.0);
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        unsafe {
            let exe = HINSTANCE(GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as _);
            let size = GetSystemMetrics(metric);
            // 32512 is the id tauri-build gives the exe icon.
            let id = PCWSTR(32512 as _);
            match LoadImageW(exe, id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                Ok(icon) => {
                    SendMessageW(hwnd, WM_SETICON, WPARAM(kind as _), LPARAM(icon.0 as _));
                }
                Err(e) => paths::log(&format!("window: no {size} px icon in the exe: {e}")),
            }
        }
    }
}

/// F-6: Tao 0.38 rebuilds the native style with `WS_CAPTION` even when the
/// window is meant to be undecorated, so `set_decorations(false)` alone never
/// removes the frame. Ask Tauri first (so its own state follows), then put the
/// exact bits in place with a frame-changed update. A failure is logged, never
/// swallowed.
#[cfg(target_os = "windows")]
fn apply_borderless(window: &tauri::Window, borderless: bool) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };
    window
        .set_decorations(!borderless)
        .map_err(|e| format!("the window refused the decoration change: {e}"))?;
    let hwnd = window
        .hwnd()
        .map_err(|e| format!("the window has no native handle: {e}"))?;
    let hwnd = HWND(hwnd.0);
    let (style, next) = unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let next = windowing::borderless_style(style, borderless);
        SetWindowLongW(hwnd, GWL_STYLE, next as i32);
        SetWindowPos(
            hwnd,
            HWND(std::ptr::null_mut()),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .map_err(|e| format!("the native frame could not be refreshed: {e}"))?;
        (style, next)
    };
    paths::log(&format!(
        "window: borderless={borderless}, native style {style:#010x} -> {next:#010x}"
    ));
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn apply_borderless(window: &tauri::Window, borderless: bool) -> Result<(), String> {
    window
        .set_decorations(!borderless)
        .map_err(|e| e.to_string())
}

fn set_window_borderless(window: &tauri::Window, borderless: bool) {
    if let Err(error) = apply_borderless(window, borderless) {
        paths::log(&format!("window: borderless={borderless} failed: {error}"));
    }
}

#[tauri::command]
fn set_borderless(app: AppHandle, borderless: bool) {
    if let Some(window) = app.get_window("main") {
        set_window_borderless(&window, borderless);
    }
}

#[tauri::command]
fn open_in_new_window(path: String, disk: Option<String>) -> Result<(), String> {
    let text = path.trim();
    if text.is_empty() || text.starts_with('-') {
        return Err("That is not something the player may open.".into());
    }
    if !links::is_stream_url(text) && !PathBuf::from(text).exists() {
        return Err(format!("No file found at {text}"));
    }
    let exe = std::env::current_exe().map_err(|e| format!("Could not find the player: {e}"))?;
    std::process::Command::new(exe)
        .env("GOOSEPLAYER_NEW_WINDOW", "1")
        .arg(text)
        // The new window plays the file only from the disk checked here.
        .args(disk.map(|disk| format!("--disk={disk}")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open a second window: {e}"))
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    if guard::open_https_in_browser(url.trim()) {
        Ok(())
    } else {
        Err("Only https addresses can be opened in the browser.".into())
    }
}

/// H10.1: a program in Windows' own folder, named by the API. Never a bare
/// name (Rust's search looks in the exe's folder first) and never an
/// environment variable.
fn windows_exe(name: &str) -> PathBuf {
    use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
    let needed = unsafe { GetWindowsDirectoryW(None) } as usize;
    if needed > 0 {
        let mut buffer = vec![0u16; needed];
        let written = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
        if written > 0 && written < buffer.len() {
            return PathBuf::from(String::from_utf16_lossy(&buffer[..written])).join(name);
        }
    }
    PathBuf::from(r"C:\Windows").join(name)
}

/// H10.1: a program in `System32`, named by the API.
pub fn system32_exe(name: &str) -> PathBuf {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let needed = unsafe { GetSystemDirectoryW(None) } as usize;
    if needed > 0 {
        let mut buffer = vec![0u16; needed];
        let written = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
        if written > 0 && written < buffer.len() {
            return PathBuf::from(String::from_utf16_lossy(&buffer[..written])).join(name);
        }
    }
    PathBuf::from(r"C:\Windows\System32").join(name)
}

#[cfg(not(test))]
fn shutdown_pc(seconds: u64) -> Result<(), String> {
    let secs = seconds.clamp(5, 600).to_string();
    std::process::Command::new(system32_exe("shutdown.exe"))
        .args(["/s", "/t", &secs])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not ask Windows to shut down: {e}"))
}

#[tauri::command]
fn cancel_shutdown() -> Result<(), String> {
    #[cfg(test)]
    panic!("unexpected OS cancellation in test");
    #[cfg(not(test))]
    {
        std::process::Command::new(system32_exe("shutdown.exe"))
        .arg("/a")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not cancel the shutdown: {e}"))
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    #[cfg(test)]
    { let _ = app; panic!("unexpected exit in test"); }
    #[cfg(not(test))]
    quit_now(app);
}

#[cfg(not(test))]
fn quit_now(app: AppHandle) {
    engine::save_resume_now(&app);
    engine::save_window_state(&app);
    {
        let state = app.state::<Mutex<ResumeStore>>();
        lock(&state).end_session();
    }
    engine::arm_exit_watchdog();
    if let Some(window) = app.get_window("main") {
        let _ = window.close();
    } else {
        std::process::exit(0);
    }
}

/// Explorer does not accept the `\\?\` form that `canonicalize` returns on
/// Windows. A `\\?\UNC\server\share` path becomes `\\server\share`.
fn explorer_path(path: &std::path::Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest.to_string());
    }
    path.to_path_buf()
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    let target = PathBuf::from(path);
    if !target.exists() {
        return Err("That file or folder does not exist.".into());
    }
    let canonical = target.canonicalize().map_err(|e| e.to_string())?;
    let canonical = explorer_path(&canonical);
    let folder = if canonical.is_dir() {
        canonical
    } else {
        canonical
            .parent()
            .map(|parent| parent.to_path_buf())
            .ok_or_else(|| "That file has no folder.".to_string())?
    };
    // The user's own `Folder` association decides the file manager. Spawn and
    // return: the window opening is not the app's to wait for.
    std::process::Command::new(windows_exe("explorer.exe"))
        .arg(&folder)
        .spawn()
        .map_err(|e| format!("Could not open the folder: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod library_folders_tests;
#[cfg(test)]
mod library_volume_tests;
#[cfg(test)]
mod disk_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_programs_are_started_by_their_full_path() {
        let explorer = windows_exe("explorer.exe");
        assert!(explorer.is_absolute(), "{}", explorer.display());
        assert!(explorer.ends_with(r"explorer.exe"));
        let shutdown = system32_exe("shutdown.exe");
        assert!(shutdown.is_absolute(), "{}", shutdown.display());
        let text = shutdown.to_string_lossy().to_lowercase();
        assert!(text.contains(r"\system32\"), "{}", shutdown.display());
        assert!(shutdown.ends_with(r"shutdown.exe"));
    }

    #[test]
    fn save_settings_preserves_native_fields_from_an_old_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "gp-settings-merge-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        let mut current = Settings::default();
        current.shares = vec![
            settings::Share { name: "old".into(), path: r"\\OLD\Share".into() },
            settings::Share { name: "gone".into(), path: r"\\GONE\Share".into() },
        ];
        current.media_servers = vec![
            settings::MediaServer { name: "old".into(), description: "http://old.invalid/one.xml".into() },
            settings::MediaServer { name: "gone".into(), description: "http://gone.invalid/two.xml".into() },
        ];
        let lib_new_dir = dir.join("lib-new");
        std::fs::create_dir_all(&lib_new_dir).unwrap();
        let lib_new = lib_new_dir.to_string_lossy().to_string();
        current.library_sources = vec![r"C:\Old".into(), r"C:\Gone".into()];
        current.library_scan_stamps = vec!["stamp-old".into()];
        current.last_update_check = 111;
        current.link_type_enabled = false;
        current.theme = "dark".into();
        current.volume = 80.0;
        let action = current
            .keymap
            .iter()
            .find(|binding| binding.editable)
            .unwrap()
            .action
            .clone();
        keys::rebind(&mut current.keymap, &action, "Ctrl+Alt+F12").unwrap();
        let rebound_map = current.keymap.clone();
        let state = Mutex::new(current.clone());
        settings::save_to(&path, &current).unwrap();

        // The page captured an old snapshot before any native change.
        let mut page = current.clone();
        page.volume = 55.0;
        page.theme = "light".into();

        // Native writers change their own fields while the page snapshot waits.
        let (_saved, ()) = with_settings_locked(&path, &state, |next| {
            add_share_to(next, "new", r"\\NEW\Share")?;
            next.shares.retain(|share| share.path != r"\\OLD\Share");
            next.shares.retain(|share| share.path != r"\\GONE\Share");
            Ok(())
        })
        .unwrap();
        let (_saved, ()) = with_settings_locked(&path, &state, |next| {
            next.media_servers.retain(|server| server.name != "old" && server.name != "gone");
            next.media_servers.push(settings::MediaServer {
                name: "new".into(),
                description: "http://new.invalid/one.xml".into(),
            });
            next.library_sources.retain(|source| source != r"C:\Old" && source != r"C:\Gone");
            next.library_sources.push(lib_new.clone());
            Ok(())
        })
        .unwrap();
        record_scan_stamps(&state, true, &path).unwrap();
        let (_saved, ()) = with_settings_locked(&path, &state, |next| {
            next.link_type_enabled = true;
            next.last_update_check = 222;
            Ok(())
        })
        .unwrap();

        let saved = save_settings_payload(&path, &state, page.clone()).unwrap();
        assert_eq!(saved.volume, 55.0, "ordinary page preference is applied");
        assert_eq!(saved.theme, "light");
        assert!(saved.link_type_enabled, "link type stays with its native writer");
        assert_eq!(
            saved.shares,
            vec![settings::Share { name: "new".into(), path: r"\\NEW\Share".into() }],
            "removed shares stay removed and the added one survives"
        );
        assert_eq!(
            saved.media_servers,
            vec![settings::MediaServer { name: "new".into(), description: "http://new.invalid/one.xml".into() }]
        );
        assert_eq!(saved.library_sources, vec![lib_new.clone()]);
        assert!(!saved.library_scan_stamps.is_empty(), "new scan stamps stay");
        assert!(saved.library_scan_stamps[0].contains("lib-new"), "the new stamp is for the current source");
        assert_eq!(saved.last_update_check, 222, "the automatic update stamp stays");
        assert_eq!(saved.keymap, rebound_map, "the rebound shortcut stays");
        assert_eq!(
            update::decision(true, true, "https://example.invalid/latest.json", "key", saved.last_update_check, 222 + 1000),
            update::Decision::TooSoon,
            "the next startup still respects the daily check interval"
        );

        let reloaded = settings::load_from(&path);
        assert_eq!(reloaded.volume, 55.0);
        assert_eq!(reloaded.theme, "light");
        assert!(reloaded.link_type_enabled);
        assert_eq!(reloaded.shares, saved.shares);
        assert_eq!(reloaded.media_servers, saved.media_servers);
        assert_eq!(reloaded.library_sources, saved.library_sources);
        assert_eq!(reloaded.library_scan_stamps, saved.library_scan_stamps);
        assert_eq!(reloaded.last_update_check, 222);
        assert_eq!(reloaded.keymap, rebound_map);
        assert_eq!(state.lock().unwrap().clone(), reloaded, "in-memory state matches the file");

        // Shortcuts still rebind after a stale page save, and a later page save keeps it.
        let (_next, ()) = with_settings_locked(&path, &state, |next| {
            keys::rebind(&mut next.keymap, &action, "Ctrl+Alt+F11")
        })
        .unwrap();
        let mut newer_page = saved.clone();
        newer_page.volume = 33.0;
        let saved = save_settings_payload(&path, &state, newer_page).unwrap();
        assert_eq!(
            keys::binding(&saved.keymap, &action).unwrap().chords,
            vec!["Ctrl+Alt+F11".to_string()]
        );
        assert_eq!(saved.shares.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_read_modify_save_is_serialized_against_a_native_change() {
        let dir = std::env::temp_dir().join(format!(
            "gp-settings-lock-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let state = std::sync::Arc::new(Mutex::new(Settings::default()));
        settings::save_to(&path, &state.lock().unwrap()).unwrap();

        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let native_state = state.clone();
        let native_path = path.clone();
        let native = std::thread::spawn(move || {
            with_settings_locked(&native_path, &native_state, |next| {
                next.library_sources.push(r"C:\Native".into());
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
            .unwrap();
        });
        started_rx.recv().unwrap();

        let (done_tx, done_rx) = std::sync::mpsc::channel::<Settings>();
        let page_state = state.clone();
        let page_path = path.clone();
        let page = std::thread::spawn(move || {
            let mut snapshot = Settings::default();
            snapshot.theme = "light".into();
            let saved = save_settings_payload(&page_path, &page_state, snapshot).unwrap();
            done_tx.send(saved).unwrap();
        });
        // The page save must wait for the native change to finish its save,
        // rather than replacing the file in the middle of it.
        assert!(done_rx.recv_timeout(std::time::Duration::from_millis(150)).is_err());
        release_tx.send(()).unwrap();
        native.join().unwrap();
        let saved = done_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        page.join().unwrap();
        assert_eq!(saved.library_sources, vec![r"C:\Native".to_string()]);
        assert_eq!(saved.theme, "light");
        let reloaded = settings::load_from(&path);
        assert_eq!(reloaded.library_sources, vec![r"C:\Native".to_string()]);
        assert_eq!(reloaded.theme, "light");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn incomplete_scans_keep_library_rows_and_matches_until_a_complete_pass() {
        let base = std::env::temp_dir().join(format!(
            "gp-library-scan-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root_a = base.join("root-a");
        let root_b = base.join("root-b");
        std::fs::create_dir_all(root_a.join("nested")).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();
        let a1 = root_a.join("a1 clip.mkv");
        let a2 = root_a.join("a2 clip.mkv");
        let a3 = root_a.join("nested").join("a3 clip.mkv");
        let b1 = root_b.join("b1 clip.mkv");
        std::fs::write(&a1, [1u8; 64]).unwrap();
        std::fs::write(&a2, [2u8; 64]).unwrap();
        std::fs::write(&a3, [3u8; 64]).unwrap();
        std::fs::write(&b1, [4u8; 64]).unwrap();
        let conn = history::open(&base.join("history.sqlite3")).unwrap();
        let sources = vec![
            root_a.to_string_lossy().to_string(),
            root_b.to_string_lossy().to_string(),
        ];
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert!(!pass.incomplete, "a clean scan is complete");
        assert_eq!(pass.scanned, 4);
        assert_eq!(pass.removed, 0);

        let path_a1 = a1.to_string_lossy().to_string();
        let path_a2 = a2.to_string_lossy().to_string();
        let path_a3 = a3.to_string_lossy().to_string();
        let path_b1 = b1.to_string_lossy().to_string();
        let row_id = |path: &str| -> i64 {
            let (rows, _) = history::library_rows(&conn, "", "title", 100, 0).unwrap();
            rows.into_iter().find(|row| row.path == path).unwrap().id
        };
        let id_a1 = row_id(&path_a1);
        let id_a2 = row_id(&path_a2);
        let id_a3 = row_id(&path_a3);
        let id_b1 = row_id(&path_b1);
        history::library_set_match(&conn, id_a1, 4242, "matched.jpg", Some("Manual Title"), Some(1999))
            .unwrap();
        let matched = history::library_get(&conn, id_a1).unwrap();
        assert_eq!(matched.tmdb_id, Some(4242));
        assert_eq!(matched.poster, "matched.jpg");
        let assert_matched = |conn: &rusqlite::Connection| {
            let row = history::library_get(conn, id_a1).unwrap();
            assert_eq!(row.id, id_a1, "the manually matched row keeps its ID");
            assert_eq!(row.tmdb_id, Some(4242), "the matched film survives");
            assert_eq!(row.poster, "matched.jpg", "its poster survives");
        };

        // 1. One root unavailable: nothing is pruned, every row, ID and match stays.
        let hidden_root_b = base.join("root-b-away");
        std::fs::rename(&root_b, &hidden_root_b).unwrap();
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert!(pass.incomplete);
        assert_eq!(pass.removed, 0);
        assert_eq!(history::library_get(&conn, id_b1).unwrap().tmdb_id, None);
        assert_matched(&conn);
        assert!(history::library_get(&conn, id_a2).is_some());
        assert!(history::library_get(&conn, id_a3).is_some());
        std::fs::rename(&hidden_root_b, &root_b).unwrap();

        // 2. A nested read error below a readable root is also incomplete.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(root_a.join("nested"))
                .unwrap();
            let pass = scan_library_sources(&conn, &sources).unwrap();
            assert!(pass.incomplete, "the nested folder could not be read");
            assert_eq!(pass.removed, 0);
            assert_eq!(history::library_get(&conn, id_a3).unwrap().id, id_a3);
            assert_eq!(history::library_get(&conn, id_a3).unwrap().tmdb_id, None);
            assert_matched(&conn);
            assert_eq!(history::library_get(&conn, id_b1).unwrap().id, id_b1);
            drop(held);
        }

        // 3. A capped scan suppresses pruning too.
        let pass = scan_library_sources_with_limit(&conn, &sources, 1).unwrap();
        assert!(pass.incomplete);
        assert_eq!(pass.removed, 0);
        assert_matched(&conn);
        assert!(history::library_get(&conn, id_a2).is_some());
        assert!(history::library_get(&conn, id_a3).is_some());
        assert!(history::library_get(&conn, id_b1).is_some());

        // 4. Restore access; a genuinely deleted file is pruned on a complete pass.
        std::fs::remove_file(&a2).unwrap();
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert!(!pass.incomplete);
        assert_eq!(pass.removed, 1);
        assert!(history::library_get(&conn, id_a2).is_none(), "the deleted file leaves the table");
        assert_matched(&conn);
        assert_eq!(history::library_get(&conn, id_a3).unwrap().id, id_a3);
        assert_eq!(history::library_get(&conn, id_b1).unwrap().id, id_b1);

        // 5. A readable, empty root is a complete scan: its absent file is pruned.
        std::fs::remove_file(&b1).unwrap();
        assert!(root_b.is_dir());
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert!(!pass.incomplete);
        assert_eq!(pass.removed, 1);
        assert!(history::library_get(&conn, id_b1).is_none());
        assert_matched(&conn);
        assert_eq!(history::library_get(&conn, id_a3).unwrap().id, id_a3);

        // The scan never modified the media files that remain.
        assert_eq!(std::fs::read(&a1).unwrap(), vec![1u8; 64]);
        assert_eq!(std::fs::read(&a3).unwrap(), vec![3u8; 64]);
        assert!(!a2.exists());

        // A failed scan does not mark its stamps current; a complete one does.
        let settings_path = base.join("settings.json");
        let mut settings = Settings::default();
        settings.library_sources = sources.clone();
        settings.library_scan_stamps = vec!["old stamp".into()];
        settings::save_to(&settings_path, &settings).unwrap();
        let state = Mutex::new(settings);
        record_scan_stamps(&state, false, &settings_path).unwrap();
        let reloaded = settings::load_from(&settings_path);
        assert!(reloaded.library_scan_stamps.is_empty());
        assert!(library_scan::due(&reloaded.library_scan_stamps, &reloaded.library_sources).0);
        record_scan_stamps(&state, true, &settings_path).unwrap();
        let reloaded = settings::load_from(&settings_path);
        assert!(!reloaded.library_scan_stamps.is_empty());
        assert!(!library_scan::due(&reloaded.library_scan_stamps, &reloaded.library_sources).0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stale_second_window_settings_save_preserves_native_changes() {
        let dir = std::env::temp_dir().join(format!(
            "gp-settings-cross-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let initial = Settings::default();
        settings::save_to(&path, &initial).unwrap();
        let process_a = Mutex::new(initial.clone());
        let process_b = Mutex::new(initial.clone());
        let mut cached_b = initial.clone();
        cached_b.volume = 36.0;

        // A adds a server, a share and a library folder.
        let (_saved, ()) = with_settings_locked(&path, &process_a, |next| {
            add_server_to(next, "Test server", "http://example.invalid/one.xml")?;
            add_share_to(next, "Test share", r"\\NAS\Media")?;
            add_library_source_to(next, r"C:\Media")?;
            Ok(())
        })
        .unwrap();

        // B saves its stale snapshot with changed volume.
        let saved = save_settings_payload(&path, &process_b, cached_b).unwrap();
        assert_eq!(saved.volume, 36.0);
        assert_eq!(saved.media_servers.len(), 1, "A's server survives B's stale save");
        assert_eq!(saved.shares.len(), 1);
        assert_eq!(saved.library_sources, vec![r"C:\Media".to_string()]);
        let reloaded = settings::load_from(&path);
        assert_eq!(reloaded.media_servers.len(), 1);
        assert_eq!(reloaded.volume, 36.0);
        assert_eq!(process_b.lock().unwrap().media_servers.len(), 1);

        // Reverse order: B saves volume first, then A's native writer adds
        // another server on the latest disk state.
        let mut cached_b2 = Settings::default();
        cached_b2.theme = "light".into();
        let saved = save_settings_payload(&path, &process_b, cached_b2).unwrap();
        assert_eq!(saved.theme, "light");
        let (saved, ()) = with_settings_locked(&path, &process_a, |next| {
            add_server_to(next, "Second", "http://example.invalid/two.xml")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(saved.media_servers.len(), 2);
        assert_eq!(saved.theme, "light");
        assert_eq!(settings::load_from(&path).media_servers.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_additions_stop_at_the_validated_limits() {
        let mut settings = Settings::default();
        for index in 1..=20 {
            add_server_to(&mut settings, &format!("s{index}"), &format!("http://example.invalid/{index}.xml"))
                .unwrap();
        }
        assert_eq!(settings.media_servers.len(), 20);
        add_server_to(&mut settings, "s21", "http://example.invalid/21.xml").unwrap();
        settings.validate();
        assert_eq!(settings.media_servers.len(), 20, "the validated state keeps 20");
        assert!(!browse::places(&settings.shares, &settings.media_servers)
            .iter()
            .any(|place| place.label == "s21"));

        for index in 1..=20 {
            add_share_to(&mut settings, &format!("sh{index}"), &format!(r"\\NAS\Share{index}")).unwrap();
        }
        assert_eq!(settings.shares.len(), 20);
        add_share_to(&mut settings, "sh21", r"\\NAS\Share21").unwrap();
        settings.validate();
        assert_eq!(settings.shares.len(), 20);
        assert!(!settings.shares.iter().any(|share| share.name == "sh21"));

        let mut settings = Settings::default();
        for index in 1..=20 {
            add_library_source_to(&mut settings, &format!(r"C:\Library{index}")).unwrap();
        }
        assert_eq!(settings.library_sources.len(), 20);
        add_library_source_to(&mut settings, r"C:\Library21").unwrap();
        settings.validate();
        assert_eq!(settings.library_sources.len(), 20);
    }

    #[test]
    fn a_scan_whose_sources_change_mid_pass_is_stale_and_keeps_rows_due() {
        let base = std::env::temp_dir().join(format!(
            "gp-scan-stale-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        let other = base.join("other");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(root.join("a clip.mkv"), b"x").unwrap();
        std::fs::write(root.join("b clip.mkv"), b"x").unwrap();
        let sources = vec![root.to_string_lossy().to_string()];
        let conn = history::open(&base.join("history.sqlite3")).unwrap();
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert_eq!(pass.scanned, 2);

        let mut settings = Settings::default();
        settings.library_sources = sources.clone();
        let snapshot = capture_scan_snapshot(&settings);
        assert!(scan_snapshot_fresh(&settings, &snapshot));

        // Mid-scan: B is removed (a prune would delete its row); the enumeration
        // saw only A, and the folder stamp changed after the snapshot.
        std::fs::remove_file(root.join("b clip.mkv")).unwrap();
        let raw = scan_raw_sources(&sources, library_scan::SCAN_LIMIT);
        assert_eq!(raw.scanned.len(), 1);
        assert!(!scan_snapshot_fresh(&settings, &snapshot), "folder change is stale");
        let pass = apply_scan(&conn, &raw, false, || true).unwrap();
        assert!(pass.incomplete);
        assert_eq!(pass.removed, 0, "a stale pass suppresses pruning");
        let (rows, _) = history::library_rows(&conn, "", "title", 100, 0).unwrap();
        assert!(rows.iter().any(|row| row.path.ends_with("b clip.mkv")), "B's row survives");

        // A changed configured source list is stale too.
        let mut changed = settings.clone();
        changed.library_sources.push(other.to_string_lossy().to_string());
        assert!(!scan_snapshot_fresh(&changed, &snapshot));

        // A stale scan leaves the retry signal due.
        let settings_path = base.join("settings.json");
        settings::save_to(&settings_path, &settings).unwrap();
        let state = Mutex::new(settings);
        record_scan_stamps_after(&state, true, &settings_path, Some(&snapshot)).unwrap();
        let reloaded = settings::load_from(&settings_path);
        assert!(reloaded.library_scan_stamps.is_empty());
        assert!(library_scan::due(&reloaded.library_scan_stamps, &reloaded.library_sources).0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn nested_changes_are_detected_and_only_configured_sources_block_pruning() {
        let base = std::env::temp_dir().join(format!(
            "gp-scan-nested-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("library");
        let child = root.join("Season 1");
        let outside = base.join("outside");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let keep = child.join("Keep.mkv");
        std::fs::write(&keep, b"x").unwrap();
        let conn = history::open(&base.join("history.sqlite3")).unwrap();
        let sources = vec![root.to_string_lossy().to_string()];
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert_eq!(pass.scanned, 1);
        let keep_path = keep.to_string_lossy().to_string();
        let id = history::library_upsert(&conn, &keep_path, "Keep", "other", None, 1, 1).unwrap();
        history::library_set_match(&conn, id, 999, "manual.jpg", None, None).unwrap();
        let mut settings = Settings::default();
        settings.library_sources = sources.clone();
        let snapshot = capture_scan_snapshot(&settings);
        assert!(scan_snapshot_fresh(&settings, &snapshot));

        // A change one folder down (removal then restoration) changes the
        // snapshot even when the root's own time does not move.
        let away = base.join("temporarily-missing");
        std::fs::rename(&keep, &away).unwrap();
        let raw_without = scan_raw_sources(&sources, library_scan::SCAN_LIMIT);
        assert_eq!(raw_without.scanned.len(), 0);
        // Restore before cleanup. The snapshot must be stale and protect the row.
        std::fs::rename(&away, &keep).unwrap();
        assert!(!scan_snapshot_fresh(&settings, &snapshot), "a nested restoration must be detected");
        let pass = apply_scan(&conn, &raw_without, true, || {
            scan_snapshot_fresh(&settings, &snapshot)
        })
        .unwrap();
        assert!(pass.incomplete, "a nested change marks the scan incomplete");
        assert_eq!(pass.removed, 0);
        let restored = history::library_get(&conn, id).expect("the matched row survives");
        assert_eq!(restored.id, id);
        assert_eq!(restored.tmdb_id, Some(999));
        assert_eq!(restored.poster, "manual.jpg");

        // A nested addition is a change below the root too, and makes a scan due.
        let snapshot_add = capture_scan_snapshot(&settings);
        let saved: Vec<String> = snapshot_add.stamps.iter().flatten().cloned().collect();
        assert!(!library_scan::due(&saved, &sources).0, "the captured tree is current before the addition");
        let added = child.join("Added.mkv");
        std::fs::write(&added, b"x").unwrap();
        assert!(!scan_snapshot_fresh(&settings, &snapshot_add), "a nested addition must be detected");
        assert!(
            library_scan::due(&saved, &sources).0,
            "a nested addition makes the saved stamps due"
        );

        // A missing child directory or a removed source is uncertain and stale.
        let snapshot_missing = capture_scan_snapshot(&settings);
        let child_away = base.join("child-away");
        std::fs::rename(&child, &child_away).unwrap();
        assert!(!scan_snapshot_fresh(&settings, &snapshot_missing), "a missing nested folder is stale");
        assert!(library_scan::due(&[], &sources).0, "a missing folder leaves a scan due");
        std::fs::rename(&child_away, &child).unwrap();
        let snapshot_source = capture_scan_snapshot(&settings);
        let mut changed = settings.clone();
        changed.library_sources.clear();
        assert!(!scan_snapshot_fresh(&changed, &snapshot_source), "removing a source is stale");

        // Stable deletion prunes even when unrelated files exist outside the
        // configured source and excluded files sit inside it.
        std::fs::write(&outside.join("Season 1 Keep.mkv"), b"x").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::remove_file(&keep).unwrap();
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert!(!pass.incomplete, "excluded non-media and outside files are not reasons to skip");
        assert_eq!(pass.removed, 1);
        assert!(history::library_get(&conn, id).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_restored_matched_row_survives_a_stale_prune_and_a_genuine_delete_removes_it() {
        let base = std::env::temp_dir().join(format!(
            "gp-scan-restore-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("library");
        std::fs::create_dir_all(&root).unwrap();
        let keep = root.join("Keep.mkv");
        std::fs::write(&keep, b"x").unwrap();
        let conn = history::open(&base.join("history.sqlite3")).unwrap();
        let sources = vec![root.to_string_lossy().to_string()];
        let pass = scan_library_sources(&conn, &sources).unwrap();
        assert_eq!(pass.scanned, 1);
        let keep_path = keep.to_string_lossy().to_string();
        let id = history::library_upsert(&conn, &keep_path, "Keep", "other", None, 1, 1).unwrap();
        history::library_set_match(&conn, id, 999, "manual.jpg", None, None).unwrap();
        assert_eq!(history::library_get(&conn, id).unwrap().tmdb_id, Some(999));

        // The filesystem change arrives just after the prune commits: the
        // reversible prune must restore the row with its ID, match and poster.
        let raw = RawScan {
            scanned: Vec::new(),
            incomplete: false,
        };
        let mut checks = 0;
        let pass = apply_scan(&conn, &raw, true, || {
            checks += 1;
            checks <= 2 // fresh before delete and before commit; stale after commit
        })
        .unwrap();
        assert!(pass.incomplete, "post-commit change marks the scan incomplete");
        assert_eq!(pass.removed, 0, "a stale prune counts as no removal");
        let restored = history::library_get(&conn, id).expect("the row is restored");
        assert_eq!(restored.tmdb_id, Some(999));
        assert_eq!(restored.poster, "manual.jpg");

        // A stable pass with the same absence is a genuine deletion.
        let pass = apply_scan(&conn, &raw, true, || true).unwrap();
        assert!(!pass.incomplete);
        assert_eq!(pass.removed, 1);
        assert!(history::library_get(&conn, id).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn explorer_paths_lose_the_verbatim_prefix() {
        assert_eq!(
            explorer_path(std::path::Path::new(r"\\?\C:\Users\example\Pictures")),
            PathBuf::from(r"C:\Users\example\Pictures")
        );
        assert_eq!(
            explorer_path(std::path::Path::new(r"\\?\UNC\server\share\clip.mp4")),
            PathBuf::from(r"\\server\share\clip.mp4")
        );
        assert_eq!(
            explorer_path(std::path::Path::new(r"C:\plain\path")),
            PathBuf::from(r"C:\plain\path")
        );
    }

    #[test]
    fn a_test_run_copy_never_touches_the_clipboard() {
        // F10.1 Major: the gate itself is pinned here. `write` must not run.
        *OCR_COPY.lock().unwrap_or_else(|p| p.into_inner()) = String::new();
        let answer = copy_ocr_text_with("abc".into(), true, |_| {
            panic!("the clipboard writer must not run in a test run")
        })
        .expect("a test-run copy succeeds");
        assert_eq!(answer, "copy: 3 characters (test run)");
        assert_eq!(
            OCR_COPY.lock().unwrap_or_else(|p| p.into_inner()).as_str(),
            "abc"
        );

        // A multibyte string counts characters, not bytes.
        let answer = copy_ocr_text_with("goose ✨".into(), true, |_| panic!("no clipboard"))
            .expect("a test-run copy succeeds");
        assert_eq!(answer, "copy: 7 characters (test run)");
    }

    #[test]
    fn a_protected_copy_uses_the_writer_once() {
        let seen = std::sync::Arc::new(Mutex::new(String::new()));
        let sink = seen.clone();
        let answer = copy_ocr_text_with("hello".into(), false, move |text| {
            *sink.lock().unwrap_or_else(|p| p.into_inner()) = text;
            Ok(())
        })
        .expect("a protected copy succeeds");
        assert_eq!(answer, "Copied 5 characters.");
        assert_eq!(
            seen.lock().unwrap_or_else(|p| p.into_inner()).as_str(),
            "hello"
        );
    }
}

fn current_title(app: &AppHandle) -> String {
    app.mpv()
        .get_property("media-title".into(), "string".into(), "main".into())
        .ok()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            app.mpv()
                .get_property("filename".into(), "string".into(), "main".into())
                .ok()
                .and_then(|v| v.as_str().map(|s| s.to_string()))
        })
        .unwrap_or_else(|| "GoosePlayer".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(single_instance: bool) {
    // H7: one process-level TLS provider for every client in the app. The
    // updater's own download step builds a rustls client without installing
    // one (its check step does), and rustls panics rather than guessing.
    let _ = rustls::crypto::ring::default_provider().install_default();
    // H1: the identity follows the data folder. A run on any folder that is not
    // positively the user's real one gets `.scratch`, so `tauri-plugin-single-
    // instance` (mutex, window class, hand-over) never joins the owner's player,
    // and the main view's WebView2 folder moves with it.
    let mut context = tauri::generate_context!();
    let base = context.config().identifier.clone();
    let data_dir = paths::data_dir();
    let identity_is_real = guard::folder_is_real(&data_dir, guard::real_data_dir().as_deref());
    let identity = guard::identifier_for(&base, &data_dir, guard::real_data_dir().as_deref());
    if identity != base {
        context.config_mut().identifier = identity;
    }
    // H1: a scratch identity's main view profile goes inside the app's own data
    // folder (an absolute path, so Windows' known folder cannot pull it back
    // into the owner's profile). The real identity keeps building the window
    // from the config exactly as before.
    let main_view_dir = paths::main_view_data_dir(&data_dir, identity_is_real);
    let window_config = if main_view_dir.is_some() {
        let config = context.config().app.windows.first().cloned();
        context.config_mut().app.windows.clear();
        config
    } else {
        None
    };
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_libmpv::init());
    if single_instance {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            instance::received(app, argv, std::path::Path::new(&cwd));
        }));
    }
    builder
        .setup(move |app| {
            // H1: build the main window ourselves only in a scratch run, with
            // its WebView2 folder inside the data folder. The real run already
            // got its window from the config above `setup`.
            if let (Some(config), Some(dir)) = (window_config, main_view_dir) {
                if let Err(error) = std::fs::create_dir_all(&dir) {
                    paths::log(&format!(
                        "paths: could not make the main view folder ({:?})",
                        error.kind()
                    ));
                }
                match tauri::WebviewWindowBuilder::from_config(app.handle(), &config) {
                    Ok(window) => {
                        if window.data_directory(dir).build().is_err() {
                            paths::log("paths: the main window could not be built");
                        } else {
                            paths::log("paths: scratch identity, the main view uses a scratch profile");
                        }
                    }
                    Err(_) => paths::log("paths: the main window config could not be read"),
                }
            }
            // F3.2: one line if the owner's own run sees the test variables.
            secrets::warn_about_test_variables();
            let settings = settings::load_from(&paths::settings_file());
            instance::log_startup(std::env::args_os());
            let saved_window = engine::load_window_state();
            app.manage(Mutex::new(settings.clone()));
            app.manage(Mutex::new(resume::load_store()));
            app.manage(Mutex::new(saved_window.clone()));
            app.manage(Mutex::new(RecentFolders::default()));
            app.manage(UpdateState::default());

            engine::init_mpv(&app.handle().clone());
            // F9.5: a crash can leave a sync-*.wav; no sync is running at boot.
            let _ = sync::clean_stale(&paths::temp_dir(), false);
            smtc::start(app.handle().clone());
            youtube::start(app.handle().clone());

            if let Some(window) = app.get_window("main") {
                #[cfg(target_os = "windows")]
                use_native_icon_sizes(&window);
                let monitors: Vec<windowing::Rect> = window
                    .available_monitors()
                    .map(|list| {
                        list.into_iter()
                            .map(|monitor| windowing::Rect {
                                x: monitor.position().x,
                                y: monitor.position().y,
                                width: monitor.size().width,
                                height: monitor.size().height,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (work_area, scale) = window
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .map(|monitor| {
                        let area = monitor.work_area();
                        let rect = windowing::Rect {
                            x: area.position.x,
                            y: area.position.y,
                            width: area.size.width,
                            height: area.size.height,
                        };
                        (rect, monitor.scale_factor())
                    })
                    .unwrap_or((windowing::Rect { x: 0, y: 0, width: 1920, height: 1080 }, 1.0));
                let restored = windowing::restore(&saved_window, &monitors, &work_area, scale);
                // Place before size: a move to a screen with another scaling resizes the window.
                let _ = window.set_position(PhysicalPosition::new(restored.x, restored.y));
                let _ = window.set_size(PhysicalSize::new(restored.width, restored.height));
                if restored.maximized {
                    let _ = window.maximize();
                }
                set_window_borderless(&window, settings.borderless);
                let _ = window.set_always_on_top(settings.always_on_top == "always");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let app = window.app_handle();
                engine::save_resume_now(app);
                engine::save_window_state(app);
                {
                    let state = app.state::<Mutex<ResumeStore>>();
                    lock(&state).end_session();
                }
                engine::arm_exit_watchdog();
                // The engine plugin holds this close back, then looks for a window
                // with one view only. With the YouTube view there it finds none.
                if let Some(view) = app.get_webview(youtube::LABEL) {
                    let _ = view.close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            get_settings,
            save_settings,
            rebind_shortcut,
            reset_shortcuts,
            plan_open,
            plan_paths,
            browse_places,
            browse_list,
            browse_recent,
            add_share,
            remove_share,
            add_server,
            remove_server,
            dlna_discover,
            dlna_browse,
            library_sources,
            library_open_scan_due,
            library_add_source,
            library_track_folder,
            library_offline_sources,
            disk::source_disks,
            disk::source_lost,
            disk::legacy_resume,
            library_remove_source,
            library_scan,
            library_list,
            library_poster,
            library_find_match,
            library_set_match_choice,
            tmdb_status,
            tmdb_save,
            tmdb_remove,
            tmdb_test,
            update_check,
            update_download,
            update_install,
            update_status,
            wait_mpv,
            get_resume,
            save_resume,
            clear_resume,
            flush_resume,
            resolve_link,
            start_engine,
            take_screenshot,
            ocr_languages,
            ocr_picture,
            copy_ocr_text,
            ocr_last_copy,
            window_info_get,
            window_always_on_top,
            close_file,
            save_window_state,
            fit_window_to_video,
            resize_window,
            set_always_on_top,
            set_borderless,
            set_ambient_glow,
            set_upscale_preset,
            export::export_clip,
            export::export_status,
            export::export_cancel,
            sync::fix_timing,
            sync::sync_status,
            sync::sync_cancel,
            sync::sync_temp_clean,
            sync::timing_reset,
            sync::timing_restore,
            sync::timing_undo,
            picture_subs::picture_subs_convert,
            picture_subs::picture_subs_status,
            picture_subs::picture_subs_cancel,
            opensubtitles::os_status,
            opensubtitles::os_save,
            opensubtitles::os_remove,
            opensubtitles::os_test,
            opensubtitles::os_search,
            opensubtitles::os_download,
            history::subs_for_video,
            quit_app,
            reveal_path,
            open_in_new_window,
            open_external,
            cancel_shutdown,
            history::history_record,
            history::history_recent,
            history::history_in_progress,
            history::history_search,
            history::history_resume,
            history::history_clear,
            history::history_clear_one,
            history::history_clear_in_progress,
            history::history_remove_recent,
            history::queue_get,
            history::queue_set,
            history::queue_reorder_cmd,
            history::queue_save,
            history::queue_load,
            thumbs::thumb_at,
            thumbs::thumb_cache_info,
            sleep::sleep_start,
            sleep::sleep_cancel,
            mpv_guard::mpv_command,
            mpv_guard::mpv_set_property,
            mpv_guard::mpv_get_property,
            mpv_guard::mpv_load,
            completion::playback_state,
            completion::playback_intent,
            completion::completion_action,
            youtube::youtube_open,
            youtube::youtube_open_waiting,
            youtube::youtube_close,
            youtube::youtube_visible,
            youtube::youtube_bounds,
            youtube::youtube_navigate,
            youtube::youtube_history,
            youtube::youtube_mini,
            youtube::youtube_status,
            youtube::youtube_probe,
            youtube::youtube_key_probe,
            linktype::set_link_type,
            linktype::link_type_status,
            ytdlp::yt_tools_status,
            ytdlp::yt_install,
            ytdlp::yt_update,
            ytdlp::yt_resolve,
            ytdlp::yt_play,
        ])
        .run(context)
        .expect("error while running GoosePlayer");
}
