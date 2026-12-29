use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_libmpv::MpvExt;

use crate::paths;
use crate::resume::ResumeStore;
use crate::settings::Settings;
use crate::stats::{self, LiveStats, StatsProvider};
use crate::windowing::{is_mini, WindowState};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub fullscreen: bool,
}

struct MpvSource<'a> {
    app: &'a AppHandle,
}

impl StatsProvider for MpvSource<'_> {
    fn get(&self, name: &str, format: &str) -> Option<serde_json::Value> {
        self.app
            .mpv()
            .get_property(name.to_string(), format.to_string(), "main")
            .ok()
    }
}

pub fn snapshot(app: &AppHandle) -> LiveStats {
    stats::build(&MpvSource { app })
}

/// The guard options as mpv reports them (the list has no brackets).
pub const WHITELIST_READ_BACK: &str =
    "protocol_whitelist=http,https,tls,tcp,udp,rtp,crypto,httpproxy,data";

/// The player's own engine also has a time limit, in microseconds: FFmpeg's
/// rtsp reader has none, so a silent server loaded without end.
pub const MAIN_READ_BACK: &str =
    "protocol_whitelist=http,https,tls,tcp,udp,rtp,crypto,httpproxy,data,timeout=30000000";

/// What each engine must have taken at its start. A start option that mpv
/// refuses makes the wrapper hang (Gotchas), so this is read back after the
/// instance answers, before it may load anything.
pub fn expected_guard(label: &str) -> Vec<(&'static str, &'static str)> {
    match label {
        "thumb" => vec![
            ("options/demuxer-lavf-o", WHITELIST_READ_BACK),
            ("options/access-references", "no"),
            ("options/ytdl", "no"),
        ],
        // F9: the analysis engine reads only the file the player already has.
        // I2: the export engine reads the one local file the player has.
        "export" => vec![
            ("options/demuxer-lavf-o", WHITELIST_READ_BACK),
            ("options/access-references", "no"),
            ("options/ytdl", "no"),
        ],
        // F-8: the clip measuring engine loads the clip the app just wrote.
        "measure" => vec![
            ("options/demuxer-lavf-o", WHITELIST_READ_BACK),
            ("options/access-references", "no"),
            ("options/ytdl", "no"),
        ],
        // F10.2: the picture-subtitle engine reads the same local file and
        // renders its subtitle track without a window.
        "pic" => vec![
            ("options/demuxer-lavf-o", WHITELIST_READ_BACK),
            ("options/access-references", "no"),
            ("options/ytdl", "no"),
        ],
        label if label.starts_with("sync") => vec![
            ("options/demuxer-lavf-o", WHITELIST_READ_BACK),
            ("options/access-references", "no"),
            ("options/ytdl", "no"),
        ],
        _ => vec![
            ("options/demuxer-lavf-o", MAIN_READ_BACK),
            ("options/access-references", "yes"),
            ("options/ytdl", "no"),
            ("options/tls-verify", "yes"),
        ],
    }
}

/// Pure compare, with the value forms mpv returns.
pub fn verify_guard(
    expected: &[(&str, &str)],
    read: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, String> {
    let mut values = Vec::new();
    for (name, want) in expected {
        let Some(got) = read(name) else {
            return Err(format!("{name} could not be read back"));
        };
        if got != *want {
            return Err(format!("{name} is “{got}”, expected “{want}”"));
        }
        values.push((name.to_string(), got));
    }
    Ok(values)
}

/// A6: the two fixed values behind one glow strength. `None` refuses a name
/// the page sent; the page never sends the option values themselves.
pub fn glow_values(strength: &str) -> Option<(&'static str, f64)> {
    match strength {
        "off" => Some(("color", 0.0)),
        "soft" => Some(("blur", 40.0)),
        "medium" => Some(("blur", 80.0)),
        "strong" => Some(("blur", 160.0)),
        _ => None,
    }
}

/// A6.2: the two options the settings ask for at engine start.
fn glow_start_options(strength: &str) -> Option<(&'static str, f64)> {
    let (mode, radius) = glow_values(strength)?;
    if mode == "blur" {
        Some((mode, radius))
    } else {
        None
    }
}

/// The list of root certificates next to the engine files. The engine reads
/// only the roots that Windows already holds, and a new Windows holds few: it
/// fetches the others when a program uses Windows' own check, which the engine
/// does not. Only the main engine opens links; the others refuse them.
fn root_list() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    root_list_in(exe.parent()?)
}

fn root_list_in(program_folder: &std::path::Path) -> Option<std::path::PathBuf> {
    let list = program_folder.join("lib").join("cacert.pem");
    if list.is_file() {
        return Some(list);
    }
    paths::log("mpv: lib\\cacert.pem is missing; only the roots in Windows count");
    None
}

fn mpv_config(
    test_run: bool,
    roots: Option<std::path::PathBuf>,
    glow: Option<(&'static str, f64)>,
    lang: Vec<(&'static str, String)>,
    glsl: String,
) -> Result<tauri_plugin_libmpv::MpvConfig, serde_json::Error> {
    let mut initial = serde_json::json!({
        "vo": "gpu-next",
        "hwdec": "auto-safe",
        "keep-open": "yes",
        "target-colorspace-hint": "auto",
        "volume-max": "200",
        "audio-pitch-correction": "yes",
        "sub-auto": "fuzzy",
        "reset-on-next-file": "sid",
        "ytdl": "no",
        "osc": "no",
        "osd-level": "0",
        "input-default-bindings": "no",
        "input-vo-keyboard": "no",
        "force-window": "yes",
        "loop-file": "no",
        // A served stream list must not open a local path or a share. The
        // brackets are part of the value: mpv splits the key/value list at
        // every comma, so without them it refuses the option and the engine
        // never starts. `access-references` keeps its default (yes), so the
        // entries of a served list still play.
        "demuxer-lavf-o": "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data],timeout=30000000",
        "tls-verify": "yes",
    });
    // These roots count together with the ones in the Windows store.
    if let Some(list) = roots {
        initial["tls-ca-file"] = serde_json::json!(list.to_string_lossy());
    }
    if test_run {
        // E2: a test run must not play a sound even if a script forgets to
        // mute. `ao=null` makes the engine discard its audio output; a run of
        // the real player leaves the default audio output alone.
        initial["ao"] = serde_json::json!("null");
    }
    if let Some((mode, radius)) = glow {
        initial["border-background"] = serde_json::json!(mode);
        initial["background-blur-radius"] = serde_json::json!(radius.to_string());
    }
    // F5.2: the language rules; empty when the switch is off.
    for (name, value) in lang {
        initial[name] = serde_json::json!(value);
    }
    // D3.2: the shader list is absolute paths the app wrote itself.
    if !glsl.is_empty() {
        initial["glsl-shaders"] = serde_json::json!(glsl);
    }
    let observed = serde_json::json!({
        "pause": "flag",
        "time-pos": "double",
        "duration": "double",
        "volume": "double",
        "mute": "flag",
        "speed": "double",
        "eof-reached": "flag",
        "chapter": "int64",
        "filename": "string",
        "media-title": "string",
        "idle-active": "flag",
        "core-idle": "flag",
        "demuxer-cache-time": "double",
    });
    serde_json::from_value(serde_json::json!({
        "initialOptions": initial,
        "observedProperties": observed,
    }))
}

/// The plugin's `init` deadlocks when called from Tauri's async command thread,
/// so mpv is created once here on a dedicated thread that stays alive.
static INIT_FAILED: AtomicBool = AtomicBool::new(false);

/// A command for the mpv instance, serialised through the engine thread.
#[derive(Debug)]
enum EngineCommand {
    Command {
        name: String,
        args: Vec<serde_json::Value>,
    },
}

/// The engine command channel. Installed only after mpv initialises; `None`
/// while the engine is starting, so callers are refused early instead of
/// touching mpv from their own thread.
static COMMAND_SENDER: Mutex<Option<std::sync::mpsc::Sender<EngineCommand>>> = Mutex::new(None);

/// Queue an mpv command for the engine thread. Returns false when the engine
/// is not ready yet; never calls mpv on the caller's thread.
pub fn submit(command_name: &str, args: Vec<serde_json::Value>) -> bool {
    let guard = lock(&COMMAND_SENDER);
    match guard.as_ref() {
        Some(sender) => sender
            .send(EngineCommand::Command {
                name: command_name.to_string(),
                args,
            })
            .is_ok(),
        None => false,
    }
}

/// A6.2: the page sends one of four names; Rust maps it to fixed values, sets
/// the two options and reads them back. `border-background` and
/// `background-blur-radius` never reach WRITE_PROPERTIES.
#[tauri::command]
pub async fn set_ambient_glow(
    app: AppHandle,
    strength: String,
) -> Result<serde_json::Value, String> {
    let Some((mode, radius)) = glow_values(&strength) else {
        paths::log(&format!("glow: refused the strength {strength:?}"));
        return Err("The player does not offer that glow strength.".into());
    };
    tauri::async_runtime::spawn_blocking(move || {
        app.mpv()
            .set_property("border-background", &serde_json::json!(mode), "main")
            .map_err(|e| format!("The engine refused the glow: {e}"))?;
        app.mpv()
            .set_property(
                "background-blur-radius",
                &serde_json::json!(radius.to_string()),
                "main",
            )
            .map_err(|e| format!("The engine refused the glow radius: {e}"))?;
        let read = |name: &str| {
            app.mpv()
                .get_property(name.to_string(), "string".to_string(), "main")
                .ok()
                .and_then(|value| value.as_str().map(|s| s.to_string()))
                .unwrap_or_default()
        };
        Ok(serde_json::json!({
            "strength": strength,
            "borderBackground": read("border-background"),
            "backgroundBlurRadius": read("background-blur-radius"),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// F5.2: apply the language rules to the running engine. A missing engine or
/// a refused option is logged; the next start sets them again.
pub fn apply_language_rules(app: &AppHandle, settings: &crate::settings::Settings) {
    let options = crate::settings::language_options(settings);
    if options.is_empty() {
        // The switch is off: put mpv's own defaults back, so a change of mind
        // acts at once instead of at the next start.
        for (name, value) in [
            ("alang", ""),
            ("slang", ""),
            ("subs-with-matching-audio", "yes"),
            ("subs-fallback", "default"),
            ("subs-fallback-forced", "yes"),
        ] {
            if let Err(error) = app.mpv().set_property(
                name,
                &serde_json::json!(value),
                "main",
            ) {
                paths::log(&format!("languages: {name} could not be reset: {error}"));
            }
        }
        return;
    }
    for (name, value) in options {
        if let Err(error) = app.mpv().set_property(
            name,
            &serde_json::json!(value),
            "main",
        ) {
            paths::log(&format!("languages: {name} refused: {error}"));
        }
    }
}

/// D3.3: the page sends a preset name; Rust writes the shaders, sets
/// `glsl-shaders` and reads it back. The option never reaches
/// WRITE_PROPERTIES, so the page cannot set a filter of its own.
#[tauri::command]
pub async fn set_upscale_preset(
    app: AppHandle,
    preset: String,
) -> Result<serde_json::Value, String> {
    let value = crate::upscale::preset_value(&paths::data_dir(), &preset)?;
    let text = value.clone();
    tauri::async_runtime::spawn_blocking(move || {
        app.mpv()
            .set_property("glsl-shaders", &serde_json::json!(text), "main")
            .map_err(|e| format!("The engine refused the shaders: {e}"))?;
        let read = app
            .mpv()
            .get_property("glsl-shaders".to_string(), "string".to_string(), "main")
            .ok()
            .and_then(|value| value.as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        Ok(serde_json::json!({ "preset": preset, "glslShaders": read }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// D3.3: put the saved preset on the running engine (a change acts at once;
/// mpv rebuilds its filter chain).
pub fn apply_upscale(app: &AppHandle, settings: &crate::settings::Settings) {
    match crate::upscale::preset_value(&paths::data_dir(), &settings.upscale_preset) {
        Ok(value) => {
            if let Err(error) = app.mpv().set_property(
                "glsl-shaders",
                &serde_json::json!(value),
                "main",
            ) {
                paths::log(&format!("upscale: glsl-shaders refused: {error}"));
            }
        }
        Err(error) => paths::log(&format!("upscale: {error}")),
    }
}

pub fn init_mpv(app: &AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        // Never fall back to an empty config: that would silently drop
        // `ytdl=no`, `volume-max` and every other start option.
        let test_run = crate::guard::is_test_run();
        // A6: the engine starts with the saved glow, so it is there before the
        // first picture (a normal window, fullscreen and the mini player all
        // draw through this one engine).
        let glow = {
            let state = handle.state::<Mutex<crate::settings::Settings>>();
            let settings = lock(&state);
            glow_start_options(&settings.ambient_glow)
        };
        let lang = {
            let state = handle.state::<Mutex<crate::settings::Settings>>();
            let settings = lock(&state);
            crate::settings::language_options(&settings)
        };
        let glsl = {
            let state = handle.state::<Mutex<crate::settings::Settings>>();
            let settings = lock(&state);
            crate::upscale::preset_value(&paths::data_dir(), &settings.upscale_preset)
                .unwrap_or_default()
        };
        let config = match mpv_config(test_run, root_list(), glow, lang, glsl) {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("mpv: start options could not be read: {error}"));
                INIT_FAILED.store(true, Ordering::SeqCst);
                return;
            }
        };
        if test_run {
            paths::log("mpv: test run, no sound output (ao=null)");
        }
        crate::load_order::LOADS.note(); // Core recreation invalidates all prior entries.
        match handle.mpv().init(config, "main") {
            Ok(_) => {
                let expected = expected_guard("main");
                let read = |name: &str| {
                    handle
                        .mpv()
                        .get_property(name.to_string(), "string".to_string(), "main")
                        .ok()
                        .and_then(|value| value.as_str().map(|s| s.to_string()))
                };
                match verify_guard(&expected, read) {
                    Ok(values) => {
                        for (name, value) in &values {
                            paths::log(&format!("mpv: guard {name} = {value}"));
                        }
                    }
                    Err(error) => {
                        paths::log(&format!("mpv: guard refused: {error}; the engine will load nothing"));
                        INIT_FAILED.store(true, Ordering::SeqCst);
                        return;
                    }
                }
                paths::log("mpv: initialized");
                // The mpv instance belongs to this thread: every command is
                // serialised here so the SMTC button callback (a foreign
                // event thread) never drives mpv directly.
                let (sender, receiver) = std::sync::mpsc::channel::<EngineCommand>();
                *lock(&COMMAND_SENDER) = Some(sender);
                loop {
                    match receiver.recv_timeout(Duration::from_secs(3600)) {
                        Ok(EngineCommand::Command { name, args }) => {
                            match handle.mpv().command(&name, &args, "main") {
                                Ok(()) => paths::log(&format!(
                                    "engine: ran {name} {}",
                                    serde_json::to_string(&args).unwrap_or_default()
                                )),
                                Err(error) => {
                                    paths::log(&format!("engine: mpv refused {name}: {error}"))
                                }
                            }
                        }
                        // A quiet engine is fine; keep the instance alive
                        // exactly as the old sleep loop did.
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            // No senders left; park instead of spinning so the
                            // thread never exits while the mpv instance must
                            // stay alive.
                            std::thread::sleep(Duration::from_secs(3600));
                        }
                    }
                }
            }
            Err(error) => paths::log(&format!("mpv: init failed: {error}")),
        }
    });
}

pub fn init_failed() -> bool {
    INIT_FAILED.load(Ordering::SeqCst)
}

pub fn start(app: AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            if app.get_window("main").is_none() {
                break;
            }
            tick = tick.wrapping_add(1);
            let live = snapshot(&app);
            let _ = app.emit_to("main", "goose:stats", &live);
            crate::smtc::tick(&app);
            if tick % 5 == 0 {
                save_resume_now(&app);
                save_window_state(&app);
            }
        }
    });
}

fn read_number(app: &AppHandle, name: &str) -> Option<f64> {
    app.mpv()
        .get_property(name.to_string(), "double".to_string(), "main")
        .ok()
        .and_then(|value| value.as_f64())
}

pub fn save_resume_now(app: &AppHandle) {
    let enabled = {
        let state = app.state::<Mutex<Settings>>();
        let settings = lock(&state);
        settings.resume_enabled
    };
    if !enabled {
        return;
    }
    let path = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()));
    let Some(path) = path else { return };
    if path.is_empty() || path.contains("://") {
        return;
    }
    let (Some(position), Some(duration)) = (read_number(app, "time-pos"), read_number(app, "duration")) else {
        return;
    };
    // H4.1: the start-screen tile reads the history row, which the page only
    // writes every 5 s. Read the title before taking the resume lock, so no
    // mpv call runs under it.
    let title = app
        .mpv()
        .get_property("media-title".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            app.mpv()
                .get_property("filename".to_string(), "string".to_string(), "main")
                .ok()
                .and_then(|value| value.as_str().map(|s| s.to_string()))
        })
        .unwrap_or_else(|| "GoosePlayer".into());
    if !crate::disk::may_save(&path, position, duration) {
        return;
    }
    let source = crate::disk::playing(&path);
    let legacy_ok = crate::disk::legacy_allowed(&path);
    let state = app.state::<Mutex<ResumeStore>>();
    let mut store = lock(&state);
    let resume_path = store.path().to_path_buf();
    // Coordinate deletion and progress writes across processes for this
    // profile. The outer file lock is held through both the resume save and
    // the history row write; a clear takes the same lock. A session that
    // started before the clear is rejected by its generation instead of
    // merely being ordered after the delete.
    let _ = crate::file_lock::with_file_lock(&resume_path, || {
        // Automatic saves, timers and exit must never imply an intentional
        // restart. Only the explicit Start over command may release suppression.
        if !store.progress_allowed(&source) {
            return Ok(());
        }
        if store.record_for_session(&source, position, duration) {
            store.prune();
            let _ = store.save();
        }
        if let Ok(conn) = crate::history::open_default() {
            let _ = crate::history::init_schema(&conn);
            let record = crate::history::HistoryRecord {
                source: path.clone(),
                title,
                kind: "file".into(),
                position,
                duration,
            };
            let _ = crate::history::record_on(&conn, &record, &source, legacy_ok);
        }
        Ok(())
    });
}

pub fn load_window_state() -> WindowState {
    std::fs::read_to_string(paths::window_file())
        .ok()
        .and_then(|text| serde_json::from_str::<WindowState>(&text).ok())
        .unwrap_or_default()
}

/// A maximized window reports the maximized frame as its size; saving that
/// as the normal size makes the next unmaximize fill the screen. Keep the last
/// normal geometry and only record that the window is maximized.
fn merged_window_state(
    previous: &WindowState,
    position: (i32, i32),
    size: (u32, u32),
    maximized: bool,
) -> WindowState {
    if maximized && !is_mini(previous.width, previous.height, 1.0) {
        WindowState {
            x: previous.x,
            y: previous.y,
            width: previous.width,
            height: previous.height,
            maximized: true,
        }
    } else {
        WindowState {
            x: position.0,
            y: position.1,
            width: size.0,
            height: size.1,
            maximized,
        }
    }
}

pub fn save_window_state(app: &AppHandle) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    if window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    if is_mini(size.width, size.height, window.scale_factor().unwrap_or(1.0)) {
        return;
    }
    let state = app.state::<Mutex<WindowState>>();
    let next = {
        let saved = lock(&state);
        merged_window_state(
            &saved,
            (position.x, position.y),
            (size.width, size.height),
            window.is_maximized().unwrap_or(false),
        )
    };
    {
        let mut saved = lock(&state);
        *saved = next.clone();
    }
    if let Ok(json) = serde_json::to_string_pretty(&next) {
        let _ = paths::write_atomic(&paths::window_file(), &json);
    }
}

static CLOSING: AtomicBool = AtomicBool::new(false);

pub fn arm_exit_watchdog() {
    if CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        std::process::exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn start_options_keep_the_safety_values() {
        let config = mpv_config(false, None, None, Vec::new(), String::new()).expect("the start options are valid");
        assert_eq!(config.initial_options.get("ytdl"), Some(&serde_json::json!("no")));
        assert_eq!(config.initial_options.get("volume-max"), Some(&serde_json::json!("200")));
        assert_eq!(config.initial_options.get("sub-auto"), Some(&serde_json::json!("fuzzy")));
        assert!(
            !config.initial_options.contains_key("ao"),
            "a real run keeps the default audio output"
        );
    }

    #[test]
    fn certificate_checking_stays_on() {
        let config = mpv_config(false, None, None, Vec::new(), String::new()).expect("valid options");
        assert_eq!(config.initial_options.get("tls-verify"), Some(&serde_json::json!("yes")));
        assert!(expected_guard("main").contains(&("options/tls-verify", "yes")), "read back at the start");
        for (name, value) in &config.initial_options {
            let value = value.to_string();
            assert!(!value.contains("verify"), "{name} may not carry a verify switch: {value}");
        }
        assert!(
            !crate::mpv_guard::WRITE_PROPERTIES.iter().any(|name| name.contains("tls") || name.contains("lavf")),
            "the page cannot change it"
        );
    }

    #[test]
    fn the_root_list_is_found_next_to_the_program_and_may_be_missing() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        let list = root_list_in(folder).expect("the list is in the repo");
        let config = mpv_config(false, Some(list.clone()), None, Vec::new(), String::new()).expect("valid options");
        assert_eq!(
            config.initial_options.get("tls-ca-file"),
            Some(&serde_json::json!(list.to_string_lossy()))
        );
        assert_eq!(root_list_in(&folder.join("src")), None);
        let without = mpv_config(false, None, None, Vec::new(), String::new()).expect("valid options");
        assert!(!without.initial_options.contains_key("tls-ca-file"));
    }

    #[test]
    fn the_notices_name_the_root_list_in_use() {
        use sha2::{Digest, Sha256};
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        let list = std::fs::read(folder.join("lib").join("cacert.pem")).expect("the list");
        let hash: String = Sha256::digest(&list).iter().map(|byte| format!("{byte:02x}")).collect();
        let notices = std::fs::read_to_string(folder.join("..").join("THIRD_PARTY_NOTICES.md")).expect("the notices");
        assert!(notices.contains(&hash), "{hash}");
    }

    #[test]
    fn a_test_run_starts_with_no_sound_output() {
        let config = mpv_config(true, None, None, Vec::new(), String::new()).expect("the start options are valid");
        assert_eq!(
            config.initial_options.get("ao"),
            Some(&serde_json::json!("null")),
            "a test run must not reach an audio device"
        );
    }

    #[test]
    fn the_engine_refuses_a_local_protocol_for_lists() {
        let config = mpv_config(false, None, None, Vec::new(), String::new()).expect("the start options are valid");
        assert_eq!(
            config.initial_options.get("demuxer-lavf-o"),
            Some(&serde_json::json!(
                "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data],timeout=30000000"
            ))
        );
        assert!(
            !config.initial_options.contains_key("access-references"),
            "the engine keeps access-references=yes so a served list still expands"
        );
    }

    #[test]
    fn the_glow_strengths_are_fixed_and_unknown_names_are_refused() {
        assert_eq!(glow_values("off"), Some(("color", 0.0)));
        assert_eq!(glow_values("soft"), Some(("blur", 40.0)));
        assert_eq!(glow_values("medium"), Some(("blur", 80.0)));
        assert_eq!(glow_values("strong"), Some(("blur", 160.0)));
        assert_eq!(glow_values("max"), None, "the page cannot name a value");
        assert_eq!(glow_values(""), None);
        assert_eq!(glow_start_options("off"), None, "off leaves both options alone");
        assert_eq!(glow_start_options("medium"), Some(("blur", 80.0)));
        let config = mpv_config(false, None, glow_start_options("strong"), Vec::new(), String::new()).expect("valid options");
        assert_eq!(
            config.initial_options.get("border-background"),
            Some(&serde_json::json!("blur"))
        );
        assert_eq!(
            config.initial_options.get("background-blur-radius"),
            Some(&serde_json::json!("160"))
        );
        let off = mpv_config(false, None, glow_start_options("off"), Vec::new(), String::new()).expect("valid options");
        assert!(!off.initial_options.contains_key("border-background"));
        assert!(!off.initial_options.contains_key("background-blur-radius"));
    }

    #[test]
    fn the_language_rules_reach_the_start_options() {
        let lang = vec![
            ("alang", "eng,jpn".to_string()),
            ("subs-with-matching-audio", "forced".to_string()),
        ];
        let config = mpv_config(false, None, None, lang, String::new()).expect("valid options");
        assert_eq!(
            config.initial_options.get("alang"),
            Some(&serde_json::json!("eng,jpn"))
        );
        assert_eq!(
            config.initial_options.get("subs-with-matching-audio"),
            Some(&serde_json::json!("forced"))
        );
        assert!(!config.initial_options.contains_key("slang"));
    }

    #[test]
    fn a_maximized_window_keeps_the_last_normal_size() {
        let previous = WindowState { x: 100, y: 80, width: 1280, height: 720, maximized: false };
        let next = merged_window_state(&previous, (-8, -8), (2560, 1440), true);
        assert_eq!((next.x, next.y, next.width, next.height), (100, 80, 1280, 720));
        assert!(next.maximized);
    }

    #[test]
    fn a_normal_window_updates_its_geometry() {
        let previous = WindowState { x: 100, y: 80, width: 1280, height: 720, maximized: true };
        let next = merged_window_state(&previous, (300, 200), (960, 540), false);
        assert_eq!((next.x, next.y, next.width, next.height), (300, 200, 960, 540));
        assert!(!next.maximized);
    }

    #[test]
    fn a_maximized_first_save_without_a_normal_size_uses_the_current_size() {
        let previous = WindowState::default();
        let next = merged_window_state(&previous, (0, 0), (1920, 1080), true);
        assert_eq!((next.width, next.height), (1920, 1080));
        assert!(next.maximized);
    }

    #[test]
    fn a_maximized_window_does_not_keep_the_size_of_the_mini_player() {
        let previous = WindowState { x: 376, y: 195, width: 420, height: 236, maximized: false };
        let next = merged_window_state(&previous, (0, 0), (1920, 1080), true);
        assert_eq!((next.width, next.height), (1920, 1080));
    }

    #[test]
    fn an_engine_command_carries_its_name_and_args() {
        let command = EngineCommand::Command {
            name: "set".to_string(),
            args: vec!["pause".into(), "no".into()],
        };
        let EngineCommand::Command { name, args } = command;
        assert_eq!(name, "set");
        assert_eq!(args, vec![serde_json::json!("pause"), serde_json::json!("no")]);
    }

    #[test]
    fn submit_is_refused_before_the_engine_starts() {
        // No test starts mpv, so the channel is never installed and a
        // command submitted from any thread is refused without touching mpv.
        assert!(!submit("playlist-next", Vec::new()));
    }

    #[test]
    fn the_guard_compares_the_values_mpv_returns() {
        let expected = expected_guard("main");
        let values = std::collections::HashMap::from([
            ("options/demuxer-lavf-o", MAIN_READ_BACK),
            ("options/access-references", "yes"),
            ("options/ytdl", "no"),
            ("options/tls-verify", "yes"),
        ]);
        let read = |name: &str| values.get(name).map(|v| v.to_string());
        let seen = verify_guard(&expected, read).expect("the engine took its guard");
        assert_eq!(seen.len(), 4);

        let wrong = |name: &str| {
            if name == "options/ytdl" {
                Some("yes".to_string())
            } else {
                values.get(name).map(|v| v.to_string())
            }
        };
        assert!(verify_guard(&expected, wrong).is_err());

        let missing = |_: &str| None;
        assert!(verify_guard(&expected, missing).is_err());
    }

    #[test]
    fn the_thumbnail_engine_expects_references_off() {
        let expected = expected_guard("thumb");
        assert!(expected.contains(&("options/access-references", "no")));
        assert!(expected.contains(&("options/ytdl", "no")));
        assert!(expected.contains(&("options/demuxer-lavf-o", WHITELIST_READ_BACK)));
    }
}
