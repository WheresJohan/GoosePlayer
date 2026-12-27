//! K2: the app's own link helper (yt-dlp) and its JavaScript runtime (Deno).
//!
//! Both live in `tools` inside the app's data folder, are pinned here with the
//! SHA-256 of the release asset, and are only run with the fixed argument list
//! below. Never a cookie, an account, a cookie file or the copy on the PATH.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

use crate::paths;
use crate::streams::{Chapter, Job, StreamFormat};

use crate::load_order::LOADS;

/// YouTube refuses (403) most addresses it hands out for the first seconds;
/// yt-dlp names the moment in `available_at`. The engine plays a video whose
/// audio address was refused without a sound, so a load waits for it. The cap
/// keeps a wrong answer from holding a load back for long.
const READY_WAIT_LIMIT: Duration = Duration::from_secs(30);

fn ready_wait(ready_at: u64, now: u64) -> Duration {
    Duration::from_secs(ready_at.saturating_sub(now)).min(READY_WAIT_LIMIT)
}

fn ready_at(format: &serde_json::Value) -> u64 {
    format.get("available_at").and_then(|v| v.as_f64()).unwrap_or(0.0).ceil() as u64
}

pub const YTDLP_VERSION: &str = "2026.12.06";
pub const YTDLP_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp.exe";
pub const YTDLP_SHA: &str =
    "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5";
pub const YTDLP_SIZE: u64 = 23_634_477;

/// C6: the only places an update looks. The tag must be a date version; each
/// download has a size limit; GitHub's answer is text, parsed field by field.
pub const YTDLP_API_LATEST: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
pub const YTDLP_RELEASE_DOWNLOAD: &str = "https://github.com/yt-dlp/yt-dlp/releases/download/";
const API_LIMIT: u64 = 512 * 1024;
const SUMS_LIMIT: u64 = 1024 * 1024;
const EXE_LIMIT: u64 = 100 * 1024 * 1024;

pub const DENO_VERSION: &str = "2.9.8";
pub const DENO_URL: &str =
    "https://github.com/denoland/deno/releases/download/v2.9.8/deno-x86_64-pc-windows-msvc.zip";
pub const DENO_SHA: &str =
    "cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf";
pub const DENO_SIZE: u64 = 42_917_472;
/// What the first download brings in, as the question and the window say it.
const DOWNLOAD_MB: u64 = (YTDLP_SIZE + DENO_SIZE) / 1_000_000;
/// The zip above holds this `deno.exe`; checked after extraction.
pub const DENO_EXE_SHA: &str =
    "924397800533d3eb0ed0c889b20ad70e18b970d93acd8135bc043f425e528266";
pub const DENO_EXE_SIZE: u64 = 98_081_568;

const PLAY_HELPER_TIMEOUT: Duration = Duration::from_secs(90);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    pub installed: bool,
    pub ytdlp_version: String,
    pub deno_version: String,
    pub ytdlp_bytes: u64,
    pub deno_bytes: u64,
    pub folder: String,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistPreview {
    pub title: String,
    pub entries: Vec<PlaylistEntry>,
    pub truncated: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct JobPreview {
    pub job: String,
    pub title: String,
    pub channel: String,
    pub duration: Option<f64>,
    pub chapters: Vec<ChapterPreview>,
    pub heights: Vec<u32>,
    pub is_live: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChapterPreview {
    pub start: f64,
    pub title: String,
}

pub fn tools_dir() -> PathBuf {
    paths::ensure_data_dir().join("tools")
}

fn ytdlp_path() -> PathBuf {
    tools_dir().join("yt-dlp.exe")
}

fn deno_path() -> PathBuf {
    tools_dir().join("deno.exe")
}

fn versions_file() -> PathBuf {
    tools_dir().join("versions.json")
}

/// `installed` is the version on this PC; without one it is an offer of the
/// pinned version.
fn status_message(installed: Option<&str>) -> String {
    if let Some(version) = installed {
        return format!("yt-dlp {version} and Deno {DENO_VERSION} are on this PC, from github.com/yt-dlp and github.com/denoland. They run with no account; no cookies and no sign-in data are ever passed.");
    }
    format!(
        "yt-dlp {YTDLP_VERSION} and Deno {DENO_VERSION} are downloaded on your first click, from github.com/yt-dlp and github.com/denoland. About {} MB in all. They run on this PC with no account; no cookies and no sign-in data are ever passed.",
        DOWNLOAD_MB
    )
}

pub fn status() -> ToolsStatus {
    let installed = ytdlp_path().is_file() && deno_path().is_file();
    let (version, _, bytes) = installed_ytdlp();
    let message = status_message(installed.then_some(version.as_str()));
    ToolsStatus {
        installed,
        ytdlp_version: version,
        deno_version: DENO_VERSION.into(),
        ytdlp_bytes: bytes,
        deno_bytes: DENO_SIZE,
        folder: tools_dir().to_string_lossy().to_string(),
        message,
    }
}

/// The version, hash and size the app recorded for the yt-dlp it installed;
/// the pinned values only while no record exists. C6 line 4: every run is
/// checked against this record, not against a value baked into the build.
fn installed_ytdlp() -> (String, String, u64) {
    if let Ok(text) = std::fs::read_to_string(versions_file()) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            let record = value.get("ytdlp");
            let version = record
                .and_then(|v| v.get("version"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let sha = record
                .and_then(|v| v.get("sha256"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let bytes = record
                .and_then(|v| v.get("bytes"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if valid_version(version) && sha.len() == 64 && bytes > 0 {
                return (version.to_string(), sha.to_ascii_lowercase(), bytes);
            }
        }
    }
    (YTDLP_VERSION.to_string(), YTDLP_SHA.to_string(), YTDLP_SIZE)
}

fn sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>())
}

fn verified(path: &Path, size: u64, sha: &str) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("{} is missing", path.display()))?;
    if meta.len() != size {
        return Err(format!("{} is {} bytes, expected {size}", path.display(), meta.len()));
    }
    let got = sha256(path)?;
    if !got.eq_ignore_ascii_case(sha) {
        return Err(format!("{} does not match its SHA-256 (got {got})", path.display()));
    }
    Ok(())
}

/// Both downloads are checked before either is started.
pub fn verify_tools() -> Result<(), String> {
    let (_, sha, size) = installed_ytdlp();
    verified(&ytdlp_path(), size, &sha)?;
    verified(&deno_path(), DENO_EXE_SIZE, DENO_EXE_SHA)
}

pub const NOT_READY: &str = "The link helper is not ready yet. Try again in a moment.";

/// One question and one download at a time, over all windows of the player:
/// two would write the same temporary file. Nobody else can open the file
/// while this handle lives, and Windows removes it with the handle, also
/// after a crash.
fn tools_lock() -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options.share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    options
        .open(paths::ensure_data_dir().join("link-helper.lock"))
        .map_err(|error| {
            paths::log(&format!("link helper: another download is busy ({error})"));
            NOT_READY.to_string()
        })
}

fn download(url: &str, target: &Path, expected_size: u64, expected_sha: &str) -> Result<(), String> {
    let tmp = target.with_extension("download");
    let _ = std::fs::remove_file(&tmp);
    let client = reqwest::blocking::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|e| {
            paths::log_web("link helper", e);
            "The link helper could not be downloaded. Check the connection."
        })?;
    if !response.status().is_success() {
        return Err(format!("The download server answered {}.", response.status()));
    }
    {
        let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        std::io::copy(&mut response, &mut file).map_err(|e| {
            paths::log(&format!("link helper: {e}"));
            "The download stopped too early. Check the connection and the free disk space."
        })?;
        file.flush().map_err(|e| e.to_string())?;
    }
    let size = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len();
    if size != expected_size {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("The download is {size} bytes, expected {expected_size}."));
    }
    let got = sha256(&tmp)?;
    if !got.eq_ignore_ascii_case(expected_sha) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("The download's SHA-256 is {got}, not the pinned one."));
    }
    std::fs::rename(&tmp, target).map_err(|e| e.to_string())
}

fn extract_deno(zip_path: &Path, target: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("The Deno archive could not be read: {e}"))?;
    let mut entry = archive
        .by_name("deno.exe")
        .map_err(|_| "The Deno archive holds no deno.exe.".to_string())?;
    // `status` counts the helper as installed once deno.exe is there, so it
    // may only appear complete.
    let tmp = target.with_extension("unpacking");
    let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    drop(entry);
    std::fs::rename(&tmp, target).map_err(|e| e.to_string())
}

pub fn install(confirm: bool) -> Result<ToolsStatus, String> {
    let dir = tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    if status().installed {
        verify_tools()?;
        return Ok(status());
    }
    if !confirm {
        return Err("The link helper is not installed yet.".into());
    }
    paths::log(&format!("ytdlp: installing {YTDLP_VERSION} and Deno {DENO_VERSION}"));
    download(YTDLP_URL, &ytdlp_path(), YTDLP_SIZE, YTDLP_SHA)?;
    let zip_path = dir.join("deno.zip");
    download(DENO_URL, &zip_path, DENO_SIZE, DENO_SHA)?;
    extract_deno(&zip_path, &deno_path())?;
    let _ = std::fs::remove_file(&zip_path);
    verify_tools()?;
    write_record(YTDLP_VERSION, YTDLP_SHA, YTDLP_SIZE)?;
    paths::log("ytdlp: both programs are installed and their SHA-256 values match");
    Ok(status())
}

fn write_record(version: &str, sha: &str, bytes: u64) -> Result<(), String> {
    let record = serde_json::json!({
        "ytdlp": {
            "version": version,
            "sha256": sha,
            "bytes": bytes,
            "url": format!("{YTDLP_RELEASE_DOWNLOAD}{version}/yt-dlp.exe")
        },
        "deno": {
            "version": DENO_VERSION,
            "sha256": DENO_SHA,
            "bytes": DENO_SIZE,
            "url": DENO_URL
        },
        "installed": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    });
    let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
    paths::write_atomic(&versions_file(), &text).map_err(|e| format!("Could not record the installed version: {e}"))
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub installed: String,
    pub latest: String,
    pub size: u64,
    pub newer: bool,
    pub updated: bool,
    pub message: String,
}

pub fn valid_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text.split('.').count() >= 2
        && text.split('.').all(|part| {
            !part.is_empty() && part.len() <= 4 && part.chars().all(|c| c.is_ascii_digit())
        })
}

/// Compare date versions field by field; a shorter version is older.
pub fn version_newer(latest: &str, installed: &str) -> bool {
    let parse = |text: &str| -> Vec<u64> {
        text.split('.')
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    parse(latest) > parse(installed)
}

/// Reduce GitHub's answer to the fixed fields the app shows. Never trusts a
/// download address from the text: the URL is built from the version.
pub fn parse_release(text: &str, installed: &str) -> Result<UpdateInfo, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "GitHub's answer could not be read.".to_string())?;
    let tag = value.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    if !valid_version(tag) {
        return Err("The newest release has no date version.".into());
    }
    let mut size = 0u64;
    let mut found = false;
    if let Some(assets) = value.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            if asset.get("name").and_then(|v| v.as_str()) == Some("yt-dlp.exe") {
                size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                found = true;
            }
        }
    }
    if !found || size == 0 || size > EXE_LIMIT {
        return Err("The newest release has no usable yt-dlp.exe.".into());
    }
    let newer = version_newer(tag, installed);
    Ok(UpdateInfo {
        installed: installed.to_string(),
        latest: tag.to_string(),
        size,
        newer,
        updated: false,
        message: if newer {
            format!(
                "yt-dlp {tag} is available: {} MB, from github.com/yt-dlp/yt-dlp.",
                size / 1_000_000
            )
        } else {
            format!("yt-dlp {installed} is the newest version.")
        },
    })
}

pub fn check_update() -> Result<UpdateInfo, String> {
    let installed = installed_ytdlp().0;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let text = fetch_text_capped(&client, YTDLP_API_LATEST, API_LIMIT)?;
    parse_release(&text, &installed)
}

fn fetch_text_capped(
    client: &reqwest::blocking::Client,
    url: &str,
    limit: u64,
) -> Result<String, String> {
    let response = client
        .get(url)
        .send()
        .map_err(|e| {
            paths::log_web("link helper", e);
            "The link helper's server could not be reached. Check the connection."
        })?;
    if !response.status().is_success() {
        return Err(format!("The server answered {}.", response.status()));
    }
    if let Some(length) = response.content_length() {
        if length > limit {
            return Err("The answer is larger than this check allows.".into());
        }
    }
    use std::io::Read;
    let mut text = String::new();
    response
        .take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|e| {
            paths::log(&format!("link helper: {e}"));
            "The link helper's server could not be reached. Check the connection."
        })?;
    if text.len() as u64 > limit {
        return Err("The answer is larger than this check allows.".into());
    }
    Ok(text)
}

fn download_capped(
    client: &reqwest::blocking::Client,
    url: &str,
    target: &Path,
    limit: u64,
) -> Result<u64, String> {
    let _ = std::fs::remove_file(target);
    let response = client
        .get(url)
        .send()
        .map_err(|e| {
            paths::log_web("link helper", e);
            "The link helper could not be downloaded. Check the connection."
        })?;
    if !response.status().is_success() {
        return Err(format!("The download server answered {}.", response.status()));
    }
    if let Some(length) = response.content_length() {
        if length > limit {
            return Err("The download is larger than this check allows.".into());
        }
    }
    use std::io::{Read, Write};
    let mut file = std::fs::File::create(target).map_err(|e| e.to_string())?;
    let mut reader = response.take(limit + 1);
    std::io::copy(&mut reader, &mut file).map_err(|e| {
            paths::log(&format!("link helper: {e}"));
            "The download stopped too early. Check the connection and the free disk space."
        })?;
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    let size = std::fs::metadata(target).map_err(|e| e.to_string())?.len();
    if size > limit {
        let _ = std::fs::remove_file(target);
        return Err("The download is larger than this check allows.".into());
    }
    Ok(size)
}

/// The release's `SHA2-256SUMS` names the file; take only a 64-hex digest.
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        if file == name
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Install a newer release, checking it against the release's own checksum
/// list before the old file is replaced. The old file stays until the new one
/// has passed and the recorded version verifies.
pub fn update_from(info: &UpdateInfo) -> Result<ToolsStatus, String> {
    if !info.newer {
        return Err(format!("yt-dlp {} is already the newest version.", info.installed));
    }
    let (installed, _, _) = installed_ytdlp();
    if !version_newer(&info.latest, &installed) {
        return Err(format!("yt-dlp {installed} is already the newest version."));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let base = format!("{YTDLP_RELEASE_DOWNLOAD}{}/", info.latest);
    let sums = fetch_text_capped(&client, &format!("{base}SHA2-256SUMS"), SUMS_LIMIT)?;
    let sha = checksum_for(&sums, "yt-dlp.exe")
        .ok_or("That release publishes no checksum for yt-dlp.exe.")?;
    let dir = tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let current = ytdlp_path();
    let tmp = dir.join("yt-dlp.new.exe");
    let old = dir.join("yt-dlp.old.exe");
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&old);
    let size = download_capped(&client, &format!("{base}yt-dlp.exe"), &tmp, EXE_LIMIT)?;
    if size != info.size {
        let _ = std::fs::remove_file(&tmp);
        return Err("The download's size does not match the release.".into());
    }
    let got = sha256(&tmp)?;
    if !got.eq_ignore_ascii_case(&sha) {
        let _ = std::fs::remove_file(&tmp);
        return Err("The download does not match the release's SHA-256.".into());
    }
    let previous_record = std::fs::read_to_string(versions_file()).ok();
    std::fs::rename(&current, &old).map_err(|e| format!("Could not set the old yt-dlp aside: {e}"))?;
    if let Err(error) = std::fs::rename(&tmp, &current) {
        let _ = std::fs::rename(&old, &current);
        return Err(format!("Could not put the new yt-dlp in place: {error}"));
    }
    if let Err(error) = write_record(&info.latest, &sha, size) {
        let _ = std::fs::remove_file(&current);
        let _ = std::fs::rename(&old, &current);
        return Err(error);
    }
    if let Err(error) = verify_tools() {
        let _ = std::fs::remove_file(&current);
        let _ = std::fs::rename(&old, &current);
        match previous_record {
            Some(text) => {
                let _ = paths::write_atomic(&versions_file(), &text);
            }
            None => {
                let _ = std::fs::remove_file(versions_file());
            }
        }
        return Err(format!("The new yt-dlp did not verify: {error}"));
    }
    let _ = std::fs::remove_file(&old);
    paths::log(&format!(
        "ytdlp: updated to {0} ({1} bytes, SHA-256 {2})",
        info.latest, size, sha
    ));
    Ok(status())
}

/// The fixed argument list. The URL is always last, after `--`.
pub fn helper_args(url: &str, playlist: bool) -> Result<Vec<String>, String> {
    let text = url.trim();
    if text
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == '\\' || c.is_control())
    {
        return Err("That address holds characters a link may not hold.".into());
    }
    let parsed = url::Url::parse(text).map_err(|_| "That is not a link.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("The link helper only accepts http or https links.".into());
    }
    let mut args: Vec<String> = vec![
        "--ignore-config".into(),
        "--no-warnings".into(),
        "--no-download".into(),
        "--socket-timeout".into(),
        "15".into(),
        "--js-runtimes".into(),
        format!("deno:{}", deno_path().to_string_lossy()),
        "--cache-dir".into(),
        paths::ensure_data_dir().join("yt-dlp-cache").to_string_lossy().to_string(),
        "--no-plugin-dirs".into(),
    ];
    if playlist {
        args.push("--flat-playlist".into());
        args.push("--playlist-end".into());
        args.push("201".into());
    } else {
        args.push("--no-playlist".into());
    }
    args.push("-J".into());
    args.push("--".into());
    args.push(parsed.to_string());
    Ok(args)
}

/// H9: the helper's reason as one plain line: no `ERROR: [site] id:` prefix,
/// at most 200 characters. Text, never markup.
fn one_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("ERROR:"))
        .or_else(|| text.lines().find(|line| !line.trim().is_empty()))
        .unwrap_or("The link helper gave no reason.")
        .trim();
    strip_helper_prefix(line).chars().take(200).collect()
}

/// `ERROR: [youtube] 00000000000: This video is unavailable` → the reason only.
fn strip_helper_prefix(line: &str) -> &str {
    let Some(rest) = line.strip_prefix("ERROR:") else {
        return line;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix('[') else {
        return line;
    };
    let Some(close) = rest.find(']') else {
        return line;
    };
    let after = rest[close + 1..].trim_start();
    // `[youtube] <video id>: reason` — the id sits between the site and the
    // colon; it is never part of the message.
    if let Some(colon) = after.find(':') {
        let reason = after[colon + 1..].trim_start();
        if !reason.is_empty() {
            return reason;
        }
    }
    line
}

/// C3: the time limit ends the whole process tree. yt-dlp.exe is a one-file
/// program that starts a second copy of itself, and that one starts Deno;
/// killing only the first leaves them holding the output pipe. A Windows job
/// object kills every process of the tree, and its pipes close at once.
#[cfg(windows)]
struct ProcessTree {
    job: Option<windows::Win32::Foundation::HANDLE>,
    pid: u32,
}

#[cfg(windows)]
impl ProcessTree {
    fn attach(child: &std::process::Child) -> Self {
        use std::os::windows::io::AsRawHandle;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            if let Ok(job) = CreateJobObjectW(None, PCWSTR::null()) {
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .is_ok();
                let assigned = set
                    && AssignProcessToJobObject(
                        job,
                        HANDLE(child.as_raw_handle() as *mut std::ffi::c_void),
                    )
                    .is_ok();
                if assigned {
                    return Self {
                        job: Some(job),
                        pid: child.id(),
                    };
                }
                let _ = CloseHandle(job);
            }
            Self {
                job: None,
                pid: child.id(),
            }
        }
    }

    fn kill(&self) {
        use std::os::windows::process::CommandExt;
        if let Some(job) = self.job {
            let _ = unsafe {
                windows::Win32::System::JobObjects::TerminateJobObject(job, 1)
            };
        } else {
            let pid = self.pid.to_string();
            // E3.1: ask Windows where its own system folder is; a bare
            // "taskkill" would let PATH decide which program runs.
            let exe = system_taskkill();
            let _ = std::process::Command::new(&exe)
                .args(["/PID", &pid, "/T", "/F"])
                .creation_flags(0x0800_0000)
                .status();
        }
    }
}

/// `<Windows system folder>\taskkill.exe`.
#[cfg(windows)]
fn system_taskkill() -> PathBuf {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let needed = unsafe { GetSystemDirectoryW(None) } as usize;
    if needed > 0 {
        let mut buffer = vec![0u16; needed];
        let written = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
        if written > 0 && written < buffer.len() {
            let folder = String::from_utf16_lossy(&buffer[..written]);
            return PathBuf::from(folder).join("taskkill.exe");
        }
    }
    // A failed call must not fall back to PATH. Windows always names this
    // folder; if it cannot, the system drive's system folder is still a full
    // path and never a program someone put on PATH.
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
        .join("taskkill.exe")
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        if let Some(job) = self.job {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(job) };
        }
    }
}

fn run_helper(url: &str, playlist: bool) -> Result<String, String> {
    verify_tools()?;
    let args = helper_args(url, playlist)?;
    let (status, out, err) = run_process_tree(&ytdlp_path(), &args, PLAY_HELPER_TIMEOUT)?;
    if !status.success() {
        let reason = one_line(&err);
        paths::log(&format!("ytdlp: playback helper failed ({status})"));
        return Err(reason);
    }
    Ok(out)
}

const HELPER_ANSWER_CAP: usize = 32 * 1024 * 1024;

/// Keep at most `limit` bytes of helper text, cutting on a character boundary
/// (F7). Used by the bounded pipe reader so neither stream can grow memory
/// without limit.
fn cap_text(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Read a helper pipe with a hard memory cap: keep at most `cap` bytes, then
/// keep reading and discarding to EOF so a full pipe cannot deadlock the wait.
/// Returns the kept text and whether more bytes were seen (F7, CR-N10).
fn read_bounded<R: std::io::Read>(mut reader: R, cap: usize) -> (String, bool) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut scratch = [0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let read = match reader.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        total = total.saturating_add(read);
        if buffer.len() < cap {
            let take = (cap - buffer.len()).min(read);
            buffer.extend_from_slice(&scratch[..take]);
        }
    }
    (cap_text(&String::from_utf8_lossy(&buffer), cap), total > cap)
}

/// Read at most `HELPER_ANSWER_CAP` bytes and set `overflow` when the helper's
/// answer was larger than the cap (CR-N10).
fn read_capped<R: std::io::Read>(
    reader: R,
    overflow: &std::sync::atomic::AtomicBool,
) -> String {
    let (text, over) = read_bounded(reader, HELPER_ANSWER_CAP);
    if over {
        overflow.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    text
}

/// Run a fixed program with a time limit; at the limit the whole tree ends and
/// the call returns. Output is read on two threads so a full pipe cannot
/// deadlock the wait.
fn run_process_tree(
    exe: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<(std::process::ExitStatus, String, String), String> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(exe);
    command.args(args);
    // Deno would keep its cache, with a copy of itself, in %LOCALAPPDATA%\deno.
    // That folder can belong to a Deno of the user, so the uninstaller leaves
    // it alone; the data folder goes with the player.
    command.env("DENO_DIR", paths::ensure_data_dir().join("deno"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("The link helper could not start: {e}"))?;
    #[cfg(windows)]
    let tree = ProcessTree::attach(&child);
    let stdout = child.stdout.take().ok_or("No helper output.")?;
    let stderr = child.stderr.take().ok_or("No helper error output.")?;
    let overflow = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let out_overflow = overflow.clone();
    let out_reader = std::thread::spawn(move || read_capped(stdout, &out_overflow));
    let err_reader = std::thread::spawn(move || read_bounded(stderr, HELPER_ANSWER_CAP).0);
    let started = Instant::now();
    let status = loop {
        if overflow.load(std::sync::atomic::Ordering::SeqCst) {
            #[cfg(windows)]
            tree.kill();
            #[cfg(not(windows))]
            {
                let _ = child.kill();
            }
            let _ = child.wait();
            let _ = out_reader.join();
            let _ = err_reader.join();
            return Err("The link helper's answer was larger than 32 MB; the run was stopped.".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > timeout {
            #[cfg(windows)]
            tree.kill();
            #[cfg(not(windows))]
            {
                let _ = child.kill();
            }
            let _ = child.wait();
            let _ = out_reader.join();
            let _ = err_reader.join();
            return Err("The link helper took too long and was stopped.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let out = out_reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    if out.len() > HELPER_ANSWER_CAP {
        return Err("The link helper's answer was larger than 32 MB; the run was stopped.".into());
    }
    Ok((status, out, err))
}

fn text(value: &serde_json::Value, key: &str) -> String {
    // E3.2: a title is page text and can carry control characters. A NUL in
    // the options string would cut it at that byte (Windows command-line
    // strings end there); CR/LF and the rest are just wrong in a media title.
    // `chars().take(300)` alone kept them.
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect()
}

fn headers(value: &serde_json::Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(map) = value.get("http_headers").and_then(|v| v.as_object()) {
        for (name, value) in map.iter().take(12) {
            if let Some(text) = value.as_str() {
                let name = name.trim();
                let text = text.trim();
                if !name.is_empty()
                    && name.len() <= 80
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
                    && !text.is_empty()
                    && text.len() <= 500
                    && !text.contains(['\r', '\n', '\0'])
                {
                    out.push((name.to_string(), text.to_string()));
                }
            }
        }
    }
    out
}

/// Only the fields the player uses; a hostile answer cannot reach mpv.
pub fn parse_video(page_url: &str, value: &serde_json::Value) -> Result<JobPreview, String> {
    let title = text(value, "title");
    if title.is_empty() {
        return Err("The link helper did not name a video.".into());
    }
    let channel = {
        let channel = text(value, "channel");
        if channel.is_empty() { text(value, "uploader") } else { channel }
    };
    let duration = value.get("duration").and_then(|v| v.as_f64());
    let is_live = value.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut chapters = Vec::new();
    if let Some(list) = value.get("chapters").and_then(|v| v.as_array()) {
        for chapter in list.iter().take(500) {
            let Some(start) = chapter.get("start_time").and_then(|v| v.as_f64()) else {
                continue;
            };
            chapters.push(Chapter {
                start,
                title: text(chapter, "title"),
            });
        }
    }

    let mut formats: Vec<StreamFormat> = Vec::new();
    let mut heights: Vec<u32> = Vec::new();
    let entries = value.get("formats").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    // C4: a video with dubbed tracks has several audio streams at the same
    // bitrate. yt-dlp marks the original/default one in `language_preference`
    // (higher is better); the bitrate only breaks a tie.
    let audio = entries
        .iter()
        .filter(|f| f.get("vcodec").and_then(|v| v.as_str()) == Some("none"))
        .filter_map(|f| {
            let url = f.get("url").and_then(|v| v.as_str())?;
            if !url.starts_with("https://") || url.contains('\u{0}') {
                return None;
            }
            let abr = f.get("abr").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let preference = f
                .get("language_preference")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            Some((preference, abr, url.to_string(), ready_at(f)))
        })
        .max_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    a.1.partial_cmp(&b.1)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        });
    for format in &entries {
        let vcodec = format.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
        if vcodec == "none" {
            continue;
        }
        let Some(url) = format.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        if !url.starts_with("https://") || url.contains('\u{0}') {
            continue;
        }
        let height = format.get("height").and_then(|v| v.as_u64()).map(|h| h as u32);
        if let Some(height) = height {
            if !heights.contains(&height) {
                heights.push(height);
            }
        }
        let has_audio = format
            .get("acodec")
            .and_then(|v| v.as_str())
            .map(|codec| codec != "none")
            .unwrap_or(false);
        let audio = if has_audio { None } else { audio.as_ref() };
        formats.push(StreamFormat {
            height,
            video: url.to_string(),
            audio: audio.map(|a| a.2.clone()),
            headers: headers(format),
            ready_at: ready_at(format).max(audio.map_or(0, |a| a.3)),
        });
    }
    if formats.is_empty() {
        return Err("The link helper found no playable video stream.".into());
    }
    heights.sort_unstable_by(|a, b| b.cmp(a));
    let job = Job {
        title: title.clone(),
        formats,
        is_live,
        source: page_url.to_string(),
    };
    let id = crate::streams::store(job);
    Ok(JobPreview {
        job: id,
        title,
        channel,
        duration,
        chapters: chapters
            .into_iter()
            .map(|c| ChapterPreview { start: c.start, title: c.title })
            .collect(),
        heights,
        is_live,
    })
}

pub fn parse_playlist(value: &serde_json::Value) -> Result<PlaylistPreview, String> {
    let title = text(value, "title");
    let entries = value.get("entries").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for entry in entries.iter().take(201) {
        let url = entry
            .get("webpage_url")
            .and_then(|v| v.as_str())
            .or_else(|| entry.get("url").and_then(|v| v.as_str()))
            .unwrap_or("");
        let url = if url.starts_with("http://") || url.starts_with("https://") {
            url.to_string()
        } else if let Some(id) = entry.get("id").and_then(|v| v.as_str()) {
            // CR-N16: a video id is exactly 11 characters of the URL alphabet.
            // An id with a space or a NUL must never become an address.
            if id.len() != 11
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                continue;
            }
            format!("https://www.youtube.com/watch?v={id}")
        } else {
            continue;
        };
        let name = text(entry, "title");
        out.push(PlaylistEntry {
            title: if name.is_empty() { url.clone() } else { name },
            url,
        });
    }
    // CR-N16: "truncated" means the answer held more entries than were kept,
    // also when skipped entries brought the count under the kept limit.
    let truncated = entries.len() > out.len().min(200);
    out.truncate(200);
    if out.is_empty() {
        return Err("That playlist has no playable entries.".into());
    }
    Ok(PlaylistPreview {
        title,
        entries: out,
        truncated,
    })
}

/// The page's load of a link-helper result. Rust picks the format and builds
/// the per-file options; a stream address never comes back from the page.
/// mpv's `loadfile` takes ONE options argument: a list joined with `,`.
pub fn play_args(job: &Job, height: Option<u32>, start: Option<f64>) -> Result<Vec<serde_json::Value>, String> {
    let format = crate::streams::choose(job, height).ok_or("The video has no playable format.")?;
    let mut options: Vec<String> = Vec::new();
    // The stream URL gives mpv no name; the media box and the player's title
    // must show the video's own title, never the address.
    if !job.title.is_empty() {
        options.push(format!("force-media-title={}", quoted(&job.title)));
    }
    // G5: a live YouTube stream has a separate HLS manifest per track. An
    // `audio-file` option for that manifest keeps mpv from ever starting the
    // video (tested: the video URL alone plays at once; with the option the
    // engine stays idle at position 0). For a live job the audio is added by
    // `yt_play` after the video has started.
    if !job.is_live {
        if let Some(audio) = format.audio.as_deref() {
            options.push(format!("audio-file={}", quoted(audio)));
        }
    }
    // C2: `http-header-fields` is a list split at `,`; yt-dlp's User-Agent
    // holds `(KHTML, like Gecko)` and Accept holds several commas. The
    // `-append` form takes one whole item, and the length-quoted form keeps
    // its commas out of the outer option list.
    // A live stream's HLS manifest and segments need no per-file headers; the
    // signed address carries its own authorisation. (Adding them kept the
    // live demuxer at position 0 in the G5 run.)
    if !job.is_live {
        for (name, value) in &format.headers {
            options.push(format!(
                "http-header-fields-append={}",
                quoted(&format!("{name}: {value}"))
            ));
        }
    }
    if let Some(seconds) = start {
        if seconds.is_finite() && seconds >= 0.0 {
            options.push(format!("start=+{seconds:.3}"));
        }
    }
    let mut args = vec![
        serde_json::Value::String(format.video.clone()),
        serde_json::Value::String("replace".into()),
        serde_json::Value::from(-1),
    ];
    if !options.is_empty() {
        args.push(serde_json::Value::String(options.join(",")));
    }
    Ok(args)
}

/// mpv's length-quoted form: `%n%text`, so `,` and `=` stay in the value.
fn quoted(text: &str) -> String {
    format!("%{}%{}", text.len(), text)
}

pub fn resolve(url: &str, playlist: bool) -> Result<serde_json::Value, String> {
    let out = run_helper(url, playlist)?;
    let value: serde_json::Value =
        serde_json::from_str(&out).map_err(|_| "The link helper's answer could not be read.".to_string())?;
    if playlist || value.get("_type").and_then(|v| v.as_str()) == Some("playlist") {
        let preview = parse_playlist(&value)?;
        return Ok(serde_json::json!({ "kind": "playlist", "playlist": preview }));
    }
    let page = value
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .unwrap_or(url);
    let preview = parse_video(page, &value)?;
    Ok(serde_json::json!({ "kind": "video", "video": preview }))
}

#[tauri::command]
pub fn yt_tools_status() -> ToolsStatus {
    status()
}

/// The owner's click is the dialog's OK button. No download starts without it.
#[tauri::command]
pub async fn yt_install(app: AppHandle) -> Result<ToolsStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _only_one = tools_lock()?;
        if status().installed {
            verify_tools()?;
            return Ok(status());
        }
        let accepted = app
            .dialog()
            .message(status_message(None))
            .title("Download the link helper?")
            .buttons(MessageDialogButtons::OkCancel)
            .blocking_show();
        if !accepted {
            return Err("The download was not started.".into());
        }
        let _ = app.emit_to("main", "goose:link-helper-download", DOWNLOAD_MB);
        install(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn yt_update(app: AppHandle) -> Result<UpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _only_one = tools_lock()?;
        let info = check_update()?;
        if !info.newer {
            return Ok(info);
        }
        let accepted = app
            .dialog()
            .message(format!(
                "The link helper is yt-dlp {}.\n\nThe newest release is yt-dlp {} ({} MB), from github.com/yt-dlp/yt-dlp. It replaces the old file only after its SHA-256 matches the release's own list.\n\nDownload it now?",
                info.installed,
                info.latest,
                info.size / 1_000_000
            ))
            .title("Update the link helper?")
            .buttons(MessageDialogButtons::OkCancel)
            .blocking_show();
        if !accepted {
            return Err("The update was not started.".into());
        }
        let status = update_from(&info)?;
        let mut done = info;
        done.updated = true;
        done.message = format!(
            "yt-dlp {} is installed ({} MB).",
            done.latest,
            status.ytdlp_bytes / 1_000_000
        );
        Ok(done)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn yt_resolve(url: String, playlist: bool) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || resolve(&url, playlist))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn yt_play(
    app: AppHandle,
    job: String,
    height: Option<u32>,
    start: Option<f64>,
    session: Option<u64>,
    attempt: u64,
) -> Result<crate::completion::Outcome, String> {
    use tauri_plugin_libmpv::MpvExt;
    use crate::completion::{Outcome, Status, publish};
    let token = LOADS.note();
    let work = crate::streams::get(&job).ok_or("That video's links have expired; open it again.")?;
    // G5: a live job's audio is a second live manifest. It is added after the
    // video has started, never as a load option (see `play_args`).
    let chosen = crate::streams::choose(&work, height);
    let ready_at = chosen.as_ref().map_or(0, |format| format.ready_at);
    let live_audio = if work.is_live { chosen.and_then(|format| format.audio) } else { None };
    let args = play_args(&work, height, start)?;
    // H8.1: this load owns the engine until another load raises the token.

    let waiting = app.clone();
    let current = tauri::async_runtime::spawn_blocking(move || {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let until = Instant::now() + ready_wait(ready_at, now);
        if Instant::now() < until {
            let Some(stop) = LOADS.commit(token, || crate::stop_playback(&waiting)) else {
                return Ok::<_, String>(false);
            };
            stop?;
        }
        while LOADS.current(token) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(LOADS.current(token))
    })
    .await
    .map_err(|e| e.to_string())??;
    if !current {
        return Ok(Outcome::Status(Status::Skipped));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(load) = LOADS.commit(token, || {
            let state = app.state::<std::sync::Mutex<crate::resume::ResumeStore>>();
            crate::disk::finish();
            crate::engine::lock(&state).begin_session_for(&work.source, session);
            crate::load_playback(&app, &args, token, session, attempt)
        }) else { return Ok(Outcome::Status(Status::Skipped)) };
        let owner = load?;
        if let Some(audio) = live_audio {
            std::thread::sleep(std::time::Duration::from_millis(3000));
            if !LOADS.current(token) {
                crate::paths::log("ytdlp: live audio skipped: another file was loaded");
                return Ok(Outcome::Status(Status::Skipped));
            }
            // The video must have started as well: a live load that is still
            // idle gets no audio track (the next load would own it).
            let mut started = false;
            for _ in 0..20 {
                if !LOADS.current(token) {
                    break;
                }
                let position = app
                    .mpv()
                    .get_property("time-pos".into(), "double".into(), "main".into())
                    .ok()
                    .and_then(|value| value.as_f64());
                if position.map(|seconds| seconds > 0.0).unwrap_or(false) {
                    started = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            if !started || !LOADS.current(token) {
                crate::paths::log(
                    "ytdlp: live audio skipped: the video is no longer the loaded file or has not started",
                );
                return Ok(publish(token, owner));
            }
            let audio_arg = vec![serde_json::json!(audio), serde_json::json!("select")];
            let Some(result) = LOADS.commit(token, || app.mpv().command("audio-add", &audio_arg, "main")) else {
                return Ok(Outcome::Status(Status::Skipped));
            };
            match result {
                Ok(_) => crate::paths::log("ytdlp: live stream audio track added after the video"),
                Err(_) => crate::paths::log("ytdlp: live stream audio track was not added"),
            }
        }
        Ok(publish(token, owner))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deno_archive_copies_only_the_named_entry() {
        let dir = std::env::temp_dir().join(format!("gp-deno-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("deno.zip");
        let target = dir.join("output.bin");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("readme.txt", options).unwrap();
        writer.write_all(b"ignored").unwrap();
        writer.start_file("deno.exe", options).unwrap();
        writer.write_all(b"synthetic helper contents").unwrap();
        drop(writer.finish().unwrap());

        extract_deno(&archive, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"synthetic helper contents");
        assert!(!dir.join("readme.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn helper_text_is_capped_without_splitting_a_character() {
        assert_eq!(cap_text("short", 10), "short");
        assert_eq!(cap_text("abcdef", 3), "abc");
        assert_eq!(cap_text("aé", 2), "a", "a multi-byte character is not split");
        assert_eq!(cap_text("éa", 2), "é");
    }

    #[test]
    fn a_bounded_reader_keeps_only_the_cap_but_drains_the_pipe() {
        let input = vec![b'x'; HELPER_ANSWER_CAP + 5000];
        let (kept, over) = read_bounded(std::io::Cursor::new(&input), HELPER_ANSWER_CAP);
        assert!(over);
        assert_eq!(kept.len(), HELPER_ANSWER_CAP);
        // A short reader that ends early must stay under the cap.
        let (kept, over) = read_bounded(std::io::Cursor::new(vec![b'a'; 5]), HELPER_ANSWER_CAP);
        assert_eq!(kept, "aaaaa");
        assert!(!over);
    }

    #[test]
    fn the_fixed_arguments_never_include_a_cookie_or_the_path() {
        let args = helper_args("https://www.youtube.com/watch?v=x", false).unwrap();
        assert!(args.contains(&"--ignore-config".to_string()));
        assert!(args.contains(&"--no-download".to_string()));
        assert!(args.contains(&"--no-playlist".to_string()));
        assert!(args.iter().any(|a| a.starts_with("deno:")));
        assert_eq!(args.last().unwrap(), "https://www.youtube.com/watch?v=x");
        // F11/G3: the next-to-last argument is always the `--` separator, so a
        // hostile address can never become an option.
        assert_eq!(
            args.get(args.len() - 2).map(String::as_str),
            Some("--"),
            "the helper call must keep its -- before the address"
        );
        for forbidden in ["--cookies", "--cookies-from-browser", "--netrc", "--exec", "--username", "--password"] {
            assert!(!args.iter().any(|a| a == forbidden), "{forbidden}");
        }
    }

    #[test]
    fn a_helper_reason_loses_its_prefix_and_stays_short() {
        assert_eq!(
            one_line("ERROR: [youtube] 00000000000: This video is unavailable\n"),
            "This video is unavailable"
        );
        assert_eq!(
            one_line("ERROR: [youtube] abc: Sign in to confirm you are not a bot"),
            "Sign in to confirm you are not a bot"
        );
        assert_eq!(one_line("ERROR: Unable to extract player response"), "ERROR: Unable to extract player response");
        let long = format!("ERROR: [youtube] x: {}", "a".repeat(500));
        assert_eq!(one_line(&long).chars().count(), 200);
    }

    #[test]
    fn a_playlist_answer_reports_what_it_dropped() {
        // 250 entries, 200 kept: truncated.
        let mut entries = Vec::new();
        for id in 0..250 {
            entries.push(serde_json::json!({ "id": format!("vid{:08}", id), "title": "t" }));
        }
        let preview = parse_playlist(&serde_json::json!({ "entries": entries })).unwrap();
        assert_eq!(preview.entries.len(), 200);
        assert!(preview.truncated);
        // 10,007 entries, 197 kept because the rest carried no usable id.
        let mut entries = Vec::new();
        for id in 0..10_007 {
            entries.push(serde_json::json!({
                "id": if id < 197 { format!("goodvid{id:04}") } else { "bad id".to_string() },
                "title": "t"
            }));
        }
        let preview = parse_playlist(&serde_json::json!({ "entries": entries })).unwrap();
        assert_eq!(preview.entries.len(), 197);
        assert!(preview.truncated, "a short list from a longer answer is still truncated");
        assert!(preview.entries.iter().all(|e| !e.url.contains(' ')));
        // Exactly the kept count: not truncated.
        let entries: Vec<_> = (0..5)
            .map(|id| serde_json::json!({ "id": format!("goodvid{id:04}") }))
            .collect();
        let preview = parse_playlist(&serde_json::json!({ "entries": entries })).unwrap();
        assert!(!preview.truncated);
    }

    #[test]
    fn a_new_load_invalidates_a_delayed_live_audio_add() {
        let token = LOADS.note();
        assert!(LOADS.current(token));
        let next = LOADS.note();
        assert!(!LOADS.current(token));
        assert!(LOADS.current(next));
    }

    #[test]
    fn hostile_text_is_never_an_option() {
        for bad in [
            "--exec=calc",
            "-J",
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "https://example.com/a b\"c",
        ] {
            assert!(helper_args(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_text_names_the_version_on_this_pc() {
        let text = status_message(Some("2027.01.02"));
        assert!(text.contains("2027.01.02") && !text.contains(YTDLP_VERSION), "{text}");
        assert!(!text.contains("downloaded on your first click"), "{text}");
        let offer = status_message(None);
        assert!(offer.contains(YTDLP_VERSION) && offer.contains("About 66 MB"), "{offer}");
    }

    #[cfg(windows)]
    #[test]
    fn a_second_download_is_refused_while_the_first_runs() {
        let first = tools_lock().expect("the first one starts");
        assert_eq!(tools_lock().unwrap_err(), NOT_READY);
        drop(first);
        assert!(!paths::data_dir().join("link-helper.lock").exists(), "nothing stays behind");
        drop(tools_lock().expect("free again"));
    }

    #[cfg(windows)]
    #[test]
    fn the_helper_keeps_denos_cache_in_the_data_folder() {
        let shell = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
            .join("System32")
            .join("cmd.exe");
        let args = ["/c".to_string(), "echo %DENO_DIR%".to_string()];
        let (_, out, _) = run_process_tree(&shell, &args, Duration::from_secs(20)).expect("cmd runs");
        assert_eq!(Path::new(out.trim()), paths::data_dir().join("deno"));
    }

    #[test]
    fn a_playlist_call_is_flat_and_capped() {
        let args = helper_args("https://www.youtube.com/playlist?list=x", true).unwrap();
        assert!(args.contains(&"--flat-playlist".to_string()));
        assert!(args.contains(&"201".to_string()));
        assert!(!args.contains(&"--no-playlist".to_string()));
    }

    #[test]
    fn the_video_answer_is_reduced_to_what_plays() {        let value = serde_json::json!({
            "title": "A video",
            "channel": "A channel",
            "duration": 120.0,
            "chapters": [{ "start_time": 0.0, "title": "Start" }],
            "formats": [
                { "format_id": "137", "height": 1080, "vcodec": "avc1", "acodec": "none", "url": "https://cdn/v.mp4", "http_headers": { "User-Agent": "x" } },
                { "format_id": "140", "vcodec": "none", "acodec": "mp4a", "url": "https://cdn/a.m4a", "abr": 128 },
                { "format_id": "18", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "url": "https://cdn/m.mp4" },
                { "format_id": "bad", "height": 720, "vcodec": "avc1", "acodec": "none", "url": "http://insecure/x" }
            ]
        });
        let preview = parse_video("https://www.youtube.com/watch?v=x", &value).unwrap();
        assert_eq!(preview.title, "A video");
        assert_eq!(preview.channel, "A channel");
        assert_eq!(preview.heights, vec![1080, 360]);
        let job = crate::streams::get(&preview.job).unwrap();
        let chosen = crate::streams::choose(&job, Some(1080)).unwrap();
        assert_eq!(chosen.audio.as_deref(), Some("https://cdn/a.m4a"));
        assert!(chosen.headers.iter().any(|(name, _)| name == "User-Agent"));
    }

    #[test]
    fn a_load_waits_until_the_site_serves_the_audio() {
        // GP-6, as seen on 2026-12-24: the picture's address works at once, the
        // audio's answers 403 until `available_at`, and mpv plays on silently.
        let value = serde_json::json!({
            "title": "A dubbed video",
            "formats": [
                { "format_id": "140-21", "vcodec": "none", "acodec": "mp4a.40.2", "url": "https://cdn/a.m4a", "abr": 129.5, "language_preference": 10, "available_at": 1016 },
                { "format_id": "18", "height": 360, "vcodec": "avc1", "acodec": "mp4a.40.2", "url": "https://cdn/m.mp4", "available_at": 1005 },
                { "format_id": "270", "height": 1080, "vcodec": "avc1", "acodec": "none", "url": "https://cdn/v.m3u8", "available_at": 999 }
            ]
        });
        let preview = parse_video("https://www.youtube.com/watch?v=x", &value).unwrap();
        let job = crate::streams::get(&preview.job).unwrap();
        let wait = |height, now| ready_wait(crate::streams::choose(&job, Some(height)).unwrap().ready_at, now);
        assert_eq!(wait(1080, 1000), Duration::from_secs(16), "the pair waits for its audio");
        assert_eq!(wait(360, 1000), Duration::from_secs(5), "a combined format waits for itself only");
        assert_eq!(wait(1080, 1016), Duration::ZERO, "a later quality change does not wait");
        assert_eq!(ready_wait(u64::MAX, 1000), READY_WAIT_LIMIT, "a wrong answer cannot block a load");
        assert_eq!(ready_wait(0, 1000), Duration::ZERO, "a site without the field loads at once");
    }

    #[test]
    fn length_quoting_keeps_commas_and_equals() {
        assert_eq!(quoted("a,b=c"), "%5%a,b=c");
    }

    #[test]
    fn a_control_character_never_reaches_the_options() {
        let value = serde_json::json!({ "title": "A\u{0}video\r\nB\u{7}C" });
        assert_eq!(text(&value, "title"), "AvideoBC");
        let job = crate::streams::Job {
            title: text(&value, "title"),
            is_live: false,
            source: String::new(),
            formats: vec![crate::streams::StreamFormat {
                height: Some(360),
                video: "https://cdn/v.mp4".into(),
                audio: Some("https://cdn/a.m4a".into()),
                headers: Vec::new(),
                ready_at: 0,
            }],
        };
        let args = play_args(&job, Some(360), None).unwrap();
        let options = args[3].as_str().unwrap();
        assert!(
            !options.chars().any(char::is_control),
            "the options string holds a control character: {options:?}"
        );
        assert!(options.contains("force-media-title=%8%AvideoBC"), "{options}");
    }

    #[test]
    fn a_dubbed_video_keeps_the_original_audio_track() {
        // Recorded from a real run of the app's own yt-dlp on 2026-12-06 14:31
        // for https://www.youtube.com/watch?v=q6fgVVmdpgY (MrBeast).
        let text = include_str!("../testdata/ytdlp-dubbed-2026-12-06.json");
        let value: serde_json::Value =
            serde_json::from_str(text).expect("the recorded answer parses");
        let preview = parse_video("https://www.youtube.com/watch?v=q6fgVVmdpgY", &value)
            .expect("the recorded answer names a video");
        let job = crate::streams::get(&preview.job).expect("the job is kept");
        let chosen = crate::streams::choose(&job, Some(720)).expect("a format");
        let audio = chosen.audio.expect("the chosen video has an audio part");
        let formats = value
            .get("formats")
            .and_then(|v| v.as_array())
            .expect("the answer has formats");
        let original: Vec<&serde_json::Value> = formats
            .iter()
            .filter(|f| f.get("vcodec").and_then(|v| v.as_str()) == Some("none"))
            .filter(|f| {
                f.get("language_preference").and_then(|v| v.as_f64()) == Some(10.0)
                    && f.get("language").and_then(|v| v.as_str()) == Some("en")
            })
            .collect();
        assert!(!original.is_empty(), "the original English track is in the answer");
        assert!(
            original
                .iter()
                .any(|f| f.get("url").and_then(|v| v.as_str()) == Some(audio.as_str())),
            "the engine must take an English original audio format, not a dub"
        );
        let dubbed = formats
            .iter()
            .filter(|f| f.get("vcodec").and_then(|v| v.as_str()) == Some("none"))
            .filter(|f| f.get("language_preference").and_then(|v| v.as_f64()) == Some(-1.0))
            .count();
        assert!(dubbed > 0, "the fixture holds dubbed tracks to choose against");
    }

    #[test]
    fn taskkill_is_started_by_its_full_system_path() {
        let exe = system_taskkill();
        assert!(exe.is_absolute(), "{exe:?}");
        assert_eq!(exe.file_name().unwrap(), "taskkill.exe");
        assert!(
            exe.is_file(),
            "Windows' own system folder holds taskkill.exe: {exe:?}"
        );
    }

    #[test]
    fn a_link_load_is_four_arguments_at_most() {
        let mut job = crate::streams::Job {
            title: "A video".into(),
            is_live: false,
            source: String::new(),
            formats: vec![crate::streams::StreamFormat {
                height: Some(1080),
                video: "https://cdn/v.mp4".into(),
                audio: Some("https://cdn/a.m4a".into()),
                headers: vec![
                    ("User-Agent".into(), "Mozilla (KHTML, like Gecko)".into()),
                    ("Accept".into(), "text/html,application/xhtml+xml".into()),
                ],
                ready_at: 0,
            }],
        };
        let args = play_args(&job, Some(1080), Some(12.5)).unwrap();
        assert_eq!(args.len(), 4, "mpv takes one options argument: {args:?}");
        let options = args[3].as_str().unwrap();
        assert!(options.starts_with("force-media-title=%7%A video,"), "{options}");
        assert!(options.contains("audio-file=%"), "{options}");
        assert_eq!(
            options.matches("http-header-fields-append=").count(),
            2,
            "one entry per header: {options}"
        );
        assert!(
            options.contains("http-header-fields-append=%39%User-Agent: Mozilla (KHTML, like Gecko)"),
            "{options}"
        );
        assert!(options.ends_with("start=+12.500"), "{options}");
        job.formats[0].headers.clear();
        let plain = play_args(&job, Some(1080), None).unwrap();
        assert_eq!(plain.len(), 4);
        assert!(!plain[3].as_str().unwrap().contains("http-header-fields"));
    }

    #[test]
    fn a_live_stream_loads_its_audio_after_the_video() {
        // G5: the live audio manifest as `audio-file` kept the engine idle at
        // position 0. A live job's load options must not carry it.
        let mut job = crate::streams::Job {
            title: "A live stream".into(),
            is_live: true,
            source: String::new(),
            formats: vec![crate::streams::StreamFormat {
                height: Some(1080),
                video: "https://cdn/live-v.m3u8".into(),
                audio: Some("https://cdn/live-a.m3u8".into()),
                headers: Vec::new(),
                ready_at: 0,
            }],
        };
        let args = play_args(&job, Some(1080), None).unwrap();
        let options = args[3].as_str().unwrap();
        assert!(!options.contains("audio-file"), "a live load never carries audio-file: {options}");
        job.is_live = false;
        let recorded = play_args(&job, Some(1080), None).unwrap();
        assert!(
            recorded[3].as_str().unwrap().contains("audio-file=%"),
            "a recorded video still loads its separate audio track"
        );
    }

    #[test]
    fn a_header_value_with_a_comma_stays_one_header() {
        let value = serde_json::json!({
            "http_headers": {
                "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36",
                "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                "Bad Header": "x",
                "X-Test": "a\r\nInjected: yes"
            }
        });
        let list = headers(&value);
        assert_eq!(list.len(), 2, "only letters, digits and '-' name a header: {list:?}");
        let agent = list
            .iter()
            .find(|(name, _)| name == "User-Agent")
            .expect("the User-Agent header");
        assert!(agent.1.contains("(KHTML, like Gecko)"));
    }

    #[test]
    fn the_time_limit_ends_the_whole_process_tree() {
        let started = Instant::now();
        let result = run_process_tree(
            Path::new("cmd.exe"),
            &[
                "/C".into(),
                "ping -n 30 127.0.0.1 >nul & ping -n 30 127.0.0.1 >nul".into(),
            ],
            Duration::from_millis(700),
        );
        let elapsed = started.elapsed();
        assert!(result.is_err(), "the stand-in must be stopped");
        assert!(
            elapsed < Duration::from_secs(3),
            "the call must return within 2 s after the limit, took {elapsed:?}"
        );
        std::thread::sleep(Duration::from_millis(300));
        let out = std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq PING.EXE", "/NH"])
            .output()
            .expect("tasklist runs");
        let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        assert!(
            !text.contains("ping.exe"),
            "a ping of the stopped tree survived: {text}"
        );
    }

    #[test]
    fn a_recorded_github_answer_gives_the_pinned_release() {
        // Recorded 2026-12-06 13:20 from
        // https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest
        let text = include_str!("../testdata/ytdlp-release-2026-12-06.json");
        let same = parse_release(text, YTDLP_VERSION).expect("the recorded answer parses");
        assert_eq!(same.latest, "2026.12.06");
        assert_eq!(same.size, 23_634_477);
        assert!(!same.newer);
        let older = parse_release(text, "2020.01.01").expect("the recorded answer parses");
        assert!(older.newer);
    }

    #[test]
    fn an_incomplete_github_answer_has_a_read_error() {
        let error = parse_release(r#"{"tag_name":"2026.12.06""#, YTDLP_VERSION).unwrap_err();
        assert_eq!(error, "GitHub's answer could not be read.");
    }

    #[test]
    fn a_tag_that_is_not_a_date_version_is_refused() {
        for text in [
            r#"{"tag_name":"nightly","assets":[{"name":"yt-dlp.exe","size":23634477}]}"#,
            r#"{"tag_name":"2026.12.06-rc1","assets":[{"name":"yt-dlp.exe","size":23634477}]}"#,
            r#"{"tag_name":"","assets":[{"name":"yt-dlp.exe","size":23634477}]}"#,
            r#"{"tag_name":"2026.12.06","assets":[]}"#,
            r#"{"tag_name":"2026.12.06","assets":[{"name":"yt-dlp_linux","size":100}]}"#,
        ] {
            assert!(parse_release(text, "2026.12.06").is_err(), "{text}");
        }
    }

    #[test]
    fn versions_are_compared_field_by_field() {
        assert!(version_newer("2026.12.06", "2026.12.05"));
        assert!(version_newer("2027.01.01", "2026.12.06"));
        assert!(!version_newer("2026.12.06", "2026.12.06"));
        assert!(!version_newer("2026.12.05", "2026.12.06"));
        assert!(!version_newer("2026.12", "2026.12.06"));
        assert!(valid_version("2026.12.06"));
        assert!(!valid_version("2026.12.06-rc1"));
        assert!(!valid_version("v2026.12.06"));
    }

    #[test]
    fn a_wrong_hash_is_not_accepted() {
        let dir = std::env::temp_dir().join(format!("gp-ytdlp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp folder");
        let file = dir.join("x.bin");
        std::fs::write(&file, b"abc").expect("test file");
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verified(&file, 3, good).is_ok());
        assert!(verified(&file, 3, &"0".repeat(64)).is_err());
        assert!(verified(&file, 4, good).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checksums_are_read_from_the_release_list() {
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let sums = format!("{good}  yt-dlp.exe\n{good} *yt-dlp_linux\n");
        assert_eq!(checksum_for(&sums, "yt-dlp.exe").as_deref(), Some(good));
        assert!(checksum_for("not-a-hash  yt-dlp.exe", "yt-dlp.exe").is_none());
        assert!(checksum_for(&sums, "yt-dlp_x86.exe").is_none());
    }
}
