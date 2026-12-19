//! K2.8: one running player.
//!
//! `tauri-plugin-single-instance` hands the second process's arguments to the
//! first. A link or file then plays in the running window, unless the owner's
//! setting asks for a new window; that path spawns the same second process as
//! before, with `GOOSEPLAYER_NEW_WINDOW=1` so it does not forward itself back.
//!
//! H6.3: a `gooseplayer://` link as the first argument of a first start takes
//! the same path as a hand-over: one parser and one switch.

use std::path::Path;

use tauri::{AppHandle, Emitter, Manager};

use crate::engine::lock;
use crate::settings::Settings;
use crate::{linktype, links};

pub(crate) fn log_startup(argv: impl IntoIterator<Item = std::ffi::OsString>) {
    let has_arguments = argv.into_iter().nth(1).is_some();
    crate::paths::log(&format!(
        "GoosePlayer {} starting (launch arguments present: {has_arguments})",
        env!("CARGO_PKG_VERSION")
    ));
}

/// Turn one start argument into what the player may open. `None` means
/// "nothing opens", with one log line saying why. Shared by `received` (a
/// hand-over) and `bootstrap_args` (a first start).
pub fn target_from_argument(raw: &str, cwd: &Path, link_type_on: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // C7: an argument that starts with `-` is refused here too. The exe has
    // proof hooks behind such arguments.
    if trimmed.starts_with('-') {
        crate::paths::log("instance: refused an argument that starts with '-'");
        return None;
    }
    if trimmed.to_ascii_lowercase().starts_with("gooseplayer:") {
        if !link_type_on {
            crate::paths::log("instance: the link type is off; the gooseplayer link is dropped");
            return None;
        }
        return match linktype::parse_open_argument(raw) {
            Ok(address) => Some(address),
            Err(error) => {
                // The parser constructs these messages from fixed rule text.
                crate::paths::log(&format!("instance: refused GoosePlayer link: {error}"));
                None
            }
        };
    }
    if links::is_stream_url(trimmed) {
        return Some(trimmed.to_string());
    }
    // C7: the single-instance plugin hands over the second process's working
    // folder; a relative path is resolved against that, never against the
    // first process's folder.
    let candidate = Path::new(trimmed);
    let path = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        cwd.join(candidate)
    };
    if !path.exists() {
        crate::paths::log("instance: the arriving argument is not a file or a link");
        return None;
    }
    Some(path.to_string_lossy().to_string())
}

/// The arguments a first start hands to the page. A `gooseplayer://` link is
/// parsed here, so `boot.args` never carries the raw link (F4).
pub fn bootstrap_args(settings: &Settings) -> Vec<String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some(index) = args
        .iter()
        .position(|arg| !arg.trim().is_empty() && !arg.trim().starts_with('-'))
    else {
        return args;
    };
    if args[index]
        .trim()
        .to_ascii_lowercase()
        .starts_with("gooseplayer:")
    {
        match target_from_argument(&args[index], &cwd, settings.link_type_enabled) {
            Some(target) => args[index] = target,
            None => return Vec::new(),
        }
    }
    args
}

pub fn received(app: &AppHandle, argv: Vec<String>, cwd: &Path) {
    let Some(raw) = argv.iter().skip(1).find(|arg| !arg.trim().is_empty()) else {
        return;
    };
    let settings = {
        let state = app.state::<std::sync::Mutex<Settings>>();
        let current = lock(&state).clone();
        current
    };
    let Some(target) = target_from_argument(raw, cwd, settings.link_type_enabled) else {
        return;
    };
    if settings.open_in_new_window {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .env("GOOSEPLAYER_NEW_WINDOW", "1")
                .arg(&target)
                .spawn();
        }
        return;
    }
    let _ = app.emit_to("main", "goose:open-arg", target);
    if let Some(window) = app.get_window("main") {
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_and_argument_refusals_do_not_log_input() {
        let nested = "gooseplayer://open?url=https%3A%2F%2FGP28_LAUNCH_USER%40example.invalid%2FGP28_LAUNCH_MEDIA%3Fsig%3DGP28_LAUNCH_QUERY";
        let missing = "GP28_LAUNCH_PATH/GP28_LAUNCH_FILE.mp4";
        let stream = "https://example.invalid/media?sig=GP28_LAUNCH_DIRECT";
        let argv = ["GP28_LAUNCH_EXE/gooseplayer.exe", nested, missing, stream];
        log_startup(argv.map(std::ffi::OsString::from));
        log_startup([std::ffi::OsString::from(argv[0])]);

        let cwd = crate::paths::temp_dir();
        assert_eq!(target_from_argument(nested, &cwd, true), None);
        assert_eq!(target_from_argument(missing, &cwd, true), None);
        assert_eq!(target_from_argument(stream, &cwd, true).as_deref(), Some(stream));

        let log = std::fs::read_to_string(crate::paths::log_file()).unwrap();
        assert!(!log.contains("GP28_LAUNCH_"));
        for expected in [
            "starting (launch arguments present: true)",
            "starting (launch arguments present: false)",
            "instance: refused GoosePlayer link: That address holds a user name or a password.",
            "instance: the arriving argument is not a file or a link",
        ] {
            assert!(log.contains(expected), "missing diagnostic: {expected}");
        }
    }

    #[test]
    fn a_first_start_parses_a_link_only_when_the_switch_is_on() {
        let cwd = std::env::temp_dir();
        let link = "gooseplayer://open?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DjNQXAC9IVRw";
        assert_eq!(
            target_from_argument(link, &cwd, true).as_deref(),
            Some("https://www.youtube.com/watch?v=jNQXAC9IVRw")
        );
        assert_eq!(target_from_argument(link, &cwd, false), None);
    }

    #[test]
    fn hostile_links_are_refused_by_the_shared_function() {
        let cwd = std::env::temp_dir();
        for bad in [
            "gooseplayer://open?url=file%3A%2F%2F%2FC%3A%2FWindows%2Fwin.ini",
            "gooseplayer://open?url=javascript%3Aalert(1)",
            "gooseplayer://open?url=https%3A%2F%2Fuser%3Asecret%40www.youtube.com%2Fwatch%3Fv%3Dx",
            "gooseplayer://open?url=http%3A%2F%2F127.0.0.1%3A9222%2Fjson",
            "gooseplayer://open?url=http%3A%2F%2Flocalhost%2Fx.mp4",
            "gooseplayer://open?url=--smtc-probe",
        ] {
            assert_eq!(target_from_argument(bad, &cwd, true), None, "{bad}");
        }
    }
}
