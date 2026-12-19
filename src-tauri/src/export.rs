//! I2 (round 2): clip and GIF export.
//!
//! The page sends the two marks and fixed choices; Rust opens Windows' own save
//! dialog in the owner's run (a test run writes into `<data>\exports\`), and
//! runs an engine of its own with no window and the same guard as every other
//! engine. Original quality copies the cache between two keyframes; the other
//! formats re-encode in mpv's encoding mode, and a format is finished only
//! when its engine is gone.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_libmpv::MpvExt;

use crate::paths;

const WAIT: Duration = Duration::from_secs(10);
/// The cache the copy may hold, in bytes. A range whose share of the file is
/// larger than this is refused with a plain message.
const CACHE_LIMIT: u64 = 512 * 1024 * 1024;

/// The picture chains of a clip. 4:2:0 needs an even size, hence the crop.
const SDR_CHAIN: &str = "crop=trunc(iw/2)*2:trunc(ih/2)*2,zscale=p=bt709:t=bt709:m=bt709:r=tv,format=yuv420p";
/// Without `desat=0` bright colours turn pale. The timeline pictures use it too.
pub const HDR_CHAIN: &str = "crop=trunc(iw/2)*2:trunc(ih/2)*2,zscale=t=linear:npl=100,format=gbrpf32le,tonemap=hable:desat=0,zscale=p=bt709:t=bt709:m=bt709:r=tv,format=yuv420p";

static STARTED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
// F-8: a separate engine measures every finished clip, for all four formats.
// It never writes anything and lives for the app's lifetime; one instance is
// enough, so an export never has to re-open it.
static MEASURE_STARTED: AtomicBool = AtomicBool::new(false);
static MEASURE_READY: AtomicBool = AtomicBool::new(false);
static MEASURE_FAILED: AtomicBool = AtomicBool::new(false);
static PROGRESS: Mutex<f64> = Mutex::new(0.0);
static MESSAGE: Mutex<String> = Mutex::new(String::new());
static OUTPUT: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Original,
    Mp4,
    Webm,
    Gif,
}

impl Format {
    pub fn parse(name: &str) -> Option<Format> {
        match name {
            "original" => Some(Format::Original),
            "mp4" => Some(Format::Mp4),
            "webm" => Some(Format::Webm),
            "gif" => Some(Format::Gif),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Original => "mkv",
            Format::Mp4 => "mp4",
            Format::Webm => "webm",
            Format::Gif => "gif",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Original => "Original quality (MKV, no re-encoding)",
            Format::Mp4 => "MP4",
            Format::Webm => "WebM",
            Format::Gif => "GIF",
        }
    }
}

pub fn allowed_height(height: &str) -> bool {
    matches!(height, "source" | "1080" | "720" | "480")
}

pub fn allowed_gif_width(width: u32) -> bool {
    matches!(width, 320 | 480 | 640)
}

pub fn allowed_gif_fps(fps: u32) -> bool {
    matches!(fps, 10 | 15 | 24)
}

/// I2.4: one fixed option set per format, built here and never by the page.
/// The encoding engine sets no `vo`/`ao`: mpv installs its own outputs for the
/// file in encoding mode.
pub fn encode_options(
    format: Format,
    height: &str,
    sound: bool,
    gif_width: u32,
    gif_fps: u32,
    hdr: bool,
) -> Value {
    let mut options = serde_json::Map::new();
    match format {
        Format::Mp4 => {
            options.insert("of".into(), json!("mp4"));
            // Windows' own encoder: it is on every PC, whatever the graphics card.
            options.insert("ovc".into(), json!("h264_mf"));
            options.insert(
                "ovcopts".into(),
                json!("rate_control=quality,quality=60,profile=100,color_primaries=bt709,color_trc=bt709,colorspace=bt709"),
            );
            if sound {
                options.insert("oac".into(), json!("aac"));
            }
        }
        Format::Webm => {
            options.insert("of".into(), json!("webm"));
            options.insert("ovc".into(), json!("libvpx-vp9"));
            if sound {
                options.insert("oac".into(), json!("libopus"));
            }
        }
        Format::Gif => {
            options.insert("of".into(), json!("gif"));
            options.insert("ovc".into(), json!("gif"));
            options.insert("audio".into(), json!("no"));
        }
        Format::Original => return json!({}),
    }
    let mut filters: Vec<String> = Vec::new();
    if format != Format::Gif && height != "source" {
        filters.push(format!("scale=-2:{height}:flags=lanczos"));
    }
    filters.push(if hdr { HDR_CHAIN } else { SDR_CHAIN }.into());
    if format == Format::Gif {
        filters.push(format!("fps={gif_fps},scale={gif_width}:-2:flags=lanczos"));
    }
    // One graph: between separate filters mpv converts the picture itself,
    // which cuts everything above 100 cd/m² and leaves RGB.
    options.insert("vf".into(), json!(format!("lavfi=[{}]", filters.join(","))));
    Value::Object(options)
}

fn common_options() -> serde_json::Map<String, Value> {
    let mut initial = serde_json::Map::new();
    initial.insert("ytdl".into(), json!("no"));
    initial.insert("sub-auto".into(), json!("no"));
    // R1: a clip holds no subtitles; a selected subtitle track also holds the
    // demuxer cache at its last packet. The export engine never takes one.
    initial.insert("sid".into(), json!("no"));
    initial.insert("osd-level".into(), json!("0"));
    initial.insert("input-default-bindings".into(), json!("no"));
    initial.insert("input-vo-keyboard".into(), json!("no"));
    initial.insert("force-window".into(), json!("no"));
    initial.insert(
        "demuxer-lavf-o".into(),
        json!("protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]"),
    );
    initial.insert("access-references".into(), json!("no"));
    initial
}

fn config_for(encode: bool, extra: &serde_json::Map<String, Value>) -> Result<tauri_plugin_libmpv::MpvConfig, String> {
    let mut initial = common_options();
    if encode {
        // Encoding mode reads --o and the encoders at load time, so they go
        // in as start options, exactly as the probe did.
        for (name, value) in extra {
            initial.insert(name.clone(), value.clone());
        }
        // mpv sets its own picture and sound outputs in encoding mode.
        initial.insert("idle".into(), json!("once"));
    } else {
        initial.insert("vo".into(), json!("null"));
        initial.insert("ao".into(), json!("null"));
        initial.insert("cache".into(), json!("yes"));
        initial.insert(
            "demuxer-max-bytes".into(),
            json!(format!("{CACHE_LIMIT}")),
        );
        initial.insert("cache-secs".into(), json!("7200"));
        initial.insert("keep-open".into(), json!("yes"));
    }
    serde_json::from_value(serde_json::json!({
        "initialOptions": initial,
        "observedProperties": {
            "eof-reached": "flag",
            "idle-active": "flag",
            "time-pos": "double",
        },
    }))
    .map_err(|e| e.to_string())
}

fn wait_ready() -> Result<(), String> {
    for _ in 0..(WAIT.as_millis() / 50) {
        if READY.load(Ordering::SeqCst) {
            return Ok(());
        }
        if FAILED.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("The export engine did not start.".into())
}

fn ensure(app: &AppHandle, encode: bool, extra: serde_json::Map<String, Value>) -> Result<(), String> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return wait_ready();
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let config = match config_for(encode, &extra) {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("export: the engine options are wrong: {error}"));
                FAILED.store(true, Ordering::SeqCst);
                return;
            }
        };
        match handle.mpv().init(config, "export") {
            Ok(_) => {
                let expected = crate::engine::expected_guard("export");
                let read = |name: &str| {
                    handle
                        .mpv()
                        .get_property(name.to_string(), "string".to_string(), "export")
                        .ok()
                        .and_then(|value| value.as_str().map(|s| s.to_string()))
                };
                match crate::engine::verify_guard(&expected, read) {
                    Ok(values) => {
                        for (name, value) in &values {
                            paths::log(&format!("export: guard {name} = {value}"));
                        }
                        READY.store(true, Ordering::SeqCst);
                    }
                    Err(error) => {
                        paths::log(&format!("export: guard refused: {error}"));
                        let _ = handle.mpv().destroy("export");
                        FAILED.store(true, Ordering::SeqCst);
                    }
                }
            }
            Err(error) => {
                paths::log(&format!("export: the engine did not start: {error}"));
                FAILED.store(true, Ordering::SeqCst);
            }
        }
    });
    // A refused engine must not stay alive for the next caller to trip over.
    if let Err(error) = wait_ready() {
        let _ = app.mpv().destroy("export");
        mark_done();
        return Err(error);
    }
    Ok(())
}

fn set(app: &AppHandle, name: &str, value: Value) -> Result<(), String> {
    app.mpv()
        .set_property(name, &value, "export")
        .map_err(|e| format!("The export engine refused {name}: {e}"))
}

fn command(app: &AppHandle, name: &str, args: Vec<Value>) -> Result<(), String> {
    app.mpv()
        .command(name, &args, "export")
        .map_err(|e| format!("The export engine refused {name}: {e}"))
}

fn read_number(app: &AppHandle, name: &str) -> Option<f64> {
    app.mpv()
        .get_property(name.to_string(), "double".to_string(), "export")
        .ok()
        .and_then(|value| value.as_f64())
}

pub fn local_source(path: &str) -> Result<(), String> {
    let text = path.trim();
    if text.is_empty() {
        return Err("Open a local file first.".into());
    }
    if text.contains("://") {
        return Err("A link cannot be saved as a clip. Open a file on this PC instead.".into());
    }
    if !Path::new(text).is_file() {
        return Err("That file is not on this PC.".into());
    }
    Ok(())
}

/// B1.3: the part of the file the range covers, from its size and length. The
/// copy sits in the demuxer cache, so a range over the limit is refused.
pub fn range_too_big(size_bytes: u64, length: f64, start: f64, end: f64) -> bool {
    if length <= 0.0 || end <= start {
        return false;
    }
    let share = (end - start) / length;
    (size_bytes as f64 * share) > CACHE_LIMIT as f64
}

/// The target must not be the film itself, and it is empty before the engine
/// starts, so an old clip in its place never passes for the new one.
fn claim_target(source: &Path, target: &Path) -> Result<(), String> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.into());
    if real(source) == real(target) {
        return Err("A clip cannot replace the film it is cut from. Choose another name.".into());
    }
    std::fs::File::create(target)
        .map(|_| ())
        .map_err(|_| "That file cannot be written. Another program may have it open.".into())
}

/// After a failure no file name stays behind, or the page reports it as saved.
fn settle(result: &Result<Value, String>) {
    if let Err(error) = result {
        set_message(error);
        *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

pub fn status() -> Value {
    json!({
        "running": BUSY.load(Ordering::SeqCst),
        "progress": *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()),
        "output": OUTPUT.lock().unwrap_or_else(|p| p.into_inner()).clone(),
        "message": MESSAGE.lock().unwrap_or_else(|p| p.into_inner()).clone(),
    })
}

fn set_message(text: &str) {
    *MESSAGE.lock().unwrap_or_else(|p| p.into_inner()) = text.to_string();
}

#[tauri::command]
pub async fn export_status() -> Result<Value, String> {
    Ok(status())
}

#[tauri::command]
pub async fn export_cancel() -> Result<Value, String> {
    CANCEL.store(true, Ordering::SeqCst);
    Ok(status())
}

fn quit_engine(app: &AppHandle) {
    let _ = command(app, "quit", Vec::new());
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if app
            .mpv()
            .get_property("idle-active".to_string(), "flag".to_string(), "export")
            .is_err()
        {
            break;
        }
    }
    let _ = app.mpv().destroy("export");
}

fn mark_done() {
    STARTED.store(false, Ordering::SeqCst);
    READY.store(false, Ordering::SeqCst);
    FAILED.store(false, Ordering::SeqCst);
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn export_clip(
    app: AppHandle,
    start: f64,
    end: f64,
    format: String,
    height: String,
    sound: bool,
    gif_width: Option<u32>,
    gif_fps: Option<u32>,
) -> Result<Value, String> {
    let Some(format) = Format::parse(&format) else {
        return Err("The player does not offer that export format.".into());
    };
    if !allowed_height(&height) {
        return Err("The player does not offer that height.".into());
    }
    let gif_width = gif_width.unwrap_or(480);
    let gif_fps = gif_fps.unwrap_or(15);
    if format == Format::Gif && (!allowed_gif_width(gif_width) || !allowed_gif_fps(gif_fps)) {
        return Err("The player does not offer that GIF size or rate.".into());
    }
    if !start.is_finite() || !end.is_finite() || start < 0.0 || end - start < 0.2 {
        return Err("Mark the start and the end of the clip first.".into());
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("An export is already running.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.0;
    set_message("Preparing the export…");
    let result = run_export(app.clone(), start, end, format, height, sound, gif_width, gif_fps).await;
    settle(&result);
    BUSY.store(false, Ordering::SeqCst);
    mark_done();
    result
}

async fn run_export(
    app: AppHandle,
    start: f64,
    end: f64,
    format: Format,
    height: String,
    sound: bool,
    gif_width: u32,
    gif_fps: u32,
) -> Result<Value, String> {
    let source = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    local_source(&source)?;
    let duration = app
        .mpv()
        .get_property("duration".to_string(), "double".to_string(), "main")
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0);
    let hdr = source_is_hdr(&app);

    // B1.3: the copy lives in the cache; refuse a range too big for it.
    if format == Format::Original {
        let size = std::fs::metadata(&source).map(|m| m.len()).unwrap_or(0);
        if range_too_big(size, duration, start, end) {
            return Err(
                "That range is too large to copy without re-encoding. Choose MP4 for an exact cut, or mark a shorter range."
                    .into(),
            );
        }
    }

    let name = Path::new(&source)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "clip".into());
    let target = if crate::guard::is_test_run() {
        let dir = paths::ensure_data_dir().join("exports");
        std::fs::create_dir_all(&dir).map_err(|_| "The export folder could not be made.".to_string())?;
        paths::log("export: test run, the save dialog is skipped; the clip goes to the exports folder");
        dir.join(format!("{name} clip.{}", format.extension()))
    } else {
        let chosen = app
            .dialog()
            .file()
            .set_title("Save the clip")
            .set_file_name(format!("{name} clip.{}", format.extension()))
            .add_filter(format.label(), &[format.extension()])
            .blocking_save_file();
        let Some(chosen) = chosen else {
            return Err("The export was cancelled.".into());
        };
        chosen
            .into_path()
            .map_err(|_| "That place cannot be written.".to_string())?
    };
    claim_target(Path::new(&source), &target)?;
    *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) =
        Some(target.to_string_lossy().to_string());
    paths::log(&format!(
        "export: starting clip from {start:.3} to {end:.3} ({}), HDR={hdr}",
        format.label()
    ));
    set_message("Exporting…");

    let encode = format != Format::Original;
    let mut engine_options = serde_json::Map::new();
    if encode {
        if let Some(map) = encode_options(format, &height, sound, gif_width, gif_fps, hdr).as_object() {
            engine_options = map.clone();
        }
        engine_options.insert("o".into(), json!(target.to_string_lossy()));
        engine_options.insert("start".into(), json!(format!("{start:.3}")));
        engine_options.insert("end".into(), json!(format!("{end:.3}")));
    }
    if let Err(error) = ensure(&app, encode, engine_options) {
        let _ = app.mpv().destroy("export");
        mark_done();
        let _ = std::fs::remove_file(&target);
        return Err(error);
    }
    let outcome = if encode {
        run_encode(&app, &source, start, end, &target, format, &height, sound, gif_width, gif_fps, hdr).await
    } else {
        run_original(&app, &source, start, end, &target, duration).await
    };
    // F-8: every way out stops the engine and takes the partial file with it.
    // A failed Original export used to leave its engine loaded, and the next
    // export then waited on it forever.
    quit_engine(&app);
    if CANCEL.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&target);
        return Err("The export was cancelled; the partial file is gone.".into());
    }
    if let Err(error) = outcome {
        let _ = std::fs::remove_file(&target);
        return Err(error);
    }
    // S5: measure the file that was written, for every format, after the
    // encoding engine is gone (a file is finished only when its engine is).
    let measured = measure_output(&app, &target);
    if std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0) < 1024 {
        let _ = std::fs::remove_file(&target);
        return Err("The clip could not be encoded.".into());
    }
    let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 1.0;
    let marked = end - start;
    let ended_early = duration > 0.0 && end > duration + 0.05;
    let length = measured.unwrap_or_else(|| if ended_early { (duration - start).max(0.0) } else { marked });
    let message = clip_message(format, length, marked, ended_early);
    set_message(&message);
    Ok(json!({
        "path": target.to_string_lossy(),
        "bytes": size,
        "format": format.label(),
        "message": message,
    }))
}

/// S5: the wording of a finished clip. The measured length is always the real
/// one; when the file ends before the end mark the message says so instead of
/// presenting the marked range as the clip.
pub fn clip_message(format: Format, length: f64, marked: f64, ended_early: bool) -> String {
    let tail = if ended_early {
        " The file ended before the end mark, so the clip stops where the file ends."
    } else {
        ""
    };
    if format == Format::Original {
        format!(
            "Saved {length:.1} s (marked: {marked:.1} s). Original quality cuts only at full pictures. Choose MP4 for an exact cut.{tail}"
        )
    } else {
        format!("Saved {length:.1} s (marked: {marked:.1} s).{tail}")
    }
}

fn measure_wait_ready() -> Result<(), String> {
    for _ in 0..(WAIT.as_millis() / 50) {
        if MEASURE_READY.load(Ordering::SeqCst) {
            return Ok(());
        }
        if MEASURE_FAILED.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("The measuring engine did not start.".into())
}

/// One refusal must not poison every later measurement for the process life.
fn measure_quit(app: &AppHandle) {
    let _ = app.mpv().destroy("measure");
    MEASURE_STARTED.store(false, Ordering::SeqCst);
    MEASURE_READY.store(false, Ordering::SeqCst);
    MEASURE_FAILED.store(false, Ordering::SeqCst);
}

/// The measuring engine: no picture, no sound, no output file, one guard.
fn ensure_measure(app: &AppHandle) -> Result<(), String> {
    if MEASURE_STARTED.swap(true, Ordering::SeqCst) {
        if let Err(error) = measure_wait_ready() {
            measure_quit(app);
            return Err(error);
        }
        return Ok(());
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let config = serde_json::from_value(serde_json::json!({
            "initialOptions": {
                "vo": "null",
                "ao": "null",
                "ytdl": "no",
                "sub-auto": "no",
                "osd-level": "0",
                "input-default-bindings": "no",
                "input-vo-keyboard": "no",
                "force-window": "no",
                "demuxer-lavf-o": "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]",
                "access-references": "no"
            },
            "observedProperties": { "idle-active": "flag" }
        }));
        let config: tauri_plugin_libmpv::MpvConfig = match config {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("export: the measuring options are wrong: {error}"));
                MEASURE_FAILED.store(true, Ordering::SeqCst);
                return;
            }
        };
        match handle.mpv().init(config, "measure") {
            Ok(_) => {
                let expected = crate::engine::expected_guard("measure");
                let read = |name: &str| {
                    handle
                        .mpv()
                        .get_property(name.to_string(), "string".to_string(), "measure")
                        .ok()
                        .and_then(|value| value.as_str().map(|s| s.to_string()))
                };
                match crate::engine::verify_guard(&expected, read) {
                    Ok(values) => {
                        for (name, value) in &values {
                            paths::log(&format!("export: measure guard {name} = {value}"));
                        }
                        MEASURE_READY.store(true, Ordering::SeqCst);
                    }
                    Err(error) => {
                        paths::log(&format!("export: measure guard refused: {error}"));
                        let _ = handle.mpv().destroy("measure");
                        MEASURE_FAILED.store(true, Ordering::SeqCst);
                    }
                }
            }
            Err(error) => {
                paths::log(&format!("export: the measuring engine did not start: {error}"));
                MEASURE_FAILED.store(true, Ordering::SeqCst);
            }
        }
    });
    if let Err(error) = measure_wait_ready() {
        measure_quit(app);
        return Err(error);
    }
    Ok(())
}

/// The output's own length, read by loading it into the measuring engine after
/// the write has finished. All four formats go through this, so the message
/// never shows the marked range where the real file is shorter.
fn measure_output(app: &AppHandle, target: &Path) -> Option<f64> {
    if ensure_measure(app).is_err() {
        return None;
    }
    let args = vec![json!(target.to_string_lossy()), json!("replace")];
    let loaded = app.mpv().command("loadfile", &args, "measure").is_ok();
    let mut measured = None;
    if loaded {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(100));
            let length = app
                .mpv()
                .get_property("duration".to_string(), "double".to_string(), "measure")
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            if length > 0.0 {
                measured = Some(length);
                break;
            }
        }
    }
    // N1: let go of the file before the message names it; a loaded engine keeps
    // a Windows handle on the freshly exported clip until it stops.
    let _ = app.mpv().command("stop", &Vec::new(), "measure");
    measured
}


pub fn source_is_hdr(app: &AppHandle) -> bool {
    let read = |name: &str| {
        app.mpv()
            .get_property(name.to_string(), "string".to_string(), "main")
            .ok()
            .and_then(|value| value.as_str().map(|s| s.to_string()))
            .unwrap_or_default()
    };
    // bt.2020 alone is wide colour, not HDR.
    let gamma = read("video-params/gamma");
    gamma == "pq" || gamma == "hlg"
}

/// AW7: the clip carries the sound track that plays in the player. The export
/// engine loads the same file, so its track ids are the same; `aid` picks it.
fn copy_playing_audio(app: &AppHandle) {
    let aid = app
        .mpv()
        .get_property("aid".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|text| text.to_string()));
    let aid = match aid.as_deref() {
        Some("auto") => app
            .mpv()
            .get_property(
                "current-tracks/audio/id".to_string(),
                "int64".to_string(),
                "main",
            )
            .ok()
            .and_then(|value| value.as_i64())
            .map(|id| id.to_string()),
        _ => aid,
    };
    if let Some(text) = aid {
        if set(app, "aid", json!(text)).is_err() {
            paths::log("export: the playing sound track could not be copied; the default is used");
        }
    }
}

/// R1: the proof that the export engine has no subtitle track while it runs.
fn log_sub_track(app: &AppHandle) {
    std::thread::sleep(Duration::from_millis(200));
    let sub = app
        .mpv()
        .get_property(
            "current-tracks/sub/id".to_string(),
            "int64".to_string(),
            "export",
        )
        .ok()
        .and_then(|value| value.as_i64());
    paths::log(&format!(
        "export: current-tracks/sub/id on the export engine = {sub:?}"
    ));
}

/// B1.2/B1.3: the copy runs from the keyframe at or before the mark to the
/// keyframe at or after it, so the message gives the real length beside the
/// marked one. The engine is paused at the start mark; the cache is filled and
/// read once it has passed the end mark.
async fn run_original(
    app: &AppHandle,
    source: &str,
    start: f64,
    end: f64,
    target: &Path,
    duration: f64,
) -> Result<(), String> {
    set(app, "start", json!(format!("{start:.3}")))?;
    command(app, "loadfile", vec![json!(source), json!("replace")])?;
    // The copy reads the demuxer cache as it fills; the engine must play.
    set(app, "pause", json!(false))?;
    copy_playing_audio(app);
    log_sub_track(app);
    let started = Instant::now();
    let limit = Duration::from_secs(120);
    // S5: the end mark may lie past the file's real end. Watch `eof-reached`
    // (set because this engine has `keep-open=yes`) and stop there instead of
    // burning the whole limit.
    let mut copy_end = end;
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("The export was cancelled; the partial file is gone.".into());
        }
        if started.elapsed() > limit {
            return Err("The clip could not be copied in time.".into());
        }
        // `demuxer-cache-state` is a node: read its fields one by one.
        let cache_end = app
            .mpv()
            .get_property(
                "demuxer-cache-state/cache-end".to_string(),
                "double".to_string(),
                "export",
            )
            .ok()
            .and_then(|value| value.as_f64());
        let pos = read_number(app, "time-pos").unwrap_or(0.0);
        let eof = app
            .mpv()
            .get_property("eof-reached".to_string(), "flag".to_string(), "export")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = if duration > 0.0 {
            (pos / duration).clamp(0.0, 0.9)
        } else {
            0.1
        };
        if eof || (duration > 0.0 && pos >= duration - 0.05 && cache_end.map(|value| value < end + 0.5).unwrap_or(true)) {
            // Stop at the file's own end (or where playback really stopped).
            let reached = if duration > 0.0 { duration } else { pos };
            copy_end = reached.max(start + 0.05).min(end);
            paths::log(&format!(
                "export: eof-reached before the end mark (reached {reached:.3} s, mark {end:.3} s)"
            ));
            break;
        }
        if cache_end.map(|value| value >= end + 0.5).unwrap_or(false) || pos > end {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    command(
        app,
        "dump-cache",
        vec![
            json!(format!("{start:.3}")),
            json!(format!("{copy_end:.3}")),
            json!(target.to_string_lossy()),
        ],
    )?;
    let mut last = 0u64;
    for _ in 0..600 {
        std::thread::sleep(Duration::from_millis(100));
        let size = std::fs::metadata(target).map(|m| m.len()).unwrap_or(0);
        if size > 1024 && size == last {
            break;
        }
        last = size;
    }
    if std::fs::metadata(target).map(|m| m.len()).unwrap_or(0) < 1024 {
        let _ = std::fs::remove_file(target);
        return Err("The clip could not be copied.".into());
    }
    Ok(())
}

/// An encoder that fails at once leaves the engine idle before the first look,
/// so idle also counts as the end after a few seconds without a start.
fn encode_ended(idle: bool, started_encoding: bool, waited: Duration) -> bool {
    idle && (started_encoding || waited > Duration::from_secs(5))
}

#[allow(clippy::too_many_arguments)]
async fn run_encode(
    app: &AppHandle,
    source: &str,
    start: f64,
    end: f64,
    target: &Path,
    format: Format,
    height: &str,
    sound: bool,
    gif_width: u32,
    gif_fps: u32,
    hdr: bool,
) -> Result<(), String> {
    let options = encode_options(format, height, sound, gif_width, gif_fps, hdr);
    if let Some(map) = options.as_object() {
        for (name, value) in map {
            set(app, name, value.clone())?;
        }
    }
    set(app, "o", json!(target.to_string_lossy()))?;
    set(app, "start", json!(format!("{start:.3}")))?;
    set(app, "end", json!(format!("{end:.3}")))?;
    command(app, "loadfile", vec![json!(source), json!("replace")])?;
    if sound && format != Format::Gif {
        copy_playing_audio(app);
    }
    log_sub_track(app);
    let started = Instant::now();
    let limit = Duration::from_secs(1800);
    // `idle=once` makes the engine idle at the end, but it also reads idle at
    // the very start: wait until the encoder has taken the file first.
    let mut started_encoding = false;
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("The export was cancelled; the partial file is gone.".into());
        }
        if started.elapsed() > limit {
            return Err("The export took too long.".into());
        }
        let pos = read_number(app, "time-pos").unwrap_or(0.0);
        let idle = app
            .mpv()
            .get_property("idle-active".to_string(), "flag".to_string(), "export")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if !idle || std::fs::metadata(target).map(|m| m.len()).unwrap_or(0) > 1024 {
            started_encoding = true;
        }
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) =
            ((pos - start) / (end - start).max(0.1)).clamp(0.0, 0.98);
        // B1.4: an encoding engine writes the end of its file when its play
        // loop ends — with `idle=once` that is `idle-active`, not a file size.
        if encode_ended(idle, started_encoding, started.elapsed()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if std::fs::metadata(target).map(|m| m.len()).unwrap_or(0) < 1024 {
        let _ = std::fs::remove_file(target);
        return Err("The clip could not be encoded.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_format_or_size_is_refused() {
        assert!(Format::parse("mp4").is_some());
        for bad in ["", "mkv", "MP4", "avi", "url"] {
            assert!(Format::parse(bad).is_none(), "{bad:?} must be refused");
        }
        assert!(allowed_height("720"));
        assert!(!allowed_height("2160"));
        assert!(allowed_gif_width(480));
        assert!(!allowed_gif_width(400));
        assert!(allowed_gif_fps(24));
        assert!(!allowed_gif_fps(30));
    }

    #[test]
    fn each_format_gets_its_own_fixed_options() {
        let mp4 = encode_options(Format::Mp4, "720", true, 0, 0, false);
        assert_eq!(mp4["of"], json!("mp4"));
        assert_eq!(mp4["ovc"], json!("h264_mf"));
        assert_eq!(mp4["oac"], json!("aac"));
        assert_eq!(
            mp4["vf"],
            json!("lavfi=[scale=-2:720:flags=lanczos,crop=trunc(iw/2)*2:trunc(ih/2)*2,zscale=p=bt709:t=bt709:m=bt709:r=tv,format=yuv420p]")
        );
        assert!(mp4.get("vo").is_none(), "encoding mode sets its own outputs");
        let no_sound = encode_options(Format::Mp4, "source", false, 0, 0, false);
        assert!(no_sound.get("oac").is_none());
        let webm = encode_options(Format::Webm, "1080", true, 0, 0, false);
        assert_eq!(webm["ovc"], json!("libvpx-vp9"));
        assert_eq!(webm["oac"], json!("libopus"));
        let gif = encode_options(Format::Gif, "source", true, 640, 24, false);
        assert_eq!(gif["of"], json!("gif"));
        assert!(gif["vf"].as_str().unwrap().ends_with("format=yuv420p,fps=24,scale=640:-2:flags=lanczos]"));
        assert_eq!(gif["audio"], json!("no"));
        let original = encode_options(Format::Original, "source", true, 0, 0, false);
        assert_eq!(original, json!({}));
        let hdr = encode_options(Format::Mp4, "source", true, 0, 0, true);
        assert_eq!(hdr["vf"], json!(format!("lavfi=[{HDR_CHAIN}]")));
    }

    #[test]
    fn a_clip_never_replaces_the_film_or_passes_for_an_old_one() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("gp-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (film, clip) = (dir.join("film.mkv"), dir.join("clip.mp4"));
        std::fs::write(&film, [1u8; 2048]).unwrap();
        std::fs::write(&clip, [2u8; 2048]).unwrap();
        let other_spelling = dir.join(".").join("FILM.mkv");
        assert!(claim_target(&film, &other_spelling).unwrap_err().contains("cannot replace the film"));
        assert_eq!(std::fs::read(&film).unwrap().len(), 2048, "the film is untouched");
        // Share mode 1 (FILE_SHARE_READ): another program reads the old clip.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&clip).unwrap();
        assert!(claim_target(&film, &clip).unwrap_err().contains("cannot be written"));
        assert_eq!(std::fs::read(&clip).unwrap().len(), 2048, "the old clip is untouched");
        drop(held);
        claim_target(&film, &clip).unwrap();
        // run_encode and run_export report "Saved" only from 1024 bytes on.
        assert_eq!(std::fs::metadata(&clip).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_export_names_no_file() {
        *OUTPUT.lock().unwrap() = Some("C:\\clip.mp4".into());
        settle(&Err("The clip could not be encoded.".into()));
        assert_eq!(status()["output"], Value::Null);
        assert_eq!(status()["message"], json!("The clip could not be encoded."));
    }

    #[test]
    fn an_encoder_that_never_starts_ends_the_wait() {
        let soon = Duration::from_millis(80);
        let later = Duration::from_secs(6);
        assert!(!encode_ended(true, false, soon), "idle is also the state before the start");
        assert!(encode_ended(true, false, later));
        assert!(encode_ended(true, true, soon));
        assert!(!encode_ended(false, true, later), "a running encoder is never cut off");
    }

    #[test]
    fn a_link_is_never_a_clip_source() {
        assert_eq!(
            local_source("https://www.youtube.com/watch?v=x"),
            Err("A link cannot be saved as a clip. Open a file on this PC instead.".into())
        );
        assert_eq!(local_source(""), Err("Open a local file first.".into()));
        assert_eq!(
            local_source(r"C:\no\such\file.mkv"),
            Err("That file is not on this PC.".into())
        );
    }

    #[test]
    fn a_clip_that_stops_at_the_files_end_says_so() {
        // S5: marks 1 to 8 on a 3.018 s file.
        let message = clip_message(Format::Mp4, 2.0, 7.0, true);
        assert!(message.contains("Saved 2.0 s"), "{message}");
        assert!(message.contains("file ended before the end mark"), "{message}");
        let plain = clip_message(Format::Mp4, 5.0, 5.0, false);
        assert_eq!(plain, "Saved 5.0 s (marked: 5.0 s).");
        let original = clip_message(Format::Original, 2.0, 7.0, true);
        assert!(original.contains("Original quality"), "{original}");
        assert!(original.contains("file ended before the end mark"), "{original}");
    }

    #[test]
    fn a_range_over_the_cache_limit_is_refused() {
        // 6 s of a 30 s film that is 120 MB: 24 MB, fine.
        assert!(!range_too_big(120 * 1024 * 1024, 30.0, 8.0, 14.0));
        // 10 minutes of a 2-hour film that is 20 GB: 1.7 GB, refused.
        assert!(range_too_big(20 * 1024 * 1024 * 1024, 7200.0, 0.0, 600.0));
        assert!(!range_too_big(0, 0.0, 0.0, 10.0), "unknown size is not refused here");
    }

    #[test]
    fn the_command_takes_no_path() {
        let source = include_str!("export.rs");
        let start = source.find("pub async fn export_clip(").expect("the command exists");
        let head = &source[start..start + 400];
        assert!(!head.contains("path:"), "the export command must take no path");
        assert!(!head.contains("target:"), "the export command must take no target");
    }
}
