//! Start-up guards that must run before any web view exists.
//!
//! S3: a WebView2 debugging port set through `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`
//! on the owner's real data folder would hand their Google session to any
//! script on this PC. The app keeps that variable only when the data folder is
//! proven to be a test folder:
//!
//! 1. it is not `<profile folder of the process token>\AppData\Local\GoosePlayer`,
//!    after Windows has resolved both paths;
//! 2. a marker file `test-data-folder.txt` lies in it (only test tools write it);
//! 3. `GOOSEPLAYER_GUARD_AS_REAL` is not `1`.
//!
//! In every other case, and when a Windows call fails, the app removes the
//! variable. The same decision gates the test-only commands and the view's
//! test arguments.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::TOKEN_QUERY;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFinalPathNameByHandleW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GETFINALPATHNAMEBYHANDLE_FLAGS, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::GetUserProfileDirectoryW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::paths;

pub const MARKER_FILE: &str = "test-data-folder.txt";

/// One decision, shared by every test-only door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Remove the debugging arguments, refuse test-only commands.
    Protected,
    /// The folder is proven to be a test folder.
    TestRun,
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// The profile folder Windows names for the process token, never an
/// environment variable. `None` when the API fails.
pub fn profile_dir() -> Option<PathBuf> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut size = 0u32;
        let _ = GetUserProfileDirectoryW(token, PWSTR(std::ptr::null_mut()), &mut size);
        if size == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buffer = vec![0u16; size as usize];
        let ok = GetUserProfileDirectoryW(token, PWSTR(buffer.as_mut_ptr()), &mut size).is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16(&buffer[..end])
            .ok()
            .map(PathBuf::from)
    }
}

/// `<profile folder of the process token>\AppData\Local\GoosePlayer`.
pub fn real_data_dir() -> Option<PathBuf> {
    profile_dir().map(|profile| profile.join("AppData").join("Local").join("GoosePlayer"))
}

/// Windows' own final spelling of a folder: resolves `..`, `.`, trailing dots,
/// short names, junctions and case. `None` when it does not exist or a call
/// fails; the decision treats that as the protected side.
fn final_path(path: &Path) -> Option<String> {
    let name = wide(path.as_os_str());
    unsafe {
        let handle = CreateFileW(
            PCWSTR(name.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .ok()?;
        let needed = GetFinalPathNameByHandleW(handle, &mut [], GETFINALPATHNAMEBYHANDLE_FLAGS(0));
        if needed == 0 {
            let _ = CloseHandle(handle);
            return None;
        }
        let mut buffer = vec![0u16; needed as usize + 1];
        let written = GetFinalPathNameByHandleW(handle, &mut buffer, GETFINALPATHNAMEBYHANDLE_FLAGS(0));
        let _ = CloseHandle(handle);
        if written == 0 {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        let text = String::from_utf16(&buffer[..end]).ok()?;
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
        Some(text.trim_end_matches('\\').to_ascii_lowercase())
    }
}

/// Whether two paths name the same folder after Windows resolved them.
/// `None` means a Windows call failed.
pub fn same_folder(left: &Path, right: &Path) -> Option<bool> {
    Some(final_path(left)? == final_path(right)?)
}

/// Windows' own spelling of a path, lowercased, for a prefix comparison.
/// `None` when the path does not exist or a call fails.
pub fn final_name(path: &Path) -> Option<String> {
    final_path(path)
}

/// Windows' spelling of a folder that may not exist yet: the resolved parent
/// and the folder's own name. Used for the identity decision only, where a
/// missing real folder on the very first start must still answer "real".
fn resolved_even_if_missing(path: &Path) -> Option<String> {
    if let Some(final_name) = final_path(path) {
        return Some(final_name);
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let parent = path.parent()?;
    final_path(parent).map(|resolved| {
        if resolved.is_empty() {
            name
        } else {
            format!("{resolved}\\{name}")
        }
    })
}

/// H1: is this folder positively the user's real data folder? Only the folder
/// comparison answers; the marker and `GOOSEPLAYER_GUARD_AS_REAL` play no part.
/// A missing real folder is compared through its parent, so the very first
/// start answers "real". Every failure answers false (the scratch side).
pub fn folder_is_real(data_dir: &Path, real_dir: Option<&Path>) -> bool {
    let Some(real_dir) = real_dir else {
        return false;
    };
    match (
        resolved_even_if_missing(data_dir),
        resolved_even_if_missing(real_dir),
    ) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// H1: the running player's identity. The plain identifier on the real data
/// folder, `.scratch` everywhere else, so a check and the owner's player can
/// never hand each other files, links or recent items.
pub fn identifier_for(base: &str, data_dir: &Path, real_dir: Option<&Path>) -> String {
    if folder_is_real(data_dir, real_dir) {
        base.to_string()
    } else {
        format!("{base}.scratch")
    }
}

/// The live identity decision for this process.
pub fn identity_is_real() -> bool {
    folder_is_real(&paths::data_dir(), real_data_dir().as_deref())
}

/// H5: a final path on a UNC share names a folder Windows reached through
/// another name. `\\127.0.0.1\C$\...` and `\\?\UNC\...` reach the same folder
/// as the local spelling, so a marker inside it must not turn it into a test
/// folder. Tested as text; the test opens no share.
pub fn is_unc_spelling(final_text: &str) -> bool {
    final_text.to_ascii_lowercase().starts_with("unc\\")
}

/// The pure decision, so it can be tested with given folders.
pub fn decide(data_dir: &Path, real_dir: Option<&Path>, marker: bool, switch_on: bool) -> Decision {
    if switch_on {
        return Decision::Protected;
    }
    // H5: a share spelling of the real folder stays protected, marker or not.
    if final_path(data_dir)
        .map(|text| is_unc_spelling(&text))
        .unwrap_or(false)
    {
        return Decision::Protected;
    }
    let Some(real_dir) = real_dir else {
        return Decision::Protected;
    };
    if !marker {
        return Decision::Protected;
    }
    match same_folder(data_dir, real_dir) {
        Some(false) => Decision::TestRun,
        Some(true) | None => Decision::Protected,
    }
}

fn switch_on() -> bool {
    std::env::var("GOOSEPLAYER_GUARD_AS_REAL").ok().as_deref() == Some("1")
}

fn marker_in(data_dir: &Path) -> bool {
    data_dir.join(MARKER_FILE).is_file()
}

/// The live decision for this process.
pub fn is_test_run() -> bool {
    let data = paths::data_dir();
    decide(&data, real_data_dir().as_deref(), marker_in(&data), switch_on())
        == Decision::TestRun
}

/// Refuse a test-only door outside a proven test folder, with one log line.
pub fn test_run_only(what: &'static str) -> bool {
    if is_test_run() {
        return true;
    }
    paths::log(&format!(
        "guard: refused {what}: not a proven test data folder or the protection switch is on"
    ));
    false
}

/// Remove the debugging arguments before the first web view is created unless
/// the folder is a proven test folder.
pub fn enforce_debug_port_guard() {
    let data = paths::data_dir();
    let real = real_data_dir();
    let marker = marker_in(&data);
    let switch = switch_on();
    let decision = decide(&data, real.as_deref(), marker, switch);
    let had = std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some();
    if decision == Decision::TestRun {
        paths::log("guard: test run (test marker and scratch identity confirmed); the debugging-port variable stays");
        return;
    }
    let reason = if switch {
        "the GOOSEPLAYER_GUARD_AS_REAL switch is on"
    } else if real.is_none() {
        "Windows gave no real folder"
    } else if !marker {
        "no test marker file"
    } else {
        "this is the real data folder"
    };
    std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    paths::log(&format!(
        "guard: protected data folder ({reason}); WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS was {}",
        if had { "removed" } else { "not set" }
    ));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserAction {
    Opened,
    Skipped,
    Refused,
}

/// Decide what to do with an address that already parsed as `https`: open it
/// through Windows' own "open" verb. In a test run the Windows call is skipped
/// (rule 7: a check never starts the owner's browser); the caller still shows
/// its message. Never a shell with text from a page.
pub fn browser_action(url: &str, test_run: bool) -> BrowserAction {
    let Ok(parsed) = url::Url::parse(url) else {
        return BrowserAction::Refused;
    };
    if parsed.scheme() != "https" {
        return BrowserAction::Refused;
    }
    if test_run {
        paths::log("guard: test run, not opening the HTTPS link in the system browser");
        return BrowserAction::Skipped;
    }
    let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(wide_url.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value greater than 32 on success.
    if result.0 as usize > 32 {
        BrowserAction::Opened
    } else {
        BrowserAction::Refused
    }
}

pub fn open_https_in_browser(url: &str) -> bool {
    !matches!(browser_action(url, is_test_run()), BrowserAction::Refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gp-guard-{tag}-{}-{}",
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
    fn the_windows_folder_can_be_read() {
        let dir = real_data_dir().expect("the token's profile folder answers");
        assert!(dir.ends_with(r"AppData\Local\GoosePlayer"), "{}", dir.display());
    }

    #[test]
    fn the_real_folder_is_guarded_with_and_without_a_marker() {
        let real = scratch_dir("real");
        assert_eq!(decide(&real, Some(&real), false, false), Decision::Protected);
        assert_eq!(decide(&real, Some(&real), true, false), Decision::Protected);
    }

    #[test]
    fn a_scratch_folder_needs_its_marker() {
        let real = scratch_dir("real2");
        let data = scratch_dir("data2");
        assert_eq!(decide(&data, Some(&real), false, false), Decision::Protected);
        assert_eq!(decide(&data, Some(&real), true, false), Decision::TestRun);
    }

    #[test]
    fn a_failed_windows_call_and_the_switch_protect() {
        let data = scratch_dir("data3");
        assert_eq!(decide(&data, None, true, false), Decision::Protected);
        let real = scratch_dir("real3");
        assert_eq!(decide(&data, Some(&real), true, true), Decision::Protected);
    }

    #[test]
    fn windows_resolves_the_spellings_before_they_are_compared() {
        let dir = scratch_dir("spell");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).expect("sub");
        let plain = dir.canonicalize().unwrap();
        let bare = plain.to_string_lossy().to_string();
        let bare = bare.strip_prefix(r"\\?\").unwrap_or(&bare).to_string();
        let mut spellings: Vec<PathBuf> = vec![
            PathBuf::from(format!("{bare}\\")),
            PathBuf::from(format!("{bare}\\.")),
            PathBuf::from(format!("{bare}\\sub\\..")),
            PathBuf::from(bare.to_ascii_uppercase()),
        ];
        spellings.push(PathBuf::from(format!(r"\\?\{bare}")));
        for spelling in spellings {
            assert_eq!(
                same_folder(&spelling, &plain),
                Some(true),
                "{} must resolve to {}",
                spelling.display(),
                plain.display()
            );
        }
        let other = scratch_dir("other-spell");
        assert_eq!(same_folder(&plain, &other), Some(false));
    }

    #[test]
    fn the_real_folder_ignores_scratch_environment() {
        if std::env::var_os("GP_GUARD_CHILD").is_some() {
            let expected = std::env::var("GP_EXPECT_REAL").expect("the parent passes the answer");
            assert_eq!(
                real_data_dir().map(|p| p.to_string_lossy().to_string()).as_deref(),
                Some(expected.as_str()),
                "the profile folder of the token must not follow USERPROFILE or LOCALAPPDATA"
            );
            return;
        }
        let real = real_data_dir().expect("the real answer").to_string_lossy().to_string();
        let scratch = scratch_dir("child-env");
        let exe = std::env::current_exe().expect("the test binary");
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "guard::tests::the_real_folder_ignores_scratch_environment",
                "--nocapture",
            ])
            .env("GP_GUARD_CHILD", "1")
            .env("GP_EXPECT_REAL", &real)
            .env("USERPROFILE", &scratch)
            .env("LOCALAPPDATA", scratch.join("AppData").join("Local"))
            .status()
            .expect("the child test runs");
        assert!(status.success(), "the child saw a different real folder");
    }

    #[test]
    fn the_test_run_is_skipped_and_other_addresses_are_refused() {
        assert_eq!(
            browser_action("https://example.com/", true),
            BrowserAction::Skipped,
            "a test run must not call Windows"
        );
        assert_eq!(
            browser_action("http://example.com/", true),
            BrowserAction::Refused
        );
        assert_eq!(
            browser_action("file:///C:/Windows/win.ini", false),
            BrowserAction::Refused
        );
        assert_eq!(browser_action("not a link", false), BrowserAction::Refused);
    }

    #[test]
    fn the_running_identity_follows_the_data_folder_only() {
        let real = scratch_dir("id-real");
        let scratch = scratch_dir("id-scratch");
        let plain = identifier_for("com.example.app", &real, Some(&real));
        assert_eq!(plain, "com.example.app", "the real folder keeps the identifier");
        assert_eq!(
            identifier_for("com.example.app", &scratch, Some(&real)),
            "com.example.app.scratch",
            "a scratch folder must not share the owner's identity"
        );
        assert_eq!(
            identifier_for("com.example.app", &scratch, None),
            "com.example.app.scratch",
            "a failed comparison is the scratch side"
        );
        // The very first start: the real folder does not exist yet. Windows'
        // parent resolves, and the name is compared through it.
        let parent = scratch_dir("id-first");
        let missing = parent.join("GoosePlayer");
        assert!(!missing.exists());
        assert_eq!(
            identifier_for("com.example.app", &missing, Some(&missing)),
            "com.example.app",
            "a real folder that does not exist yet still answers real"
        );
        assert!(!folder_is_real(&missing, Some(&scratch)));
    }

    #[test]
    fn a_share_spelling_of_the_data_folder_is_protected() {
        assert!(is_unc_spelling(
            r"unc\127.0.0.1\c$\users\me\appdata\local\gooseplayer"
        ));
        assert!(is_unc_spelling(r"UNC\server\share\gooseplayer"));
        assert!(!is_unc_spelling(r"c:\users\me\appdata\local\gooseplayer"));
        // The decision itself needs no share: a local scratch folder with a
        // marker is still a test run, so the text rule is what changed.
        let real = scratch_dir("unc-real");
        let data = scratch_dir("unc-data");
        assert_eq!(decide(&data, Some(&real), true, false), Decision::TestRun);
    }
}
