//! H2.2: the three version files must always agree.
//!
//! A text test in the style of `acl_check.rs`: no build, no running app, just
//! the three files read and compared. `package.json` and `tauri.conf.json` are
//! read as JSON; `Cargo.toml` is scanned for the `[package]` version line, so
//! no extra crate is needed for one number.

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is `<repo>\src-tauri` for every test run.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the manifest lives in src-tauri")
        .to_path_buf()
}

pub fn package_json_version() -> String {
    let text = std::fs::read_to_string(repo_root().join("package.json"))
        .expect("package.json to be readable");
    let value: serde_json::Value = serde_json::from_str(&text).expect("package.json to be JSON");
    value
        .get("version")
        .and_then(|v| v.as_str())
        .expect("package.json to hold a version")
        .to_string()
}

pub fn tauri_conf_version() -> String {
    let text = std::fs::read_to_string(repo_root().join("src-tauri").join("tauri.conf.json"))
        .expect("tauri.conf.json to be readable");
    let value: serde_json::Value =
        serde_json::from_str(&text).expect("tauri.conf.json to be JSON");
    value
        .get("version")
        .and_then(|v| v.as_str())
        .expect("tauri.conf.json to hold a version")
        .to_string()
}

pub fn cargo_toml_version() -> String {
    let text = std::fs::read_to_string(repo_root().join("src-tauri").join("Cargo.toml"))
        .expect("Cargo.toml to be readable");
    let mut in_package = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if in_package {
            if let Some(rest) = trimmed.strip_prefix("version") {
                if let Some(value) = rest.trim_start().strip_prefix('=') {
                    return value.trim().trim_matches('"').to_string();
                }
            }
        }
    }
    panic!("Cargo.toml has no [package] version");
}

/// The one number all three files must carry.
pub fn agreed_version() -> Result<String, String> {
    let package = package_json_version();
    let conf = tauri_conf_version();
    let cargo = cargo_toml_version();
    if package != conf || package != cargo {
        return Err(format!(
            "the version files disagree: package.json {package}, tauri.conf.json {conf}, Cargo.toml {cargo}"
        ));
    }
    Ok(package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_version_files_agree() {
        let version = agreed_version().expect("the three version files must agree");
        assert!(
            !version.is_empty() && version.split('.').count() >= 2,
            "a version looks like 0.1.0, got {version:?}"
        );
    }
}
