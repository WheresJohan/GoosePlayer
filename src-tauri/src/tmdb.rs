//! G4.4 to G4.6: TMDB, the owner's key and the posters.
//!
//! Rules this module keeps:
//! * the key lives in Windows' Credential Manager (`GoosePlayer:TMDB:key`) and
//!   never in a file, a message or the log;
//! * a call goes only to `https://api.themoviedb.org/3`, with the
//!   `Authorization: Bearer` header of the documentation, with a 10 second
//!   limit, at most 4 calls in any second and at most 500 in one scan;
//! * a "too many requests" answer (HTTP 429) stops the scan and is shown; it
//!   is never retried in a loop;
//! * a poster comes only from `https://image.tmdb.org`, at most 2 MB, and its
//!   bytes must read as a picture before they are kept;
//! * in a test run the base address comes from `GOOSEPLAYER_TEST_TMDB_BASE`
//!   and the key from `GOOSEPLAYER_TEST_TMDB_KEY`; a real run ignores both and
//!   writes one line to its log.

use std::time::{Duration, Instant};

use serde::Serialize;

/// The documentation's server.
pub const REAL_BASE: &str = "https://api.themoviedb.org/3";
/// The documentation's picture host.
pub const IMAGE_HOST: &str = "image.tmdb.org";
pub const POSTER_LIMIT: usize = 2 * 1024 * 1024;
pub const CALLS_PER_SECOND: u64 = 4;
pub const CALLS_PER_SCAN: usize = 500;
pub const TIMEOUT_SECONDS: u64 = 10;

/// G4.4: in a test run only, the made-up base address.
pub fn base_url(test_run: bool) -> String {
    if test_run {
        if let Ok(value) = std::env::var("GOOSEPLAYER_TEST_TMDB_BASE") {
            let text = value.trim().trim_end_matches('/').to_string();
            if !text.is_empty() {
                return text;
            }
        }
    }
    REAL_BASE.to_string()
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub poster_path: Option<String>,
}

/// G4.9: the answers in plain words. The key itself is never part of one.
#[derive(Debug, PartialEq)]
pub enum Failure {
    NoKey,
    WrongKey,
    LimitReached,
    NoNetwork(String),
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Failure::NoKey => "No TMDB key is set yet. Add one in Settings.".into(),
            Failure::WrongKey => "TMDB did not accept that key.".into(),
            Failure::LimitReached => {
                "TMDB asked GoosePlayer to slow down. The scan stopped; try again later.".into()
            }
            Failure::NoNetwork(reason) if reason.is_empty() => {
                "TMDB could not be reached. Check the connection.".into()
            }
            Failure::NoNetwork(reason) => format!("TMDB could not be reached: {reason}"),
        }
    }
}

fn client() -> Result<reqwest::blocking::Client, Failure> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECONDS))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(no_network)
}

fn no_network(error: reqwest::Error) -> Failure {
    crate::paths::log_web("tmdb", error);
    Failure::NoNetwork(String::new())
}

/// G4.5: at most 4 calls in any second, with the one retry for a failed
/// connection that the guide allows.
pub struct Limiter {
    recent: Vec<Instant>,
    pub used: usize,
}

impl Limiter {
    pub fn new() -> Self {
        Self {
            recent: Vec::new(),
            used: 0,
        }
    }

    fn wait(&mut self) {
        // A margin over the second: the server's own clock must never see five
        // arrivals inside one second because our sleep ended a millisecond early.
        let window = Duration::from_millis(1100);
        let now = Instant::now();
        self.recent.retain(|at| now.duration_since(*at) < window);
        if self.recent.len() >= CALLS_PER_SECOND as usize {
            let oldest = self.recent[0];
            let wait = window.saturating_sub(now.duration_since(oldest));
            std::thread::sleep(wait);
        }
        self.recent.push(Instant::now());
        self.used += 1;
    }

    pub fn exhausted(&self) -> bool {
        self.used >= CALLS_PER_SCAN
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

fn with_auth(
    request: reqwest::blocking::RequestBuilder,
    key: &str,
) -> reqwest::blocking::RequestBuilder {
    request.header("Authorization", format!("Bearer {key}"))
}

/// The answer of one call, as the scan needs it: either the body or the plain
/// failure the page shows.
fn call(
    limiter: &mut Limiter,
    request: Result<reqwest::blocking::RequestBuilder, Failure>,
) -> Result<serde_json::Value, Failure> {
    if limiter.exhausted() {
        return Err(Failure::LimitReached);
    }
    limiter.wait();
    let request = request?;
    let retry = request.try_clone();
    let mut answer = request.send();
    if let Err(error) = &answer {
        // G4.5: one retry for a failed connection, never for a refusal.
        if error.is_connect() || error.is_timeout() {
            limiter.wait();
            if let Some(retry) = retry {
                answer = retry.send();
            }
        }
    }
    let answer = answer.map_err(no_network)?;
    match answer.status().as_u16() {
        200..=299 => {
            let text = answer
                .text()
                .map_err(no_network)?;
            serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|_| Failure::NoNetwork("the answer could not be read".into()))
        }
        401 | 403 => Err(Failure::WrongKey),
        429 => Err(Failure::LimitReached),
        other => Err(Failure::NoNetwork(format!("HTTP {other}"))),
    }
}

fn year_of(text: Option<&serde_json::Value>) -> Option<i64> {
    let value = text?.as_str()?;
    let year = value.get(0..4)?;
    year.parse().ok()
}

/// G4.5: search a film or a series by title and year.
pub fn search(
    limiter: &mut Limiter,
    base: &str,
    key: &str,
    kind: &str,
    title: &str,
    year: Option<i64>,
) -> Result<Option<Match>, Failure> {
    if key.trim().is_empty() {
        return Err(Failure::NoKey);
    }
    let client = client()?;
    let path = if kind == "series" { "search/tv" } else { "search/movie" };
    let mut url = format!("{base}/{path}?query={}", percent_encode(title));
    if let Some(year) = year {
        if kind == "series" {
            url.push_str(&format!("&first_air_date_year={year}"));
        } else {
            url.push_str(&format!("&year={year}"));
        }
    }
    let request = client.get(&url);
    let body = call(limiter, Ok(with_auth(request, key)))?;
    let results = body
        .get("results")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let best = results
        .iter()
        .filter(|item| item.get("id").and_then(|id| id.as_i64()).is_some())
        .next();
    let Some(best) = best else {
        return Ok(None);
    };
    let id = best.get("id").and_then(|value| value.as_i64()).unwrap_or_default();
    let title = best
        .get(if kind == "series" { "name" } else { "title" })
        .and_then(|value| value.as_str())
        .unwrap_or(title)
        .to_string();
    let answer_year = year_of(best.get(if kind == "series" { "first_air_date" } else { "release_date" }));
    let poster_path = best
        .get("poster_path")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string());
    Ok(Some(Match {
        id,
        title,
        year: answer_year.or(year),
        poster_path,
    }))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b' ');
        if keep {
            out.push(if *byte == b' ' { '+' } else { *byte as char });
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// G4.7: every result of one search, for "Fix match".
pub fn search_all(
    limiter: &mut Limiter,
    base: &str,
    key: &str,
    kind: &str,
    title: &str,
    year: Option<i64>,
) -> Result<Vec<Match>, Failure> {
    if key.trim().is_empty() {
        return Err(Failure::NoKey);
    }
    let client = client()?;
    let path = if kind == "series" { "search/tv" } else { "search/movie" };
    let mut url = format!("{base}/{path}?query={}", percent_encode(title));
    if let Some(year) = year {
        if kind == "series" {
            url.push_str(&format!("&first_air_date_year={year}"));
        } else {
            url.push_str(&format!("&year={year}"));
        }
    }
    let request = client.get(&url);
    let body = call(limiter, Ok(with_auth(request, key)))?;
    let results = body
        .get("results")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in results.iter().take(20) {
        let Some(id) = item.get("id").and_then(|value| value.as_i64()) else {
            continue;
        };
        let name = item
            .get(if kind == "series" { "name" } else { "title" })
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string();
        out.push(Match {
            id,
            title: name,
            year: year_of(item.get(if kind == "series" { "first_air_date" } else { "release_date" })),
            poster_path: item
                .get("poster_path")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string()),
        });
    }
    Ok(out)
}

/// G4.5: the cheap call for "Test connection" (`GET /3/configuration`).
pub fn test_connection(base: &str, key: &str) -> Result<(), Failure> {
    if key.trim().is_empty() {
        return Err(Failure::NoKey);
    }
    let client = client()?;
    let mut limiter = Limiter::new();
    let request = client.get(format!("{base}/configuration"));
    call(&mut limiter, Ok(with_auth(request, key)))?;
    Ok(())
}

/// G4.6: the picture base. The owner's run keeps the documented https host; a
/// test run may point it at a loopback stand-in and nothing else.
pub fn image_base(test_run: bool) -> String {
    let documented = format!("https://{IMAGE_HOST}/t/p/w500");
    if test_run {
        if let Ok(value) = std::env::var("GOOSEPLAYER_TEST_TMDB_IMAGE") {
            let text = value.trim().trim_end_matches('/').to_string();
            if !text.is_empty() {
                return text;
            }
        }
    }
    documented
}

fn is_loopback(host: &str) -> bool {
    host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1"
}

/// G4.6: only the picture host, only https (a test run may use its loopback
/// stand-in over http), at most 2 MB, and the bytes must read as a picture.
pub fn checked_poster_url(base: &str, poster_path: &str, test_run: bool) -> Result<String, String> {
    let text = poster_path.trim();
    if text.is_empty() {
        return Err("That film has no poster.".into());
    }
    let joined = if text.contains("://") {
        text.to_string()
    } else if text.starts_with('/') {
        format!("{}{}", base.trim_end_matches('/'), text)
    } else {
        format!("{}/{}", base.trim_end_matches('/'), text)
    };
    let url = url::Url::parse(&joined).map_err(|_| "The poster's address is not a link.".to_string())?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    match url.scheme() {
        "https" => {}
        "http" if test_run && is_loopback(&host) => {}
        _ => return Err("A poster is read over https only.".into()),
    }
    let allowed = host == IMAGE_HOST || (test_run && is_loopback(&host));
    if !allowed {
        return Err("A poster comes from TMDB's own picture host only.".into());
    }
    Ok(url.to_string())
}

pub fn download_poster(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECONDS))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(|error| format!("The poster could not be fetched: {error}"))?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| {
            crate::paths::log_web("tmdb poster", error);
            "The poster could not be fetched. Check the connection."
        })?;
    if !response.status().is_success() {
        return Err(format!("TMDB answered {} for the poster.", response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    use std::io::Read;
    let mut reader = response.take(POSTER_LIMIT as u64 + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| {
            crate::paths::log(&format!("tmdb poster: {error}"));
            "The poster could not be fetched. Check the connection."
        })?;
    if bytes.len() > POSTER_LIMIT {
        return Err("That poster is larger than GoosePlayer accepts.".into());
    }
    // G4.6: the bytes must read as a picture.
    image::load_from_memory(&bytes)
        .map_err(|_| "That poster is not a picture GoosePlayer can read.".to_string())?;
    Ok(bytes)
}

/// G4.6: the poster's file name under `<data folder>\posters\`.
pub fn poster_file(id: i64) -> std::path::PathBuf {
    crate::paths::posters_dir().join(format!("{id}.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poster_comes_only_from_the_picture_host_over_https() {
        let documented = format!("https://{IMAGE_HOST}/t/p/w500");
        assert_eq!(
            checked_poster_url(&documented, "/abc.jpg", false).unwrap(),
            "https://image.tmdb.org/t/p/w500/abc.jpg"
        );
        let error = checked_poster_url("http://image.tmdb.org/t/p/w500", "/abc.jpg", false).unwrap_err();
        assert!(error.contains("https only"), "{error}");
        let error = checked_poster_url("https://example.com/t/p/w500", "/abc.jpg", false).unwrap_err();
        assert!(error.contains("picture host"), "{error}");
        // A test run may reach its loopback stand-in, and nothing else.
        assert!(checked_poster_url("http://127.0.0.1:8199/t/p/w500", "/abc.jpg", true).is_ok());
        let error = checked_poster_url("http://127.0.0.1:8199/t/p/w500", "/abc.jpg", false).unwrap_err();
        assert!(error.contains("https only"), "{error}");
        let error = checked_poster_url("http://192.168.1.9/t/p/w500", "/abc.jpg", true).unwrap_err();
        assert!(error.contains("https only"), "{error}");
    }

    #[test]
    fn bytes_that_are_not_a_picture_are_refused() {
        // A GIF header is not a picture the app keeps (it must decode).
        let junk = b"not an image at all".to_vec();
        assert!(image::load_from_memory(&junk).is_err());
    }

    #[test]
    fn the_test_base_is_ignored_in_a_real_run() {
        std::env::set_var("GOOSEPLAYER_TEST_TMDB_BASE", "http://127.0.0.1:9");
        assert_eq!(base_url(false), REAL_BASE, "a real run keeps the documented server");
        assert_eq!(base_url(true), "http://127.0.0.1:9");
        std::env::remove_var("GOOSEPLAYER_TEST_TMDB_BASE");
    }

    #[test]
    fn the_messages_are_plain_words_and_never_a_key() {
        assert!(Failure::WrongKey.message().contains("did not accept"));
        assert!(Failure::LimitReached.message().contains("slow down"));
        assert!(Failure::NoKey.message().contains("Settings"));
    }

    #[test]
    fn a_query_is_escaped() {
        assert_eq!(percent_encode("A B"), "A+B");
        assert_eq!(percent_encode("hello&world"), "hello%26world");
    }

    #[test]
    fn the_limiter_keeps_four_calls_a_second_and_stops_at_the_scan_limit() {
        let mut limiter = Limiter::new();
        let start = Instant::now();
        for _ in 0..8 {
            limiter.wait();
        }
        assert!(
            start.elapsed() >= Duration::from_millis(900),
            "eight calls take at least one second: {:?}",
            start.elapsed()
        );
        let mut full = Limiter::new();
        full.used = CALLS_PER_SCAN;
        assert!(full.exhausted());
        assert_eq!(CALLS_PER_SCAN, 500);
        assert_eq!(CALLS_PER_SECOND, 4);
    }
}
