//! I2 (round 2): clip and GIF export.
//!
//! The page sends the two marks and fixed choices; Rust opens Windows' own save
//! dialog in the owner's run (a test run writes into `<data>\exports\`), and
//! runs an engine of its own with no window and the same guard as every other
//! engine. Original quality copies the cache between two keyframes; the other
//! formats re-encode in mpv's encoding mode, and a format is finished only
//! when its engine is gone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
/// Serializes cancellation requests with the decision to replace the
/// destination file: whichever takes this lock first wins.
static DECISION: Mutex<()> = Mutex::new(());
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

/// The target must not be the film itself. The existing destination is never
/// truncated here: the engine writes a sibling scratch file and only a
/// validated, finished export replaces the destination.
fn claim_target(source: &Path, target: &Path) -> Result<(), String> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.into());
    if real(source) == real(target) {
        return Err("A clip cannot replace the film it is cut from. Choose another name.".into());
    }
    Ok(())
}

/// One export's reserved scratch file beside its destination. The file name
/// keeps the container extension the encoder expects, and a failed or
/// cancelled export removes only this scratch file.
#[derive(Debug)]
struct ExportTarget {
    final_path: PathBuf,
    temp_path: PathBuf,
    committed: bool,
}

impl ExportTarget {
    fn prepare(source: &Path, target: &Path, format: Format) -> Result<Self, String> {
        claim_target(source, target)?;
        let parent = target
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let extension = format.extension();
        for _ in 0..1000 {
            let sequence = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
            let name = format!(
                ".goose-export-{}-{}.{}",
                std::process::id(),
                sequence,
                extension
            );
            let temp_path = parent.join(name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
            {
                Ok(handle) => {
                    drop(handle);
                    return Ok(Self {
                        final_path: target.to_path_buf(),
                        temp_path,
                        committed: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => {
                    return Err("That file cannot be written. Another program may have it open.".into());
                }
            }
        }
        Err("That file cannot be written. Another program may have it open.".into())
    }

    fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    fn commit(mut self) -> Result<PathBuf, String> {
        let outcome = std::fs::rename(&self.temp_path, &self.final_path);
        self.committed = true;
        match outcome {
            Ok(()) => Ok(self.final_path.clone()),
            Err(_) => {
                let _ = std::fs::remove_file(&self.temp_path);
                Err("That file cannot be written. Another program may have it open.".into())
            }
        }
    }

    fn discard(self) {
        let _ = std::fs::remove_file(&self.temp_path);
    }
}

impl Drop for ExportTarget {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// The decision lock: cancellation and replacement are serialized here. A
/// cancel that wins keeps the original and removes the scratch file; a
/// replacement that wins commits inside the lock and reports the real result.
struct ReplaceGate<'a> {
    cancel: &'a AtomicBool,
    decision: &'a Mutex<()>,
}

impl ReplaceGate<'_> {
    fn finish<T>(
        &self,
        target: ExportTarget,
        outcome: Result<(), String>,
        validate: impl FnOnce(&Path) -> Result<T, String>,
        commit: impl FnOnce(ExportTarget) -> Result<PathBuf, String>,
    ) -> Result<(PathBuf, T), String> {
        if let Err(error) = outcome {
            target.discard();
            return Err(error);
        }
        let value = match validate(target.temp_path()) {
            Ok(value) => value,
            Err(error) => {
                target.discard();
                return Err(error);
            }
        };
        let guard = self
            .decision
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.cancel.load(Ordering::SeqCst) {
            drop(guard);
            target.discard();
            return Err("The export was cancelled; the partial file is gone.".into());
        }
        let final_path = commit(target)?;
        drop(guard);
        Ok((final_path, value))
    }
}

fn finish_export<T>(
    target: ExportTarget,
    outcome: Result<(), String>,
    validate: impl FnOnce(&Path) -> Result<T, String>,
    gate: &ReplaceGate<'_>,
) -> Result<(PathBuf, T), String> {
    gate.finish(target, outcome, validate, ExportTarget::commit)
}

/// The measuring engine reached the probe near the clip's end without EOF.
fn clip_end_reached(probe_at: f64, position: f64, eof: bool) -> bool {
    position >= probe_at - 0.15 && !eof
}

const READBACK_ERROR: &str = "The exported clip could not be read back, so the original was kept.";
const CANCEL_ERROR: &str = "The export was cancelled; the partial file is gone.";

/// Structural validation of the finished container, independent of the
/// header duration. Every declared element/box/sub-block must fit in the file
/// and the top-level structure must be complete through EOF.
fn validate_clip_container(
    format: Format,
    scratch: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() {
        return Err(CANCEL_ERROR.into());
    }
    let mut file = std::fs::File::open(scratch).map_err(|_| READBACK_ERROR.to_string())?;
    let len = file.metadata().map(|meta| meta.len()).map_err(|_| READBACK_ERROR.to_string())?;
    let valid = match format {
        Format::Original | Format::Webm => validate_matroska(&mut file, len, cancelled),
        Format::Mp4 => validate_mp4(&mut file, len, cancelled),
        Format::Gif => validate_gif(&mut file, len, cancelled),
    };
    if cancelled() {
        return Err(CANCEL_ERROR.into());
    }
    if valid {
        Ok(())
    } else {
        Err(READBACK_ERROR.into())
    }
}

fn read_exact_at(
    file: &mut std::fs::File,
    len: u64,
    pos: &mut u64,
    count: usize,
) -> Result<Vec<u8>, ()> {
    use std::io::{Read, Seek, SeekFrom};
    let end = pos.checked_add(count as u64).ok_or(())?;
    if end > len {
        return Err(());
    }
    file.seek(SeekFrom::Start(*pos)).map_err(|_| ())?;
    let mut buf = vec![0u8; count];
    file.read_exact(&mut buf).map_err(|_| ())?;
    *pos = end;
    Ok(buf)
}

fn read_slice_at(file: &mut std::fs::File, start: u64, count: usize, len: u64) -> Result<Vec<u8>, ()> {
    use std::io::{Read, Seek, SeekFrom};
    let end = start.checked_add(count as u64).ok_or(())?;
    if end > len {
        return Err(());
    }
    file.seek(SeekFrom::Start(start)).map_err(|_| ())?;
    let mut buf = vec![0u8; count];
    file.read_exact(&mut buf).map_err(|_| ())?;
    Ok(buf)
}

fn read_ebml_vint(
    file: &mut std::fs::File,
    len: u64,
    pos: &mut u64,
    keep_marker: bool,
) -> Result<(u64, u8, bool), ()> {
    let first = read_exact_at(file, len, pos, 1)?[0];
    if first == 0 {
        return Err(());
    }
    let mut width = 1u8;
    let mut mask = 0x80u8;
    while width <= 8 && first & mask == 0 {
        mask >>= 1;
        width += 1;
    }
    if width > 8 {
        return Err(());
    }
    let mut value: u64 = if keep_marker {
        first as u64
    } else {
        (first & (mask - 1)) as u64
    };
    if width > 1 {
        let rest = read_exact_at(file, len, pos, (width - 1) as usize)?;
        for byte in rest {
            value = (value << 8) | byte as u64;
        }
    }
    let unknown = !keep_marker && value == (1u64 << (7 * width as u32)) - 1;
    Ok((value, width, unknown))
}

fn ebml_id_at(file: &mut std::fs::File, len: u64, at: u64) -> Result<Option<(u64, u8)>, ()> {
    if at >= len {
        return Ok(None);
    }
    let mut pos = at;
    let (id, width, _) = read_ebml_vint(file, len, &mut pos, true)?;
    Ok(Some((id, width)))
}

fn is_ebml_master(id: u64) -> bool {
    matches!(
        id,
        0x1A45DFA3 // EBML
            | 0x18538067 // Segment
            | 0x114D9B74 // SeekHead
            | 0x4DBB // Seek
            | 0x1549A966 // Info
            | 0x1654AE6B // Tracks
            | 0xAE // TrackEntry
            | 0xE0 // Video
            | 0xE1 // Audio
            | 0xE2 // TrackOperation
            | 0xE3 // TrackCombinePlanes
            | 0xE4 // TrackPlane
            | 0x7670 // Projection
            | 0x55B0 // Colour
            | 0x55D0 // MasteringMetadata
            | 0x6D80 // ContentEncodings
            | 0x6240 // ContentEncoding
            | 0x5034 // ContentCompression
            | 0x5035 // ContentEncryption
            | 0x1F43B675 // Cluster
            | 0xA0 // BlockGroup
            | 0x75A1 // BlockAdditions
            | 0xA6 // BlockMore
            | 0x1C53BB6B // Cues
            | 0xBB // CuePoint
            | 0xB7 // CueTrackPositions
            | 0xDB // CueReference
            | 0x1254C367 // Tags
            | 0x7373 // Tag
            | 0x63C0 // Targets
            | 0x67C8 // SimpleTag
            | 0x1941A469 // Attachments
            | 0x61A7 // AttachedFile
            | 0x1043A770 // Chapters
            | 0x45B9 // EditionEntry
            | 0xB6 // ChapterAtom
            | 0x80 // ChapterDisplay (Matroska master)
            | 0x8F // ChapterTrack
    )
}

fn is_cluster_child(id: u64) -> bool {
    matches!(
        id,
        0xE7 // Timecode
            | 0xA3 // SimpleBlock
            | 0xA0 // BlockGroup
            | 0xA7 // Position
            | 0xAB // PrevSize
            | 0x5854 // SilentTracks
            | 0xAF // EncryptedBlock
            | 0xEC // Void
            | 0xBF // CRC-32
    )
}

#[derive(Default)]
struct EbmlCheck {
    duration_ticks: Option<f64>,
    cluster_ticks: i64,
    last_block_ticks: Option<i64>,
    last_gap_ticks: i64,
    max_block_ticks: Option<i64>,
    saw_block: bool,
    unknown_layout: bool,
}

fn parse_ebml_element(
    file: &mut std::fs::File,
    len: u64,
    pos: &mut u64,
    parent_end: u64,
    depth: usize,
    state: &mut EbmlCheck,
    cancelled: &dyn Fn() -> bool,
) -> Result<u64, ()> {
    if depth > 64 {
        return Err(());
    }
    if cancelled() {
        return Err(());
    }
    let (id, _, _) = read_ebml_vint(file, len, pos, true)?;
    let (size, _, unknown) = read_ebml_vint(file, len, pos, false)?;
    let payload_start = *pos;
    let payload_end = if unknown {
        state.unknown_layout = true;
        if !matches!(id, 0x18538067 | 0x1F43B675) {
            return Err(());
        }
        parent_end
    } else {
        let end = payload_start.checked_add(size).ok_or(())?;
        if end > parent_end || end > len {
            return Err(());
        }
        end
    };
    if is_ebml_master(id) {
        if unknown && id == 0x1F43B675 {
            // Unknown-size cluster ends at the next non-cluster element.
            while *pos < parent_end {
                let Some((next_id, _)) = ebml_id_at(file, len, *pos)? else {
                    break;
                };
                if !is_cluster_child(next_id) {
                    break;
                }
                parse_ebml_element(file, len, pos, parent_end, depth + 1, state, cancelled)?;
            }
        } else if unknown && id == 0x18538067 {
            while *pos < parent_end {
                if ebml_id_at(file, len, *pos)?.is_none() {
                    break;
                }
                parse_ebml_element(file, len, pos, parent_end, depth + 1, state, cancelled)?;
            }
        } else {
            while *pos < payload_end {
                parse_ebml_element(file, len, pos, payload_end, depth + 1, state, cancelled)?;
            }
            if *pos != payload_end {
                return Err(());
            }
        }
    } else {
        if unknown {
            return Err(());
        }
        match id {
            0x4489 => {
                if size != 4 && size != 8 {
                    return Err(());
                }
                let bytes = read_slice_at(file, payload_start, size as usize, len)?;
                if bytes.len() == 4 {
                    let value = f32::from_be_bytes(bytes.try_into().unwrap()) as f64;
                    if value.is_finite() && value > 0.0 {
                        state.duration_ticks = Some(value);
                    }
                } else if bytes.len() == 8 {
                    let value = f64::from_be_bytes(bytes.try_into().unwrap());
                    if value.is_finite() && value > 0.0 {
                        state.duration_ticks = Some(value);
                    }
                } else {
                    return Err(());
                }
                *pos = payload_end;
            }
            0xE7 => {
                if size == 0 || size > 8 {
                    return Err(());
                }
                let bytes = read_slice_at(file, payload_start, size as usize, len)?;
                let mut value = 0i64;
                for byte in bytes {
                    value = (value << 8) | byte as i64;
                }
                state.cluster_ticks = value;
                *pos = payload_end;
            }
            0xA3 | 0xA1 => {
                // SimpleBlock/Block: track VINT, signed 16-bit relative
                // timecode, flags, then frame data.
                let prefix_len = size.min(12) as usize;
                let prefix = read_slice_at(file, payload_start, prefix_len, len)?;
                if prefix.is_empty() {
                    return Err(());
                }
                let mut track_width = 1usize;
                let mut marker = 0x80u8;
                while track_width <= 8 && prefix[0] & marker == 0 {
                    marker >>= 1;
                    track_width += 1;
                }
                if track_width > 8 || prefix.len() < track_width + 2 {
                    return Err(());
                }
                let relative =
                    i16::from_be_bytes([prefix[track_width], prefix[track_width + 1]]);
                let timestamp = state.cluster_ticks + relative as i64;
                if let Some(previous) = state.last_block_ticks {
                    if timestamp > previous {
                        state.last_gap_ticks = timestamp - previous;
                    }
                }
                state.last_block_ticks = Some(timestamp);
                state.max_block_ticks = Some(
                    state
                        .max_block_ticks
                        .map(|current| current.max(timestamp))
                        .unwrap_or(timestamp),
                );
                state.saw_block = true;
                *pos = payload_end;
            }
            _ => {
                *pos = payload_end;
            }
        }
    }
    if *pos > parent_end {
        return Err(());
    }
    Ok(id)
}

fn validate_matroska(file: &mut std::fs::File, len: u64, cancelled: &dyn Fn() -> bool) -> bool {
    let mut pos = 0u64;
    let mut state = EbmlCheck::default();
    let header = parse_ebml_element(file, len, &mut pos, len, 0, &mut state, cancelled);
    if !matches!(header, Ok(0x1A45DFA3)) {
        return false;
    }
    let segment = parse_ebml_element(file, len, &mut pos, len, 0, &mut state, cancelled);
    if !matches!(segment, Ok(0x18538067)) || pos != len {
        return false;
    }
    if state.unknown_layout {
        if let Some(duration) = state.duration_ticks {
            if state.saw_block {
                let last = state.max_block_ticks.unwrap_or(0) as f64;
                let gap = if state.last_gap_ticks > 0 {
                    state.last_gap_ticks as f64
                } else {
                    1000.0
                };
                if last + gap * 2.0 + 100.0 < duration {
                    return false;
                }
            }
        }
    }
    true
}

fn is_mp4_container(kind: &[u8; 4]) -> bool {
    matches!(
        kind,
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"dinf" | b"edts"
            | b"udta" | b"mvex" | b"moof" | b"traf" | b"mfra"
    )
}

fn validate_mp4_boxes(
    file: &mut std::fs::File,
    len: u64,
    start: u64,
    end: u64,
    depth: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ()> {
    if depth > 32 {
        return Err(());
    }
    let mut pos = start;
    let mut steps = 0u32;
    while pos < end {
        steps += 1;
        if steps % 128 == 0 && cancelled() {
            return Err(());
        }
        if end - pos < 8 {
            return Err(());
        }
        let header = read_slice_at(file, pos, 8, len)?;
        let size32 = u32::from_be_bytes(header[0..4].try_into().unwrap());
        let kind: [u8; 4] = header[4..8].try_into().unwrap();
        let (header_len, size) = if size32 == 1 {
            if end - pos < 16 {
                return Err(());
            }
            let extra = read_slice_at(file, pos + 8, 8, len)?;
            (16u64, u64::from_be_bytes(extra.try_into().unwrap()))
        } else if size32 == 0 {
            return Err(());
        } else {
            (8u64, size32 as u64)
        };
        if size < header_len || pos.checked_add(size).ok_or(())? > end {
            return Err(());
        }
        if is_mp4_container(&kind) {
            validate_mp4_boxes(file, len, pos + header_len, pos + size, depth + 1, cancelled)?;
        } else if &kind == b"meta" {
            if size < header_len + 4 {
                return Err(());
            }
            validate_mp4_boxes(
                file, len, pos + header_len + 4, pos + size, depth + 1, cancelled,
            )?;
        }
        pos += size;
    }
    if pos != end {
        return Err(());
    }
    Ok(())
}

fn validate_mp4(file: &mut std::fs::File, len: u64, cancelled: &dyn Fn() -> bool) -> bool {
    let mut pos = 0u64;
    let mut seen_ftyp = false;
    let mut seen_moov = false;
    let mut seen_mdat = false;
    while pos < len {
        if cancelled() {
            return false;
        }
        if len - pos < 8 {
            return false;
        }
        let header = match read_slice_at(file, pos, 8, len) {
            Ok(bytes) => bytes,
            Err(_) => return false,
        };
        let size32 = u32::from_be_bytes(header[0..4].try_into().unwrap());
        let kind: [u8; 4] = header[4..8].try_into().unwrap();
        let (header_len, size) = if size32 == 1 {
            if len - pos < 16 {
                return false;
            }
            let extra = match read_slice_at(file, pos + 8, 8, len) {
                Ok(bytes) => bytes,
                Err(_) => return false,
            };
            (16u64, u64::from_be_bytes(extra.try_into().unwrap()))
        } else if size32 == 0 {
            return false;
        } else {
            (8u64, size32 as u64)
        };
        if size < header_len || pos.checked_add(size).map(|v| v > len).unwrap_or(true) {
            return false;
        }
        match &kind {
            b"ftyp" => seen_ftyp = true,
            b"mdat" => seen_mdat = true,
            b"moov" => {
                seen_moov = true;
                if validate_mp4_boxes(
                    file, len, pos + header_len, pos + size, 1, cancelled,
                )
                .is_err()
                {
                    return false;
                }
            }
            _ => {}
        }
        pos += size;
    }
    pos == len && seen_ftyp && seen_moov && seen_mdat
}

fn gif_sub_blocks(
    file: &mut std::fs::File,
    len: u64,
    pos: &mut u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ()> {
    loop {
        if cancelled() {
            return Err(());
        }
        let count = read_exact_at(file, len, pos, 1)?[0] as u64;
        if count == 0 {
            return Ok(());
        }
        let next = pos.checked_add(count).ok_or(())?;
        if next > len {
            return Err(());
        }
        *pos = next;
    }
}

fn validate_gif(file: &mut std::fs::File, len: u64, cancelled: &dyn Fn() -> bool) -> bool {
    let mut pos = 0u64;
    let header = match read_exact_at(file, len, &mut pos, 13) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    if &header[..6] != b"GIF87a" && &header[..6] != b"GIF89a" {
        return false;
    }
    let packed = header[10];
    if packed & 0x80 != 0 {
        let table = 3u64 * (2u64 << (packed & 0x07));
        match pos.checked_add(table) {
            Some(next) if next <= len => pos = next,
            _ => return false,
        }
    }
    let mut images = 0usize;
    loop {
        if cancelled() {
            return false;
        }
        if pos >= len {
            return false;
        }
        let introducer = match read_exact_at(file, len, &mut pos, 1) {
            Ok(bytes) => bytes[0],
            Err(_) => return false,
        };
        match introducer {
            0x3B => return pos == len && images > 0,
            0x21 => {
                if read_exact_at(file, len, &mut pos, 1).is_err() {
                    return false;
                }
                if gif_sub_blocks(file, len, &mut pos, cancelled).is_err() {
                    return false;
                }
            }
            0x2C => {
                let descriptor = match read_exact_at(file, len, &mut pos, 9) {
                    Ok(bytes) => bytes,
                    Err(_) => return false,
                };
                let image_packed = descriptor[8];
                if image_packed & 0x80 != 0 {
                    let table = 3u64 * (2u64 << (image_packed & 0x07));
                    match pos.checked_add(table) {
                        Some(next) if next <= len => pos = next,
                        _ => return false,
                    }
                }
                if read_exact_at(file, len, &mut pos, 1).is_err() {
                    return false;
                }
                if gif_sub_blocks(file, len, &mut pos, cancelled).is_err() {
                    return false;
                }
                images += 1;
            }
            _ => return false,
        }
    }
}

/// Positive evidence that the finished scratch file is a real clip: a large
/// enough file, a successful measurement with a positive, finite duration, and
/// container lengths/sub-blocks that cover the whole file through EOF.
#[cfg(test)]
fn validate_measured_clip(
    format: Format,
    scratch: &Path,
    measured: Option<f64>,
) -> Result<(f64, u64), String> {
    validate_measured_clip_with(format, scratch, measured, &|| false)
}

fn validate_measured_clip_with(
    format: Format,
    scratch: &Path,
    measured: Option<f64>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(f64, u64), String> {
    if cancelled() {
        return Err(CANCEL_ERROR.into());
    }
    let size = std::fs::metadata(scratch).map(|meta| meta.len()).unwrap_or(0);
    if size < 1024 {
        return Err(if format == Format::Original {
            "The clip could not be copied.".into()
        } else {
            "The clip could not be encoded.".into()
        });
    }
    let Some(length) = measured else {
        return Err(READBACK_ERROR.into());
    };
    if !length.is_finite() || length <= 0.0 {
        return Err(READBACK_ERROR.into());
    }
    validate_clip_container(format, scratch, cancelled)?;
    if cancelled() {
        return Err(CANCEL_ERROR.into());
    }
    Ok((length, size))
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
    {
        let _guard = DECISION
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        CANCEL.store(true, Ordering::SeqCst);
    }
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
    let export = ExportTarget::prepare(Path::new(&source), &target, format)?;
    let scratch = export.temp_path().to_path_buf();
    *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) = None;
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
        engine_options.insert("o".into(), json!(scratch.to_string_lossy()));
        engine_options.insert("start".into(), json!(format!("{start:.3}")));
        engine_options.insert("end".into(), json!(format!("{end:.3}")));
    }
    if let Err(error) = ensure(&app, encode, engine_options) {
        let _ = app.mpv().destroy("export");
        mark_done();
        export.discard();
        return Err(error);
    }
    let outcome = if encode {
        run_encode(&app, &source, start, end, &scratch, format, &height, sound, gif_width, gif_fps, hdr).await
    } else {
        run_original(&app, &source, start, end, &scratch, duration).await
    };
    // F-8: every way out stops the engine before the output is checked or
    // placed. A failed Original export used to leave its engine loaded, and
    // the next export then waited on it forever.
    quit_engine(&app);
    // S5: measure the finished scratch file after the encoding engine is gone
    // (a file is finished only when its engine is), and require positive
    // evidence that it is a readable clip before it may replace the original.
    let gate = ReplaceGate {
        cancel: &CANCEL,
        decision: &DECISION,
    };
    let (final_path, (length, size)) = finish_export(export, outcome, |written| {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("The export was cancelled; the partial file is gone.".into());
        }
        let measured = measure_output(&app, written);
        if CANCEL.load(Ordering::SeqCst) {
            return Err("The export was cancelled; the partial file is gone.".into());
        }
        validate_measured_clip_with(format, written, measured, &|| CANCEL.load(Ordering::SeqCst))
    }, &gate)?;
    *OUTPUT.lock().unwrap_or_else(|p| p.into_inner()) =
        Some(final_path.to_string_lossy().to_string());
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = 1.0;
    let marked = end - start;
    let ended_early = duration > 0.0 && end > duration + 0.05;
    let message = clip_message(format, length, marked, ended_early);
    set_message(&message);
    Ok(json!({
        "path": final_path.to_string_lossy(),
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
                "pause": "yes",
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
    if let Some(duration) = measured {
        // Header duration alone is not proof: a truncated or damaged stream
        // still reports its container duration. Prove that the file is
        // readable all the way to its expected end by seeking near the end
        // and decoding there without hitting EOF early.
        let probe_at = (duration - 0.2).max(0.0);
        let mut complete = probe_at <= 0.0;
        if !complete {
            let seek_args = vec![json!(probe_at), json!("absolute+exact")];
            if app.mpv().command("seek", &seek_args, "measure").is_ok() {
                for _ in 0..60 {
                    if CANCEL.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    let position = app
                        .mpv()
                        .get_property("time-pos".to_string(), "double".to_string(), "measure")
                        .ok()
                        .and_then(|value| value.as_f64())
                        .unwrap_or(0.0);
                    let eof = app
                        .mpv()
                        .get_property("eof-reached".to_string(), "flag".to_string(), "measure")
                        .ok()
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false);
                    if clip_end_reached(probe_at, position, eof) {
                        complete = true;
                        break;
                    }
                    if eof || position >= probe_at - 0.15 {
                        complete = false;
                        break;
                    }
                }
            }
        }
        if !complete {
            paths::log("export: the clip could not be read through to its end");
            measured = None;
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

    static OUTPUT_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn temp_export_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gp-export-{label}-{}-{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn scratch_files(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(".goose-export-"))
            .collect()
    }

    fn settle_value(result: Result<Value, String>) -> Result<Value, String> {
        let safe = result.clone();
        settle(&safe);
        result
    }

    #[test]
    fn claiming_an_export_target_never_truncates_the_existing_clip() {
        let dir = temp_export_dir("keep");
        let (film, clip) = (dir.join("film.mkv"), dir.join("clip.mp4"));
        std::fs::write(&film, [1u8; 2048]).unwrap();
        std::fs::write(&clip, [9u8; 2048]).unwrap();
        claim_target(&film, &clip).unwrap();
        assert_eq!(std::fs::read(&clip).unwrap(), vec![9u8; 2048], "the old clip is intact");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_gate<'a>(cancel: &'a AtomicBool, decision: &'a Mutex<()>) -> ReplaceGate<'a> {
        ReplaceGate { cancel, decision }
    }

    #[test]
    fn an_export_replaces_the_destination_only_after_success() {
        use std::os::windows::fs::OpenOptionsExt;
        let _guard = OUTPUT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        for format in [Format::Original, Format::Mp4, Format::Webm, Format::Gif] {
            let ext = format.extension();
            let dir = temp_export_dir(&format!("{ext}-pipeline"));
            let film = dir.join("film.mkv");
            let target = dir.join(format!("clip.{ext}"));
            std::fs::write(&film, [1u8; 2048]).unwrap();
            let seed = vec![9u8; 2048];
            std::fs::write(&target, &seed).unwrap();
            let cancel = AtomicBool::new(false);
            let decision = Mutex::new(());
            let gate = test_gate(&cancel, &decision);

            let other_spelling = dir.join(".").join("FILM.mkv");
            assert!(ExportTarget::prepare(&film, &other_spelling, format)
                .unwrap_err()
                .contains("cannot replace the film"));
            assert_eq!(std::fs::read(&target).unwrap(), seed);

            // Cancel mid-export: the original bytes stay and only the scratch file goes.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            let scratch = export.temp_path().to_path_buf();
            assert_eq!(scratch.extension().and_then(|v| v.to_str()), Some(ext));
            assert_eq!(scratch.parent(), target.parent(), "scratch is a sibling");
            std::fs::write(&scratch, [2u8; 64]).unwrap();
            cancel.store(true, Ordering::SeqCst);
            let result = settle_value(
                finish_export(export, Ok(()), |_| Ok(()), &gate)
                    .map(|_| json!(null))
                    .map_err(|error| error.to_string()),
            );
            assert!(result.is_err());
            cancel.store(false, Ordering::SeqCst);
            assert_eq!(status()["output"], Value::Null, "a cancelled export saves nothing");
            assert_eq!(std::fs::read(&target).unwrap(), seed, "{ext}: destination preserved on cancel");
            assert!(scratch_files(&dir).is_empty(), "{ext}: scratch removed on cancel");

            // Engine startup failure: same preservation.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            std::fs::write(export.temp_path(), [3u8; 64]).unwrap();
            let failed = finish_export(
                export,
                Err("The export engine did not start.".into()),
                |_| Ok(()),
                &gate,
            );
            assert!(failed.is_err());
            assert_eq!(std::fs::read(&target).unwrap(), seed, "{ext}: destination preserved on engine failure");
            assert!(scratch_files(&dir).is_empty(), "{ext}: scratch removed on engine failure");

            // Invalid output: too small to be a clip, so it never replaces the original.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            std::fs::write(export.temp_path(), [4u8; 32]).unwrap();
            let invalid = finish_export(export, Ok(()), |written| {
                let size = std::fs::metadata(written).map(|m| m.len()).unwrap_or(0);
                if size < 1024 {
                    Err("The clip could not be encoded.".into())
                } else {
                    Ok(size)
                }
            }, &gate);
            assert!(invalid.is_err());
            assert_eq!(std::fs::read(&target).unwrap(), seed, "{ext}: destination preserved on invalid output");
            assert!(scratch_files(&dir).is_empty(), "{ext}: scratch removed on invalid output");

            // A locked destination makes the replacement fail and keeps the original.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            std::fs::write(export.temp_path(), [7u8; 2048]).unwrap();
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&target)
                .unwrap();
            let locked = finish_export(export, Ok(()), |_| Ok(99), &gate);
            assert!(locked.is_err(), "{ext}: a locked destination is a failed export");
            assert_eq!(std::fs::read(&target).unwrap(), seed, "{ext}: locked destination untouched");
            assert!(scratch_files(&dir).is_empty(), "{ext}: scratch removed on failed replacement");
            drop(held);

            // A second attempt after the failure succeeds and replaces the destination.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            let scratch = export.temp_path().to_path_buf();
            std::fs::write(&scratch, [8u8; 2048]).unwrap();
            let (saved, size) = finish_export(export, Ok(()), |written| {
                Ok(std::fs::metadata(written).unwrap().len())
            }, &gate)
            .unwrap();
            assert_eq!(saved, target);
            assert_eq!(size, 2048);
            assert_eq!(std::fs::read(&target).unwrap(), vec![8u8; 2048], "{ext}: overwrite success");
            assert!(scratch_files(&dir).is_empty(), "{ext}: no scratch left after success");
            assert_eq!(status()["output"], Value::Null, "the helper alone does not announce a saved path");

            // With no previous clip, cancellation leaves no output at all.
            let empty_target = dir.join(format!("fresh.{ext}"));
            let export = ExportTarget::prepare(&film, &empty_target, format).unwrap();
            std::fs::write(export.temp_path(), [5u8; 64]).unwrap();
            cancel.store(true, Ordering::SeqCst);
            assert!(finish_export(export, Ok(()), |_| Ok(()), &gate).is_err());
            assert!(!empty_target.exists(), "{ext}: no file appears for a cancelled first export");
            assert!(scratch_files(&dir).is_empty(), "{ext}: scratch removed for a cancelled first export");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    fn ebml_id(id: u32) -> Vec<u8> {
        let bytes = id.to_be_bytes();
        let first = bytes.iter().position(|byte| *byte != 0).unwrap();
        bytes[first..].to_vec()
    }

    fn ebml_size(value: usize, width: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; width];
        let mut left = value;
        for index in (0..width).rev() {
            bytes[index] = (left & 0xff) as u8;
            left >>= 8;
        }
        bytes[0] |= 1 << (8 - width);
        bytes
    }

    fn ebml_element(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = ebml_id(id);
        out.extend(ebml_size(payload.len(), 4));
        out.extend_from_slice(payload);
        out
    }

    fn valid_matroska_bytes(unknown_segment: bool) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend(ebml_element(0x4286, &[1])); // EBMLVersion
        header.extend(ebml_element(0x4282, b"matroska"));
        let mut info = Vec::new();
        info.extend(ebml_element(0x4489, &3.0f64.to_be_bytes()));
        let mut cluster = Vec::new();
        cluster.extend(ebml_element(0xE7, &[0]));
        cluster.extend(ebml_element(0xA3, &[0x81, 0, 0, 0x80, 1, 2, 3, 4]));
        cluster.extend(ebml_element(0xA3, &[0x81, 0, 40, 0x80, 5, 6, 7, 8]));
        let mut segment_payload = Vec::new();
        segment_payload.extend(ebml_element(0x1549A966, &info));
        segment_payload.extend(ebml_element(0x1F43B675, &cluster));
        segment_payload.extend(ebml_element(0xEC, &vec![0u8; 2048]));
        let mut out = ebml_element(0x1A45DFA3, &header);
        out.extend(ebml_id(0x18538067));
        if unknown_segment {
            out.extend_from_slice(&[0xFF]);
        } else {
            out.extend(ebml_size(segment_payload.len(), 4));
        }
        out.extend(segment_payload);
        out
    }

    fn valid_mp4_bytes() -> Vec<u8> {
        let boxed = |kind: &[u8], payload: &[u8]| -> Vec<u8> {
            let mut out = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(payload);
            out
        };
        let mut out = boxed(b"ftyp", b"isom\0\0\x02\0isom");
        out.extend(boxed(b"mdat", &vec![7u8; 2048]));
        out.extend(boxed(b"moov", &boxed(b"mvhd", &[0u8; 20])));
        out
    }

    fn valid_gif_bytes() -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend([4, 0, 4, 0, 0x80, 0, 0]); // screen descriptor + GCT flag
        out.extend([0, 0, 0, 255, 255, 255]); // two-entry global colour table
        out.extend([0x21, 0xFE]); // comment extension, padded past the size floor
        for _ in 0..5 {
            out.push(250);
            out.extend(vec![b'A'; 250]);
        }
        out.push(0);
        for _ in 0..2 {
            out.push(0x2C);
            out.extend([0, 0, 0, 0, 2, 0, 2, 0, 0]); // image descriptor
            out.push(2); // LZW minimum code size
            out.extend([3, 0x84, 0x8F, 0x00]); // one sub-block
            out.push(0); // sub-block terminator
        }
        out.push(0x3B);
        out
    }

    #[test]
    fn container_cuts_and_damage_near_the_end_are_refused_before_replacement() {
        let dir = temp_export_dir("container-cuts");
        let cases: Vec<(Format, Vec<u8>)> = vec![
            (Format::Original, valid_matroska_bytes(false)),
            (Format::Original, valid_matroska_bytes(true)),
            (Format::Webm, valid_matroska_bytes(false)),
            (Format::Mp4, valid_mp4_bytes()),
        ];
        for (format, full) in cases {
            let kept = dir.join(format!("kept.{}", format.extension()));
            std::fs::write(&kept, &full).unwrap();
            assert!(validate_measured_clip(format, &kept, Some(3.0)).is_ok(), "{format:?} full valid container");
            let len = full.len();
            let mut cuts = vec![len - 1, len - 2, len - 8, len - 40, len / 2, len * 3 / 4];
            cuts.sort_unstable();
            cuts.dedup();
            for cut in cuts {
                let short = dir.join(format!("cut-{}.{}", cut, format.extension()));
                std::fs::write(&short, &full[..cut]).unwrap();
                assert!(
                    validate_measured_clip(format, &short, Some(3.0)).is_err(),
                    "{format:?} cut at {cut}/{len} must be refused"
                );
            }
        }
        let full_gif = valid_gif_bytes();
        let kept_gif = dir.join("kept.gif");
        std::fs::write(&kept_gif, &full_gif).unwrap();
        assert!(validate_measured_clip(Format::Gif, &kept_gif, Some(3.0)).is_ok());
        for cut in [full_gif.len() - 1, full_gif.len() - 3, full_gif.len() / 2] {
            let short = dir.join(format!("cut-{cut}.gif"));
            std::fs::write(&short, &full_gif[..cut]).unwrap();
            assert!(validate_measured_clip(Format::Gif, &short, Some(3.0)).is_err(), "GIF cut at {cut}");
        }
        // A malformed GIF sub-block that still ends in the 0x3B trailer.
        let mut damaged = full_gif.clone();
        let subblock = damaged.len() - 6;
        damaged[subblock] = 120;
        let damaged_path = dir.join("damaged.gif");
        std::fs::write(&damaged_path, &damaged).unwrap();
        assert!(validate_measured_clip(Format::Gif, &damaged_path, Some(3.0)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clip_must_be_readable_through_its_expected_end() {
        let probe = 2.796;
        // Full 595,263-byte control read back at 2.877 s with no EOF.
        assert!(clip_end_reached(probe, 2.87722, false));
        // Truncated scratch files report the container duration (2.996 s)
        // but hit EOF after only 0.17 s or 1.25 s of readable frames.
        assert!(!clip_end_reached(probe, 0.16922, true));
        assert!(!clip_end_reached(probe, 1.25222, true));
        // Reaching the seek target but already at EOF is not complete either.
        assert!(!clip_end_reached(probe, 2.9, true));
        assert!(!clip_end_reached(probe, 2.0, false));
    }

    #[test]
    fn a_gif_without_its_trailer_is_not_accepted() {
        let dir = temp_export_dir("gif-trailer");
        let full = dir.join("full.gif");
        let cut = dir.join("cut.gif");
        let bytes = valid_gif_bytes();
        std::fs::write(&full, &bytes).unwrap();
        std::fs::write(&cut, &bytes[..bytes.len() - 1]).unwrap();
        assert!(validate_measured_clip(Format::Gif, &full, Some(1.0)).is_ok());
        assert!(validate_measured_clip(Format::Gif, &cut, Some(1.0)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nonempty_garbage_and_measurement_failure_never_replace_a_clip() {
        let _guard = OUTPUT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        for format in [Format::Original, Format::Mp4, Format::Webm, Format::Gif] {
            let ext = format.extension();
            let dir = temp_export_dir(&format!("{ext}-validate"));
            let film = dir.join("film.mkv");
            let target = dir.join(format!("clip.{ext}"));
            std::fs::write(&film, [1u8; 2048]).unwrap();
            let seed = vec![9u8; 2048];
            std::fs::write(&target, &seed).unwrap();
            let cancel = AtomicBool::new(false);
            let decision = Mutex::new(());
            let gate = test_gate(&cancel, &decision);

            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            let scratch = export.temp_path().to_path_buf();
            // Non-empty garbage of plausible length: only measurement success
            // establishes validity, not a size check alone.
            std::fs::write(&scratch, vec![0u8; 4096]).unwrap();
            assert!(validate_measured_clip(format, &scratch, None).is_err(), "{ext}: unreadable output is refused");
            assert!(validate_measured_clip(format, &scratch, Some(0.0)).is_err());
            assert!(validate_measured_clip(format, &scratch, Some(f64::NAN)).is_err());
            let failed = finish_export(
                export,
                Ok(()),
                |written| validate_measured_clip(format, written, None),
                &gate,
            );
            assert!(failed.is_err(), "{ext}: measurement failure is a failed export");
            assert_eq!(std::fs::read(&target).unwrap(), seed, "{ext}: garbage never replaces the original");
            assert!(scratch_files(&dir).is_empty(), "{ext}: failed scratch removed");

            // Successful retry with positive measurement and a complete container.
            let export = ExportTarget::prepare(&film, &target, format).unwrap();
            let scratch = export.temp_path().to_path_buf();
            let retry = match format {
                Format::Original | Format::Webm => valid_matroska_bytes(false),
                Format::Mp4 => valid_mp4_bytes(),
                Format::Gif => valid_gif_bytes(),
            };
            std::fs::write(&scratch, &retry).unwrap();
            let (saved, (length, size)) = finish_export(
                export,
                Ok(()),
                |written| validate_measured_clip(format, written, Some(2.5)),
                &gate,
            )
            .unwrap();
            assert_eq!(saved, target);
            assert_eq!(length, 2.5);
            assert_eq!(size, retry.len() as u64);
            assert_eq!(std::fs::read(&target).unwrap(), retry, "{ext}: retry succeeds");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn cancellation_during_measurement_and_replacement_are_serialized() {
        use std::sync::mpsc;
        let _guard = OUTPUT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());

        // Cancel wins while measurement is still running.
        let dir = temp_export_dir("late-cancel");
        let film = dir.join("film.mkv");
        let target = dir.join("clip.mkv");
        std::fs::write(&film, [1u8; 4096]).unwrap();
        let seed = vec![9u8; 4096];
        std::fs::write(&target, &seed).unwrap();
        let cancel = AtomicBool::new(false);
        let decision = Mutex::new(());
        let export = ExportTarget::prepare(&film, &target, Format::Original).unwrap();
        std::fs::write(export.temp_path(), [6u8; 4096]).unwrap();
        let gate = test_gate(&cancel, &decision);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let result = std::thread::scope(|scope| {
            let finish = scope.spawn(move || {
                finish_export(
                    export,
                    Ok(()),
                    |_| {
                        entered_tx.send(()).unwrap();
                        release_rx.recv().unwrap();
                        Ok(2.5)
                    },
                    &gate,
                )
            });
            entered_rx.recv().unwrap();
            {
                let _lock = decision.lock().unwrap();
                cancel.store(true, Ordering::SeqCst);
            }
            release_tx.send(()).unwrap();
            finish.join().unwrap()
        });
        assert!(result.is_err(), "a cancel arriving during measurement wins");
        assert_eq!(std::fs::read(&target).unwrap(), seed, "the old clip stays");
        assert!(scratch_files(&dir).is_empty(), "scratch is cleaned when cancel wins");
        let _ = std::fs::remove_dir_all(&dir);

        // Replacement wins while commit is inside the decision lock; a late
        // cancel waits and then reports that the real outcome was saved.
        let dir = temp_export_dir("late-replace");
        let film = dir.join("film.mkv");
        let target = dir.join("clip.mkv");
        std::fs::write(&film, [1u8; 4096]).unwrap();
        std::fs::write(&target, vec![9u8; 4096]).unwrap();
        let cancel = AtomicBool::new(false);
        let decision = Mutex::new(());
        let export = ExportTarget::prepare(&film, &target, Format::Original).unwrap();
        std::fs::write(export.temp_path(), [6u8; 4096]).unwrap();
        let gate = test_gate(&cancel, &decision);
        let (commit_tx, commit_rx) = mpsc::channel();
        let (release_commit_tx, release_commit_rx) = mpsc::channel();
        let (cancel_done_tx, cancel_done_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let finish = scope.spawn(move || {
                gate.finish(
                    export,
                    Ok(()),
                    |_| Ok(2.5),
                    |export| {
                        commit_tx.send(()).unwrap();
                        release_commit_rx.recv().unwrap();
                        export.commit()
                    },
                )
            });
            commit_rx.recv().unwrap();
            let cancel_thread = scope.spawn(|| {
                let _lock = decision.lock().unwrap();
                cancel.store(true, Ordering::SeqCst);
                cancel_done_tx.send(()).unwrap();
            });
            assert!(
                cancel_done_rx.recv_timeout(Duration::from_millis(150)).is_err(),
                "cancel waits while replacement commits"
            );
            release_commit_tx.send(()).unwrap();
            let replaced = finish.join().unwrap();
            assert!(replaced.is_ok(), "replacement wins and reports its actual success");
            cancel_thread.join().unwrap();
            assert!(cancel_done_rx.recv_timeout(Duration::from_millis(500)).is_ok());
        });
        assert_eq!(std::fs::read(&target).unwrap(), vec![6u8; 4096], "the replacement is real");
        assert!(scratch_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_export_names_no_file() {
        let _guard = OUTPUT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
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
