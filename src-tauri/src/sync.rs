//! F9: fix subtitle timing by matching the subtitle's lines to the sound.
//!
//! The method follows ffsubsync: decode the file's sound to mono PCM, make a
//! speech signal out of it (a line of sound or not), make the same kind of
//! signal out of the subtitle's cue times, and slide one over the other. The
//! best shift wins, at seven speed ratios. Nothing leaves this PC.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::AppHandle;
use tauri_plugin_libmpv::MpvExt;

use crate::paths;


const SAMPLE_RATE: usize = 16_000;
const STEP_SECONDS: f64 = 0.02;
const WAIT: Duration = Duration::from_secs(8);

static READY_LABELS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static FAILED_LABELS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static PROGRESS: Mutex<f64> = Mutex::new(0.0);
static MESSAGE: Mutex<String> = Mutex::new(String::new());

/// The speed ratios the phase names.
pub const RATIOS: [f64; 7] = [
    1.0,
    25.0 / 23.976,
    23.976 / 25.0,
    24.0 / 23.976,
    23.976 / 24.0,
    25.0 / 24.0,
    24.0 / 25.0,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
}

/// The cue times of a SubRip, WebVTT or ASS file. Small on purpose: the app
/// only needs the times, and a hostile file can never reach memory unbounded.
pub fn parse_cues(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = text.lines();
    let mut in_events = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_events = trimmed.eq_ignore_ascii_case("[events]");
            continue;
        }
        if in_events {
            if let Some(rest) = trimmed.strip_prefix("Dialogue:") {
                let parts: Vec<&str> = rest.split(',').collect();
                if parts.len() >= 3 {
                    if let (Some(start), Some(end)) = (hms(parts[1]), hms(parts[2])) {
                        cues.push(Cue { start, end });
                    }
                }
            }
            continue;
        }
        // "00:00:01,000 --> 00:00:04,000" (SubRip) or "00:01.000 --> 00:04.000" (WebVTT)
        if let Some((left, right)) = trimmed.split_once("-->") {
            if let (Some(start), Some(end)) = (hms(left), hms(right)) {
                cues.push(Cue { start, end });
            }
        }
    }
    cues.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    // A file with a million cues is not a subtitle; cap it.
    cues.truncate(20_000);
    cues
}

fn hms(text: &str) -> Option<f64> {
    let text = text.trim().split_whitespace().next()?.replace(',', ".");
    let parts: Vec<&str> = text.split(':').collect();
    let (hours, minutes, seconds) = match parts.len() {
        3 => (parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?, parts[2].parse::<f64>().ok()?),
        2 => (0.0, parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?),
        _ => return None,
    };
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// Speech or not, one value per 20 ms step, from the streamed RMS steps.
/// The threshold is relative to the loudest part, so a quiet recording still
/// gets a useful signal; a file of silence has no speech at all.
pub fn speech_signal(steps: &[f32]) -> Vec<f32> {
    let peak = steps.iter().cloned().fold(0.0f32, f32::max);
    if peak <= 1e-6 {
        return vec![0.0; steps.len()];
    }
    let threshold = peak * 0.15;
    let out: Vec<f32> = steps
        .iter()
        .map(|value| if *value >= threshold { 1.0 } else { 0.0 })
        .collect();
    let on = out.iter().filter(|v| **v > 0.0).count();
    crate::paths::log(&format!("sync: speech {} of {} steps", on, out.len()));
    out
}
/// The cue signal: a line on screen or not, over the same time base.
pub fn cue_signal(cues: &[Cue], duration: f64, ratio: f64, shift: f64) -> Vec<f32> {
    let steps = ((duration / STEP_SECONDS).ceil() as usize).max(1);
    let mut signal = vec![0.0f32; steps];
    for cue in cues {
        let start = ((cue.start * ratio + shift) / STEP_SECONDS).floor().max(0.0) as usize;
        let end = ((cue.end * ratio + shift) / STEP_SECONDS).ceil().max(0.0) as usize;
        for index in start..end.min(steps) {
            signal[index] = 1.0;
        }
    }
    signal
}

/// A10: how many cue starts land on a speech onset at this lag.
fn onset_score(speech: &[f32], cues: &[f32], lag: isize) -> f64 {
    let mut hits = 0.0;
    let mut total = 0.0;
    for (index, cue) in cues.iter().enumerate() {
        if *cue == 0.0 {
            continue;
        }
        if index > 0 && cues[index - 1] != 0.0 {
            continue; // not a start
        }
        total += 1.0;
        let target = index as isize + lag;
        if target > 0 && (target as usize) < speech.len() {
            let on = speech[target as usize] > 0.0;
            let was_off = speech[(target - 1) as usize] == 0.0;
            if on && was_off {
                hits += 1.0;
            }
        }
    }
    if total == 0.0 {
        0.0
    } else {
        hits / total
    }
}

/// The overlap score of two signals at one lag, in steps.
fn score(speech: &[f32], cues: &[f32], lag: isize) -> f64 {
    let mut total = 0.0;
    let mut all = 0.0;
    for (index, cue) in cues.iter().enumerate() {
        if *cue == 0.0 {
            continue;
        }
        all += 1.0;
        let target = index as isize + lag;
        if target >= 0 && (target as usize) < speech.len() {
            total += speech[target as usize] as f64;
        }
    }
    if all == 0.0 {
        0.0
    } else {
        total / all
    }
}

/// The best shift for one ratio, and its score.
fn best_shift(speech: &[f32], cues: &[Cue], duration: f64, ratio: f64) -> (f64, f64) {
    let base = cue_signal(cues, duration, ratio, 0.0);
    let mut best = (0.0, f64::MIN);
    let max_lag = (60.0 / STEP_SECONDS) as isize;
    for lag in -max_lag..=max_lag {
        // F9 A12: a cancel must stop the search, not wait for it.
        if CANCEL.load(Ordering::SeqCst) {
            return (0.0, f64::MIN);
        }
        let value = score(speech, &base, lag);
        if value > best.1 {
            best = (lag as f64 * STEP_SECONDS, value);
        }
    }
    best
}

pub struct Match {
    pub ratio: f64,
    pub shift: f64,
    pub confidence: f64,
}

/// The whole search. `None` when the match is not clearly better than the next.
pub fn find_match(speech: &[f32], cues: &[Cue], duration: f64) -> Option<Match> {
    // The best ratio, then the shape of its scores around the answer.
    let mut best_ratio = 1.0;
    let mut best_value = f64::MIN;
    for ratio in RATIOS {
        if CANCEL.load(Ordering::SeqCst) {
            return None;
        }
        let (_, value) = best_shift(speech, cues, duration, ratio);
        if value > best_value {
            best_value = value;
            best_ratio = ratio;
        }
    }
    let base = cue_signal(cues, duration, best_ratio, 0.0);
    let max_lag = (60.0 / STEP_SECONDS) as isize;
    let scores: Vec<(f64, f64)> = (-max_lag..=max_lag)
        .map(|lag| (lag as f64 * STEP_SECONDS, score(speech, &base, lag)))
        .collect();
    let top = scores
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::MIN, f64::max);
    // The peak is flat for a second or so: take its middle, not its first edge.
    let peak: Vec<f64> = scores
        .iter()
        .filter(|(_, value)| *value >= top * 0.98)
        .map(|(shift, _)| *shift)
        .collect();
    if peak.is_empty() {
        return None;
    }
    // A10: inside the flat stretch the starts decide: a cue begins when its
    // line begins. The middle is only the tie-break.
    let middle = peak.iter().sum::<f64>() / peak.len() as f64;
    let mut best_onset = f64::MIN;
    let mut shift = middle;
    for candidate in &peak {
        let lag = (*candidate / STEP_SECONDS).round() as isize;
        let value = onset_score(speech, &base, lag);
        if value > best_onset + 1e-9
            || ((value - best_onset).abs() <= 1e-9
                && (*candidate - middle).abs() < (shift - middle).abs())
        {
            best_onset = value;
            shift = *candidate;
        }
    }
    // A different explanation is a shift more than two seconds away.
    let next = scores
        .iter()
        .filter(|(candidate, _)| (*candidate - shift).abs() > 2.0)
        .map(|(_, value)| *value)
        .fold(f64::MIN, f64::max);
    crate::paths::log(&format!(
        "sync: best ratio {best_ratio:.5} shift {shift:.2} score {top:.4} next {next:.4}"
    ));
    if top <= 0.0 || top < 0.55 || top < next * 1.05 {
        return None;
    }
    Some(Match {
        ratio: best_ratio,
        shift,
        confidence: top,
    })
}

/// F-5: the guard of the second run. The analysis measures the raw cues, so
/// subtract what the player already applies; a neutral residual means the
/// subtitles already match and nothing may be changed.
pub fn residual_is_neutral(
    found_shift: f64,
    found_ratio: f64,
    current_delay: f64,
    current_speed: f64,
) -> bool {
    let speed = if current_speed > 0.0 { current_speed } else { 1.0 };
    let residual_shift = found_shift - current_delay;
    let residual_ratio = found_ratio / speed;
    residual_shift.abs() < 0.15 && (residual_ratio - 1.0).abs() < 0.001
}

/// Float samples from the WAV the engine wrote, mixed to mono at the file's
/// own rate, which the header names (the engine does not always honour a
/// requested sample rate).
/// A9: the WAV is read in chunks and reduced to one RMS value per 20 ms step
/// on the way, so a two-hour film costs a few megabytes, not hundreds. The
/// rate comes from the sample count and the player's own duration when it is
/// known (the PCM output does not always honour the requested rate), and from
/// the header otherwise.
pub fn read_wav(path: &Path, duration: f64) -> Result<(Vec<f32>, u32), String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file =
        std::fs::File::open(path).map_err(|_| "The decoded sound could not be read.".to_string())?;
    let total = file
        .metadata()
        .map_err(|_| "The decoded sound could not be read.".to_string())?
        .len() as usize;
    if total < 44 {
        return Err("The decoded sound was empty.".to_string());
    }
    // Some writers put a LIST chunk before fmt/data; 64 KiB covers any header.
    let mut header = vec![0u8; 65536.min(total)];
    file.read_exact(&mut header)
        .map_err(|_| "The decoded sound could not be read.".to_string())?;
    let mut offset = 12;
    let mut data_start = None;
    let mut channels = 1usize;
    let mut header_rate = SAMPLE_RATE as u32;
    while offset + 8 <= header.len() {
        let id = &header[offset..offset + 4];
        let size = u32::from_le_bytes([
            header[offset + 4],
            header[offset + 5],
            header[offset + 6],
            header[offset + 7],
        ]) as usize;
        if id == b"fmt " && offset + 8 + 16 <= header.len() {
            let body = offset + 8;
            channels = u16::from_le_bytes([header[body + 2], header[body + 3]]).max(1) as usize;
            header_rate = u32::from_le_bytes([
                header[body + 4],
                header[body + 5],
                header[body + 6],
                header[body + 7],
            ]);
        }
        if id == b"data" {
            data_start = Some(offset + 8);
            break;
        }
        offset += 8 + size + (size & 1);
    }
    let start = data_start.ok_or_else(|| "The decoded sound had no data chunk.".to_string())?;
    let frames = (total.saturating_sub(start) / (2 * channels)) as f64;
    let rate = if duration > 1.0 && frames > 0.0 {
        (frames / duration).round() as u32
    } else {
        header_rate
    };
    if rate == 0 {
        return Err("The decoded sound has no sample rate.".to_string());
    }
    let step_samples = ((rate as f64 * STEP_SECONDS) as usize).max(1);
    file.seek(SeekFrom::Start(start as u64))
        .map_err(|_| "The decoded sound could not be read.".to_string())?;
    let mut steps: Vec<f32> = Vec::new();
    let mut sum = 0.0f64;
    let mut count = 0usize;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| "The decoded sound could not be read.".to_string())?;
        if read == 0 {
            break;
        }
        for frame in buffer[..read].chunks_exact(2 * channels) {
            let mut value = 0.0f32;
            for channel in 0..channels {
                let pair = &frame[channel * 2..channel * 2 + 2];
                value += i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.0;
            }
            value /= channels as f32;
            sum += (value * value) as f64;
            count += 1;
            if count == step_samples {
                steps.push((sum / count as f64).sqrt() as f32);
                sum = 0.0;
                count = 0;
            }
        }
    }
    if count > 0 {
        steps.push((sum / count as f64).sqrt() as f32);
    }
    Ok((steps, rate))
}
fn config_for(target: &Path) -> Result<tauri_plugin_libmpv::MpvConfig, String> {
    serde_json::from_value(serde_json::json!({
        "initialOptions": {
            "vo": "null",
            "ao": "pcm",
            "ao-pcm-file": target.to_string_lossy(),
            "ao-pcm-waveheader": "yes",
            "vid": "no",
            "audio-channels": "mono",
            "audio-samplerate": "16000",
            "keep-open": "yes",
            "ytdl": "no",
            "sub-auto": "no",
            "osd-level": "0",
            "input-default-bindings": "no",
            "input-vo-keyboard": "no",
            "force-window": "no",
            "demuxer-lavf-o": "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]",
            "access-references": "no",
        },
        "observedProperties": { "eof-reached": "flag", "idle-active": "flag" },
    }))
    .map_err(|e| e.to_string())
}

fn wait_ready(label: &str) -> Result<(), String> {
    for _ in 0..(WAIT.as_millis() / 50) {
        if READY_LABELS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|l| l == label) {
            return Ok(());
        }
        if FAILED_LABELS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|l| l == label) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("The analysis engine did not start.".into())
}

/// One engine per run: mpv opens the PCM output file when the audio output is
/// created, so a second run needs its own engine and its own file.
fn ensure(app: &AppHandle, label: &str, target: &Path) -> Result<(), String> {
    if READY_LABELS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .any(|l| l == label)
    {
        return Ok(());
    }
    let handle = app.clone();
    let label_owned = label.to_string();
    let target_owned = target.to_path_buf();
    std::thread::spawn(move || {
        let config = match config_for(&target_owned) {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("sync: the engine options are wrong: {error}"));
                FAILED_LABELS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(label_owned);
                return;
            }
        };
        match handle.mpv().init(config, &label_owned) {
            Ok(_) => {
                let expected = crate::engine::expected_guard(&label_owned);
                let read = |name: &str| {
                    handle
                        .mpv()
                        .get_property(name.to_string(), "string".to_string(), &label_owned)
                        .ok()
                        .and_then(|value| value.as_str().map(|s| s.to_string()))
                };
                match crate::engine::verify_guard(&expected, read) {
                    Ok(values) => {
                        for (name, value) in &values {
                            paths::log(&format!("sync: guard {name} = {value}"));
                        }
                        READY_LABELS
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .push(label_owned);
                    }
                    Err(error) => {
                        paths::log(&format!("sync: guard refused: {error}"));
                        // A8: a refused guard must not leave the engine loaded.
                        let _ = handle.mpv().destroy(&label_owned);
                        FAILED_LABELS
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .push(label_owned);
                    }
                }
            }
            Err(error) => {
                paths::log(&format!("sync: the engine did not start: {error}"));
                FAILED_LABELS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(label_owned);
            }
        }
    });
    wait_ready(label)
}
fn decode_sound(app: &AppHandle, label: &str, source: &str, target: &Path, duration: f64) -> Result<(), String> {
    if target.exists() {
        let _ = std::fs::remove_file(target);
    }
    if target.exists() {
        let _ = std::fs::remove_file(target);
    }
    app.mpv()
        .command("loadfile", &vec![json!(source), json!("replace")], label)
        .map_err(|e| format!("The file could not be analysed: {e}"))?;
    let started = Instant::now();
    let limit = Duration::from_secs(60);
    let total = duration.max(1.0);
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            let _ = app.mpv().command("stop", &Vec::<Value>::new(), label);
            let _ = std::fs::remove_file(target);
            return Err("cancelled".into());
        }
        if started.elapsed() > limit {
            let _ = app.mpv().command("stop", &Vec::<Value>::new(), label);
            let _ = std::fs::remove_file(target);
            return Err("The sound took too long to analyse.".into());
        }
        // The engine keeps the file open (`keep-open=yes`), so its own
        // `eof-reached` is the end signal. A file that stopped growing is not
        // a finished file: a slow decoder pauses.
        let eof = app
            .mpv()
            .get_property("eof-reached".to_string(), "flag".to_string(), label)
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if eof {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) =
            (started.elapsed().as_secs_f64() / (total / 40.0)).min(0.9);
    }
    let _ = app.mpv().command("stop", &Vec::<Value>::new(), label);
    let size = std::fs::metadata(target).map(|m| m.len()).unwrap_or(0);
    if size <= 44 {
        let _ = std::fs::remove_file(target);
        return Err("The sound of this file could not be read.".into());
    }
    Ok(())
}

/// A11: a subtitle file is often Windows-1252; only UTF-8, UTF-16 by its byte
/// order mark, or a lossy byte read. At most 20 MB.
pub fn read_subtitle_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|_| "The subtitle file could not be read.".to_string())?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("That subtitle file is larger than 20 MB.".into());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec())
            .map_err(|_| "The subtitle file could not be read.".to_string());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let little = bytes.starts_with(&[0xFF, 0xFE]);
        let body = &bytes[2..];
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|pair| {
                if little {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    match String::from_utf8(bytes.clone()) {
        Ok(text) => Ok(text),
        // Not UTF-8: read it as one character per byte (close to Windows-1252
        // for the letters a subtitle uses), so the times still parse.
        Err(_) => Ok(bytes.iter().map(|byte| *byte as char).collect()),
    }
}

/// The selected subtitle track's own file, or None when it lives inside the
/// video (F9.1: the entry is greyed with that reason).
fn selected_subtitle_file(app: &AppHandle) -> Option<String> {
    let read = |name: String| {
        app.mpv()
            .get_property(name, "string".to_string(), "main")
            .ok()
            .and_then(|value| value.as_str().map(|s| s.to_string()))
    };
    if let Some(path) = read("current-tracks/sub/external-filename".to_string()) {
        if !path.trim().is_empty() {
            return Some(path);
        }
    }
    let count = app
        .mpv()
        .get_property("track-list/count".to_string(), "int64".to_string(), "main")
        .ok()
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    for index in 0..count {
        if read(format!("track-list/{index}/type")).as_deref() != Some("sub") {
            continue;
        }
        if read(format!("track-list/{index}/selected")).as_deref() != Some("yes") {
            continue;
        }
        if let Some(path) = read(format!("track-list/{index}/external-filename")) {
            if !path.trim().is_empty() {
                return Some(path);
            }
        }
    }
    None
}

pub fn status() -> Value {
    json!({
        "running": BUSY.load(Ordering::SeqCst),
        "progress": *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()),
        "message": MESSAGE.lock().unwrap_or_else(|p| p.into_inner()).clone(),
    })
}

fn set_message(text: &str) {
    *MESSAGE.lock().unwrap_or_else(|p| p.into_inner()) = text.to_string();
}

#[tauri::command]
pub async fn sync_status() -> Result<Value, String> {
    Ok(status())
}

#[tauri::command]
pub async fn sync_cancel() -> Result<Value, String> {
    CANCEL.store(true, Ordering::SeqCst);
    Ok(status())
}

/// F9.4/F9.5: analyse and apply, with a message and Undo handled by the page.
/// A12: the decode and the match run on the blocking pool, never on the async
/// worker that also answers status reads and Cancel.
#[tauri::command]
pub async fn fix_timing(app: AppHandle) -> Result<Value, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || fix_timing_run(handle))
        .await
        .map_err(|e| e.to_string())?
}

fn fix_timing_run(app: AppHandle) -> Result<Value, String> {
    let subtitle_path = selected_subtitle_file(&app).ok_or_else(|| {
        "Timing can only be fixed for a subtitle file, not for a track inside the video.".to_string()
    })?;
    let text = read_subtitle_text(Path::new(&subtitle_path))?;
    let cues = parse_cues(&text);
    if cues.len() < 3 {
        return Err("This subtitle has too few lines to match.".into());
    }
    let source = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if source.is_empty() || source.contains("://") {
        return Err("Timing can only be fixed for a file on this PC.".into());
    }
    let duration = app
        .mpv()
        .get_property("duration".to_string(), "double".to_string(), "main")
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0);
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("A timing fix is already running.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.0;
    set_message("Listening to the file…");

    static RUN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let run = RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let temp = paths::temp_dir().join(format!("sync-{}-{run}.wav", std::process::id()));
    let result = (|| -> Result<Value, String> {
        let label = format!("sync{}", run);
        ensure(&app, &label, &temp)?;
        let decoded = decode_sound(&app, &label, &source, &temp, duration);
        // A8: the engine is destroyed in every case, and the WAV is read
        // only after it is gone: a file is finished when its engine is gone.
        let _ = app.mpv().destroy(&label);
        decoded?;
        set_message("Matching the lines to the sound…");
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.95;
        let (steps, rate) = read_wav(&temp, duration)?;
        let speech = speech_signal(&steps);
        let sound_duration = speech.len() as f64 * STEP_SECONDS;
        paths::log(&format!(
            "sync: {} steps at {} Hz ({:.1} s), {} cues",
            steps.len(),
            rate,
            sound_duration,
            cues.len()
        ));
        let Some(found) = find_match(&speech, &cues, sound_duration) else {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("The timing fix was cancelled; nothing was changed.".into());
            }
            return Ok(json!({
                "matched": false,
                "message": "Could not match the subtitles to the speech. Nothing was changed.",
            }));
        };
        // F-5: the analysis measures the raw cues on disk, so compare its
        // answer with what the player already applies. A second run on an
        // already-fixed subtitle is neutral and changes nothing.
        let before_delay = app
            .mpv()
            .get_property("sub-delay".to_string(), "double".to_string(), "main")
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0);
        let before_speed = app
            .mpv()
            .get_property("sub-speed".to_string(), "double".to_string(), "main")
            .ok()
            .and_then(|value| value.as_f64())
            .filter(|value| *value > 0.0)
            .unwrap_or(1.0);
        let residual_shift = found.shift - before_delay;
        let residual_ratio = found.ratio / before_speed;
        if residual_is_neutral(found.shift, found.ratio, before_delay, before_speed) {
            return Ok(json!({
                "matched": true,
                "changed": false,
                "shift": residual_shift,
                "ratio": residual_ratio,
                "beforeDelay": before_delay,
                "beforeSpeed": before_speed,
                "message": "The subtitles already match the speech. Nothing was changed.",
            }));
        }
        // Apply the absolute correction the analysis measured; a new fix
        // replaces the previous one instead of stacking on top of it.
        let delay = found.shift;
        let speed = found.ratio;
        let _ = app.mpv().set_property("sub-speed", &json!(speed), "main");
        let _ = app.mpv().set_property("sub-delay", &json!(delay), "main");
        let moved = if residual_shift >= 0.0 {
            format!("Subtitles moved {:.1} s later", residual_shift)
        } else {
            format!("Subtitles moved {:.1} s earlier", -residual_shift)
        };
        let ratio_text = if (residual_ratio - 1.0).abs() > 0.001 {
            format!(", speed ×{:.4}", residual_ratio)
        } else {
            String::new()
        };
        let message = format!("{moved}{ratio_text}.");
        paths::log(&format!(
            "sync: {message} confidence {:.3} (raw shift {:.3}, ratio {:.5}; applied {delay:.3}/{speed:.5})",
            found.confidence, found.shift, found.ratio
        ));
        // F9.4: remember the applied pair for this video and subtitle.
        if let Err(error) = crate::timing::save(&source, &subtitle_path, delay, speed) {
            paths::log(&format!("sync: the timing result was not remembered: {error}"));
        }
        Ok(json!({
            "matched": true,
            "changed": true,
            "shift": found.shift,
            "ratio": found.ratio,
            "confidence": found.confidence,
            "beforeDelay": before_delay,
            "beforeSpeed": before_speed,
            "delay": delay,
            "speed": speed,
            "message": message,
        }))
    })();
    let _ = std::fs::remove_file(&temp);
    BUSY.store(false, Ordering::SeqCst);
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 1.0;
    match &result {
        Ok(value) => {
            if let Some(text) = value["message"].as_str() {
                set_message(text);
            }
        }
        Err(error) => set_message(error),
    }
    result
}

/// F9.5: every `sync-*.wav` whose run is over is removed. While a run is
/// active nothing is deleted, so the running decode keeps its file.
#[tauri::command]
pub async fn sync_temp_clean() -> Result<Value, String> {
    let dir = paths::temp_dir();
    clean_stale(&dir, BUSY.load(Ordering::SeqCst))
}

pub(crate) fn clean_stale(dir: &Path, busy: bool) -> Result<Value, String> {
    let mut left = Vec::new();
    let mut removed = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("sync-") || !name.ends_with(".wav") {
                continue;
            }
            if busy {
                left.push(name);
            } else {
                match std::fs::remove_file(entry.path()) {
                    Ok(()) => removed.push(name),
                    Err(_) => left.push(name),
                }
            }
        }
    }
    if !removed.is_empty() {
        paths::log(&format!(
            "sync: removed {} stale temp file(s) at the start",
            removed.len()
        ));
    }
    Ok(json!({ "left": left, "removed": removed }))
}

fn current_video(app: &AppHandle) -> Option<String> {
    let source = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if source.is_empty() || source.contains("://") || !Path::new(&source).is_file() {
        return None;
    }
    Some(source)
}

/// F9.4: a new file starts from plain timing. The page's own property write
/// refuses `sub-speed` (the page guard allows only a fixed list), so the reset
/// goes through the engine the same way the restore does.
#[tauri::command]
pub async fn timing_reset(app: AppHandle) -> Result<Value, String> {
    let _ = app.mpv().set_property("sub-speed", &json!(1.0), "main");
    let _ = app.mpv().set_property("sub-delay", &json!(0.0), "main");
    Ok(json!({ "delay": 0.0, "speed": 1.0 }))
}

/// F9.4: when a video + subtitle pair is selected again, put back the timing
/// fix the player saved for it. The page calls this after every track change;
/// a pair with no saved row answers `found: false` and changes nothing.
#[tauri::command]
pub async fn timing_restore(app: AppHandle) -> Result<Value, String> {
    let Some(source) = current_video(&app) else {
        return Ok(json!({ "found": false }));
    };
    let Some(subtitle) = selected_subtitle_file(&app) else {
        return Ok(json!({ "found": false }));
    };
    let Some((delay, speed)) = crate::timing::load(&source, &subtitle)? else {
        return Ok(json!({ "found": false }));
    };
    let _ = app.mpv().set_property("sub-speed", &json!(speed), "main");
    let _ = app.mpv().set_property("sub-delay", &json!(delay), "main");
    paths::log(&format!(
        "sync: remembered timing restored for this pair ({delay:.3} s, ×{speed:.5})"
    ));
    Ok(json!({ "found": true, "delay": delay, "speed": speed }))
}

/// F9.4: Undo clears the remembered pair and restores the values the fix found.
#[tauri::command]
pub async fn timing_undo(app: AppHandle, delay: f64, speed: f64) -> Result<Value, String> {
    if let (Some(source), Some(subtitle)) = (current_video(&app), selected_subtitle_file(&app)) {
        if let Err(error) = crate::timing::clear(&source, &subtitle) {
            paths::log(&format!("sync: the remembered timing was not cleared: {error}"));
        }
    }
    let _ = app.mpv().set_property("sub-delay", &json!(delay), "main");
    let _ = app.mpv().set_property("sub-speed", &json!(speed), "main");
    Ok(json!({ "cleared": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cues(list: &[(f64, f64)]) -> Vec<Cue> {
        list.iter().map(|(start, end)| Cue { start: *start, end: *end }).collect()
    }

    #[test]
    fn the_three_text_formats_give_their_times() {
        let srt = "1\n00:00:01,000 --> 00:00:04,000\nHello\n\n2\n00:00:06,500 --> 00:00:08,000\nBye\n";
        let parsed = parse_cues(srt);
        assert_eq!(parsed.len(), 2);
        assert!((parsed[0].start - 1.0).abs() < 1e-6);
        assert!((parsed[1].start - 6.5).abs() < 1e-6);
        let vtt = "WEBVTT\n\n00:01.000 --> 00:04.000\nHello\n";
        assert!((parse_cues(vtt)[0].start - 1.0).abs() < 1e-6);
        let ass = "[Script Info]\n[Events]\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,Hi\n";
        assert!((parse_cues(ass)[0].start - 1.0).abs() < 1e-6);
        assert!(parse_cues("no cues here").is_empty());
    }

    #[test]
    fn a_shift_is_found_on_a_made_up_signal() {
        // 20 s of "speech" that is on from the cues' times, a 2.5 s shift
        // between the file's lines and the sound.
        let duration = 20.0;
        let truth = cues(&[(2.0, 4.0), (6.7, 8.4), (11.9, 13.2), (16.4, 18.1)]);
        let sound = cue_signal(&truth, duration, 1.0, 0.0);
        let shifted = cues(&[(4.5, 6.5), (9.2, 10.9), (14.4, 15.7), (18.9, 20.6)]);
        let found = find_match(&sound, &shifted, duration).expect("a match");
        assert!((found.ratio - 1.0).abs() < 1e-6, "ratio {}", found.ratio);
        assert!(
            (found.shift + 2.5).abs() < 0.1,
            "the shift should be about -2.5 s, found {}",
            found.shift
        );
    }

    #[test]
    fn unrelated_lines_do_not_match() {
        let duration = 20.0;
        let truth = cues(&[(2.0, 4.0), (6.0, 8.0), (10.0, 12.0)]);
        let sound = cue_signal(&truth, duration, 1.0, 0.0);
        // Lines everywhere: no clear winner.
        let noise = cues(&[(0.0, 20.0)]);
        assert!(find_match(&sound, &noise, duration).is_none());
    }

    #[test]
    fn a_stretched_file_is_matched_at_its_ratio() {
        let duration = 60.0;
        let truth = cues(&[(5.0, 8.0), (14.4, 17.1), (25.7, 28.0), (34.2, 37.9), (45.6, 48.3)]);
        let sound = cue_signal(&truth, duration, 1.0, 0.0);
        // The subtitle was made for a slightly shorter cut.
        let ratio = 25.0 / 23.976;
        let stretched: Vec<Cue> = truth
            .iter()
            .map(|cue| Cue { start: cue.start / ratio, end: cue.end / ratio })
            .collect();
        let found = find_match(&sound, &stretched, duration).expect("a match");
        assert!(
            (found.ratio - ratio).abs() < 0.005,
            "expected the 25/23.976 ratio, found {}",
            found.ratio
        );
    }

    #[test]
    fn silence_has_no_speech() {
        let signal = speech_signal(&vec![0.0f32; 100]);
        assert!(signal.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn a_wav_is_read_back() {
        // 16-bit mono WAV with four samples of 0.5.
        let dir = std::env::temp_dir().join(format!("gp-sync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.wav");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&32000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        for _ in 0..4 {
            bytes.extend_from_slice(&16384i16.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        // Four samples at 16 kHz = 0.00025 s: one step of 20 ms holds them all.
        let (steps, rate) = read_wav(&path, 0.00025).expect("read");
        assert_eq!(rate, 16000);
        assert_eq!(steps.len(), 1);
        assert!((steps[0] - 0.5).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_fix_on_an_already_fixed_subtitle_is_neutral() {
        // The reviewer's live values: the first run applied -2.4 s / 1.0427.
        assert!(residual_is_neutral(-2.4, 1.0427, -2.4, 1.0427));
        // A raw mismatch is not neutral.
        assert!(!residual_is_neutral(-2.4, 1.0427, 0.0, 1.0));
        // A manual nudge inside the threshold is close enough.
        assert!(residual_is_neutral(-2.4, 1.0427, -2.45, 1.0427));
        // A second stacking would be far outside it.
        assert!(!residual_is_neutral(-2.4, 1.0427, -4.8, 1.0872));
    }

    #[test]
    fn stale_sync_files_go_and_a_running_one_stays() {
        let dir = std::env::temp_dir().join(format!("gp-sync-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("sync-1-1.wav"), b"x").unwrap();
        std::fs::write(dir.join("keep.wav"), b"x").unwrap();
        let answer = clean_stale(&dir, false).expect("clean");
        assert_eq!(answer["removed"].as_array().unwrap().len(), 1);
        assert!(dir.join("keep.wav").exists(), "only sync-*.wav may go");

        std::fs::write(dir.join("sync-1-2.wav"), b"x").unwrap();
        let answer = clean_stale(&dir, true).expect("clean");
        assert_eq!(answer["left"].as_array().unwrap().len(), 1);
        assert!(dir.join("sync-1-2.wav").exists(), "a running decode keeps its file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
