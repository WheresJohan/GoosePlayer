//! Test-only start hooks (H3).
//!
//! One place decides every hook. `main.rs` only passes the arguments here, so a
//! new hook cannot skip the gate by accident:
//!
//! 1. In a protected run every hook ends at once: it runs nothing, writes
//!    nothing and exits with code 3.
//! 2. A hook takes a file *name*, never a path: letters, digits, `-` and `_`,
//!    the ending `.json`, at most 64 characters. It is written to
//!    `<data folder>\hook-out\<name>`. Anything else is refused (exit code 4).
//!
//! The hooks exist for proof scripts; the app itself never calls one.

use std::path::{Path, PathBuf};

/// Exit code of a hook refused in a protected run.
pub const PROTECTED_CODE: i32 = 3;
/// Exit code of a hook whose file name or arguments are not acceptable.
pub const REFUSED_CODE: i32 = 4;

/// Every hook name the exe answers. Keep this list and `run` together: the test
/// below walks it and proves that every one of them is refused when protected.
pub const HOOKS: &[&str] = &[
    "--smtc-probe",
    "--smtc-toggle",
    "--smtc-next",
    "--smtc-previous",
    "--linktype-test",
    "--yt-install",
    "--yt-update-check",
    "--youtube-probe-gate",
];

pub fn is_hook(name: &str) -> bool {
    HOOKS.contains(&name)
}

/// `<data folder>\hook-out\<name>`, or `None` for anything that is not a plain
/// file name. A path, `..`, a drive, a stream name and an empty name all fail.
pub fn hook_file(data_dir: &Path, name: &str) -> Option<PathBuf> {
    if name.len() > 64 || !name.ends_with(".json") {
        return None;
    }
    let stem = &name[..name.len() - ".json".len()];
    if stem.is_empty()
        || !stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(data_dir.join("hook-out").join(name))
}

fn write_json(target: Option<&PathBuf>, json: &str) {
    if let Some(target) = target {
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(target, json);
    } else {
        println!("{json}");
    }
}

/// Run one hook. `None` means "not a hook, start the app". In a protected run
/// the answer is `Some(3)` before anything else happens.
pub fn run(args: &[String], test_run: bool, data_dir: &Path) -> Option<i32> {
    let first = args.first()?.as_str();
    if !is_hook(first) {
        return None;
    }
    if !test_run {
        return Some(PROTECTED_CODE);
    }
    let rest = &args[1..];
    // A hook without a file name has nowhere to answer: refuse it (exit 4)
    // instead of printing to a console a proof script may not read.
    let Some(name) = rest.first() else {
        return Some(REFUSED_CODE);
    };
    let target = match hook_file(data_dir, name) {
        Some(path) => Some(path),
        None => return Some(REFUSED_CODE),
    };
    // A test build must never perform a hook's real action: a broken gate in a
    // unit test could otherwise read media sessions, press a key or download.
    if cfg!(test) {
        write_json(
            target.as_ref(),
            &serde_json::json!({ "test": true, "hook": first }).to_string(),
        );
        return Some(0);
    }
    match first {
        "--smtc-probe" => {
            let title = rest.get(1).map(String::as_str).unwrap_or("");
            write_json(target.as_ref(), &crate::media_sessions::probe(title));
        }
        "--smtc-toggle" => {
            let title = rest.get(1).map(String::as_str).unwrap_or("");
            let json = crate::media_sessions::toggle_own_session(title, &|list| {
                write_json(target.as_ref(), list);
            });
            write_json(target.as_ref(), &json);
        }
        "--smtc-next" | "--smtc-previous" => {
            let title = rest.get(1).map(String::as_str).unwrap_or("");
            let next = first == "--smtc-next";
            let json = crate::media_sessions::skip_session(title, next, &|list| {
                write_json(target.as_ref(), list);
            });
            write_json(target.as_ref(), &json);
        }
        "--linktype-test" => {
            let class = rest.get(1).map(String::as_str).unwrap_or("");
            let json = crate::linktype::scratch_test(class, target.as_deref());
            if target.is_none() {
                println!("{json}");
            }
        }
        "--yt-install" => {
            let json = match crate::ytdlp::install(true) {
                Ok(status) => serde_json::json!({ "ok": true, "status": status }),
                Err(error) => serde_json::json!({ "ok": false, "error": error }),
            };
            write_json(target.as_ref(), &json.to_string());
        }
        "--yt-update-check" => {
            let json = match crate::ytdlp::check_update() {
                Ok(info) => serde_json::json!({ "ok": true, "info": info }),
                Err(error) => serde_json::json!({ "ok": false, "error": error }),
            };
            write_json(target.as_ref(), &json.to_string());
        }
        "--youtube-probe-gate" => {
            let json = serde_json::json!({
                "allowed": crate::youtube::probe_gate(),
                "dataDir": crate::paths::data_dir().to_string_lossy(),
            });
            write_json(target.as_ref(), &json.to_string());
        }
        _ => return Some(REFUSED_CODE),
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gp-hook-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        dir
    }

    #[test]
    fn every_hook_is_refused_in_a_protected_run() {
        let dir = scratch("gate");
        for name in HOOKS {
            let args = vec![
                (*name).to_string(),
                "x.json".to_string(),
                "a made-up title".to_string(),
            ];
            assert_eq!(
                run(&args, false, &dir),
                Some(PROTECTED_CODE),
                "{name} ran in a protected run"
            );
            assert!(
                !dir.join("hook-out").exists(),
                "{name} wrote a file in a protected run"
            );
        }
        assert_eq!(run(&["--not-a-hook".to_string()], false, &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hook_without_a_file_name_is_refused() {
        let dir = scratch("noname");
        for name in HOOKS {
            assert_eq!(
                run(&[(*name).to_string()], true, &dir),
                Some(REFUSED_CODE),
                "{name} answered without a file name"
            );
            assert!(
                !dir.join("hook-out").exists(),
                "{name} wrote a file without a name"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_test_build_writes_a_stand_in_answer() {
        let dir = scratch("standin");
        let args = vec!["--smtc-probe".to_string(), "s.json".to_string()];
        assert_eq!(run(&args, true, &dir), Some(0));
        let text = std::fs::read_to_string(dir.join("hook-out").join("s.json")).expect("answer");
        let json: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(json["test"], serde_json::json!(true));
        assert_eq!(json["hook"], serde_json::json!("--smtc-probe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hook_takes_a_file_name_not_a_path() {
        let dir = scratch("names");        for good in ["x.json", "probe-1_a.json", "A.json"] {
            assert!(hook_file(&dir, good).is_some(), "{good}");
        }
        for bad in [
            "",
            "x",
            ".json",
            "..\\x.json",
            "x.json:y",
            "C:\\x.json",
            "sub/x.json",
            "a b.json",
            "x.JSON",
            "x.json ",
            &format!("{}.json", "a".repeat(60)),
        ] {
            assert!(hook_file(&dir, bad).is_none(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
