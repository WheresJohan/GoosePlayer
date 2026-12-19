//! F3: find and download subtitles from OpenSubtitles.
//!
//! Only Rust calls the service, only `https://api.opensubtitles.com/api/v1`
//! (or the host the login answer names, when it ends with `.opensubtitles.com`).
//! A test run may use `GOOSEPLAYER_TEST_OS_BASE` (`http://127.0.0.1:<port>`);
//! a protected run ignores it. Every call follows an owner's click.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri_plugin_libmpv::MpvExt;

use crate::paths;
use crate::secrets;

const OFFICIAL_BASE: &str = "https://api.opensubtitles.com/api/v1";
const MAX_BODY: usize = 5 * 1024 * 1024;
const UA: &str = "GoosePlayer 0.1.0";

#[derive(Default)]
struct Session {
    token: Option<String>,
    base: Option<String>,
    last_test: Option<String>,
}

static SESSION: Mutex<Session> = Mutex::new(Session {
    token: None,
    base: None,
    last_test: None,
});

fn test_run() -> bool {
    crate::guard::is_test_run()
}

fn base_url() -> String {
    if test_run() {
        if let Some(base) = std::env::var("GOOSEPLAYER_TEST_OS_BASE").ok() {
            let base = base.trim().trim_end_matches('/').to_string();
            if !base.is_empty() {
                return base;
            }
        }
    }
    OFFICIAL_BASE.to_string()
}

/// A2: reqwest follows redirects by itself (up to 10, any host, http too), and
/// on a cross-host hop it keeps a custom header such as Api-Key. Every step is
/// decided here instead, and a refused hop stops the chain.
fn client(hop: Hop) -> Result<reqwest::blocking::Client, String> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        let from = attempt
            .previous()
            .last()
            .cloned()
            .unwrap_or_else(|| attempt.url().clone());
        if redirect_allowed(&from, attempt.url(), hop) {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(policy)
        .user_agent(UA)
        .build()
        .map_err(|_| "Could not start the OpenSubtitles request.".to_string())
}

/// What a hop belongs to: an API call or a subtitle download.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hop {
    Api,
    Download,
}

fn is_private_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    // An IPv6 host comes back in brackets; a zone suffix (fe80::1%eth0) is not
    // part of the address's scope test.
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split('%')
        .next()
        .unwrap_or("");
    let Ok(address) = bare.parse::<std::net::IpAddr>() else {
        return false;
    };
    match address {
        std::net::IpAddr::V4(v4) => {
            // 100.64.0.0/10 (shared) and 198.18.0.0/15 (benchmarking) are not
            // covered by the std helpers; both are "not the public Internet".
            let octets = v4.octets();
            let shared = octets[0] == 100 && (64..=127).contains(&octets[1]);
            let benchmarking = octets[0] == 198 && (18..=19).contains(&octets[1]);
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || shared
                || benchmarking
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_private_host(&mapped.to_string());
            }
            let octets = v6.octets();
            let unique_local = octets[0] & 0xfe == 0xfc; // fc00::/7
            let link_local = octets[0] == 0xfe && octets[1] & 0xc0 == 0x80; // fe80::/10
            v6.is_loopback() || v6.is_unspecified() || unique_local || link_local
        }
    }
}

fn is_stand_in(url: &url::Url) -> bool {
    if !test_run() {
        return false;
    }
    let Ok(stand_in) = url::Url::parse(&base_url()) else {
        return false;
    };
    url.host_str() == stand_in.host_str()
        && url.port_or_known_default() == stand_in.port_or_known_default()
}

/// The one address a download may start from: https on a public host, or a
/// test run's stand-in. The first hop is held to the same private-host rule as
/// every redirect after it.
pub fn link_allowed(url: &str) -> bool {
    // `https:///a.srt` normalises to a host named `a.srt`; an empty authority
    // (three slashes) is refused before parsing, as the review asked.
    let authority = url.trim_start().split_once("://").map(|(_, rest)| rest).unwrap_or("");
    if authority.starts_with('/') {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if is_stand_in(&parsed) {
        return true;
    }
    if parsed.scheme() != "https" {
        return false;
    }
    match parsed.host_str() {
        Some(host) if !host.is_empty() => !is_private_host(host),
        _ => false,
    }
}

/// A2: one rule for every redirect, as a pure function of the two addresses.
pub fn redirect_allowed(from: &url::Url, to: &url::Url, hop: Hop) -> bool {
    if from.scheme() != "https" && !is_stand_in(from) {
        return false;
    }
    if to.scheme() != "https" && !is_stand_in(to) {
        return false;
    }
    match hop {
        // An API call stays on the host it started on.
        Hop::Api => to.host_str() == from.host_str(),
        // A download never reaches the owner's own machine or network.
        Hop::Download => {
            if is_stand_in(to) {
                return true;
            }
            match to.host_str() {
                Some(host) if !host.is_empty() => !is_private_host(host),
                _ => false,
            }
        }
    }
}
fn get_json(url: &str, key: &str, token: Option<&str>) -> Result<Value, String> {
    let mut last = String::new();
    for attempt in 0..2 {
        let client = client(Hop::Api)?;
        let mut request = client.get(url).header("Api-Key", key).header("Accept", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        match request.send() {
            Ok(answer) => {
                let status = answer.status();
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    return Err("too-many".into());
                }
                let text = answer.text().unwrap_or_default();
                if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
                    return Err("refused".into());
                }
                if !status.is_success() {
                    return Err(format!("answer {status}"));
                }
                return serde_json::from_str(&text).map_err(|_| "The answer could not be read.".to_string());
            }
            Err(error) => {
                last = error.to_string();
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
    }
    Err(format!("network: {last}"))
}

fn post_json(url: &str, key: &str, token: Option<&str>, body: &Value) -> Result<Value, String> {
    let mut last = String::new();
    for attempt in 0..2 {
        let client = client(Hop::Api)?;
        let mut request = client
            .post(url)
            .header("Api-Key", key)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .body(body.to_string());
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        match request.send() {
            Ok(answer) => {
                let status = answer.status();
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    return Err("too-many".into());
                }
                let text = answer.text().unwrap_or_default();
                if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
                    return Err("refused".into());
                }
                if !status.is_success() {
                    return Err(format!("answer {status}"));
                }
                return serde_json::from_str(&text).map_err(|_| "The answer could not be read.".to_string());
            }
            Err(error) => {
                last = error.to_string();
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
    }
    Err(format!("network: {last}"))
}

/// The OpenSubtitles hash: the file's size plus the little-endian 64-bit sum
/// of its first and last 64 KiB (they overlap below 128 KiB), as 16 hex digits.
pub fn movie_hash(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|_| "The file could not be read.".to_string())?;
    let size = file.metadata().map_err(|_| "The file could not be read.".to_string())?.len();
    if size < 131_072 {
        return Err("This file is too small for the OpenSubtitles hash.".into());
    }
    let mut hash = size;
    let mut chunk = vec![0u8; 65536];
    let head = std::io::Read::read(&mut file, &mut chunk).map_err(|_| "The file could not be read.".to_string())?;
    for word in chunk[..head].chunks_exact(8) {
        hash = hash.wrapping_add(u64::from_le_bytes(word.try_into().unwrap()));
    }
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(size - 65536)).map_err(|_| "The file could not be read.".to_string())?;
    let tail = std::io::Read::read(&mut file, &mut chunk).map_err(|_| "The file could not be read.".to_string())?;
    for word in chunk[..tail].chunks_exact(8) {
        hash = hash.wrapping_add(u64::from_le_bytes(word.try_into().unwrap()));
    }
    Ok(format!("{hash:016x}"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Srt,
    Ass,
    Vtt,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Srt => "srt",
            Format::Ass => "ass",
            Format::Vtt => "vtt",
        }
    }
}

/// F3.5: the content must parse as one of the three text formats. The name the
/// service gives is never used.
pub fn detect_format(bytes: &[u8]) -> Option<Format> {
    let text = std::str::from_utf8(bytes).ok()?;
    // A1: only the head decides, and only these three shapes. An EDL, a CUE
    // sheet or a stream list can carry the ASS words in a comment, so "the
    // words stand somewhere in the file" is not a check at all.
    let head: String = text
        .trim_start_matches('\u{feff}')
        .lines()
        .skip_while(|line| line.trim().is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    let head = head.trim_start();
    if head.starts_with("WEBVTT") {
        return Some(Format::Vtt);
    }
    if head.to_ascii_lowercase().starts_with("[script info]") {
        return Some(Format::Ass);
    }
    // SubRip: a numbered cue line, then a time range with "-->".
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("").trim();
    let second = lines.next().unwrap_or("").trim();
    if first.parse::<u32>().is_ok() && is_cue_time(second) {
        return Some(Format::Srt);
    }
    None
}

/// The three head shapes of `detect_format`, read lossy so a SubRip in an
/// old code page still passes. AW6: this is the web-item gate's test.
pub fn head_is_subtitle_lossy(bytes: &[u8]) -> bool {
    // R2.5: a SubRip or ASS file saved as UTF-16 by Notepad begins with a
    // byte order mark; decode it before the head check.
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).to_string()
    };
    let head: String = text
        .trim_start_matches('\u{feff}')
        .lines()
        .skip_while(|line| line.trim().is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    let head = head.trim_start();
    if head.starts_with("WEBVTT") {
        return true;
    }
    if head.to_ascii_lowercase().starts_with("[script info]") {
        return true;
    }
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("").trim();
    let second = lines.next().unwrap_or("").trim();
    first.parse::<u32>().is_ok() && is_cue_time(second)
}

/// `00:00:01,000 --> 00:00:04,000` with both sides a time and an arrow between.
pub(crate) fn is_cue_time(line: &str) -> bool {
    let Some((left, right)) = line.split_once("-->") else {
        return false;
    };
    let side = |text: &str| {
        let text = text.trim().replace(',', ".");
        let parts: Vec<&str> = text.split(':').collect();
        parts.len() >= 2
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit() || c == '.'))
    };
    side(left) && side(right)
}

/// Drop the `[Fonts]` and `[Graphics]` sections of an ASS file. Everything
/// else is kept, so the cues and their styles still work.
pub fn strip_ass_sections(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let name = trimmed[1..trimmed.len() - 1].to_ascii_lowercase();
            skipping = name == "fonts" || name == "graphics";
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

pub fn state(app: &tauri::AppHandle) -> Value {
    let secrets = secrets::load();
    let session = SESSION.lock().unwrap_or_else(|p| p.into_inner());
    let mut value = secrets::public_state(&secrets);
    value["lastTest"] = match &session.last_test {
        Some(text) => json!(text),
        None => Value::Null,
    };
    value["loggedIn"] = json!(session.token.is_some());
    let _ = app;
    value
}

fn need_key() -> Result<secrets::Secrets, String> {
    let secrets = secrets::load();
    if secrets.key.trim().is_empty() {
        return Err("no-key".into());
    }
    Ok(secrets)
}

fn login(secrets: &secrets::Secrets, base: &str) -> Result<String, String> {
    let answer = post_json(
        &format!("{base}/login"),
        &secrets.key,
        None,
        &json!({ "username": secrets.user, "password": secrets.pass }),
    )?;
    let token = answer["token"].as_str().unwrap_or_default().to_string();
    if token.is_empty() {
        return Err("refused".into());
    }
    let host = answer["base_url"].as_str().unwrap_or_default().to_string();
    let mut session = SESSION.lock().unwrap_or_else(|p| p.into_inner());
    session.token = Some(token.clone());
    // F3.3/A3: the login may move the calls to its own host, but only a bare
    // host name under opensubtitles.com is accepted; anything else keeps the
    // official host and writes one line without the value.
    match safe_base_host(&host) {
        Some(host) => session.base = Some(format!("https://{host}/api/v1")),
        None if test_run() && !host.is_empty() => session.base = Some(base.to_string()),
        None => paths::log("opensubtitles: the login named a host that is not a bare opensubtitles.com name; the official host is kept"),
    }
    Ok(token)
}

/// A4: a login the service refuses is an error, never a silent anonymous call.
fn token_for(secrets: &secrets::Secrets, base: &str) -> Result<Option<String>, String> {
    if secrets.user.trim().is_empty() || secrets.pass.is_empty() {
        return Ok(None);
    }
    if let Some(token) = SESSION
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .token
        .clone()
    {
        return Ok(Some(token));
    }
    login(secrets, base).map(Some)
}

/// A4.3: a token the service no longer accepts is dropped, a fresh login is
/// made once, and the call is retried once.
fn drop_token() {
    SESSION.lock().unwrap_or_else(|p| p.into_inner()).token = None;
}

/// A3: a bare host name under opensubtitles.com, nothing else.
pub fn safe_base_host(text: &str) -> Option<String> {
    let host = text.trim();
    let shape_ok = !host.is_empty()
        && host.len() <= 253
        && host.ends_with(".opensubtitles.com")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !shape_ok {
        return None;
    }
    let built = url::Url::parse(&format!("https://{host}/api/v1")).ok()?;
    if built.host_str()? != host {
        return None;
    }
    Some(host.to_string())
}

/// A4.3: a "refused" answer while a token is held means the token expired.
pub fn should_retry_refused(token_held: bool, error: &str) -> bool {
    token_held && error == "refused"
}

fn current_base(base: &str) -> String {
    SESSION
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .base
        .clone()
        .unwrap_or_else(|| base.to_string())
}

/// One row of the search list, already text-shaped for the page.
fn rows_from(answer: &Value) -> Vec<Value> {
    let mut rows = Vec::new();
    let Some(items) = answer["data"].as_array() else {
        return rows;
    };
    for item in items.iter().take(40) {
        let attributes = &item["attributes"];
        let file_id = attributes["files"]
            .as_array()
            .and_then(|files| files.first())
            .and_then(|file| file["file_id"].as_i64());
        let Some(file_id) = file_id else { continue };
        let release = attributes["release"].as_str().unwrap_or("").chars().take(120).collect::<String>();
        rows.push(json!({
            "fileId": file_id,
            "language": attributes["language"].as_str().unwrap_or("").chars().take(8).collect::<String>(),
            "release": release,
            "hearingImpaired": attributes["hearing_impaired"].as_bool().unwrap_or(false),
            "downloads": attributes["download_count"].as_i64().unwrap_or(0),
            "hashMatch": attributes["moviehash_match"].as_bool().unwrap_or(false),
        }));
    }
    rows
}

fn plain(error: &str) -> String {
    match error {
        "no-key" => "OpenSubtitles needs your API key. Add it in Settings, under OpenSubtitles.".into(),
        "refused" => "OpenSubtitles refused the key or the login. Check them in Settings.".into(),
        "too-many" => "OpenSubtitles is busy: too many requests. Try again in a minute.".into(),
        other if other.starts_with("network") => "Could not reach OpenSubtitles. Check the network.".into(),
        other => format!("OpenSubtitles answered: {other}"),
    }
}

// ---- commands -------------------------------------------------------------

#[tauri::command]
pub async fn os_status(app: tauri::AppHandle) -> Result<Value, String> {
    Ok(state(&app))
}

#[tauri::command]
pub async fn os_save(app: tauri::AppHandle, key: String, user_name: String, password: String) -> Result<Value, String> {
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err("An API key is required.".into());
    }
    let secrets = secrets::Secrets {
        key,
        user: user_name.trim().to_string(),
        pass: password,
    };
    secrets::save(&secrets)?;
    {
        let mut session = SESSION.lock().unwrap_or_else(|p| p.into_inner());
        session.token = None;
        session.base = None;
        session.last_test = None;
    }
    Ok(state(&app))
}

#[tauri::command]
pub async fn os_remove(app: tauri::AppHandle) -> Result<Value, String> {
    secrets::clear()?;
    {
        let mut session = SESSION.lock().unwrap_or_else(|p| p.into_inner());
        session.token = None;
        session.base = None;
        session.last_test = None;
    }
    Ok(state(&app))
}

/// The address that proves the key. Without a login it is a small search:
/// `/infos/formats` answers every key, also a wrong one.
fn test_url(base: &str, with_login: bool) -> String {
    if with_login {
        format!("{base}/infos/user")
    } else {
        format!("{base}/subtitles?query=sintel")
    }
}

#[tauri::command]
pub async fn os_test(app: tauri::AppHandle) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        let secrets = need_key().map_err(|e| plain(&e))?;
        let base = base_url();
        let entered_login = !secrets.user.trim().is_empty() && !secrets.pass.is_empty();
        // A4.1: say which of the six states holds.
        let token = match token_for(&secrets, &base) {
            Ok(token) => token,
            Err(error) if error == "refused" => {
                return Ok::<String, String>(
                    "The key works, but OpenSubtitles refused the user name or password.".into(),
                )
            }
            Err(error) => return Err(plain(&error)),
        };
        if entered_login && token.is_none() {
            return Ok(
                "The key works, but OpenSubtitles refused the user name or password.".into(),
            );
        }
        let url = test_url(&current_base(&base), entered_login);
        match get_json(&url, &secrets.key, token.as_deref()) {
            Ok(answer) => {
                if entered_login {
                    let left = answer["data"]["allowed_downloads"]
                        .as_i64()
                        .or_else(|| answer["user"]["allowed_downloads"].as_i64());
                    let user = secrets.user.trim();
                    Ok(match left {
                        Some(left) => format!("Connected as {user}. {} left today.", downloads(left)),
                        None => format!("Connected as {user}."),
                    })
                } else {
                    Err("no-login".to_string())
                }
            }
            Err(error) => Err(plain(&error)),
        }
        .or_else(|error| {
            if error == "no-login" {
                Ok("Connected. The key works. A login raises the daily limit.".to_string())
            } else {
                Err(error)
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut session = SESSION.lock().unwrap_or_else(|p| p.into_inner());
    session.last_test = Some(match &result {
        Ok(text) => text.clone(),
        Err(text) => text.clone(),
    });
    drop(session);
    let _ = app;
    result.map(|message| json!({ "message": message }))
}

#[tauri::command]
pub async fn os_search(
    app: tauri::AppHandle,
    title: Option<String>,
    languages: Vec<String>,
) -> Result<Value, String> {
    // A6: mpv's codes are mapped to OpenSubtitles' own; unknown ones are left
    // out, and no filter at all when none is left.
    let mut langs: Vec<String> = Vec::new();
    for code in languages {
        if let Some(mapped) = os_language(&code) {
            if !langs.iter().any(|existing| existing == mapped) {
                langs.push(mapped.to_string());
            }
        }
        if langs.len() >= 8 {
            break;
        }
    }
    // A15: the file is the one the engine is playing, not one the page names.
    let playing = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    // F3.4: the file's own hash first; a link or a hashless file uses the title.
    let hash = Some(playing.clone())
        .filter(|path| Path::new(path).is_file())
        .and_then(|path| movie_hash(Path::new(&path)).ok());
    let mut fields: Vec<(String, String)> = Vec::new();
    if let Some(hash) = hash.as_deref() {
        fields.push(("moviehash".into(), hash.to_string()));
    } else if let Some(title) = title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        fields.push(("query".into(), title.chars().take(120).collect()));
    } else {
        return Err("This file has no hash and no title to search with.".into());
    }
    if !langs.is_empty() {
        fields.push(("languages".into(), langs.join(",")));
    }
    // A7.2: the reference asks for the GET parameters in alphabetical order.
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    let title_for_fallback = title
        .as_deref()
        .map(|text| text.chars().take(120).collect::<String>())
        .filter(|text| !text.trim().is_empty());
    let had_hash = hash.is_some();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let secrets = need_key().map_err(|e| plain(&e))?;
        let base = base_url();
        let token = token_for(&secrets, &base).map_err(|e| plain(&e))?;
        let search = |fields: &[(String, String)]| -> Result<Value, String> {
            let query: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("{name}={}", url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()))
                .collect();
            let url = format!("{}/subtitles?{}", current_base(&base), query.join("&"));
            get_json(&url, &secrets.key, token.as_deref()).map_err(|e| plain(&e))
        };
        let mut answer = search(&fields)?;
        let mut rows = rows_from(&answer);
        // A5: a hash the service does not know must not hide a title match.
        if rows.is_empty() && had_hash {
            if let Some(title) = title_for_fallback {
                let mut retry: Vec<(String, String)> = vec![("query".into(), title)];
                if let Some((_, languages)) = fields.iter().find(|(name, _)| name == "languages") {
                    retry.push(("languages".into(), languages.clone()));
                }
                answer = search(&retry)?;
                rows = rows_from(&answer);
            }
        }
        // Rows the service marks as the file's own come first.
        rows.sort_by_key(|row| !row["hashMatch"].as_bool().unwrap_or(false));
        let message = if rows.is_empty() { "No subtitles found.".to_string() } else { String::new() };
        Ok::<Value, String>(json!({ "rows": rows, "message": message }))
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

/// A6: mpv's 2/3-letter codes to the OpenSubtitles list. A code with no
/// partner is left out.
pub fn os_language(code: &str) -> Option<&'static str> {
    let code = code.trim().to_ascii_lowercase();
    Some(match code.as_str() {
        "en" | "eng" => "en",
        "ja" | "jpn" => "ja",
        "es" | "spa" => "es",
        "fr" | "fre" | "fra" => "fr",
        "de" | "ger" | "deu" => "de",
        "it" | "ita" => "it",
        "pt" | "por" => "pt",
        "pt-br" => "pt-br",
        "ru" | "rus" => "ru",
        "zh" | "chi" | "zho" => "zh",
        "ko" | "kor" => "ko",
        "ar" | "ara" => "ar",
        "nl" | "dut" | "nld" => "nl",
        "pl" | "pol" => "pl",
        "sv" | "swe" => "sv",
        "da" | "dan" => "da",
        "no" | "nor" => "no",
        "fi" | "fin" => "fi",
        "tr" | "tur" => "tr",
        "hi" | "hin" => "hi",
        _ => return None,
    })
}

fn video_key(path: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    let mut text = String::new();
    for byte in digest.iter().take(8) {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

pub(crate) fn subs_dir(video: &str) -> PathBuf {
    paths::ensure_data_dir().join("subs").join(video_key(video))
}

/// F-2: a row's language can be a list ("en,es"); the saved file takes the
/// first language the player knows, otherwise `und`.
pub fn saved_language(tags: &str) -> String {
    for part in tags.split([',', ';', ' ']) {
        if let Some(mapped) = os_language(part) {
            return mapped.to_string();
        }
    }
    "und".to_string()
}

/// F3.5: the one download path. Returns the saved file's path and what is left
/// of today's allowance.
pub fn fetch_and_save(
    link: &str,
    language: &str,
    video: &str,
) -> Result<(PathBuf, String), String> {
    if !link_allowed(link) {
        return Err("OpenSubtitles gave a link that is not https; nothing was saved.".into());
    }
    let client = client(Hop::Download)?;
    let answer = client
        .get(link)
        .header("User-Agent", UA)
        .send()
        .map_err(|_| "The subtitle could not be downloaded.".to_string())?;
    if !answer.status().is_success() {
        return Err(format!("The download answered {}.", answer.status()));
    }
    let mut body = Vec::new();
    answer
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|_| "The subtitle could not be read.".to_string())?;
    if body.len() > MAX_BODY {
        return Err("That subtitle file is larger than 5 MB; nothing was saved.".into());
    }
    let Some(format) = detect_format(&body) else {
        return Err("That file is not a subtitle the player can read; nothing was saved.".into());
    };
    let text = String::from_utf8_lossy(&body).to_string();
    let text = if format == Format::Ass {
        strip_ass_sections(&text)
    } else {
        text
    };
    let lang = saved_language(language);
    let dir = subs_dir(video);
    std::fs::create_dir_all(&dir).map_err(|_| "The subtitle folder could not be made.".to_string())?;
    let mut number = 1;
    loop {
        let candidate = dir.join(format!("{lang}.{number}.{}", format.extension()));
        if !candidate.exists() {
            std::fs::write(&candidate, text.as_bytes())
                .map_err(|_| "The subtitle could not be saved.".to_string())?;
            return Ok((candidate, String::new()));
        }
        number += 1;
        if number > 999 {
            return Err("Too many subtitles for this file.".into());
        }
    }
}

/// F3.5: download one row, save it, add it to the engine and remember it.
#[tauri::command]
pub async fn os_download(
    app: tauri::AppHandle,
    file_id: i64,
    language: String,
) -> Result<serde_json::Value, String> {
    // A15: the file the engine is playing, never one the page names.
    let video_path = app
        .mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if video_path.is_empty() || video_path.contains("://") {
        return Err("A subtitle can only be downloaded for a file on this PC.".into());
    }
    let video = video_path.clone();
    let language_for_file = language.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let secrets = need_key().map_err(|e| plain(&e))?;
        let base = base_url();
        let token = token_for(&secrets, &base).map_err(|e| plain(&e))?;
        let download_url = format!("{}/download", current_base(&base));
        let body = serde_json::json!({ "file_id": file_id });
        let mut answer = post_json(&download_url, &secrets.key, token.as_deref(), &body);
        if let Err(error) = &answer {
            if should_retry_refused(token.is_some(), error) {
                drop_token();
                let again = token_for(&secrets, &base).map_err(|e| plain(&e))?;
                answer = post_json(&download_url, &secrets.key, again.as_deref(), &body);
            }
        }
        let answer = answer
        .map_err(|e| plain(&e))?;
        let link = answer["link"].as_str().unwrap_or_default().to_string();
        if link.is_empty() {
            return Err("OpenSubtitles gave no download link.".to_string());
        }
        let remaining = answer["remaining"].as_i64();
        let reset = answer["reset_time_utc"].as_str().unwrap_or("").to_string();
        let (path, _) = fetch_and_save(&link, &language_for_file, &video)?;
        let reset_in = answer["reset_time"].as_str().unwrap_or("").to_string();
        Ok::<_, String>((path, remaining, reset, reset_in))
    })
    .await
    .map_err(|e| e.to_string())?;
    let (path, remaining, reset, reset_in) = result?;
    let text = path.to_string_lossy().to_string();
    // Add it to the engine and select it. A1: the engine decides what the
    // bytes are; a file it refuses is removed and not remembered.
    let app2 = app.clone();
    let sub_path = text.clone();
    let added = tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_libmpv::MpvExt;
        let count = || {
            app2.mpv()
                .get_property("track-list/count".to_string(), "int64".to_string(), "main")
                .ok()
                .and_then(|value| value.as_i64())
                .unwrap_or(0)
        };
        let before = count();
        let args = vec![serde_json::json!(sub_path), serde_json::json!("select")];
        let ok = app2.mpv().command("sub-add", &args, "main").is_ok();
        let after = count();
        ok && after > before
    })
    .await
    .unwrap_or(false);
    if !added {
        let _ = std::fs::remove_file(&text);
        return Err("That file is not a subtitle the player could open; nothing was saved.".into());
    }
    let _ = crate::history::remember_subtitle(&video_path, &text, &language);
    let message = saved_message(remaining, &reset_in);
    Ok(serde_json::json!({
        "path": text,
        "remaining": remaining,
        "resetTimeUtc": reset,
        "message": message,
    }))
}

/// The API gives `reset_time` as "07 hours and 30 minutes". Any other form is
/// left out, so a raw time stamp is never shown.
fn saved_message(remaining: Option<i64>, reset_in: &str) -> String {
    let Some(left) = remaining else {
        return "Saved.".to_string();
    };
    let digits = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    match reset_in.split_whitespace().collect::<Vec<_>>()[..] {
        [hours, "hour" | "hours", "and", minutes, "minute" | "minutes"] if digits(hours) && digits(minutes) => {
            format!("Saved. {} left today; the quota resets in {reset_in}.", downloads(left))
        }
        _ => format!("Saved. {} left today.", downloads(left)),
    }
}

fn downloads(left: i64) -> String {
    format!("{left} download{}", if left == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_without_a_login_asks_an_address_that_refuses_a_wrong_key() {
        assert_eq!(test_url("https://a/api/v1", false), "https://a/api/v1/subtitles?query=sintel");
        assert_eq!(test_url("https://a/api/v1", true), "https://a/api/v1/infos/user");
        assert!(plain("refused").contains("refused the key"));
    }

    #[test]
    fn the_saved_message_names_the_quota_in_plain_words_only() {
        assert_eq!(
            saved_message(Some(97), "07 hours and 30 minutes"),
            "Saved. 97 downloads left today; the quota resets in 07 hours and 30 minutes."
        );
        for other in ["", "2026-12-15T06:00:53.000Z", "2026-12-15 hours and 06:00 minutes", "soon"] {
            assert_eq!(saved_message(Some(4), other), "Saved. 4 downloads left today.");
        }
        assert_eq!(saved_message(Some(1), ""), "Saved. 1 download left today.");
        assert_eq!(saved_message(None, "07 hours and 30 minutes"), "Saved.");
    }

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gp-os-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn the_hash_follows_the_published_rule() {
        // 131,072 bytes of a known pattern; the expected value was computed
        // with an independent little-endian 64-bit sum.
        let mut bytes = vec![0u8; 131_072];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let path = temp_file("hash.bin", &bytes);
        let got = movie_hash(&path).unwrap();
        let mut expected: u64 = 131_072;
        for chunk in bytes[..65536].chunks_exact(8).chain(bytes[65536..].chunks_exact(8)) {
            expected = expected.wrapping_add(u64::from_le_bytes(chunk.try_into().unwrap()));
        }
        assert_eq!(got, format!("{expected:016x}"));
        assert_eq!(got.len(), 16);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        // A file below 128 KiB has no OpenSubtitles hash.
        let small = temp_file("small.bin", &[0u8; 1000]);
        assert!(movie_hash(&small).is_err());
        let _ = std::fs::remove_dir_all(small.parent().unwrap());
    }

    #[test]
    fn only_the_three_text_formats_parse() {
        assert_eq!(detect_format(b"1\r\n00:00:01,000 --> 00:00:02,000\r\nHi\r\n"), Some(Format::Srt));
        assert_eq!(detect_format(b"WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n"), Some(Format::Vtt));
        assert_eq!(
            detect_format(b"[Script Info]\nTitle: x\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n"),
            Some(Format::Ass)
        );
        assert_eq!(detect_format(b"<html><body>not a subtitle</body></html>"), None);
        assert_eq!(detect_format(&[0x50, 0x4b, 0x03, 0x04, 0, 0, 0, 0]), None, "a zip is refused");
        assert_eq!(detect_format(b""), None);
    }

    #[test]
    fn an_edl_cue_or_stream_list_never_passes_as_a_subtitle() {
        // A1: each of the three carries the ASS words, and each is refused.
        let edl = b"# mpv EDL v0\nC:\\scratch\\a.mkv,start=0,length=5\n[events]\ndialogue: x\n";
        assert_eq!(detect_format(edl), None, "an EDL is not a subtitle");
        let cue = b"REM [events]\nREM dialogue: x\nFILE \"C:\\scratch\\a.mkv\" WAVE\n  TRACK 01 AUDIO\n";
        assert_eq!(detect_format(cue), None, "a CUE sheet is not a subtitle");
        let list = b"#EXTM3U\n# [events] dialogue: x\nC:\\scratch\\a.mkv\n";
        assert_eq!(detect_format(list), None, "a stream list is not a subtitle");
        // The exact pin the review asked for: `[Script Info]` inside each
        // hostile head must not turn it into an ASS file.
        let edl_info = b"# mpv EDL v0\n[Script Info]\nC:\\scratch\\a.mkv,start=0,length=5\n";
        let cue_info = b"FILE \"C:\\scratch\\a.mkv\" WAVE\n[Script Info]\n  TRACK 01 AUDIO\n";
        let list_info = b"#EXTM3U\n[Script Info]\nC:\\scratch\\a.mkv\n";
        for head in [&edl_info[..], &cue_info[..], &list_info[..]] {
            assert_eq!(detect_format(head), None, "a sheet with [Script Info] is still a sheet");
            assert!(!head_is_subtitle_lossy(head), "the web gate refuses it the same way");
        }
        // A real ASS whose [Script Info] is on line 3 still passes.
        let ass_line_three = b"\n\n[Script Info]\nTitle: x\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n";
        assert_eq!(detect_format(ass_line_three), Some(Format::Ass));
        assert!(head_is_subtitle_lossy(ass_line_three));
        // Each broken once: the two words no longer make an ASS file pass.
        assert_eq!(detect_format(b"[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n"), None);
        // A leading blank line and a BOM do not stop a real file.
        assert_eq!(detect_format(b"\xef\xbb\xbf\n\n1\n00:00:01,000 --> 00:00:02,000\nHi\n"), Some(Format::Srt));
        assert_eq!(detect_format(b"\n\n[Script Info]\nTitle: x\n"), Some(Format::Ass));
        // A number followed by a line that is not a cue time does not pass.
        assert_eq!(detect_format(b"1\nnot a time\nHi\n"), None);
    }

    #[test]
    fn a_download_never_starts_at_a_private_address() {
        // A2: the first hop is held to the same rule as every redirect.
        for bad in [
            "https://127.0.0.1/a.srt",
            "https://192.168.1.5/a.srt",
            "https://[::1]/a.srt",
            "https://localhost/a.srt",
            "https://[::ffff:127.0.0.1]/a.srt",
            "https://[::ffff:192.168.1.5]/a.srt",
            "https://[fc00::1]/a.srt",
            "https://[fd12:3456::1]/a.srt",
            "https://[fe80::1]/a.srt",
            "https://100.64.0.1/a.srt",
            "https://198.18.0.1/a.srt",
            "https:///a.srt",
        ] {
            assert!(!link_allowed(bad), "{bad} must be refused");
        }
        assert!(link_allowed("https://cdn.opensubtitles.com/a.srt"));
        // The test-run stand-in stays reachable on its own address.
        assert!(is_private_host("127.0.0.1"));
        assert!(is_private_host("::ffff:127.0.0.1"));
        assert!(is_private_host("fc00::1"));
        assert!(is_private_host("fe80::1"));
        assert!(!is_private_host("8.8.8.8"));
        assert!(!is_private_host("2001:4860:4860::8888"));
    }

    #[test]
    fn a_row_language_list_saves_its_first_known_code() {
        assert_eq!(saved_language("en,es"), "en");
        assert_eq!(saved_language("es,en"), "es");
        assert_eq!(saved_language("ger"), "de");
        assert_eq!(saved_language("xx"), "und");
        assert_eq!(saved_language(""), "und");
    }

    #[test]
    fn the_ass_fonts_and_graphics_sections_go() {
        let text = "[Script Info]\nTitle: x\n[Fonts]\nfontname: Foo\n[Graphics]\ndata\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n";
        let stripped = strip_ass_sections(text);
        assert!(stripped.contains("[Script Info]"));
        assert!(stripped.contains("Dialogue:"));
        assert!(!stripped.contains("[Fonts]"));
        assert!(!stripped.contains("fontname: Foo"));
        assert!(!stripped.contains("[Graphics]"));
    }

    #[test]
    fn a_refused_answer_with_a_token_is_retried_once() {
        assert!(should_retry_refused(true, "refused"));
        assert!(!should_retry_refused(false, "refused"), "no token, nothing to renew");
        assert!(!should_retry_refused(true, "too-many"));
        assert!(!should_retry_refused(true, "network: timeout"));
    }
    #[test]
    fn every_redirect_step_is_decided() {
        let api = url::Url::parse("https://api.opensubtitles.com/api/v1/subtitles?moviehash=x").unwrap();
        let same = url::Url::parse("https://api.opensubtitles.com/api/v1/other").unwrap();
        let other = url::Url::parse("https://evil.example/api/v1").unwrap();
        let plain = url::Url::parse("http://api.opensubtitles.com/api/v1").unwrap();
        assert!(redirect_allowed(&api, &same, Hop::Api));
        assert!(!redirect_allowed(&api, &other, Hop::Api), "an API call stays on its host");
        assert!(!redirect_allowed(&api, &plain, Hop::Api), "a step must be https");
        assert!(!redirect_allowed(&plain, &same, Hop::Api), "an http start is refused");
        let download = url::Url::parse("https://www.opensubtitles.com/download/x").unwrap();
        for target in [
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://10.0.0.5/x",
            "https://192.168.1.5/x",
            "https://172.16.0.9/x",
            "https://169.254.1.1/x",
            "https://[::1]/x",
            "https://[::ffff:127.0.0.1]/x",
            "https://[::ffff:192.168.1.5]/x",
            "https://[fc00::1]/x",
            "https://[fd12:3456::1]/x",
            "https://[fe80::1]/x",
            "https://100.64.0.1/x",
            "https://198.18.0.1/x",
            "http://www.opensubtitles.com/x",
        ] {
            let to = url::Url::parse(target).unwrap();
            assert!(!redirect_allowed(&download, &to, Hop::Download), "{target} must be refused");
        }
        let public = url::Url::parse("https://cdn.opensubtitles.com/x").unwrap();
        assert!(redirect_allowed(&download, &public, Hop::Download));
    }

    #[test]
    fn the_login_host_must_be_a_bare_opensubtitles_name() {
        for bad in [
            "evil.example/.opensubtitles.com",
            "evil.example?.opensubtitles.com",
            "evil.example#.opensubtitles.com",
            "user@evil.example/.opensubtitles.com",
            "evil.example:443/.opensubtitles.com",
            "api.opensubtitles.com.evil.example",
            "opensubtitles.com",
            "",
        ] {
            assert!(safe_base_host(bad).is_none(), "{bad:?} must be refused");
        }
        assert_eq!(safe_base_host("vip-api.opensubtitles.com").as_deref(), Some("vip-api.opensubtitles.com"));
        assert_eq!(safe_base_host("api.opensubtitles.com").as_deref(), Some("api.opensubtitles.com"));
    }
    #[test]
    fn a_link_must_be_https() {
        assert!(link_allowed("https://www.opensubtitles.com/download/x"));
        assert!(!link_allowed("http://www.opensubtitles.com/download/x"));
        assert!(!link_allowed("file:///C:/Windows/win.ini"));
        assert!(!link_allowed("not a link"));
    }
}
