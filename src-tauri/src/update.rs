//! H7: the signed updater.
//!
//! The page gets no permission of the updater plugin: three app commands are
//! the only way in, and Rust builds the updater, hands it the address and the
//! public key itself.
//!
//! The shipped config keeps one `https` endpoint and the encoded signer public key. A
//! release build refuses every other scheme, and `dangerousInsecureTransportProtocol`
//! is never set. In a test run only, the address may come from
//! `GOOSEPLAYER_TEST_UPDATE_BASE` (a stand-in on 127.0.0.1) and the public key
//! from `GOOSEPLAYER_TEST_UPDATE_PUBKEY` (the public half of a throwaway pair).
//! A real run ignores both and writes one line to its log.
//!
//! Why the test run does not call the plugin's own `check()`: a release build
//! refuses a non-https endpoint, and the switch that would allow it is
//! config-only (see the Phase 5 report, Part 0). So the manifest is fetched
//! over the loopback and handed to `Updater::restore_update`, which runs the
//! plugin's own target selection, version comparison and signed-version check;
//! the package is then downloaded and verified by the plugin.

use serde::Serialize;

/// 24 hours, in milliseconds.
pub const ONE_DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// H7.3: the notes are shown as plain text, at most this many characters.
pub const NOTES_LIMIT: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// A check may run.
    Ready,
    /// The switch is off, or this is not an automatic check.
    Off,
    /// No address or no public key.
    NotSetUp,
    /// The last automatic check ran less than 24 hours ago.
    TooSoon,
}

/// H7.3, as one rule without a network call.
pub fn decision(
    automatic: bool,
    switch_on: bool,
    endpoint: &str,
    pubkey: &str,
    last_check_ms: i64,
    now_ms: i64,
) -> Decision {
    if endpoint.trim().is_empty() || pubkey.trim().is_empty() {
        return Decision::NotSetUp;
    }
    if !automatic {
        return Decision::Ready;
    }
    if !switch_on {
        return Decision::Off;
    }
    if last_check_ms > 0 && now_ms - last_check_ms < ONE_DAY_MS {
        return Decision::TooSoon;
    }
    Decision::Ready
}

/// H7.8: the plain words of the updater.
pub fn message(decision: Decision) -> &'static str {
    match decision {
        Decision::Ready => "",
        Decision::Off => "",
        Decision::NotSetUp => "Updates are not set up yet.",
        Decision::TooSoon => "",
    }
}

/// H7.5: the test address and key, ignored in a real run with one log line.
/// The address must be plain `http` on the loopback; anything else is refused
/// rather than used.
pub fn test_settings(test_run: bool) -> (Option<String>, Option<String>) {
    let base = std::env::var("GOOSEPLAYER_TEST_UPDATE_BASE").ok().map(|value| value.trim().trim_end_matches('/').to_string()).filter(|value| !value.is_empty());
    let key = std::env::var("GOOSEPLAYER_TEST_UPDATE_PUBKEY").ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
    if test_run {
        return (base, key);
    }
    if base.is_some() || key.is_some() {
        crate::paths::log("update: this is the owner's run; the GOOSEPLAYER_TEST_UPDATE_* variables are ignored");
    }
    (None, None)
}

/// H7.5: a test run's update address, as the guide's reviewer asked: `http`
/// on `127.0.0.1` (or `[::1]`) only, a port, no path beyond "/".
pub fn checked_test_base(text: &str) -> Result<String, String> {
    let url = url::Url::parse(text.trim()).map_err(|_| "The test update address is not a link.".to_string())?;
    if url.scheme() != "http" {
        return Err("A test update address is http on the loopback only.".into());
    }
    let host = url.host_str().unwrap_or_default();
    let loopback = host == "127.0.0.1" || host == "::1" || host == "[::1]";
    if !loopback {
        return Err("A test update address names the loopback only.".into());
    }
    if url.port().is_none() {
        return Err("A test update address needs a port.".into());
    }
    if !(url.path() == "/" || url.path().is_empty()) || url.query().is_some() || url.fragment().is_some() {
        return Err("A test update address has no path.".into());
    }
    Ok(format!("{}://{}{}", "http", if host == "::1" { "[::1]".to_string() } else { host.to_string() }, format!(":{}", url.port().unwrap())))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub date: String,
    pub size: u64,
    pub notes: String,
}

/// H7.3: the notes are outside text, at most 4,000 characters.
pub fn clean_notes(text: &str) -> String {
    text.chars().take(NOTES_LIMIT).collect()
}

/// The file name a download gets under `<data folder>\updates\`.
pub fn package_name(version: &str) -> String {
    let safe: String = version
        .chars()
        .map(|character| if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') { character } else { '_' })
        .collect();
    format!("GoosePlayer_{safe}_updater.exe")
}

/// The test manifest: exactly the dynamic format of the documentation
/// (`version`, `url`, `signature`, `notes`, `pub_date`).
pub fn read_manifest(text: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("The update file could not be read: {error}"))?;
    for field in ["version", "url", "signature"] {
        if value.get(field).and_then(|item| item.as_str()).map(|item| item.trim().is_empty()).unwrap_or(true) {
            return Err(format!("The update file has no {field}."));
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_automatic_check_needs_the_switch_the_key_and_a_day() {
        let now = 1_000_000_000_000;
        assert_eq!(
            decision(true, false, "https://example.com/latest.json", "a key", 0, now),
            Decision::Off
        );
        assert_eq!(
            decision(true, true, "", "a key", 0, now),
            Decision::NotSetUp
        );
        assert_eq!(
            decision(true, true, "https://example.com/latest.json", "  ", 0, now),
            Decision::NotSetUp
        );
        assert_eq!(
            decision(true, true, "https://example.com/latest.json", "a key", now - ONE_DAY_MS / 2, now),
            Decision::TooSoon
        );
        assert_eq!(
            decision(true, true, "https://example.com/latest.json", "a key", now - ONE_DAY_MS - 1, now),
            Decision::Ready
        );
        // A click always checks, whatever the switch says.
        assert_eq!(
            decision(false, false, "https://example.com/latest.json", "a key", now, now),
            Decision::Ready
        );
        assert_eq!(message(Decision::NotSetUp), "Updates are not set up yet.");
    }

    #[test]
    fn the_notes_are_cut_at_four_thousand_characters() {
        let long = "x".repeat(5000);
        assert_eq!(clean_notes(&long).chars().count(), NOTES_LIMIT);
        assert_eq!(clean_notes("short"), "short");
    }

    #[test]
    fn a_package_name_is_safe_for_a_file_name() {
        assert_eq!(package_name("0.1.1-test"), "GoosePlayer_0.1.1-test_updater.exe");
        assert_eq!(package_name("0.1.1/../x"), "GoosePlayer_0.1.1_.._x_updater.exe");
        assert!(!package_name("a\\b:c").contains('\\'));
        assert!(!package_name("a\\b:c").contains(':'));
    }

    #[test]
    fn a_manifest_needs_the_three_fields_of_the_documentation() {
        let good = r#"{"version":"0.1.1-test","url":"http://127.0.0.1:9/file.exe","signature":"sig","notes":"n"}"#;
        assert!(read_manifest(good).is_ok());
        assert!(read_manifest(r#"{"version":"1.0.0","url":"x"}"#).is_err());
        assert!(read_manifest("not json").is_err());
    }

    #[test]
    fn the_test_variables_are_ignored_in_a_real_run() {
        std::env::set_var("GOOSEPLAYER_TEST_UPDATE_BASE", "http://127.0.0.1:9");
        std::env::set_var("GOOSEPLAYER_TEST_UPDATE_PUBKEY", "a-public-key");
        assert_eq!(test_settings(false), (None, None));
        assert_eq!(
            test_settings(true),
            (Some("http://127.0.0.1:9".into()), Some("a-public-key".into()))
        );
        std::env::remove_var("GOOSEPLAYER_TEST_UPDATE_BASE");
        std::env::remove_var("GOOSEPLAYER_TEST_UPDATE_PUBKEY");
    }

    #[test]
    fn a_test_address_is_plain_http_on_the_loopback_with_a_port() {
        assert_eq!(checked_test_base("http://127.0.0.1:8299").unwrap(), "http://127.0.0.1:8299");
        assert_eq!(checked_test_base("http://[::1]:8299").unwrap(), "http://[::1]:8299");
        assert!(checked_test_base("https://127.0.0.1:8299").is_err());
        assert!(checked_test_base("http://example.com:8299").is_err());
        assert!(checked_test_base("http://192.168.1.5:8299").is_err());
        assert!(checked_test_base("http://127.0.0.1").is_err(), "a port is required");
        assert!(checked_test_base("http://127.0.0.1:8299/sub").is_err());
        assert!(checked_test_base("not a link").is_err());
    }
}
