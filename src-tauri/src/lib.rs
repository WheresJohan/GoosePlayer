#[cfg(test)]
mod acl_check;
#[cfg(test)]
mod version_check;
mod browse;
mod dlna;
mod engine;
mod export;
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
mod media_sessions;
mod mpv_guard;
mod ocr;
mod paths;
mod picture_subs;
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

/// H6: the page owns every setting except this one. Flipping
/// `link_type_enabled` is the registry step in `set_link_type`'s job, so keep
/// whatever the current state says instead of trusting the page payload.
fn settings_with_current_link_type(mut settings: Settings, current: &Settings) -> Settings {
    settings.link_type_enabled = current.link_type_enabled;
    settings
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, Mutex<Settings>>,
    settings: settings::Settings,
) -> Result<settings::Settings, String> {
    let mut settings = settings_with_current_link_type(settings, &lock(&state));
    settings.validate();
    settings::save_to(&paths::settings_file(), &settings)?;
    {
        let mut guard = lock(&state);
        *guard = settings.clone();
    }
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
    let mut next = lock(&state).clone();
    keys::rebind(&mut next.keymap, &action, &chord)?;
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    {
        let mut guard = lock(&state);
        *guard = next.clone();
    }
    Ok(next)
}

#[tauri::command]
fn reset_shortcuts(state: State<'_, Mutex<Settings>>) -> Result<settings::Settings, String> {
    let mut next = lock(&state).clone();
    next.keymap = keys::reset_keymap();
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    {
        let mut guard = lock(&state);
        *guard = next.clone();
    }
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
            .filter(|parent| !parent.is_empty()),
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
    let mut next = lock(&state).clone();
    add_share_to(&mut next, &name, &path)?;
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(browse::places(&next.shares, &next.media_servers))
}

#[tauri::command]
fn remove_share(
    state: State<'_, Mutex<Settings>>,
    path: String,
) -> Result<Vec<browse::Place>, String> {
    let mut next = lock(&state).clone();
    next.shares
        .retain(|share| !share.path.eq_ignore_ascii_case(path.trim()));
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(browse::places(&next.shares, &next.media_servers))
}

#[tauri::command]
fn add_server(
    state: State<'_, Mutex<Settings>>,
    name: String,
    description: String,
) -> Result<Vec<browse::Place>, String> {
    let mut next = lock(&state).clone();
    let text = description.trim();
    if !(text.starts_with("http://") || text.starts_with("https://")) {
        return Err("That media server has no usable address.".into());
    }
    if next
        .media_servers
        .iter()
        .any(|server| server.description == text)
    {
        return Err("That media server is already in the list.".into());
    }
    next.media_servers.push(settings::MediaServer {
        name: name.trim().to_string(),
        description: text.to_string(),
    });
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(browse::places(&next.shares, &next.media_servers))
}

#[tauri::command]
fn remove_server(
    state: State<'_, Mutex<Settings>>,
    description: String,
) -> Result<Vec<browse::Place>, String> {
    let mut next = lock(&state).clone();
    next.media_servers
        .retain(|server| server.description != description.trim());
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(browse::places(&next.shares, &next.media_servers))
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

fn library_sources_of(settings: &Settings) -> Vec<String> {
    settings.library_sources.clone()
}

#[tauri::command]
fn library_sources(state: State<'_, Mutex<Settings>>) -> Vec<String> {
    library_sources_of(&lock(&state))
}

/// G4.1: "when the Library opens and the time of a source folder has changed
/// since the last scan". Answers now and remembers the new stamps.
#[tauri::command]
fn library_open_scan_due(state: State<'_, Mutex<Settings>>) -> Result<bool, String> {
    let mut next = lock(&state).clone();
    let (due, stamps) = library_scan::due(&next.library_scan_stamps, &next.library_sources);
    if due {
        next.library_scan_stamps = stamps;
        next.validate();
        settings::save_to(&paths::settings_file(), &next)?;
        *lock(&state) = next;
    }
    Ok(due)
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
    let path = folder.to_string();
    let mut next = lock(&state).clone();
    if !next
        .library_sources
        .iter()
        .any(|kept| kept.eq_ignore_ascii_case(path.trim()))
    {
        next.library_sources.push(path.trim().to_string());
    }
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(library_sources_of(&next))
}

#[tauri::command]
fn library_remove_source(
    state: State<'_, Mutex<Settings>>,
    path: String,
) -> Result<Vec<String>, String> {
    let mut next = lock(&state).clone();
    next.library_sources
        .retain(|kept| !kept.eq_ignore_ascii_case(path.trim()));
    next.validate();
    settings::save_to(&paths::settings_file(), &next)?;
    *lock(&state) = next.clone();
    Ok(library_sources_of(&next))
}

/// G4.1/G4.5: one scan of every source folder, then a TMDB lookup for the
/// files without a match and a poster for each new match.
#[tauri::command]
async fn library_scan(state: State<'_, Mutex<Settings>>) -> Result<ScanSummary, String> {
    let settings = lock(&state).clone();
    let sources = settings.library_sources.clone();
    if sources.is_empty() {
        return Ok(ScanSummary {
            scanned: 0,
            matched: 0,
            posters: 0,
            removed: 0,
            message: "No folder is in the library yet. Add one first.".into(),
        });
    }
    let test_run = guard::is_test_run();
    let key = secrets::tmdb_load();
    let base = tmdb::base_url(test_run);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let conn = history::open_default()?;
        let mut scanned: Vec<library_scan::Scanned> = Vec::new();
        for source in &sources {
            if scanned.len() >= library_scan::SCAN_LIMIT {
                break;
            }
            let room = library_scan::SCAN_LIMIT - scanned.len();
            scanned.extend(library_scan::scan_folder(std::path::Path::new(source), room));
        }
        let complete = scanned.len() < library_scan::SCAN_LIMIT;
        let mut keep = std::collections::HashSet::new();
        for file in &scanned {
            history::library_upsert(
                &conn,
                &file.path,
                &file.title,
                &file.kind,
                file.year,
                file.size,
                file.file_time,
            )?;
            keep.insert(file.path.clone());
        }
        let removed = if complete {
            history::library_prune(&conn, &keep)?
        } else {
            0
        };
        let mut matched = 0usize;
        let mut posters = 0usize;
        let mut message = String::new();
        if !key.trim().is_empty() {
            let mut limiter = tmdb::Limiter::new();
            let refresh_before = now_ms() - history::TMDB_REFRESH_MS;
            let waiting =
                history::library_needing_match(&conn, tmdb::CALLS_PER_SCAN as i64, refresh_before)?;
            for (id, title, kind) in waiting {
                if limiter.exhausted() {
                    message = tmdb::Failure::LimitReached.message();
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
                                    message = error;
                                }
                            }
                        }
                        history::library_set_match(&conn, id, found.id, &poster, None, None)?;
                        matched += 1;
                    }
                    Ok(None) => {}
                    Err(failure) => {
                        message = failure.message();
                        break;
                    }
                }
            }
        } else if !scanned.is_empty() {
            message = tmdb::Failure::NoKey.message();
        }
        // A unit test of the scan keeps its rows on this connection.
        Ok::<ScanSummary, String>(ScanSummary {
            scanned: scanned.len(),
            matched,
            posters,
            removed,
            message,
        })
    })
    .await
    .map_err(|error| format!("The scan failed: {error}"))??;
    Ok(result)
}

/// G4.7: one page of the grid.
#[tauri::command]
fn library_list(
    query: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<serde_json::Value, String> {
    let conn = history::open_default()?;
    let (rows, total) = history::library_rows(
        &conn,
        &query.unwrap_or_default(),
        &sort.unwrap_or_else(|| "title".into()),
        limit.unwrap_or(60),
        offset.unwrap_or(0),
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
        let mut next = settings.clone();
        next.last_update_check = now_ms();
        settings::save_to(&paths::settings_file(), &next)?;
        *lock(&state) = next;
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
    let settings_now = lock(&state).clone();
    settings::save_to(&paths::settings_file(), &settings_now)?;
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
    let store = lock(&state);
    store.point_for(&path)
}

#[tauri::command]
fn save_resume(
    state: State<'_, Mutex<ResumeStore>>,
    path: String,
    position: f64,
    duration: f64,
) {
    let mut store = lock(&state);
    if store.record(&path, position, duration) {
        store.prune();
        let _ = store.save();
    }
}

#[tauri::command]
fn clear_resume(state: State<'_, Mutex<ResumeStore>>, path: String) {
    let mut store = lock(&state);
    if store.clear(&path) {
        let _ = store.save();
    }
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
fn close_file() {
    engine::submit("stop", Vec::new());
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
fn open_in_new_window(path: String) -> Result<(), String> {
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

#[tauri::command]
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
    std::process::Command::new(system32_exe("shutdown.exe"))
        .arg("/a")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not cancel the shutdown: {e}"))
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    engine::save_resume_now(&app);
    engine::save_window_state(&app);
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
    fn save_settings_keeps_the_current_link_type_switch() {
        let mut current = Settings::default();
        current.link_type_enabled = false;
        let mut payload = Settings::default();
        payload.link_type_enabled = true;
        payload.theme = "light".into();
        let stored = settings_with_current_link_type(payload.clone(), &current);
        assert!(!stored.link_type_enabled);
        assert_eq!(stored.theme, "light", "all other fields still come from the page");

        current.link_type_enabled = true;
        payload.link_type_enabled = false;
        let stored = settings_with_current_link_type(payload, &current);
        assert!(stored.link_type_enabled);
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
            shutdown_pc,
            cancel_shutdown,
            history::history_record,
            history::history_recent,
            history::history_in_progress,
            history::history_search,
            history::history_resume,
            history::history_clear,
            history::history_clear_one,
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
