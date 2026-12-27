//! G3: the folder browser, and the side list of places (drives, the owner's
//! shares, the media servers and the library).
//!
//! The one rule this module keeps for the page: it lists a folder the owner
//! asked for and it never guesses. A path is refused unless it is an absolute
//! path on this PC, or lies inside a share the owner added (J2.1). The app's
//! own data folder is refused too, so the browser cannot walk into the
//! database, the log or the settings.
//!
//! Nothing here touches the network by itself: a share is a path Windows
//! resolves, and a media server is only a place in the list.

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::guard;
use crate::library;
use crate::settings::{MediaServer, Share};

/// G3.2: a longer folder ends here; the page shows "and N more".
pub const MAX_ENTRIES: usize = 2000;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseEntry {
    pub name: String,
    pub path: String,
    /// "folder" | "media" | "playlist"
    pub kind: String,
    pub size: u64,
    /// Last write time in milliseconds since 1970; 0 when Windows gave none.
    pub modified: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// "drive" | "share" | "server" | "library"
    pub kind: String,
    pub label: String,
    /// The folder a click opens. Empty for the library (the page opens its view).
    pub path: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseListing {
    /// The folder this listing shows; empty for the drive list.
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<BrowseEntry>,
    /// Entries beyond `MAX_ENTRIES`.
    pub more: usize,
    /// True when `path` is empty: the rows are drives, not folder contents.
    pub drives: bool,
    pub places: Vec<Place>,
}

fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// Whether `path` lies inside one of the shares the owner added.
pub fn inside_a_share(path: &str, shares: &[Share]) -> bool {
    let candidate = lower(&path.replace('/', "\\"));
    shares.iter().any(|share| {
        let root = lower(&share.path.replace('/', "\\"));
        candidate == root
            || candidate.starts_with(&format!("{root}\\"))
    })
}

/// Whether `path` is the app's own data folder or lies inside it.
fn is_the_apps_folder(path: &Path) -> bool {
    let data = crate::paths::data_dir();
    if let Some(same) = guard::same_folder(path, &data) {
        if same {
            return true;
        }
    }
    // Windows' own spelling of both, when they resolve.
    let resolved = match (guard::final_name(path), guard::final_name(&data)) {
        (Some(left), Some(right)) => {
            left == right || left.starts_with(&format!("{right}\\"))
        }
        _ => false,
    };
    if resolved {
        return true;
    }
    // And the plain spelling, for a folder that does not exist (yet).
    let flat = |value: &Path| {
        std::path::absolute(value)
            .unwrap_or_else(|_| value.to_path_buf())
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    let here = flat(path);
    let root = flat(&data);
    here == root || here.starts_with(&format!("{root}\\"))
}

/// G3.5: one decision about one request. Every refusal is a plain sentence the
/// page shows as it is.
pub fn checked_folder(text: &str, shares: &[Share]) -> Result<PathBuf, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("No folder was given.".into());
    }
    if trimmed.contains("://") {
        return Err("That is a web address, not a folder.".into());
    }
    let path = PathBuf::from(trimmed);
    let is_unc = trimmed.starts_with("\\\\") || trimmed.starts_with("//");
    if is_unc {
        if !inside_a_share(trimmed, shares) {
            return Err(
                "That share was not added to GoosePlayer. Add it with “Add a share…” first.".into(),
            );
        }
    } else if !path.is_absolute() {
        return Err("The browser needs the full path of a folder.".into());
    }
    if is_the_apps_folder(&path) {
        return Err("That is GoosePlayer's own data folder.".into());
    }
    Ok(path)
}

/// J2.2: what a folder that would not open says, from Windows' own error.
///
/// Kept apart from the directory call so the sign-in mapping is a test, not a
/// hope: a share that refuses says what to do (open it once in File Explorer),
/// a share that does not answer says so, and a missing folder says that.
pub fn read_error_message(kind: std::io::ErrorKind, os_code: Option<i32>) -> String {
    match (os_code, kind) {
        (Some(1326), _) | (Some(5), _) => {
            "Windows needs a sign-in for this share. Open it once in File Explorer, then try again."
                .into()
        }
        (Some(53) | Some(64) | Some(67) | Some(1231), _) => {
            "That share did not answer. Check the network, or open it once in File Explorer.".into()
        }
        (_, std::io::ErrorKind::NotFound) | (Some(2) | Some(3), _) => "That folder does not exist.".into(),
        (_, std::io::ErrorKind::PermissionDenied) => {
            "Windows did not let GoosePlayer read that folder.".into()
        }
        (_, std::io::ErrorKind::TimedOut) => "That folder did not answer in time.".into(),
        _ => "That folder could not be read.".into(),
    }
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(windows)]
fn hidden_or_system(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    let attributes = meta.file_attributes();
    attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn hidden_or_system(_meta: &std::fs::Metadata) -> bool {
    false
}

/// The words for a folder that would not open. On a drive letter the reasons
/// differ from a share's: there is no sign-in to make, and an unplugged drive
/// answers like a missing folder.
pub fn folder_error(path: &Path, error: &std::io::Error) -> String {
    let code = error.raw_os_error();
    let on_a_share = path.to_string_lossy().replace('/', "\\").starts_with("\\\\");
    if !on_a_share {
        match code {
            Some(5) => return read_error_message(std::io::ErrorKind::PermissionDenied, None),
            Some(21) => return "That drive is not ready. Check that a disc or card is in it.".into(),
            Some(267) => return "That is a file, not a folder.".into(),
            Some(2) | Some(3) if path.ancestors().last().is_some_and(|root| !root.exists()) => {
                return "That drive is not connected.".into();
            }
            _ => {}
        }
    }
    read_error_message(error.kind(), code)
}

/// The kind of a row: a folder, a media file or a playlist. `None` means the
/// file is not shown at all (a text file, a subtitle, a picture).
pub fn entry_kind(path: &Path, is_dir: bool) -> Option<&'static str> {
    if is_dir {
        return Some("folder");
    }
    if library::is_media(path) {
        return Some("media");
    }
    if library::is_playlist(path) {
        return Some("playlist");
    }
    None
}

/// G3.2: folders first, then files, each in natural order.
pub fn sort_rows(rows: &mut [BrowseEntry]) {
    rows.sort_by(|a, b| {
        let folder_a = a.kind == "folder";
        let folder_b = b.kind == "folder";
        folder_b
            .cmp(&folder_a)
            .then_with(|| library::natural_cmp(&a.name, &b.name))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// G3.2: read one folder. `limit` is `MAX_ENTRIES` for the app; tests pass a
/// smaller number so the "and N more" line can be proven without 2,001 files.
pub fn list_folder(path: &Path, limit: usize) -> Result<(Vec<BrowseEntry>, usize), String> {
    let read = std::fs::read_dir(path)
        .map_err(|error| folder_error(path, &error))?;

    let mut rows: Vec<BrowseEntry> = Vec::new();
    let mut more = 0usize;
    for entry in read {
        let Ok(entry) = entry else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if hidden_or_system(&meta) {
            continue;
        }
        let file_type = meta.file_type();
        if file_type.is_symlink() && !meta.is_dir() {
            // A link to a file is opened by the same plan; a link that points
            // nowhere must not appear.
            if !entry.path().exists() {
                continue;
            }
        }
        let is_dir = meta.is_dir();
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(kind) = entry_kind(&entry.path(), is_dir) else {
            continue;
        };
        if rows.len() >= limit {
            more += 1;
            continue;
        }
        rows.push(BrowseEntry {
            name,
            path: entry.path().to_string_lossy().to_string(),
            kind: kind.to_string(),
            size: if is_dir { 0 } else { meta.len() },
            modified: modified_ms(&meta),
        });
    }
    sort_rows(&mut rows);
    Ok((rows, more))
}

/// The drive letters Windows reports, with a readable label.
#[cfg(windows)]
pub fn drive_places() -> Vec<Place> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for bit in 0..26u32 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        let kind_text = match kind {
            2 => "removable",
            3 => "disk",
            4 => "network",
            5 => "CD",
            6 => "RAM",
            _ => "drive",
        };
        let mut label = vec![0u16; 261];
        let mut serial = 0u32;
        let mut max_len = 0u32;
        let mut flags = 0u32;
        let mut fs_name = vec![0u16; 32];
        let ok = unsafe {
            GetVolumeInformationW(
                PCWSTR(wide.as_ptr()),
                Some(&mut label),
                Some(&mut serial as *mut u32),
                Some(&mut max_len as *mut u32),
                Some(&mut flags as *mut u32),
                Some(&mut fs_name),
            )
        }
        .is_ok();
        let name = if ok {
            let end = label.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&label[..end])
        } else {
            String::new()
        };
        let mut free = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let has_space = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut free as *mut u64),
                Some(&mut total as *mut u64),
                Some(&mut total_free as *mut u64),
            )
        }
        .is_ok();        let mut text = if name.is_empty() {
            format!("{letter}: ({kind_text})")
        } else {
            format!("{letter}: {name}")
        };
        if has_space && total > 0 {
            let gb = total as f64 / (1024.0 * 1024.0 * 1024.0);
            text.push_str(&format!(", {gb:.0} GB"));
        }
        out.push(Place {
            kind: "drive".into(),
            label: text,
            path: root,
        });
    }
    out
}

#[cfg(not(windows))]
pub fn drive_places() -> Vec<Place> {
    Vec::new()
}

/// G3.6: the side list: the drives, then the owner's shares and media servers,
/// then the library. The library row carries no path; the page opens its view.
pub fn places(shares: &[Share], servers: &[MediaServer]) -> Vec<Place> {
    let mut out = drive_places();
    for share in shares {
        out.push(Place {
            kind: "share".into(),
            label: share.name.clone(),
            path: share.path.clone(),
        });
    }
    for server in servers {
        out.push(Place {
            kind: "server".into(),
            label: server.name.clone(),
            path: server.description.clone(),
        });
    }
    out.push(Place {
        kind: "library".into(),
        label: "Library".into(),
        path: String::new(),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{clean_shares, Share};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gp-browse-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn shares() -> Vec<Share> {
        vec![Share {
            name: "Films".into(),
            path: r"\\NAS-ONE\Films".into(),
        }]
    }

    #[test]
    fn a_web_address_is_refused() {
        let text = checked_folder("https://example.com/clips", &shares()).unwrap_err();
        assert_eq!(text, "That is a web address, not a folder.");
    }

    #[test]
    fn a_relative_path_is_refused() {
        let text = checked_folder("Films\\2020", &shares()).unwrap_err();
        assert_eq!(text, "The browser needs the full path of a folder.");
    }

    #[test]
    fn an_empty_request_is_refused() {
        let text = checked_folder("   ", &shares()).unwrap_err();
        assert_eq!(text, "No folder was given.");
    }

    #[test]
    fn a_share_the_owner_did_not_add_is_refused() {
        let text = checked_folder(r"\\OTHER\Movies", &shares()).unwrap_err();
        assert!(text.contains("was not added"), "{text}");
        // The owner's own share, and a folder inside it, are allowed.
        assert!(checked_folder(r"\\NAS-ONE\Films", &shares()).is_ok());
        assert!(checked_folder(r"\\nas-one\films\2020\clip.mkv", &shares()).is_ok());
        // A share whose name only starts the same way is not inside it.
        assert!(checked_folder(r"\\NAS-ONE\Films2", &shares()).is_err());
    }

    #[test]
    fn the_apps_own_data_folder_is_refused() {
        let data = crate::paths::data_dir();
        std::fs::create_dir_all(&data).unwrap();
        let text = checked_folder(&data.to_string_lossy(), &shares()).unwrap_err();
        assert_eq!(text, "That is GoosePlayer's own data folder.");
        let inside = data.join("posters");
        let text = checked_folder(&inside.to_string_lossy(), &shares()).unwrap_err();
        assert_eq!(text, "That is GoosePlayer's own data folder.");
    }

    #[test]
    fn a_share_that_refuses_says_which_step_to_take() {
        use std::io::ErrorKind;
        let sign_in = read_error_message(ErrorKind::PermissionDenied, Some(1326));
        assert_eq!(
            sign_in,
            "Windows needs a sign-in for this share. Open it once in File Explorer, then try again."
        );
        assert!(read_error_message(ErrorKind::PermissionDenied, Some(5)).contains("sign-in"));
        for code in [53, 64, 67, 1231] {
            let text = read_error_message(ErrorKind::Other, Some(code));
            assert!(text.contains("did not answer"), "code {code}: {text}");
        }
        assert_eq!(
            read_error_message(ErrorKind::NotFound, Some(2)),
            "That folder does not exist."
        );
        assert_eq!(
            read_error_message(ErrorKind::NotFound, Some(3)),
            "That folder does not exist."
        );
        assert_eq!(
            read_error_message(ErrorKind::PermissionDenied, None),
            "Windows did not let GoosePlayer read that folder."
        );
        assert_eq!(
            read_error_message(ErrorKind::TimedOut, None),
            "That folder did not answer in time."
        );
    }

    #[test]
    fn rows_are_folders_first_then_natural_order() {
        let dir = scratch("order");
        std::fs::create_dir_all(dir.join("Folder 10")).unwrap();
        std::fs::create_dir_all(dir.join("Folder 2")).unwrap();
        for name in ["clip 10.mkv", "clip 2.mkv", "clip 1.mkv", "S01E10.mp4", "S01E02.mp4"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        // Not shown: a text file, a subtitle, a picture.
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("subs.srt"), b"x").unwrap();
        std::fs::write(dir.join("poster.jpg"), b"x").unwrap();
        // A playlist is shown.
        std::fs::write(dir.join("week.m3u"), b"#EXTM3U\n").unwrap();
        let (rows, more) = list_folder(&dir, MAX_ENTRIES).unwrap();
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Folder 2",
                "Folder 10",
                "clip 1.mkv",
                "clip 2.mkv",
                "clip 10.mkv",
                "S01E02.mp4",
                "S01E10.mp4",
                "week.m3u"
            ],
            "folders first, each group in natural order, no text/subtitle/picture"
        );
        assert_eq!(more, 0);
        assert_eq!(rows[0].kind, "folder");
        assert_eq!(rows[2].kind, "media");
        assert_eq!(rows[7].kind, "playlist");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hidden_file_is_skipped() {
        let dir = scratch("hidden");
        std::fs::write(dir.join("shown.mkv"), b"x").unwrap();
        std::fs::write(dir.join("hidden.mkv"), b"x").unwrap();
        // Set FILE_ATTRIBUTE_HIDDEN on one file, through the Windows API.
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Storage::FileSystem::{
                SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES,
            };
            let text: Vec<u16> = dir
                .join("hidden.mkv")
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            SetFileAttributesW(PCWSTR(text.as_ptr()), FILE_ATTRIBUTE_HIDDEN)
                .expect("the hidden bit");
            let _ = FILE_FLAGS_AND_ATTRIBUTES(0);
        }
        let (rows, _) = list_folder(&dir, MAX_ENTRIES).unwrap();
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["shown.mkv"], "a hidden file is not listed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_list_stops_at_two_thousand_and_counts_the_rest() {
        let dir = scratch("limit");
        for index in 0..(MAX_ENTRIES + 5) {
            std::fs::write(dir.join(format!("clip {index}.mkv")), b"x").unwrap();
        }
        let (rows, more) = list_folder(&dir, MAX_ENTRIES).unwrap();
        assert_eq!(rows.len(), MAX_ENTRIES, "at most 2,000 rows");
        assert_eq!(more, 5, "and 5 more");
        assert_eq!(MAX_ENTRIES, 2000);
        // A small limit proves the same rule without 2,005 files.
        let (rows, more) = list_folder(&dir, 3).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(more, MAX_ENTRIES + 2);
        assert_eq!(
            rows[0].name, "clip 0.mkv",
            "the first rows are the first in natural order"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_says_so() {
        let dir = scratch("missing");
        let gone = dir.join("not-there");
        let text = list_folder(&gone, MAX_ENTRIES).unwrap_err();
        assert_eq!(text, "That folder does not exist.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn share_paths_are_cleaned_and_the_side_list_keeps_its_order() {
        let mut list = vec![
            Share {
                name: "".into(),
                path: r"\\server\share".into(),
            },
            Share {
                name: "Pasted".into(),
                path: r"//server/share/Movies/".into(),
            },
            Share {
                name: "Web".into(),
                path: "https://example.com".into(),
            },
            Share {
                name: "Device".into(),
                path: r"\\?\C:\Windows".into(),
            },
            Share {
                name: "Half".into(),
                path: r"\\server".into(),
            },
            Share {
                name: "Twice".into(),
                path: r"\\SERVER\Share".into(),
            },
        ];
        clean_shares(&mut list);
        assert_eq!(
            list.len(),
            2,
            "the web address, the device path, the half path and the duplicate go"
        );
        assert_eq!(list[0].path, r"\\server\share");
        assert_eq!(list[0].name, "share", "an empty name comes from the path");
        assert_eq!(list[1].path, r"\\server\share\Movies");
        assert_eq!(list[1].name, "Pasted", "the owner's name is kept");

        let places = places(&[], &[]);
        let last = places.last().unwrap();
        assert_eq!(last.kind, "library");
        assert_eq!(last.label, "Library");
    }
}
