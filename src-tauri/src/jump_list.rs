//! H3 — Jump List "Recent" entries.
//!
//! Adds the file the user opens to Windows' per-app jump list ("Recent")
//! via `SHAddToRecentDocs(SHARD_PATHW, path)`. This is the cheap half of the
//! H3 Windows-integration feature (the System Media Transport Controls half
//! lives in `smtc.rs`).
//!
//! The function is deliberately tiny and self-contained: it links `shell32`
//! directly so the module needs no new Cargo feature. It fails soft — a
//! refused or missing jump list never breaks playback. The only logic that
//! can be unit-tested on any host (path sanitizing) is a plain function.

use std::path::Path;

/// `SHARD_PATHW` — the `pv` argument is a null-terminated wide-character path.
const SHARD_PATHW: u32 = 3;

/// Add `path` to the jump list's "Recent" items. Returns `Ok` even on
/// non-Windows (no-op) so callers never have to `cfg`-gate the call.
///
/// H1.4: the same decision that names the running player gates this call. A
/// run that is not on the real data folder must not put a test file into the
/// owner's Windows Recent list (`SHAddToRecentDocs` resolves that folder
/// itself, so a scratch `APPDATA` does not keep it out).
pub fn add_recent(path: &str) -> Result<(), String> {
    let path = sanitize(path);
    if path.is_empty() {
        return Ok(());
    }
    record_recent(&path, crate::guard::identity_is_real());
    Ok(())
}

/// The one side effect, split out so a test can prove the scratch side is a
/// no-op without touching Windows' recent list.
fn record_recent(path: &str, identity_real: bool) -> bool {
    if !identity_real {
        crate::paths::log("jump list: skipped, this is not the real data folder");
        return false;
    }
    #[cfg(windows)]
    {
        // Own `extern` to avoid needing the `Win32_UI_Shell` Cargo feature.
        unsafe extern "system" {
            fn SHAddToRecentDocs(uflags: u32, pv: *const core::ffi::c_void);
        }
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            SHAddToRecentDocs(SHARD_PATHW, wide.as_ptr() as *const core::ffi::c_void);
        }
        crate::paths::log("jump list: submitted a recent file to Windows");
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    true
}

/// Trim, reject empty / non-file paths. Pure so it is testable everywhere.
pub fn sanitize(path: &str) -> String {
    let path = path.trim();
    if path.is_empty() {
        return String::new();
    }
    let path = Path::new(path);
    if !path.is_file() {
        return String::new();
    }
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_and_whitespace_paths_are_rejected() {
        assert_eq!(sanitize(""), "");
        assert_eq!(sanitize("   "), "");
        assert_eq!(sanitize("\t\n"), "");
    }

    #[test]
    fn directory_paths_are_rejected() {
        // A path to a directory is not a playable file.
        let dir = std::env::temp_dir();
        assert_eq!(sanitize(dir.to_str().unwrap()), "");
    }

    #[test]
    fn an_existing_file_survives_sanitizing() {
        let file = std::env::temp_dir().join("gooseplayer-jump-list-test.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(sanitize(file.to_str().unwrap()), file.to_str().unwrap());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_missing_file_is_rejected() {
        let missing = std::env::temp_dir().join("gooseplayer-does-not-exist.mp4");
        assert_eq!(sanitize(missing.to_str().unwrap()), "");
    }

    #[test]
    fn a_scratch_run_adds_no_recent_item() {
        let file = std::env::temp_dir().join("gooseplayer-jump-list-scratch.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(
            !record_recent(file.to_str().unwrap(), false),
            "a scratch folder must not reach Windows' recent list"
        );
        let _ = std::fs::remove_file(&file);
    }
}
