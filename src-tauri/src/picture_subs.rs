//! F10.2: picture subtitles (PGS, VobSub, DVB) to text.
//!
//! A second libmpv engine renders the selected picture track over a black
//! frame (`vo=image` plus a fixed `drawbox` filter), one frame per cue. Each
//! frame is read with the offline Windows OCR from `ocr.rs`, and the result is
//! written as SubRip inside the app's data folder and added to the player with
//! a "<label> (text)" title. The job runs off the async worker, reports
//! progress, and can be cancelled at any cue.
//!
//! The engine is guarded exactly like `sync.rs`/`export.rs`: local file only,
//! `ytdl=no`, `access-references=no`, a fixed protocol whitelist, silent, and
//! destroyed on every way out. No path ever comes from the page.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::AppHandle;
use tauri_plugin_libmpv::MpvExt;

use crate::paths;

const WAIT: Duration = Duration::from_secs(8);
const LABEL: &str = "pic";
/// The read-ahead the cue sweep needs: the demuxer index it walks is filled by
/// the cache, and a paused engine only sees cues whose packets mpv has read.
const CACHE_BYTES: i64 = 64 * 1024 * 1024;
/// The fixed filter that turns the video under the subtitles black, so OCR
/// reads the subtitle only. It is a constant: the page can never change it.
const BLACK_BACKGROUND: &str = "lavfi=[drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill]";

static STARTED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static RUN: AtomicU32 = AtomicU32::new(0);
static PROGRESS: Mutex<f64> = Mutex::new(0.0);
static MESSAGE: Mutex<String> = Mutex::new(String::new());
static OUTPUT: Mutex<Option<String>> = Mutex::new(None);

/// The three codecs mpv reports for a picture subtitle track.
pub fn is_picture_codec(codec: &str) -> bool {
    matches!(codec, "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle")
}

/// SubRip's time form: `HH:MM:SS,mmm`.
pub fn srt_time(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 { seconds } else { 0.0 };
    let millis = (total * 1000.0).round() as u64;
    let hours = millis / 3_600_000;
    let minutes = (millis / 60_000) % 60;
    let secs = (millis / 1000) % 60;
    let fraction = millis % 1000;
    format!("{hours:02}:{minutes:02}:{secs:02},{fraction:03}")
}

pub fn srt_block(index: usize, start: f64, end: f64, text: &str) -> String {
    format!(
        "{}\n{} --> {}\n{}\n\n",
        index,
        srt_time(start),
        srt_time(end.max(start + 0.001)),
        text.trim()
    )
}

/// The visible text of one frame: its OCR lines, one per subtitle line.
pub fn frame_text(lines: &[crate::ocr::OcrLine]) -> String {
    let mut out = String::new();
    for line in lines {
        let text = line.text.trim();
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(text);
    }
    out
}

fn safe_name(text: &str) -> String {
    let cleaned = crate::screenshot::sanitize_stem(text);
    if cleaned.trim_matches('-').trim().is_empty() {
        "subtitle".into()
    } else {
        cleaned
    }
}

/// `<data>\subs\<video-hash>\<video-or-label>.<lang>.text.srt`, with a number
/// if that name already exists. No part of the path comes from the page except
/// the track label, which is sanitised here.
pub fn output_path(video: &str, label: &str, lang: &str) -> PathBuf {
    let dir = crate::opensubtitles::subs_dir(video);
    let fallback = Path::new(video)
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "subtitle".into());
    let stem_source = if label.trim().is_empty() {
        fallback.as_str()
    } else {
        label.trim()
    };
    let stem = safe_name(stem_source);
    let lang = safe_name(if lang.trim().is_empty() { "und" } else { lang });
    let mut candidate = dir.join(format!("{stem}.{lang}.text.srt"));
    let mut number = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}.{lang}.{number}.text.srt"));
        number += 1;
    }
    candidate
}

fn status() -> Value {
    json!({
        "running": BUSY.load(Ordering::SeqCst),
        "progress": *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()),
        "message": MESSAGE.lock().unwrap_or_else(|p| p.into_inner()).clone(),
        "output": OUTPUT.lock().unwrap_or_else(|p| p.into_inner()).clone(),
    })
}

fn set_message(text: &str) {
    *MESSAGE.lock().unwrap_or_else(|p| p.into_inner()) = text.to_string();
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
    Err("The picture-subtitle engine did not start.".into())
}

fn config_for(dir: &Path, sid: i64) -> Result<tauri_plugin_libmpv::MpvConfig, String> {
    serde_json::from_value(serde_json::json!({
        "initialOptions": {
            "vo": "image",
            // The frames the sweep and the seek steps make are throwaway; JPEG
            // keeps their disk churn small. The OCR frame is written by
            // `screenshot-to-file` as .png whatever this says.
            "vo-image-format": "jpg",
            "vo-image-outdir": dir.to_string_lossy(),
            "audio": "no",
            "pause": "yes",
            "keep-open": "yes",
            "force-window": "yes",
            "sid": sid,
            "sub-visibility": "yes",
            "sub-auto": "no",
            "osd-level": "0",
            "input-default-bindings": "no",
            "input-vo-keyboard": "no",
            "ytdl": "no",
            "access-references": "no",
            // The cue sweep walks mpv's demuxer index, and the index is only
            // filled ahead of playback by the cache: a paused engine cannot
            // see a cue until its packets have been read. 64 MiB holds a few
            // minutes of most files; longer gaps step through the cache.
            "cache": "yes",
            "demuxer-max-bytes": CACHE_BYTES,
            "cache-secs": "7200",
            "demuxer-lavf-o": "protocol_whitelist=[http,https,tls,tcp,udp,rtp,crypto,httpproxy,data]"
        },
        "observedProperties": {
            "eof-reached": "flag",
            "idle-active": "flag",
            "time-pos": "double"
        }
    }))
    .map_err(|e| e.to_string())
}

fn ensure(app: &AppHandle, dir: &Path, sid: i64) -> Result<(), String> {
    if STARTED.swap(true, Ordering::SeqCst) {
        return wait_ready();
    }
    let handle = app.clone();
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let config = match config_for(&dir, sid) {
            Ok(config) => config,
            Err(error) => {
                paths::log(&format!("pic: the engine options are wrong: {error}"));
                FAILED.store(true, Ordering::SeqCst);
                return;
            }
        };
        match handle.mpv().init(config, LABEL) {
            Ok(_) => {
                let expected = crate::engine::expected_guard("pic");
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
                            paths::log(&format!("pic: guard {name} = {value}"));
                        }
                        READY.store(true, Ordering::SeqCst);
                    }
                    Err(error) => {
                        paths::log(&format!("pic: guard refused: {error}"));
                        let _ = handle.mpv().destroy(LABEL);
                        FAILED.store(true, Ordering::SeqCst);
                    }
                }
            }
            Err(error) => {
                paths::log(&format!("pic: the engine did not start: {error}"));
                FAILED.store(true, Ordering::SeqCst);
            }
        }
    });
    wait_ready()
}

fn command(app: &AppHandle, name: &str, args: Vec<Value>) -> Result<(), String> {
    app.mpv()
        .command(name, &args, LABEL)
        .map_err(|e| e.to_string())
}

fn read_number(app: &AppHandle, name: &str) -> Option<f64> {
    app.mpv()
        .get_property(name.to_string(), "double".to_string(), LABEL)
        .ok()
        .and_then(|value| value.as_f64())
}

fn quit_engine(app: &AppHandle) {
    let _ = command(app, "quit", Vec::new());
    let _ = app.mpv().destroy(LABEL);
    STARTED.store(false, Ordering::SeqCst);
    READY.store(false, Ordering::SeqCst);
    FAILED.store(false, Ordering::SeqCst);
}

fn clear_dir(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The start times of every cue in the selected subtitle track, discovered with
/// `sub-seek 1`; the end of a cue is the next cue's start (or the file's end).
pub fn cue_times(starts: &[f64], duration: f64) -> Vec<(f64, f64)> {
    let mut cues = Vec::new();
    for (index, start) in starts.iter().enumerate() {
        let end = starts
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| duration.max(*start + 0.5));
        if end > *start + 0.01 {
            cues.push((*start, end.min(duration.max(*start + 0.01))));
        }
    }
    cues
}

/// The cue sweep's bookkeeping, split from the engine so its step and
/// de-duplication rules can be tested without libmpv.
struct CueSweep {
    /// The file's end, or a very large number when the length is unknown.
    limit: f64,
    starts: Vec<f64>,
    last: f64,
}

enum SweepStep {
    Seek(f64),
    Done,
}

impl CueSweep {
    fn new(duration: f64) -> Self {
        let limit = if duration.is_finite() && duration > 0.0 { duration } else { f64::MAX };
        Self { limit, starts: Vec::new(), last: -1.0 }
    }

    /// A subtitle is showing at `pos`. Record its start once, and say where the
    /// engine should look next. A new cue jumps past its reported end; a cue
    /// already recorded steps a second at a time, because a picture format can
    /// report an end before the picture really goes away (PGS keeps the last
    /// image up until the next clear packet).
    fn showing(&mut self, start: f64, end: Option<f64>, pos: f64) -> SweepStep {
        let is_new = start > self.last + 0.001;
        if is_new {
            self.last = start;
            self.starts.push(start);
        }
        let usable = end.filter(|end| *end > start + 0.02);
        if is_new {
            match usable {
                Some(end) => self.step(end + 0.01, pos),
                None => self.step(pos + 0.25, pos),
            }
        } else {
            let target = usable.unwrap_or(pos).max(pos) + 1.0;
            self.step(target, pos)
        }
    }

    /// Move the engine to `target`, but never back to where it already is.
    fn jump(&self, target: f64, pos: f64) -> SweepStep {
        self.step(target, pos)
    }

    fn step(&self, target: f64, pos: f64) -> SweepStep {
        let target = target.max(pos + 0.15).min(self.limit);
        if target >= self.limit - 0.01 {
            SweepStep::Done
        } else {
            SweepStep::Seek(target)
        }
    }

    fn starts(&self) -> &[f64] {
        &self.starts
    }

    fn last(&self) -> f64 {
        self.last
    }
}

/// `sub-start` of the cue showing now, if any.
fn read_start(app: &AppHandle) -> Option<f64> {
    read_number(app, "sub-start").filter(|start| start.is_finite())
}

/// Wait for a cue that starts after `after`; `sub-seek` answers asynchronously
/// and the bitmap decoder may need a few polls before the start shows.
fn wait_for_new_start(app: &AppHandle, after: f64, millis: u64) -> Option<f64> {
    let step = 15;
    for _ in 0..(millis / step).max(1) {
        std::thread::sleep(Duration::from_millis(step));
        if let Some(start) = read_start(app) {
            if start > after + 0.001 {
                return Some(start);
            }
        }
    }
    None
}

fn seek_to(app: &AppHandle, seconds: f64) -> Result<(), String> {
    command(app, "seek", vec![json!(seconds), json!("absolute+exact")])?;
    // A seek is applied on the playloop; wait until the position is really
    // there, so the next read does not see the old spot and step backwards.
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(15));
        match read_number(app, "time-pos") {
            Some(pos) if (pos - seconds).abs() <= 0.05 => break,
            Some(_) => {}
            None => break,
        }
    }
    Ok(())
}

/// Let a paused engine play for a moment so its subtitle decoder receives the
/// next packets, stopping at the first new cue. VobSub and DVB packets are
/// interleaved with the picture and are not decoded ahead while paused; PGS
/// usually is, which is why PGS worked before. Polling every 5 ms means a cue
/// that begins during the nudge is caught, not played over.
fn nudge(app: &AppHandle, after: f64, millis: u64) -> Result<Option<f64>, String> {
    app.mpv()
        .set_property("pause", &json!(false), LABEL)
        .map_err(|e| e.to_string())?;
    let mut found = None;
    for _ in 0..(millis / 5).max(1) {
        std::thread::sleep(Duration::from_millis(5));
        if let Some(start) = read_start(app) {
            if start > after + 0.001 {
                found = Some(start);
                break;
            }
        }
    }
    let _ = app.mpv().set_property("pause", &json!(true), LABEL);
    std::thread::sleep(Duration::from_millis(20));
    Ok(found)
}

fn check_cancel() -> Result<(), String> {
    if CANCEL.load(Ordering::SeqCst) {
        return Err("The conversion was cancelled; no file was written.".into());
    }
    Ok(())
}

/// The start time of every cue in the selected subtitle track.
///
/// A paused `sub-seek` alone is not enough: mpv answers from the cues its
/// demuxer has read and its bitmap decoder holds, so for VobSub/DVB (and often
/// PGS) the sweep stopped after the first cue. This walks the track instead:
/// record the cue showing now, jump past its reported end, and when nothing is
/// showing ask `sub-seek` for the next event. A short playback nudge feeds the
/// decoder when a seek finds nothing; when the read-ahead ran out, jump to the
/// end of the cache so the demuxer scans on. Ends are left to `cue_times`, so
/// a cue's end stays the next cue's start (or the file's end).
fn collect_starts(app: &AppHandle, dir: &Path, duration: f64) -> Result<Vec<f64>, String> {
    set_message("Finding the subtitle pictures…");
    seek_to(app, 0.0)?;
    let mut sweep = CueSweep::new(duration);
    for _ in 0..100_000 {
        check_cancel()?;
        // The image output writes a frame for every redraw of the throwaway
        // engine; clear them as the sweep goes so a long file cannot fill the
        // disk before the OCR pass starts.
        clear_dir(dir);
        let pos = read_number(app, "time-pos").unwrap_or(0.0);
        report_scan_progress(pos, duration);
        if let Some(start) = read_start(app) {
            let end = read_number(app, "sub-end");
            match sweep.showing(start, end, pos) {
                SweepStep::Seek(target) => {
                    seek_to(app, target)?;
                    continue;
                }
                SweepStep::Done => break,
            }
        }
        // Nothing is showing: ask mpv for the next event. A paused engine can
        // stall, so nudge playback twice, then give up on this spot.
        let mut found = None;
        for attempt in 0..3 {
            command(app, "sub-seek", vec![json!(1)])?;
            found = wait_for_new_start(app, sweep.last(), 700);
            if found.is_some() {
                break;
            }
            if attempt < 2 {
                found = nudge(app, sweep.last(), 120)?;
                if found.is_some() {
                    break;
                }
            }
        }
        if let Some(start) = found {
            let pos = read_number(app, "time-pos").unwrap_or(pos);
            let end = read_number(app, "sub-end");
            match sweep.showing(start, end, pos) {
                SweepStep::Seek(target) => {
                    seek_to(app, target)?;
                    continue;
                }
                SweepStep::Done => break,
            }
        }
        // Nothing ahead in what mpv has read. Playback reaching the end means
        // there is nothing more; otherwise jump to the end of the read window,
        // or a second ahead when the window is already here, so the sweep
        // always makes progress and never sits waiting on a stalled decoder.
        let eof = app
            .mpv()
            .get_property("eof-reached".to_string(), "flag".to_string(), LABEL)
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if eof {
            break;
        }
        let cached = read_number(app, "demuxer-cache-time").unwrap_or(0.0);
        let target = if cached > pos + 1.5 {
            (cached - 1.0).max(pos + 2.0)
        } else {
            pos + 1.0
        };
        match sweep.jump(target, pos) {
            SweepStep::Seek(target) => {
                seek_to(app, target)?;
                continue;
            }
            SweepStep::Done => break,
        }
    }
    // The OCR pass must see a still picture, whatever the last nudge left.
    let _ = app.mpv().set_property("pause", &json!(true), LABEL);
    let starts = sweep.starts().to_vec();
    let shown: Vec<String> = starts.iter().take(12).map(|start| format!("{start:.3}")).collect();
    let more = if starts.len() > 12 { ", …" } else { "" };
    paths::log(&format!(
        "pic: {} cue starts found ({}{more})",
        starts.len(),
        shown.join(", ")
    ));
    Ok(starts)
}

fn report_scan_progress(pos: f64, duration: f64) {
    let share = if duration.is_finite() && duration > 0.0 {
        (pos / duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.005 + share * 0.035;
}

/// One run: collect the cues, render and OCR one frame per cue, write the SRT,
/// and add it to the player. The engine is gone before the file is written.
fn run_conversion(
    app: AppHandle,
    video: String,
    sid: i64,
    label: String,
    lang: String,
) -> Result<Value, String> {
    crate::ocr::ready()?;
    let run = RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let dir = paths::temp_dir().join(format!("pic-subs-{}-{run}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("The temp folder could not be made: {e}"))?;
    let result = (|| -> Result<Value, String> {
        ensure(&app, &dir, sid)?;
        command(&app, "loadfile", vec![json!(video), json!("replace")])?;
        // The black background is set after the file is loaded: as a start
        // option mpv parses `lavfi` differently and ignores it.
        let _ = app
            .mpv()
            .set_property("vf", &json!(BLACK_BACKGROUND), LABEL);
        let mut duration = 0.0;
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(100));
            duration = read_number(&app, "duration").unwrap_or(0.0);
            if duration > 0.0 {
                break;
            }
        }
        if duration <= 0.0 {
            return Err("The file's length could not be read.".into());
        }
        let starts = collect_starts(&app, &dir, duration)?;
        let cues = cue_times(&starts, duration);
        if cues.is_empty() {
            return Err("No picture subtitle cues were found in that track.".into());
        }
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.04;
        set_message(&format!("Reading {} subtitle pictures…", cues.len()));
        let mut blocks = String::new();
        let mut written = 0usize;
        let mut empty = 0usize;
        let mut chars_seen = 0usize;
        for (index, (start, end)) in cues.iter().enumerate() {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("The conversion was cancelled; no file was written.".into());
            }
            let margin = ((end - start) / 2.0).clamp(0.01, 0.12);
            command(&app, "seek", vec![json!(start + margin), json!("absolute+exact")])?;
            std::thread::sleep(Duration::from_millis(120));
            clear_dir(&dir);
            let frame = dir.join(format!("cue-{index:05}.png"));
            command(
                &app,
                "screenshot-to-file",
                vec![json!(frame.to_string_lossy()), json!("subtitles")],
            )?;
            let mut text = String::new();
            for _ in 0..20 {
                if frame.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if frame.exists() {
                match crate::ocr::recognize(&frame, None) {
                    Ok(read) => {
                        text = frame_text(&read.lines);
                    }
                    Err(error) => {
                        paths::log(&format!("pic: cue {index} OCR failed: {error}"));
                    }
                }
            }
            let _ = std::fs::remove_file(&frame);
            if text.trim().is_empty() {
                empty += 1;
            } else {
                written += 1;
                chars_seen += text.chars().count();
                blocks.push_str(&srt_block(written, *start, *end, &text));
            }
            *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) =
                ((index + 1) as f64 / cues.len() as f64).clamp(0.02, 0.98);
        }
        // A8/B1.4: the engine is gone before the text file exists.
        quit_engine(&app);
        if written == 0 {
            return Err("No text was found in the subtitle pictures.".into());
        }
        let target = output_path(&video, &label, &lang);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|_| "The subtitle folder could not be made.".to_string())?;
        }
        std::fs::write(&target, blocks.as_bytes())
            .map_err(|_| "The text subtitle could not be saved.".to_string())?;
        let title = format!("{} (text)", if label.trim().is_empty() { "Subtitle" } else { label.trim() });
        let args = vec![
            json!(target.to_string_lossy()),
            json!("select"),
            json!(title),
            json!(if lang.trim().is_empty() { "und" } else { lang.trim() }),
        ];
        if app.mpv().command("sub-add", &args, "main").is_err() {
            let _ = std::fs::remove_file(&target);
            return Err("The text subtitle was saved but the player could not open it.".into());
        }
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 1.0;
        let message = format!(
            "Saved {written} lines from {} pictures ({empty} empty). The track is in the subtitle menu as “{title}”.",
            cues.len()
        );
        set_message(&message);
        *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(target.to_string_lossy().to_string());
        paths::log(&format!(
            "pic: subtitle written: {written} lines, {empty} empty of {} pictures, {chars_seen} characters",
            cues.len()
        ));
        Ok(json!({
            "path": target.to_string_lossy(),
            "pictures": cues.len(),
            "written": written,
            "empty": empty,
            "lines": written,
            "characters": chars_seen,
            "message": message,
        }))
    })();
    if result.is_err() {
        quit_engine(&app);
    }
    clear_dir(&dir);
    let _ = std::fs::remove_dir(&dir);
    result
}

#[tauri::command]
pub async fn picture_subs_status() -> Result<Value, String> {
    Ok(status())
}

#[tauri::command]
pub async fn picture_subs_cancel() -> Result<Value, String> {
    CANCEL.store(true, Ordering::SeqCst);
    Ok(status())
}

/// F10.2: convert the selected picture subtitle track of the local file that is
/// playing. The page sends only the track id and its label; the file is read
/// from the engine.
#[tauri::command]
pub async fn picture_subs_convert(
    app: AppHandle,
    sid: i64,
    label: String,
    lang: String,
) -> Result<Value, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("A picture subtitle conversion is already running.".into());
    }
    // N2: the flag is cleared the moment this run owns BUSY, before any
    // validation can return early, so a cancel meant for the previous run can
    // never kill the next one.
    CANCEL.store(false, Ordering::SeqCst);
    let result = convert_checked(app, sid, label, lang).await;
    BUSY.store(false, Ordering::SeqCst);
    result
}

async fn convert_checked(
    app: AppHandle,
    sid: i64,
    label: String,
    lang: String,
) -> Result<Value, String> {
    let video = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if video.is_empty() || video.contains("://") || !Path::new(&video).is_file() {
        return Err("Picture subtitles can only be converted for a file on this PC.".into());
    }
    if sid <= 0 {
        return Err("Choose a picture subtitle track first.".into());
    }
    // The engine decides what the track is, not the page.
    let mut codec = String::new();
    let mut found = false;
    let count = app
        .mpv()
        .get_property("track-list/count".to_string(), "int64".to_string(), "main")
        .ok()
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    for index in 0..count {
        let read = |name: String| {
            app.mpv()
                .get_property(name, "string".to_string(), "main")
                .ok()
                .and_then(|value| value.as_str().map(|s| s.to_string()))
        };
        let id = app
            .mpv()
            .get_property(
                format!("track-list/{index}/id"),
                "int64".to_string(),
                "main",
            )
            .ok()
            .and_then(|value| value.as_i64());
        // Track ids repeat across types (this sample's video and subtitle both
        // have id 1); the sid only names a subtitle track.
        if id == Some(sid) && read(format!("track-list/{index}/type")).as_deref() == Some("sub") {
            found = true;
            codec = read(format!("track-list/{index}/codec")).unwrap_or_default();
            break;
        }
    }
    if !found {
        return Err("That subtitle track is not in the playing file.".into());
    }
    if !is_picture_codec(&codec) {
        return Err("That subtitle track is already text; nothing to convert.".into());
    }
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 0.0;
    *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) = None;
    set_message("Preparing the picture subtitles…");
    let handle = app.clone();
    let job = tauri::async_runtime::spawn_blocking(move || {
        run_conversion(handle, video, sid, label, lang)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Err(error) = &job {
        set_message(error);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_picture_codecs_are_pictures() {
        for codec in ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"] {
            assert!(is_picture_codec(codec), "{codec}");
        }
        for codec in ["subrip", "ass", "webvtt", "", "hdmv_pgs_subtitle_v2"] {
            assert!(!is_picture_codec(codec), "{codec}");
        }
    }

    #[test]
    fn srt_times_are_subrip_times() {
        assert_eq!(srt_time(0.0), "00:00:00,000");
        assert_eq!(srt_time(1.0), "00:00:01,000");
        assert_eq!(srt_time(3661.234), "01:01:01,234");
        assert_eq!(srt_time(0.0006), "00:00:00,001");
        assert_eq!(srt_time(-4.0), "00:00:00,000");
    }

    #[test]
    fn a_block_ends_after_it_starts() {
        let block = srt_block(2, 3.0, 3.0, " Hi \n");
        assert!(block.starts_with("2\n00:00:03,000 --> 00:00:03,001\nHi\n\n"), "{block}");
    }

    #[test]
    fn cues_take_the_next_start_as_their_end() {
        let cues = cue_times(&[1.0, 4.0], 10.0);
        assert_eq!(cues.len(), 2);
        assert!((cues[0].1 - 4.0).abs() < 1e-9);
        assert!((cues[1].1 - 10.0).abs() < 1e-9, "the last cue ends with the file");
        // A last cue with no useful duration still gets a minimum.
        let one = cue_times(&[9.95], 10.0);
        assert!(one[0].1 > one[0].0);
    }

    #[test]
    fn the_output_name_is_sanitised_and_stays_inside_the_subs_folder() {
        let path = output_path(r"C:\Media\Film.mkv", r"..\..\evil:name", "en");
        let text = path.to_string_lossy().to_lowercase();
        assert!(text.contains(r"\subs\"), "{text}");
        assert!(!text.contains("evil:name"), "{text}");
        assert!(!text.contains("..\\..\\evil"), "{text}");
        assert!(text.ends_with(".en.text.srt"), "{text}");
    }

    #[test]
    fn a_cue_is_recorded_once_and_the_sweep_steps_past_its_end() {
        let mut sweep = CueSweep::new(48.42);
        match sweep.showing(39.831, Some(42.322), 39.90) {
            SweepStep::Seek(target) => assert!((target - 42.332).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("the sweep must continue past the first cue"),
        }
        assert_eq!(sweep.starts(), &[39.831]);
        // The same cue seen again (its reported end was early) records nothing
        // and still moves a second at a time so a long-held picture cannot
        // stall the sweep.
        match sweep.showing(39.831, Some(42.322), 42.34) {
            SweepStep::Seek(target) => assert!((target - 43.34).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("must keep stepping"),
        }
        assert_eq!(sweep.starts(), &[39.831], "one cue, one start");
        // A later cue is added in order.
        let _ = sweep.showing(45.837, Some(48.419), 45.90);
        assert_eq!(sweep.starts(), &[39.831, 45.837]);
    }

    #[test]
    fn a_bogus_cue_end_never_seeks_past_the_file() {
        let mut sweep = CueSweep::new(20.02);
        // mpv can report a huge end for a dvdsub packet.
        match sweep.showing(11.011, Some(756.653), 11.10) {
            SweepStep::Done => {}
            SweepStep::Seek(target) => panic!("seek {target} past the file"),
        }
        assert_eq!(sweep.starts(), &[11.011]);
    }

    #[test]
    fn a_cue_without_a_usable_end_steps_forward_from_where_it_is() {
        let mut sweep = CueSweep::new(10.0);
        match sweep.showing(2.0, None, 2.4) {
            SweepStep::Seek(target) => assert!((target - 2.65).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("must step"),
        }
        // An end at or before the start is not a usable end either.
        match sweep.showing(4.0, Some(4.0), 4.4) {
            SweepStep::Seek(target) => assert!((target - 4.65).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("must step"),
        }
    }

    #[test]
    fn the_sweep_never_seeks_backwards_or_past_a_known_length() {
        let mut sweep = CueSweep::new(10.0);
        // An end behind the current position still moves forward.
        match sweep.showing(1.0, Some(1.02), 5.0) {
            SweepStep::Seek(target) => assert!((target - 5.25).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("must step"),
        }
        // The very end of the file finishes the sweep.
        match sweep.jump(9.99, 9.5) {
            SweepStep::Done => {}
            SweepStep::Seek(target) => panic!("seek {target}"),
        }
        // An unknown length is treated as open-ended instead of stopping.
        let mut open = CueSweep::new(0.0);
        match open.showing(3.0, Some(4.0), 3.2) {
            SweepStep::Seek(target) => assert!((target - 4.01).abs() < 1e-9, "{target}"),
            SweepStep::Done => panic!("an unknown length must not end the sweep"),
        }
    }

    #[test]
    fn a_frame_joins_its_ocr_lines() {
        let lines = vec![
            crate::ocr::OcrLine { text: " first ".into(), x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            crate::ocr::OcrLine { text: "".into(), x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            crate::ocr::OcrLine { text: "second".into(), x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
        ];
        assert_eq!(frame_text(&lines), "first\nsecond");
    }
}
