//! The page's only way to mpv (S1).
//!
//! The web view used to hold `libmpv:default`, which includes `command` and
//! `set-property` for any name. One injected script could then start programs
//! (`run`, `subprocess`, `load-script`). Now the page calls these app commands
//! instead; every name and every value is checked against a fixed list here.
//! `loadfile` is built here too, so the page never sends per-file option text.

use std::path::Path;

use serde_json::Value;
use tauri::{AppHandle, Manager};
use tauri_plugin_libmpv::MpvExt;

use crate::paths;

pub const BBOX_FILTER: &str = "@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]";

/// Every command the page may send. `loadfile` is not one: it goes through
/// `mpv_load`, which builds the per-file options itself.
pub const COMMANDS: &[&str] = &[
    "seek",
    "add",
    "cycle",
    "sub-add",
    "frame-step",
    "frame-back-step",
    "playlist-next",
    "playlist-prev",
];

/// Every property the page may write.
pub const WRITE_PROPERTIES: &[&str] = &[
    "volume",
    "mute",
    "pause",
    "speed",
    "loop-file",
    "screenshot-directory",
    "video-crop",
    "ab-loop-a",
    "ab-loop-b",
    "sid",
    "aid",
    "sub-delay",
    "audio-delay",
    "audio-device",
    "vf",
    "af",
    "brightness",
    "contrast",
    "saturation",
    "gamma",
    "video-aspect-override",
    "video-rotate",
    "deinterlace",
    "hwdec",
    "sub-font",
    "sub-font-size",
    "sub-color",
    "sub-border-size",
    "sub-border-color",
    "sub-shadow-offset",
    "sub-pos",
    "sub-ass-override",
    "sub-bold",
];

/// The only filter texts the app itself builds, in its own order: Flip H,
/// Flip V, then the black-bar detection. A `lavfi` graph can open files
/// (`movie=`, `amovie=`), so no other text is accepted.
pub fn allowed_vf(text: &str) -> bool {
    BASIC.contains(&text) || FILTERED.contains(&text)
}

const BASIC: [&str; 4] = ["", "hflip", "vflip", "hflip,vflip"];
const FILTERED: [&str; 4] = [
    BBOX_FILTER,
    "hflip,@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]",
    "vflip,@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]",
    "hflip,vflip,@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]",
];

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse::<f64>().ok()))
}

fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" => Some(true),
            "no" | "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn is_int(value: &Value, low: i64, high: i64) -> bool {
    number(value)
        .map(|n| n.fract() == 0.0 && n >= low as f64 && n <= high as f64)
        .unwrap_or(false)
}

fn integer(value: &Value) -> Option<i64> {
    number(value).filter(|n| n.fract() == 0.0).map(|n| n as i64)
}

fn text_is(value: &Value, allowed: &[&str]) -> bool {
    value.as_str().map(|s| allowed.contains(&s)).unwrap_or(false)
}

/// A crop rectangle as the app writes it: `1920x800+0+140`, or empty to clear.
pub fn valid_crop(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let Some((w, rest)) = text.split_once('x') else {
        return false;
    };
    let Some((h, rest)) = rest.split_once('+') else {
        return false;
    };
    let Some((x, y)) = rest.split_once('+') else {
        return false;
    };
    [w, h, x, y].iter().all(|part| {
        !part.is_empty() && part.len() <= 5 && part.chars().all(|c| c.is_ascii_digit())
    })
}

fn valid_colour(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn plain_text(value: &Value, max: usize) -> bool {
    value
        .as_str()
        .map(|s| !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_control()))
        .unwrap_or(false)
}

/// Refuse writes whose value could name a file, a program, a script, a filter
/// graph or an address.
pub fn check_property(name: &str, value: &Value) -> Result<(), String> {
    // CR-N7: the list is the gate, not only a reference. A property outside it
    // is refused before the match below.
    if !WRITE_PROPERTIES.contains(&name) {
        return Err(format!("The player refuses to set “{name}”."));
    }
    let ok = match name {
        "volume" => number(value).map(|n| (0.0..=200.0).contains(&n)).unwrap_or(false),
        "mute" | "pause" | "sub-bold" => flag(value).is_some(),
        "speed" => number(value).map(|n| (0.25..=4.0).contains(&n)).unwrap_or(false),
        "loop-file" => text_is(value, &["no", "inf"]),
        "screenshot-directory" => {
            value
                .as_str()
                .map(|s| !s.is_empty() && s.len() <= 300 && !s.chars().any(|c| c == '\0' || c == '\r' || c == '\n'))
                .unwrap_or(false)
        }
        "video-crop" => value.as_str().map(valid_crop).unwrap_or(false),
        "ab-loop-a" | "ab-loop-b" => value.as_str().map(|s| s == "no").unwrap_or(false) || number(value).is_some(),
        "sid" | "aid" => {
            value.as_str().map(|s| matches!(s, "no" | "auto" | "yes")).unwrap_or(false)
                || is_int(value, 0, 100_000)
        }
        "sub-delay" | "audio-delay" => number(value).map(|n| (-3600.0..=3600.0).contains(&n)).unwrap_or(false),
        "audio-device" => value.as_str().map(|s| s == "auto").unwrap_or(false) || plain_text(value, 200),
        "vf" => value.as_str().map(allowed_vf).unwrap_or(false),
        "af" => text_is(value, &["", "dynaudnorm"]),
        "brightness" | "contrast" | "saturation" | "gamma" => is_int(value, -100, 100),
        "video-aspect-override" => value
            .as_str()
            .map(|s| s == "no" || s.split_once(':').map(|(a, b)| {
                [a, b].iter().all(|p| !p.is_empty() && p.parse::<f64>().is_ok())
            }).unwrap_or(false))
            .unwrap_or(false),
        "video-rotate" => is_int(value, 0, 359) && integer(value).map(|n| n % 90 == 0).unwrap_or(false),
        "deinterlace" => text_is(value, &["yes", "no", "auto"]),
        "hwdec" => text_is(value, &["auto-safe", "auto-copy-safe"]),
        "sub-font" => plain_text(value, 100),
        "sub-font-size" => number(value).map(|n| (8.0..=200.0).contains(&n)).unwrap_or(false),
        "sub-color" | "sub-border-color" => value.as_str().map(valid_colour).unwrap_or(false),
        "sub-border-size" => number(value).map(|n| (0.0..=20.0).contains(&n)).unwrap_or(false),
        "sub-shadow-offset" => number(value).map(|n| (0.0..=20.0).contains(&n)).unwrap_or(false),
        "sub-pos" => number(value).map(|n| (0.0..=150.0).contains(&n)).unwrap_or(false),
        "sub-ass-override" => text_is(value, &["no", "force", "scale", "strip"]),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("The player refuses to set “{name}” to that value."))
    }
}

/// Commands that take a property name carry it here: only the page's write
/// list is accepted, and only the shapes the app uses.
pub fn check_command(name: &str, args: &[Value]) -> Result<(), String> {
    if !COMMANDS.contains(&name) {
        return Err(format!("The player does not allow the mpv command “{name}”."));
    }
    match name {
        "seek" => {
            let target = args.first().and_then(|v| v.as_f64());
            let mode = args.get(1).and_then(|v| v.as_str()).unwrap_or("absolute+exact");
            let mode_ok = matches!(
                mode,
                "absolute" | "absolute+exact" | "relative" | "relative+exact"
            );
            if target.map(|n| n.is_finite()).unwrap_or(false) && mode_ok {
                Ok(())
            } else {
                Err("The player refuses that seek.".into())
            }
        }
        "add" => {
            let property = args.first().and_then(|v| v.as_str());
            let amount = args.get(1);
            if property == Some("chapter")
                && amount.map(|v| is_int(v, -1, 1) && integer(v).map(|n| n.abs() == 1).unwrap_or(false)).unwrap_or(false)
            {
                Ok(())
            } else {
                Err("The player only adds one chapter at a time.".into())
            }
        }
        "cycle" => {
            let property = args.first().and_then(|v| v.as_str());
            if property == Some("pause") && args.len() == 1 {
                Ok(())
            } else {
                Err("The player only cycles “pause”.".into())
            }
        }
        "sub-add" => {
            let target = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let flag = args.get(1).and_then(|v| v.as_str()).unwrap_or("select");
            if !matches!(flag, "select" | "auto" | "no") {
                return Err("The player refuses that subtitle flag.".into());
            }
            if crate::streams::allows_subtitle(target) {
                return Ok(());
            }
            if !local_file(target) {
                return Err("The player only adds subtitles from a local file or a link helper result.".into());
            }
            // R2.4: a file that begins as a real subtitle is never refused by
            // the pattern layer (a SubRip cue can read `File "x" not found.`).
            let head = read_head(target);
            if crate::opensubtitles::head_is_subtitle_lossy(&head) {
                return Ok(());
            }
            // A1 round 2 (AW1): the ctypes probe proved a CUE sheet makes the
            // engine open the file it names before sub-add looks for a
            // subtitle stream. Such a file is refused before it reaches mpv.
            if let Some(kind) = refused_subtitle_kind_bytes(&head) {
                return Err(format!(
                    "The player refuses {kind} saved as a subtitle; it can name other files."
                ));
            }
            Ok(())
        }
        "frame-step" | "frame-back-step" | "playlist-next" | "playlist-prev" => {
            if args.is_empty() {
                Ok(())
            } else {
                Err(format!("The player refuses arguments for “{name}”."))
            }
        }
        _ => Err(format!("The player does not allow the mpv command “{name}”.")),
    }
}

fn local_file(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && !trimmed.contains("://") && Path::new(trimmed).is_file()
}

fn read_head(path: &str) -> Vec<u8> {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut head = vec![0u8; 65536];
    match file.read(&mut head) {
        Ok(n) => {
            head.truncate(n);
            head
        }
        Err(_) => Vec::new(),
    }
}

/// AW6: while a web item plays, the main engine has `access-references=yes`,
/// and a file from this PC given to `sub-add` passes only with one of the
/// three subtitle heads. In the local state (`no`) nothing changes here; the
/// engine's own readers are already not followed there (probe cases c/d/e).
pub(crate) fn web_subtitle_gate(state: Option<&str>, head: &[u8]) -> Result<(), String> {
    if state == Some("no") {
        return Ok(());
    }
    if crate::opensubtitles::head_is_subtitle_lossy(head) {
        return Ok(());
    }
    Err("While a web video plays, the player adds only SubRip, ASS and WebVTT subtitle files.".into())
}

/// The three kinds a subtitle head can be: an EDL, a CUE sheet or a stream
/// list. This is the second layer: the web state is gated before it, and in
/// the local state the engine's own readers are not followed (AW6); it stays
/// for the page's way, where the engine's rule is a `FILE "` line with any
/// type word.
fn refused_subtitle_kind_bytes(head: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}');
    let lower = text.to_ascii_lowercase();
    let first = lower.trim_start();
    if first.starts_with("# mpv edl") {
        return Some("an EDL");
    }
    if first.starts_with("#extm3u") {
        return Some("a stream list");
    }
    for line in lower.lines().take(64) {
        let line = line.trim_start();
        if line.starts_with("file \"") {
            return Some("a CUE sheet");
        }
    }
    None
}

pub fn check_read_format(format: &str) -> Result<(), String> {
    // The wrapper DLL crashes on "node" (Phase 1 round 4, Note). Everything
    // the page reads is a string, number or flag.
    if matches!(format, "string" | "double" | "int64" | "flag") {
        Ok(())
    } else {
        Err(format!("The player refuses the mpv read format “{format}”."))
    }
}

/// CR-N5: no name that starts with `clipboard` is read, whatever the format.
/// Tested as text only: a run never reads that property, not even to prove the
/// refusal (a failed refusal would take the owner's clipboard).
pub fn check_read_name(name: &str) -> Result<(), String> {
    if name.trim_start().to_ascii_lowercase().starts_with("clipboard") {
        return Err("The player does not read the clipboard.".into());
    }
    Ok(())
}

/// The page's `loadfile`: local paths get the reference guard, network
/// addresses are served lists and must expand. A resolved link-helper result
/// carries its stream details from the Rust registry (K2.3), never from the
/// page. mpv's `loadfile` takes at most four arguments: the address, the
/// flags, the index and ONE options argument, a list joined with `,`.
pub fn load_args(path: &str, start: Option<f64>) -> Vec<Value> {
    let mut options: Vec<String> = Vec::new();
    // libmpv reports local filenames with Windows separators. Submit that
    // same spelling so the exact playback ownership check can bind the entry.
    let filename = if crate::links::is_stream_url(path) {
        path.to_owned()
    } else {
        options.push("access-references=no".into());
        path.replace('/', "\\")
    };
    if let Some(seconds) = start {
        if seconds.is_finite() && seconds >= 0.0 {
            options.push(format!("start=+{seconds:.3}"));
        }
    }
    let mut args: Vec<Value> = vec![
        Value::String(filename),
        Value::String("replace".into()),
        Value::from(-1),
    ];
    if !options.is_empty() {
        args.push(Value::String(options.join(",")));
    }
    args
}

#[tauri::command]
pub async fn mpv_command(app: AppHandle, name: String, args: Vec<Value>) -> Result<(), String> {
    if name == "sub-add" {
        if let Some(target) = args.first().and_then(|value| value.as_str()) {
            if !crate::streams::allows_subtitle(target) && local_file(target) {
                // AW6: the value the next reader takes, read from the engine,
                // never from the page. A failed read is the unsafe state.
                let state = app
                    .mpv()
                    .get_property(
                        "options/access-references".to_string(),
                        "string".to_string(),
                        "main",
                    )
                    .ok()
                    .and_then(|value| value.as_str().map(|text| text.to_string()));
                check_web_subtitle(state.as_deref(), target)?;
            }
        }
    }
    check_command_for_page(&name, &args)?;
    run(app, name, args).await
}

fn check_web_subtitle(state: Option<&str>, target: &str) -> Result<(), String> {
    web_subtitle_gate(state, &read_head(target)).inspect_err(|_| {
        paths::log("guard: refused sub-add: web-state subtitle format rule");
    })
}

fn check_command_for_page(name: &str, args: &[Value]) -> Result<(), String> {
    check_command(name, args).inspect_err(|_| {
        // Use the static name, never the caller's command string or error text.
        if let Some(command) = COMMANDS.iter().find(|&&command| command == name) {
            paths::log(&format!("guard: refused command {command}: arguments not allowed"));
        } else {
            paths::log("guard: refused command: not allowlisted");
        }
    })
}

#[tauri::command]
pub async fn mpv_set_property(app: AppHandle, name: String, value: Value) -> Result<(), String> {
    check_property_for_page(&name, &value)?;
    if name == "audio-device" {
        let text = value.as_str().unwrap_or("");
        check_audio_device_for_page(text, &audio_devices(&app))?;
    }
    // `set` is a legacy mpv command: it takes its value as text. The page's
    // helper already sends "yes"/"no" for a flag, but the command accepts a
    // real boolean too (check_property does), so make that form work instead
    // of failing inside mpv with a bare "error running command".
    run(app, "set".into(), vec![Value::String(name), property_arg(&value)]).await
}

fn check_property_for_page(name: &str, value: &Value) -> Result<(), String> {
    check_property(name, value).inspect_err(|_| {
        paths::log("guard: refused property write: name or value not allowed");
    })
}

fn check_audio_device_for_page(text: &str, names: &[String]) -> Result<(), String> {
    if audio_device_allowed(text, names) {
        return Ok(());
    }
    paths::log("guard: refused property write audio-device: output not offered");
    Err("The player does not offer that audio output.".into())
}

/// The text form `set` takes for a value the guard already accepted.
pub fn property_arg(value: &Value) -> Value {
    match value {
        Value::Bool(flag) => Value::String(if *flag { "yes" } else { "no" }.into()),
        Value::Number(number) => Value::String(number.to_string()),
        other => other.clone(),
    }
}

/// The engine's own `audio-device-list` at this moment. Read one entry at a
/// time: the wrapper DLL crashes on the `node` format.
fn audio_devices(app: &AppHandle) -> Vec<String> {
    let count = app
        .mpv()
        .get_property("audio-device-list/count".into(), "int64".into(), "main".into())
        .ok()
        .and_then(|value| value.as_i64())
        .unwrap_or(0)
        .clamp(0, 64);
    let mut names = Vec::new();
    for index in 0..count {
        if let Ok(value) = app.mpv().get_property(
            format!("audio-device-list/{index}/name"),
            "string".into(),
            "main".into(),
        ) {
            if let Some(name) = value.as_str() {
                names.push(name.to_string());
            }
        }
    }
    names
}

pub fn audio_device_allowed(text: &str, names: &[String]) -> bool {
    text == "auto" || names.iter().any(|name| name == text)
}


#[tauri::command]
pub async fn mpv_get_property(app: AppHandle, name: String, format: String) -> Result<Value, String> {
    check_read_for_page(&name, &format)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.mpv()
            .get_property(name, format, "main")
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn check_read_for_page(name: &str, format: &str) -> Result<(), String> {
    check_read_format(format).inspect_err(|_| {
        paths::log("guard: refused property read: format not allowed");
    })?;
    // CR-N5: never send the clipboard property to the engine.
    check_read_name(name).inspect_err(|_| {
        paths::log("guard: refused property read: clipboard rule");
    })
}

fn volume_matches(text: &str, expected: Option<&str>) -> bool {
    expected.is_none_or(|disk| crate::volume::id(Path::new(text)).as_deref() == Some(disk))
}

#[tauri::command]
pub async fn mpv_load(
    app: AppHandle,
    path: String,
    start: Option<f64>,
    session: Option<u64>,
    expected_volume: Option<String>,
    attempt: u64,
) -> Result<Option<Value>, String> {
    let text = path.trim();
    let token = crate::load_order::LOADS.note();
    check_load_for_page(text)?;
    tauri::async_runtime::spawn_blocking(move || {
        let text = path.trim();
        use crate::load_order::Checked;
        match crate::load_order::LOADS.commit_checked(
            token,
            || volume_matches(text, expected_volume.as_deref()),
            || {
                {
                    let state = app.state::<std::sync::Mutex<crate::resume::ResumeStore>>();
                    let mut store = crate::engine::lock(&state);
                    let source = crate::disk::begin(text, &store);
                    store.begin_session_for(&source, session);
                }
                crate::load_playback(&app, &load_args(text, start), token, session, attempt)
                    .map(|owner| Some(serde_json::json!(crate::completion::publish(token, owner))))
            },
            || crate::stop_playback(&app),
        ) {
            None => Ok(Some(serde_json::json!("skipped"))),
            Some(Checked::Loaded(result)) => result,
            Some(Checked::Refused { stopped: true }) => Ok(Some(serde_json::json!("volume_refused"))),
            Some(Checked::Refused { stopped: false }) => Ok(Some(serde_json::json!("volume_refused_stop_failed"))),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn check_load_for_page(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("Nothing to play.".into());
    }
    if !load_target_allowed(text) {
        paths::log("guard: refused load target: not a local file or supported stream address");
        return Err("The player only loads a local file or a stream address.".into());
    }
    Ok(())
}

/// `mpv_load` accepts what `plan_open` accepts and nothing else: a path to a
/// file that exists, or an address `links::is_stream_url` accepts. mpv's own
/// address types (`memory://`, `edl://`, `av://`, …) never pass.
pub fn load_target_allowed(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.starts_with('-') {
        return false;
    }
    if crate::links::is_stream_url(text) {
        return true;
    }
    !text.contains("://") && Path::new(text).is_file()
}


async fn run(app: AppHandle, name: String, args: Vec<Value>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.mpv()
            .command(&name, &args, "main")
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_volume_rejects_replacement_or_unknown() {
        let file = std::env::temp_dir().join(format!("gp-load-{}.mkv", std::process::id()));
        let path = file.to_str().unwrap();
        assert!(!volume_matches(path, Some("one")));
        std::fs::write(&file, b"video").unwrap();
        let disk = crate::volume::id(&file);
        assert!(!volume_matches(path, Some("different")));
        assert!(volume_matches(path, disk.as_deref()));
        assert!(volume_matches(path, None));
        assert!(volume_matches("https://example.com/stream", None));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn page_refusals_keep_rules_but_do_not_log_private_inputs() {
        let nested = "gooseplayer://open?url=https%3A%2F%2FGP28_MPV_USER%40example.invalid%2FGP28_MPV_MEDIA%3Fsig%3DGP28_MPV_QUERY";
        let missing = paths::temp_dir().join("GP28_MPV_PATH.srt");
        let missing = missing.to_str().unwrap();
        assert!(check_load_for_page(nested).is_err());
        assert!(check_load_for_page(missing).is_err());
        assert!(check_command_for_page("sub-add", &[Value::from(nested)]).is_err());
        assert!(check_command_for_page("GP28_MPV_COMMAND", &[Value::from(missing)]).is_err());
        let subtitle = paths::temp_dir().join("GP28_MPV_SUBTITLE.srt");
        std::fs::write(&subtitle, "GP28_MPV_SUBTITLE_HEAD").unwrap();
        assert!(check_web_subtitle(Some("yes"), subtitle.to_str().unwrap()).is_err());
        assert!(check_property_for_page("GP28_MPV_PROPERTY", &Value::from(nested)).is_err());
        assert!(check_audio_device_for_page("GP28_MPV_AUDIO", &[]).is_err());
        assert!(check_read_for_page("GP28_MPV_READ", "GP28_MPV_FORMAT").is_err());
        assert!(check_read_for_page("clipboard/GP28_MPV_READ", "string").is_err());

        let log = std::fs::read_to_string(paths::log_file()).unwrap();
        assert!(!log.contains("GP28_MPV_"));
        for expected in [
            "guard: refused load target: not a local file or supported stream address",
            "guard: refused command sub-add: arguments not allowed",
            "guard: refused command: not allowlisted",
            "guard: refused sub-add: web-state subtitle format rule",
            "guard: refused property write: name or value not allowed",
            "guard: refused property write audio-device: output not offered",
            "guard: refused property read: format not allowed",
            "guard: refused property read: clipboard rule",
        ] {
            assert!(log.contains(expected), "missing diagnostic: {expected}");
        }
    }
    use serde_json::json;

    #[test]
    fn a_property_value_reaches_mpv_as_text() {
        assert_eq!(property_arg(&json!(true)), json!("yes"));
        assert_eq!(property_arg(&json!(false)), json!("no"));
        assert_eq!(property_arg(&json!(40)), json!("40"));
        assert_eq!(property_arg(&json!("auto")), json!("auto"));
    }

    #[test]
    fn refused_commands_stay_refused() {
        let table: Vec<(&str, Vec<Value>)> = vec![
            ("run", vec![json!("calc.exe")]),
            ("subprocess", vec![json!("calc.exe")]),
            ("load-script", vec![json!("x.lua")]),
            ("loadlist", vec![json!("x.m3u")]),
            ("set", vec![json!("load-unsafe-playlists"), json!("yes")]),
            ("cycle", vec![json!("load-unsafe-playlists")]),
            ("change-list", vec![json!("script-opts"), json!("append"), json!("x")]),
            ("multiply", vec![json!("speed"), json!("2")]),
            ("loadfile", vec![json!("C:\\x.mkv")]),
        ];
        for (name, args) in table {
            assert!(check_command(name, &args).is_err(), "{name} must be refused");
        }
    }

    #[test]
    fn a_cue_edl_or_stream_list_never_reaches_sub_add() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("gooseplayer-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.join(name);
            let mut f = std::fs::File::create(&path).unwrap();
            f.write_all(text.as_bytes()).unwrap();
            path.to_string_lossy().to_string()
        };
        let cue = write("hostile.cue", "FILE \"C:\\\\scratch\\\\a.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n");
        let cue_mp3 = write("hostile-mp3.cue", "FILE \"C:\\\\scratch\\\\a.wav\" MP3\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n");
        let edl = write("hostile.edl", "# mpv EDL v0\nC:\\\\scratch\\\\a.mkv,start=0,length=5\n");
        let list = write("hostile.m3u", "#EXTM3U\nC:\\\\scratch\\\\a.mkv\n");
        let srt = write("good.srt", "1\n00:00:01,000 --> 00:00:02,000\nHi\n");
        for path in [&cue, &cue_mp3, &edl, &list] {
            assert!(
                check_command("sub-add", &[json!(path), json!("select")]).is_err(),
                "{path} must be refused before mpv"
            );
        }
        assert!(check_command("sub-add", &[json!(srt), json!("select")]).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_real_subtitle_head_is_never_taken_for_a_sheet() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("gooseplayer-utf16-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("file-line.srt");
        let mut file = std::fs::File::create(&plain).unwrap();
        file.write_all(b"1\n00:00:01,000 --> 00:00:04,000\nFile \"x\" not found.\n")
            .unwrap();
        let path = plain.to_string_lossy().to_string();
        assert!(check_command("sub-add", &[json!(path), json!("select")]).is_ok());

        let text = "1\n00:00:01,000 --> 00:00:04,000\nCaf\u{e9}\n";
        let mut le = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert!(web_subtitle_gate(Some("yes"), &le).is_ok());

        let mut be = vec![0xFE, 0xFF];
        for unit in "[Script Info]\nTitle: x\n".encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert!(web_subtitle_gate(Some("yes"), &be).is_ok());

        let hostile = b"FILE \"C:\\\\x.wav\" MP3\n  TRACK 01\n";
        assert!(web_subtitle_gate(Some("yes"), hostile).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_web_state_allows_only_the_three_heads() {
        let srt = b"1\n00:00:01,000 --> 00:00:04,000\nHi\n";
        let ass = b"[Script Info]\nTitle: x\n";
        let vtt = b"WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n";
        let cp1252 = b"1\n00:00:01,000 --> 00:00:04,000\nCaf\xe9\n";
        let edl = b"# mpv EDL v0\nC:\\\\scratch\\\\a.mkv,start=0,length=5\n";
        let cue_wave = b"FILE \"C:\\\\scratch\\\\a.wav\" WAVE\n  TRACK 01 AUDIO\n";
        let cue_mp3 = b"FILE \"C:\\\\scratch\\\\a.wav\" MP3\n  TRACK 01 AUDIO\n";
        let list = b"#EXTM3U\nC:\\\\scratch\\\\a.mkv\n";
        for head in [&srt[..], &ass[..], &vtt[..], &cp1252[..]] {
            assert!(web_subtitle_gate(Some("yes"), head).is_ok());
            assert!(web_subtitle_gate(None, head).is_ok());
        }
        for head in [&edl[..], &cue_wave[..], &cue_mp3[..], &list[..]] {
            assert!(web_subtitle_gate(Some("yes"), head).is_err());
            assert!(web_subtitle_gate(None, head).is_err());
            assert!(web_subtitle_gate(Some("no"), head).is_ok(), "the local state is unchanged");
        }
    }

    #[test]
    fn dangerous_property_writes_are_refused() {
        for (name, value) in [
            ("input-ipc-server", json!("\\\\.\\pipe\\x")),
            ("stream-record", json!("C:\\x.ts")),
            ("log-file", json!("C:\\x.log")),
            ("ytdl", json!("yes")),
            ("access-references", json!("yes")),
            ("demuxer-lavf-o", json!("protocol_whitelist=[file]")),
            ("load-unsafe-playlists", json!("yes")),
            ("vf", json!("lavfi=[movie=C:/Windows/win.ini]")),
            ("af", json!("lavfi=[amovie=C:/x.wav]")),
            ("volume", json!(250)),
            ("speed", json!(8)),
        ] {
            assert!(check_property(name, &value).is_err(), "{name}={value} must be refused");
        }
    }

    #[test]
    fn the_clipboard_property_is_never_read() {
        for name in [
            "clipboard",
            "clipboard/text",
            " clipboard",
            "CLIPBOARD",
            "clipboard/0",
        ] {
            assert!(check_read_name(name).is_err(), "{name} must be refused");
        }
        for name in ["media-title", "path", "time-pos", "pause"] {
            assert!(check_read_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn the_apps_own_writes_are_allowed() {        for (name, value) in [
            ("volume", json!(160)),
            ("mute", json!(true)),
            ("pause", json!(false)),
            ("speed", json!(1.5)),
            ("loop-file", json!("inf")),
            ("screenshot-directory", json!(r"C:\Users\x\Pictures\GoosePlayer")),
            ("video-crop", json!("1920x800+0+140")),
            ("video-crop", json!("")),
            ("ab-loop-a", json!(12.5)),
            ("ab-loop-b", json!("no")),
            ("sid", json!(2)),
            ("aid", json!("no")),
            ("sub-delay", json!(-1.5)),
            ("audio-device", json!("auto")),
            ("vf", json!("hflip,vflip,@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]")),
            ("af", json!("dynaudnorm")),
            ("brightness", json!(-40)),
            ("video-aspect-override", json!("16:9")),
            ("video-rotate", json!(270)),
            ("deinterlace", json!("yes")),
            ("hwdec", json!("auto-copy-safe")),
            ("sub-font", json!("Segoe UI")),
            ("sub-font-size", json!(42)),
            ("sub-color", json!("#FFFFFF")),
            ("sub-border-size", json!(2)),
            ("sub-border-color", json!("#000000")),
            ("sub-shadow-offset", json!(1)),
            ("sub-pos", json!(95)),
            ("sub-ass-override", json!("no")),
            ("sub-bold", json!(true)),
        ] {
            assert!(check_property(name, &value).is_ok(), "{name}={value} must be allowed");
        }
    }

    #[test]
    fn only_the_apps_commands_are_allowed() {
        assert!(check_command("seek", &[json!(30.0), json!("absolute+exact")]).is_ok());
        assert!(check_command("add", &[json!("chapter"), json!(-1)]).is_ok());
        assert!(check_command("add", &[json!("chapter"), json!(5)]).is_err());
        assert!(check_command("cycle", &[json!("pause")]).is_ok());
        assert!(check_command("cycle", &[json!("mute")]).is_err());
        assert!(check_command("frame-step", &[]).is_ok());
        assert!(check_command("frame-step", &[json!(1)]).is_err());
        assert!(check_command("seek", &[json!("1"), json!("absolute")]).is_err());
    }

    #[test]
    fn local_load_matches_mpv_separators_without_rewriting_urls() {
        assert_eq!(load_args(r"C:/Media\film.mkv", None)[0], json!(r"C:\Media\film.mkv"));
        assert_eq!(load_args("//nas/share/movie.mp4", None)[0], json!(r"\\nas\share\movie.mp4"));
        let stream = "https://example.com/a/b?next=/c";
        assert_eq!(load_args(stream, None)[0], json!(stream));
    }

    #[test]
    fn a_local_load_carries_the_reference_guard() {
        let args = load_args(r"C:\Media\film.mkv", None);
        assert_eq!(
            args,
            vec![
                json!(r"C:\Media\film.mkv"),
                json!("replace"),
                json!(-1),
                json!("access-references=no")
            ]
        );
    }

    #[test]
    fn a_web_load_expands_its_list_and_keeps_only_the_whitelist() {
        let args = load_args("https://example.com/live.m3u8", Some(12.5));
        assert_eq!(
            args,
            vec![json!("https://example.com/live.m3u8"), json!("replace"), json!(-1), json!("start=+12.500")]
        );
        assert_eq!(args.len(), 4);
        let no_start = load_args("https://example.com/live.m3u8", None);
        assert_eq!(no_start.len(), 3);
    }

    #[test]
    fn a_resume_and_the_guard_share_one_options_argument() {
        let args = load_args(r"C:\Media\film.mkv", Some(30.0));
        assert_eq!(args.len(), 4);
        assert_eq!(
            args[3],
            json!("access-references=no,start=+30.000"),
            "mpv takes one options list, not one argument per option"
        );
    }

    #[test]
    fn mpvs_own_address_types_never_pass_the_load_guard() {
        for bad in [
            "memory://#EXTM3U",
            "edl://x",
            "av://lavfi:testsrc",
            "av://dshow:video=x",
            "lavf://x",
            "fd://0",
            "appending://x",
            "slice://0-1@x",
            "archive://x",
            "ytdl://x",
            "",
            "-",
            "-x.mkv",
        ] {
            assert!(!load_target_allowed(bad), "{bad} must be refused");
        }
        for good in [
            "http://example.com/a.mp4",
            "https://example.com/live.m3u8",
            "rtsp://camera/stream",
            "udp://239.0.0.1:1234",
        ] {
            assert!(load_target_allowed(good), "{good} must be allowed");
        }
        let existing = std::env::current_exe().expect("the test binary exists");
        assert!(load_target_allowed(&existing.to_string_lossy()));
        assert!(!load_target_allowed(r"C:\does-not-exist\film.mkv"));
    }

    #[test]
    fn an_audio_device_must_be_offered_by_the_engine() {
        let names = vec![
            "auto".to_string(),
            "wasapi/{0.0.0.00000000}.{device}".to_string(),
            "null".to_string(),
        ];
        assert!(audio_device_allowed("auto", &names));
        assert!(audio_device_allowed("wasapi/{0.0.0.00000000}.{device}", &names));
        assert!(audio_device_allowed("null", &names));
        assert!(!audio_device_allowed("wasapi/../x", &names));
        assert!(!audio_device_allowed("file:x", &names));
        assert!(!audio_device_allowed("", &names));
        assert!(audio_device_allowed("auto", &[]), "auto always works");
    }

    #[test]
    fn reads_refuse_the_crashing_format() {
        assert!(check_read_format("node").is_err());
        for format in ["string", "double", "int64", "flag"] {
            assert!(check_read_format(format).is_ok());
        }
    }

    #[test]
    fn crops_are_rectangles_or_empty() {
        assert!(valid_crop(""));
        assert!(valid_crop("1920x800+0+140"));
        assert!(!valid_crop("1920x800"));
        assert!(!valid_crop("1920x800+0"));
        assert!(!valid_crop("1920x800+0+140;drop"));
    }

    #[test]
    fn only_the_apps_filter_texts_pass() {
        for text in ["", "hflip", "vflip", "hflip,vflip", BBOX_FILTER] {
            assert!(allowed_vf(text), "{text} must be allowed");
        }
        for text in [
            "lavfi=[movie=C:/Windows/win.ini]",
            "@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24],hflip",
            "hflip; vflip",
        ] {
            assert!(!allowed_vf(text), "{text} must be refused");
        }
    }
}
