//! C1 — timeline and queue thumbnails.
//!
//! A second libmpv instance runs headless (`vo=image`) on its own label, so it
//! never touches the playback window. The image video output writes a JPEG
//! at the requested time, with a second, tone-mapped render for HDR sources.
//!
//! The plugin's `init` deadlocks on Tauri's async command thread, so — exactly
//! like the main engine — the instance is created on a dedicated thread that
//! stays parked for the life of the process.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::AppHandle;
use tauri_plugin_libmpv::MpvExt;

use crate::paths;

const LABEL: &str = "thumb";
const WAIT: Duration = Duration::from_secs(8);

static STARTED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static SESSION: Mutex<()> = Mutex::new(());

fn out_dir() -> PathBuf {
    // Each window runs in a separate process. A redraw must never pick up
    // the first frame from a different window.
    paths::ensure_data_dir().join("thumb-frames").join(std::process::id().to_string())
}

fn cache_dir() -> PathBuf {
    paths::ensure_data_dir().join("thumbs")
}

/// The start options for a given frame folder. Split out so the test can use
/// a temp folder instead of the owner's real data directory. E2: in a test run
/// even this engine gets an explicit silent output.
fn config_for(
    dir: &std::path::Path,
    test_run: bool,
) -> Result<tauri_plugin_libmpv::MpvConfig, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create the thumbnail folder: {e}"))?;
    let mut initial = serde_json::json!({
        "vo": "image",
        "vo-image-format": "jpg",
        "vo-image-jpeg-quality": "82",
        "vo-image-outdir": dir.to_string_lossy(),
        "audio": "no",
        "keep-open": "yes",
        // With frames=1 mpv can unload the source before we read its gamma.
        // Pause at the first frame and allow one redraw for HDR.
        "pause": "yes",
        "frames": "2",
        "hwdec": "no",
        "ytdl": "no",
        "sub-auto": "no",
        "osd-level": "0",
        "input-default-bindings": "no",
        "input-vo-keyboard": "no",
        "force-window": "no",
        // This engine decodes local files only (thumb_at refuses URLs itself).
        // The whitelist is the main engine's exact round-4 list: the wrapper
        // accepts that text and the hostile set ran against it. The brackets
        // are part of the value because mpv splits the list at every comma.
        // `access-references=no` stops a file from pulling in other files.
        "demuxer-lavf-o": "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]",
        "access-references": "no",
    });
    if test_run {
        initial["ao"] = serde_json::json!("null");
    }
    serde_json::from_value(serde_json::json!({
        "initialOptions": initial,
        "observedProperties": { "eof-reached": "flag", "idle-active": "flag" },
    }))
    .map_err(|e| e.to_string())
}

/// Refuse anything that is not a plain local path before mpv sees it.
/// A source that is empty, carries a `://` separator, or begins with a URL
/// scheme (e.g. `https:`, `rtsp:`, `file:`) is not allowed: this engine only
/// ever decodes local files.
fn local_source(source: &str) -> Result<(), String> {
    if source.trim().is_empty() {
        return Err("A local file is required for a thumbnail.".to_string());
    }
    if source.contains("://") {
        return Err(format!("Only local files can be thumbnailed: {source}"));
    }
    // A scheme is `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`. Windows
    // drive letters ("C:\\...") are a single alpha followed by ':', so exclude
    // the one-character case.
    if let Some((scheme, rest)) = source.split_once(':') {
        let is_scheme = scheme.len() > 1
            && scheme
                .chars()
                .enumerate()
                .all(|(i, c)| c.is_ascii_alphabetic() || (i > 0 && (c.is_ascii_digit() || c == '+' || c == '-' || c == '.')));
        if is_scheme && !rest.starts_with('\\') && !rest.starts_with('/') {
            return Err(format!("Only local files can be thumbnailed: {source}"));
        }
    }
    Ok(())
}

/// Start the headless instance once and wait until it reports ready.
fn ensure(app: &AppHandle) -> Result<(), String> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return wait_ready();
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let test_run = crate::guard::is_test_run();
        let config = match config_for(&out_dir(), test_run) {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("thumbs: start options refused: {error}"));
                FAILED.store(true, Ordering::SeqCst);
                return;
            }
        };
        if test_run {
            paths::log("thumbs: test run, no sound output (ao=null)");
        }
        match handle.mpv().init(config, LABEL) {
            Ok(_) => {
                let expected = crate::engine::expected_guard(LABEL);
                let read = |name: &str| {
                    handle
                        .mpv()
                        .get_property(name.to_string(), "string".to_string(), LABEL)
                        .ok()
                        .and_then(|value| value.as_str().map(|s| s.to_string()))
                };
                match crate::engine::verify_guard(&expected, read) {
                    Ok(values) => {
                        for (name, value) in &values {
                            paths::log(&format!("thumbs: guard {name} = {value}"));
                        }
                    }
                    Err(error) => {
                        paths::log(&format!(
                            "thumbs: guard refused: {error}; the engine will not grab frames"
                        ));
                        FAILED.store(true, Ordering::SeqCst);
                        return;
                    }
                }
                let vo = handle
                    .mpv()
                    .get_property("vo".to_string(), "string".to_string(), LABEL)
                    .ok()
                    .and_then(|value| value.as_str().map(|s| s.to_string()))
                    .unwrap_or_default();
                if vo.is_empty() {
                    paths::log("thumbs: headless engine started without a vo");
                    FAILED.store(true, Ordering::SeqCst);
                    return;
                }
                paths::log(&format!("thumbs: headless engine ready (vo={vo})"));
                READY.store(true, Ordering::SeqCst);
                loop {
                    std::thread::sleep(Duration::from_secs(3600));
                }
            }
            Err(error) => {
                paths::log(&format!("thumbs: init failed: {error}"));
                FAILED.store(true, Ordering::SeqCst);
            }
        }
    });
    wait_ready()
}

fn wait_ready() -> Result<(), String> {
    let started = Instant::now();
    while started.elapsed() < WAIT {
        if READY.load(Ordering::SeqCst) {
            return Ok(());
        }
        if FAILED.load(Ordering::SeqCst) {
            return Err("The thumbnail engine could not start.".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err("The thumbnail engine did not answer.".into())
}

/// Cache key: the file identity plus a 10 second bucket, so scrubbing reuses
/// the same frame instead of decoding the file again.
#[allow(dead_code)]
fn cache_name(source: &str, seconds: f64) -> String {
    cache_name_for(source, seconds, 0, 0)
}

/// O16a: the cache key for a real file also carries its size and last
/// write time, so a film replaced under the same name and path gets fresh
/// timeline pictures instead of the replaced film's frames. A file that
/// cannot be statted keeps the plain path key.
fn cache_name_for_file(source: &str, seconds: f64) -> String {
    let (size, modified) = std::fs::metadata(source)
        .map(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            (meta.len(), modified)
        })
        .unwrap_or((0, 0));
    cache_name_for(source, seconds, size, modified)
}

fn cache_name_for(source: &str, seconds: f64, size: u64, modified_ms: u64) -> String {
    let bucket = (seconds.max(0.0) / 10.0).floor() as u64;
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in source
        .as_bytes()
        .iter()
        .chain(bucket.to_le_bytes().iter())
        .chain(size.to_le_bytes().iter())
        .chain(modified_ms.to_le_bytes().iter())
    {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    // Previous versions could cache a different video's tone mapping.
    format!("v2-{hash:016x}.jpg")
}

fn newest_frame(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".jpg") {
            continue;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).ok()?;
        if best.as_ref().map(|(stamp, _)| modified > *stamp).unwrap_or(true) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

fn clear_frames(dir: &Path) -> Result<(), String> {
    let error = |e| format!("Could not clear the previous thumbnail: {e}");
    for entry in std::fs::read_dir(dir).map_err(error)? {
        let entry = entry.map_err(error)?;
        if entry.file_name().to_string_lossy().to_lowercase().ends_with(".jpg") {
            std::fs::remove_file(entry.path()).map_err(error)?;
        }
    }
    Ok(())
}

fn wait_for_frame(app: &AppHandle, dir: &Path) -> Option<PathBuf> {
    let started = Instant::now();
    let mut seen = false;
    while started.elapsed() < WAIT {
        if newest_frame(dir).is_some() {
            // The image VO writes the file after the frame is on screen; a
            // second look makes sure the bytes are there before the copy.
            if seen {
                return newest_frame(dir);
            }
            seen = true;
        }
        let _ = app
            .mpv()
            .get_property("time-pos".to_string(), "double".to_string(), LABEL);
        std::thread::sleep(Duration::from_millis(60));
    }
    None
}

fn tone_map_filter(gamma: &str) -> Option<String> {
    matches!(gamma, "pq" | "hlg").then(|| format!("lavfi=[{}]", crate::export::HDR_CHAIN))
}

fn render_frame(app: &AppHandle, dir: &Path, source: &str) -> Result<PathBuf, String> {
    let set_filter = |filter: String| {
        app.mpv()
            .set_property("vf", &serde_json::Value::String(filter), LABEL)
            .map_err(|e| format!("The thumbnail engine refused the picture filter: {e}"))
    };
    let wait = || wait_for_frame(app, dir).ok_or("The thumbnail engine did not produce a frame.");

    set_filter(String::new())?;
    clear_frames(dir)?;
    app.mpv()
        .command(
            "loadfile",
            &vec![serde_json::json!(source), serde_json::json!("replace")],
            LABEL,
        )
        .map_err(|e| format!("The thumbnail engine refused the file: {e}"))?;
    let frame = wait()?;
    // The queue can contain a mix of SDR and HDR while the main player
    // is idle or showing an unrelated file. Read this decoder's own frame.
    let gamma = app.mpv()
        .get_property("video-params/gamma".into(), "string".into(), LABEL)
        .map_err(|e| format!("Could not read the thumbnail's transfer function: {e}"))?;
    if let Some(filter) = tone_map_filter(gamma.as_str().unwrap_or_default()) {
        // Changing vf while paused redraws the same frame. If this fails,
        // never cache the uncorrected JPEG as the final result.
        clear_frames(dir)?;
        set_filter(filter)?;
        return Ok(wait()?);
    }
    Ok(frame)
}

/// Grab one frame. Returns the cached JPEG as a base64 data URL.
pub fn grab(app: &AppHandle, source: &str, seconds: f64) -> Result<String, String> {
    local_source(source)?;
    let _gate = SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    ensure(app)?;
    let target = cache_dir().join(cache_name_for_file(source, seconds));
    if target.exists() {
        if let Ok(bytes) = std::fs::read(&target) {
            return Ok(data_url(&bytes));
        }
    }
    let dir = out_dir();
    let time = seconds.max(0.0);
    // `start` is a per-file option: setting it first makes the next load seek
    // before the first frame, which avoids the loadfile options argument the
    // plugin's wrapper rejects.
    app.mpv()
        .set_property(
            "start",
            &serde_json::Value::String(format!("+{time:.3}")),
            LABEL,
        )
        .map_err(|e| format!("The thumbnail engine refused the start time: {e}"))?;
    let rendered = render_frame(app, &dir, source);
    // Release the paused file on both success and error before the next
    // request changes vf, which could otherwise redraw this file.
    app.mpv()
        .command("stop", &Vec::new(), LABEL)
        .map_err(|e| format!("Could not stop the thumbnail engine: {e}"))?;
    let frame = rendered?;
    std::fs::create_dir_all(cache_dir()).map_err(|e| e.to_string())?;
    std::fs::copy(&frame, &target).map_err(|e| format!("Could not cache the thumbnail: {e}"))?;
    let _ = clear_frames(&dir);
    let bytes = std::fs::read(&target).map_err(|e| format!("Could not read the thumbnail: {e}"))?;
    Ok(data_url(&bytes))
}

fn data_url(bytes: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64(bytes))
}

pub fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 0b11) << 4) | (b[1] >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b[1] & 0b1111) << 2) | (b[2] >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b[2] & 0b111111) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[tauri::command]
pub async fn thumb_at(app: AppHandle, path: String, seconds: f64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || grab(&app, &path, seconds))
        .await
        .map_err(|e| e.to_string())?
}

/// A Windows-visible proof hook: where cached thumbnails live and how many exist.
#[tauri::command]
pub fn thumb_cache_info() -> Result<(String, usize), String> {
    let dir = cache_dir();
    let count = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().filter(|e| e.path().extension().map(|x| x == "jpg").unwrap_or(false)).count())
        .unwrap_or(0);
    Ok((dir.to_string_lossy().to_string(), count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn the_cache_name_is_stable_and_bucketed() {
        let a = cache_name(r"C:\Media\Film.mkv", 12.0);
        let b = cache_name(r"C:\Media\Film.mkv", 19.9);
        let c = cache_name(r"C:\Media\Film.mkv", 21.0);
        let d = cache_name(r"C:\Media\Other.mkv", 12.0);
        assert_eq!(a, b, "12s and 19.9s share the 10s bucket");
        assert_ne!(a, c, "21s is the next bucket");
        assert_ne!(a, d, "another file is another key");
        assert!(a.ends_with(".jpg"));
        assert!(a.starts_with("v2-"), "invalidate frames generated using the main player's HDR state");
    }

    #[test]
    fn tone_mapping_does_not_follow_the_previous_file() {
        for gamma in ["pq", "bt.1886", "hlg", "srgb", "auto"] {
            let filter = tone_map_filter(gamma);
            if matches!(gamma, "pq" | "hlg") {
                assert_eq!(filter, Some(format!("lavfi=[{}]", crate::export::HDR_CHAIN)));
            } else {
                assert_eq!(filter, None);
            }
        }
    }

    #[test]
    fn hdr_redraw_cannot_reuse_the_first_jpeg() {
        let dir = std::env::temp_dir().join(format!("goose-thumbs-redraw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("00000001.jpg"), b"uncorrected").unwrap();
        clear_frames(&dir).unwrap();
        assert!(newest_frame(&dir).is_none());
        let corrected = dir.join("00000002.jpg");
        std::fs::write(&corrected, b"corrected").unwrap();
        assert_eq!(newest_frame(&dir), Some(corrected));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_options_lock_down_the_engine() {
        let dir = std::env::temp_dir().join(format!("goose-thumbs-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = config_for(&dir, false).expect("valid start options");
        assert_eq!(config.initial_options.get("vo"), Some(&serde_json::json!("image")));
        assert_eq!(config.initial_options.get("audio"), Some(&serde_json::json!("no")));
        assert_eq!(config.initial_options.get("pause"), Some(&serde_json::json!("yes")));
        assert_eq!(config.initial_options.get("frames"), Some(&serde_json::json!("2")));
        assert_eq!(config.initial_options.get("hwdec"), Some(&serde_json::json!("no")));
        assert!(
            !config.initial_options.contains_key("ao"),
            "a real run leaves the audio output alone"
        );
        assert_eq!(
            config.initial_options.get("demuxer-lavf-o"),
            Some(&serde_json::json!(
                "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]"
            ))
        );
        assert_eq!(
            config.initial_options.get("access-references"),
            Some(&serde_json::json!("no"))
        );
        let test_config = config_for(&dir, true).expect("valid start options");
        assert_eq!(
            test_config.initial_options.get("ao"),
            Some(&serde_json::json!("null")),
            "a test run must not reach an audio device"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_source_refuses_urls_and_empty_strings() {
        assert!(local_source("").is_err(), "an empty source is refused");
        assert!(local_source("   ").is_err(), "a whitespace-only source is refused");
        assert!(local_source("https://example.com/video.mkv").is_err());
        assert!(local_source("rtsp://camera.local/stream").is_err());
        assert!(local_source("file:///C:/Media/Film.mkv").is_err());
        assert!(local_source("httpproxy://proxy:8080").is_err());
    }

    #[test]
    fn local_source_accepts_windows_paths() {
        assert!(local_source(r"C:\Media\Film.mkv").is_ok());
        assert!(local_source(r"D:\Media\episode 10.mkv").is_ok());
        assert!(local_source(r"\\server\share\Film.mkv").is_ok());
        assert!(local_source("/mnt/media/Film.mkv").is_ok());
    }

    /// O16a: replacing the file under the same path changes the cache key,
    /// so its timeline pictures are regenerated.
    #[test]
    fn a_replaced_file_gets_a_new_cache_name() {
        let dir = std::env::temp_dir().join(format!("goose-thumbs-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Film.mkv");
        std::fs::write(&file, b"first").unwrap();
        let source = file.to_string_lossy().to_string();
        let before = cache_name_for_file(&source, 12.0);
        assert_eq!(before, cache_name_for_file(&source, 12.0), "an unchanged file keeps its key");
        std::fs::write(&file, b"first film, replaced").unwrap();
        let after = cache_name_for_file(&source, 12.0);
        assert_ne!(before, after, "a replaced file must not reuse the old frames");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
