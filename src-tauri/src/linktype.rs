//! K2.8: the `gooseplayer://open?url=...` link type and its strict parser.
//!
//! The real registry is only written when the owner turns the switch on in
//! Settings. A check uses a scratch class name through the proof hook in
//! `main.rs`; it never touches the production key.

use winreg::enums::*;
use winreg::RegKey;

pub const PRODUCTION_CLASS: &str = "gooseplayer";

fn key_path(class: &str) -> String {
    format!(r"Software\Classes\{class}")
}

pub fn register(class: &str, exe: &std::path::Path) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(key_path(class))
        .map_err(|e| format!("Could not register the link type: {e}"))?;
    key.set_value("", &"URL:GoosePlayer".to_string())
        .map_err(|e| e.to_string())?;
    key.set_value("URL Protocol", &"".to_string())
        .map_err(|e| e.to_string())?;
    let (command, _) = key
        .create_subkey(r"shell\open\command")
        .map_err(|e| e.to_string())?;
    let value = format!("\"{}\" \"%1\"", exe.to_string_lossy());
    command.set_value("", &value).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn unregister(class: &str) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.delete_subkey_all(key_path(class)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove the link type: {error}")),
    }
}

pub fn registered(class: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(key_path(class))
        .is_ok()
}

pub fn command_value(class: &str) -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(key_path(class).to_string() + r"\shell\open\command")
        .ok()
        .and_then(|key| key.get_value::<String, _>("").ok())
}

/// Strict parse of the one argument a browser hands over. Anything else is
/// refused before the app opens anything.
pub fn parse_open_argument(arg: &str) -> Result<String, String> {
    let text = arg.trim();
    if text.is_empty() || text.len() > 2_100 {
        return Err("That link is not a GoosePlayer link.".into());
    }
    if !text.to_ascii_lowercase().starts_with("gooseplayer:") {
        return Err("That link is not a GoosePlayer link.".into());
    }
    let url = url::Url::parse(text).map_err(|_| "That GoosePlayer link could not be read.".to_string())?;
    if url.scheme() != "gooseplayer" || url.host_str() != Some("open") {
        return Err("That GoosePlayer link is not an “open” link.".into());
    }
    let mut inner: Vec<String> = url
        .query_pairs()
        .filter(|(name, _)| name == "url")
        .map(|(_, value)| value.to_string())
        .collect();
    if inner.len() != 1 {
        return Err("That GoosePlayer link must name exactly one address.".into());
    }
    let address = inner.remove(0);
    if address.len() > 2_000 {
        return Err("That address is too long.".into());
    }
    if address
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == '\\' || c.is_control())
    {
        return Err("That address holds characters a link may not hold.".into());
    }
    let parsed = url::Url::parse(&address).map_err(|_| "That address could not be read.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http and https addresses can be opened.".into());
    }
    // H6.1: sign-in data a web page put into a link never reaches a helper call.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("That address holds a user name or a password.".into());
    }
    // H6.2: a link from outside must not reach a local address. A public name
    // that resolves to a local address is not caught; this is a text rule.
    if is_local_address(&parsed) {
        return Err("That address is local, so a link from outside may not open it.".into());
    }
    Ok(parsed.to_string())
}

/// H6.2: loopback, private, link-local, unique-local and unspecified addresses,
/// in IPv4, IPv6 and the IPv4-mapped form. `localhost` and `*.localhost` too.
pub fn is_local_address(url: &url::Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => is_local_v4(ip),
        Some(url::Host::Ipv6(ip)) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_local_v4(v4);
            }
            is_local_v6(ip)
        }
        _ => false,
    }
}

fn is_local_v4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || (octets[0] == 100 && (64..128).contains(&octets[1])) // CGNAT
        || (octets[0] == 198 && (18..20).contains(&octets[1])) // benchmarking 198.18.0.0/15
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0) // IETF protocol assignments 192.0.0.0/24
        || octets[0] >= 224 // multicast 224.0.0.0/4 + reserved 240.0.0.0/4
}

fn is_local_v6(ip: std::net::Ipv6Addr) -> bool {
    let segments = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || (segments[0] & 0xfe00) == 0xfc00 // unique-local fc00::/7
        || (segments[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        || {
            // NAT64 well-known prefix 64:ff9b::/96.
            segments[0] == 0x0064
                && segments[1] == 0xff9b
                && segments[2..6].iter().all(|&s| s == 0)
        }
        || {
            // IPv4-compatible ::/96: the top 96 bits are zero and the low 32
            // bits hold an IPv4 address (`to_ipv4()`; `::` and `::1` are
            // already caught above). IPv4-mapped addresses are handled by
            // `is_local_address` before this function.
            segments[..6].iter().all(|&s| s == 0) && ip.to_ipv4().is_some()
        }
}

#[tauri::command]
pub fn set_link_type(
    state: tauri::State<'_, std::sync::Mutex<crate::settings::Settings>>,
    enabled: bool,
) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if enabled {
        register(PRODUCTION_CLASS, &exe)?;
    } else {
        unregister(PRODUCTION_CLASS)?;
    }
    let registered = registered(PRODUCTION_CLASS);
    // H6: the app's own switch is the settings field. The start reads it from
    // the settings file, and the registry only decides whether Windows routes
    // a `gooseplayer:` link here at all.
    let (next, ()) = crate::with_settings_locked(
        &crate::paths::settings_file(),
        state.inner(),
        |next| {
            next.link_type_enabled = registered;
            Ok(())
        },
    )?;
    Ok(next.link_type_enabled)
}

#[tauri::command]
pub fn link_type_status() -> bool {
    registered(PRODUCTION_CLASS)
}

/// The proof hook: writes and removes only a scratch class.
pub fn scratch_test(class: &str, target: Option<&std::path::Path>) -> String {
    if class == PRODUCTION_CLASS || !class.starts_with("gooseplayer-test-") {
        return serde_json::json!({
            "error": "the proof hook only writes gooseplayer-test-* keys"
        })
        .to_string();
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
    };
    let before = registered(class);
    let registered_ok = register(class, &exe).is_ok();
    let after = registered(class);
    let command = command_value(class).unwrap_or_default();
    let removed = unregister(class).is_ok();
    let gone = !registered(class);
    let json = serde_json::json!({
        "class": class,
        "before": before,
        "registered": registered_ok,
        "after": after,
        "command": command,
        "removed": removed,
        "gone": gone,
    });
    if let Some(target) = target {
        let _ = std::fs::write(target, json.to_string());
    }
    json.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(arg: &str) -> Option<String> {
        parse_open_argument(arg).ok()
    }

    #[test]
    fn a_plain_address_is_accepted() {
        assert_eq!(
            ok("gooseplayer://open?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3Dx").as_deref(),
            Some("https://www.youtube.com/watch?v=x")
        );
        assert_eq!(
            ok("gooseplayer://open?url=http%3A%2F%2Fexample.com%2Fclip.mp4").as_deref(),
            Some("http://example.com/clip.mp4")
        );
    }

    #[test]
    fn hostile_arguments_are_refused() {
        for bad in [
            "gooseplayer://open?url=%22quoted%22",
            "gooseplayer://open?url=https%3A%2F%2Fexample.com%2Fa%20b%22c",
            "gooseplayer://open?url=--smtc-probe",
            "gooseplayer://open?url=file%3A%2F%2F%2FC%3A%2FWindows%2Fwin.ini",
            "gooseplayer://open?url=%5C%5C127.0.0.1%5Cgp-none%5Cx.mp4",
            "gooseplayer://open?url=javascript%3Aalert(1)",
            "gooseplayer://open?url=gooseplayer%3A%2F%2Fopen%3Furl%3Dhttps%253A%252F%252Fx",
            "gooseplayer://open?url=https%3A%2F%2Fexample.com%2Fa&url=https%3A%2F%2Fexample.com%2Fb",
            "gooseplayer://elsewhere?url=https%3A%2F%2Fexample.com%2F",
            "file:///C:/Windows/win.ini",
            "",
        ] {
            assert!(ok(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn an_overlong_address_is_refused() {
        let long = format!(
            "gooseplayer://open?url=https%3A%2F%2Fexample.com%2F{}",
            "a".repeat(2_100)
        );
        assert!(ok(&long).is_none());
    }

    fn link(address: &str) -> String {
        format!(
            "gooseplayer://open?url={}",
            url::form_urlencoded::byte_serialize(address.as_bytes()).collect::<String>()
        )
    }

    #[test]
    fn a_user_name_or_password_is_refused() {
        assert!(ok(&link("https://user:secret@www.youtube.com/watch?v=x")).is_none());
        assert!(ok(&link("https://user@www.youtube.com/watch?v=x")).is_none());
        assert!(ok(&link("https://www.youtube.com/watch?v=x")).is_some());
    }

    #[test]
    fn a_local_address_is_refused_for_a_link_from_outside() {
        for bad in [
            "http://localhost/x.mp4",
            "http://x.localhost/x.mp4",
            "http://127.0.0.1:9222/json",
            "http://127.1/x",
            "http://2130706433/",
            "http://0x7f.0.0.1/",
            "http://0.0.0.0/",
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.1.1/",
            "http://100.64.0.1/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://[::]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert!(ok(&link(bad)).is_none(), "{bad}");
        }
        assert!(ok(&link("https://www.youtube.com/watch?v=x")).is_some());
        assert!(ok(&link("https://example.com/x.mp4")).is_some());
    }

    #[test]
    fn a_benchmark_address_is_refused() {
        assert!(ok(&link("http://198.18.0.1/")).is_none());
    }

    #[test]
    fn an_ietf_protocol_assignment_address_is_refused() {
        assert!(ok(&link("http://192.0.0.1/")).is_none());
    }

    #[test]
    fn a_multicast_address_is_refused() {
        assert!(ok(&link("http://224.0.0.1/")).is_none());
    }

    #[test]
    fn a_reserved_address_is_refused() {
        assert!(ok(&link("http://240.0.0.1/")).is_none());
    }

    #[test]
    fn a_nat64_address_is_refused() {
        assert!(ok(&link("http://[64:ff9b::7f00:1]/")).is_none());
    }

    #[test]
    fn an_ipv4_compatible_address_is_refused() {
        assert!(ok(&link("http://[::127.0.0.1]/")).is_none());
    }
}
