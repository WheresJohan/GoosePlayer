use std::path::{Path, PathBuf};

/// The one folder GoosePlayer owns: %LOCALAPPDATA%\GoosePlayer.
///
/// G1: a test build never reads or writes that folder. Every file below it
/// (`gooseplayer.log`, `settings.json`, `resume.json`, the history database,
/// the view's profile) then lives in one folder in `%TEMP%` instead. The
/// release build is unchanged.
#[cfg(not(test))]
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join("gooseplayer-data")
        });
    base.join("GoosePlayer")
}

#[cfg(test)]
pub fn data_dir() -> PathBuf {
    // CR-N19: one fixed folder, never a fresh one per test run.
    std::env::temp_dir().join("gooseplayer-test-data")
}

pub fn ensure_data_dir() -> PathBuf {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn settings_file() -> PathBuf {
    ensure_data_dir().join("settings.json")
}

pub fn resume_file() -> PathBuf {
    ensure_data_dir().join("resume.json")
}

pub fn window_file() -> PathBuf {
    ensure_data_dir().join("window.json")
}

pub fn log_file() -> PathBuf {
    ensure_data_dir().join("gooseplayer.log")
}

pub fn temp_dir() -> PathBuf {
    let dir = ensure_data_dir().join("tmp");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// H3.3: posters of the video library, made when the first poster is written.
pub fn posters_dir() -> PathBuf {
    let dir = ensure_data_dir().join("posters");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// H3.3: a downloaded update package, made when the first one is written.
pub fn updates_dir() -> PathBuf {
    let dir = ensure_data_dir().join("updates");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// H1: where the main view's WebView2 profile lives.
///
/// `None` means "leave Windows' own default alone": for the owner's real data
/// folder that is `AppData\Local\com.goose.gooseplayer\EBWebView`, unchanged
/// from every accepted build.
///
/// A scratch identity gets `Some(<data folder>\webview-main)` instead, so a
/// start that redirects `LOCALAPPDATA` but forgets `USERPROFILE` can no longer
/// write a profile folder into the owner's real `AppData\Local`: Tauri's
/// config `dataDirectory` is relative to Windows' known folder, which follows
/// `USERPROFILE`, so the folder must be handed in as an absolute path.
/// `WEBVIEW2_USER_DATA_FOLDER` is not used: it would merge this view's folder
/// with the YouTube view's.
pub fn main_view_data_dir(data_dir: &Path, identity_is_real: bool) -> Option<PathBuf> {
    if identity_is_real {
        None
    } else {
        Some(data_dir.join("webview-main"))
    }
}

/// Pictures\GoosePlayer under the user's home folder.
pub fn default_screenshot_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| ensure_data_dir());
    home.join("Pictures").join("GoosePlayer")
}

pub fn resolve_screenshot_dir(configured: &str) -> PathBuf {
    let text = configured.trim();
    if text.is_empty() {
        default_screenshot_dir()
    } else {
        PathBuf::from(text)
    }
}

/// The raw text of a web error is for the log only. The address stays out: it
/// can hold a key.
pub fn log_web(place: &str, error: reqwest::Error) {
    log(&format!("{place}: {:?}", error.without_url()));
}

pub fn log(message: &str) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{stamp}] {message}\r\n");
    let path = log_file();
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = file.write_all(line.as_bytes());
    }
}

/// Write a file so that a reader never sees a half-written document.
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_build_keeps_every_file_in_temp() {
        let dir = data_dir();
        assert!(
            dir.starts_with(std::env::temp_dir()),
            "a test build must use %TEMP%, not {}",
            dir.display()
        );
        let expected = "gooseplayer-test-data".to_string();
        assert_eq!(dir.file_name().unwrap().to_string_lossy(), expected);
        for file in [settings_file(), resume_file(), window_file(), log_file()] {
            assert!(file.starts_with(&dir), "{} is outside the test folder", file.display());
            assert!(
                !file.to_string_lossy().to_lowercase().contains(r"\appdata\local\gooseplayer"),
                "{} points at the owner's real data folder",
                file.display()
            );
        }
        let real = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        if let Some(real) = real {
            assert_ne!(dir, real.join("GoosePlayer"), "the real data folder is never a test folder");
        }
    }

    #[test]
    fn the_main_view_folder_follows_the_identity() {
        let data = PathBuf::from(r"C:\scratch\appdata\local\GoosePlayer");
        assert_eq!(
            main_view_data_dir(&data, true),
            None,
            "the real data folder keeps Windows' default EBWebView folder"
        );
        let scratch = main_view_data_dir(&data, false).expect("a scratch run gets a folder");
        assert_eq!(scratch, data.join("webview-main"));
        assert!(
            scratch.starts_with(&data),
            "the scratch profile must lie inside the app's own data folder"
        );
        assert!(
            !scratch
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains(r"com.goose.gooseplayer\ebwebview"),
            "the scratch run must never name the owner's profile folder"
        );
    }

    #[test]
    fn the_new_folders_lie_under_the_data_folder() {
        let dir = data_dir();
        assert_eq!(posters_dir(), dir.join("posters"));
        assert_eq!(updates_dir(), dir.join("updates"));
    }

    #[test]
    fn screenshot_dir_falls_back_to_default() {
        assert_eq!(
            resolve_screenshot_dir("   "),
            default_screenshot_dir()
        );
        assert_eq!(
            resolve_screenshot_dir(r"D:\Shots"),
            PathBuf::from(r"D:\Shots")
        );
    }
}
