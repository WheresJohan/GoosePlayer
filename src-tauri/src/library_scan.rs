//! G4: the video library's scan.
//!
//! A scan reads the owner's source folders, in the background, one at a time,
//! and never writes outside the data folder. A file's title and year come from
//! its name (`<title> (<year>)`, `<title>.<year>.…`, `<series> S01E02`); the
//! network is only asked when a key is set, and only for files without a match.
//!
//! Nothing here logs a path of the owner's beyond what the page shows, and
//! nothing here touches the network.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::library;

/// G4.1: at most 5,000 files in one scan; the rest comes with the next scan.
pub const SCAN_LIMIT: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub title: String,
    pub year: Option<i64>,
    /// "film" | "series" | "other"
    pub kind: String,
}

/// G4.3: the name patterns. Digits that belong to an episode number do not
/// invent a year, and a year only counts when it is a plausible one.
pub fn parse_name(stem: &str) -> Named {
    let text = stem.trim();
    if text.is_empty() {
        return Named {
            title: "Untitled".into(),
            year: None,
            kind: "other".into(),
        };
    }
    // <series> S01E02 (also s1e2, S01.E02, 1x02)
    let series = series_parts(text);
    if let Some(title) = series {
        return Named {
            title: tidy(&title),
            year: None,
            kind: "series".into(),
        };
    }
    // <title> (<year>), at the end.
    if let Some((title, year)) = parenthesised_year(text) {
        return Named {
            title: tidy(&title),
            year: Some(year),
            kind: "film".into(),
        };
    }
    // <title>.<year>.…  (dots as separators, the year one of them)
    if let Some((title, year)) = dotted_year(text) {
        return Named {
            title: tidy(&title),
            year: Some(year),
            kind: "film".into(),
        };
    }
    // <title> <year>, at the end, with a plausible year.
    if let Some((title, year)) = trailing_year(text) {
        return Named {
            title: tidy(&title),
            year: Some(year),
            kind: "film".into(),
        };
    }
    Named {
        title: tidy(text),
        year: None,
        kind: "other".into(),
    }
}

fn plausible_year(value: &str) -> Option<i64> {
    if value.len() != 4 {
        return None;
    }
    let year: i64 = value.parse().ok()?;
    if (1888..=2100).contains(&year) {
        Some(year)
    } else {
        None
    }
}

fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for character in text.chars() {
        let mapped = match character {
            '.' | '_' => ' ',
            other => other,
        };
        if mapped == ' ' {
            if !last_was_space && !out.is_empty() {
                out.push(' ');
            }
            last_was_space = true;
        } else {
            out.push(mapped);
            last_was_space = false;
        }
    }
    out.trim().trim_matches('-').trim().to_string()
}

fn parenthesised_year(text: &str) -> Option<(String, i64)> {
    let end = text.rfind(')')?;
    if end + 1 != text.len() {
        return None;
    }
    let open = text[..end].rfind('(')?;
    let year = plausible_year(text[open + 1..end].trim())?;
    let title = text[..open].trim().to_string();
    if title.is_empty() {
        return None;
    }
    Some((title, year))
}

fn trailing_year(text: &str) -> Option<(String, i64)> {
    let mut parts = text.rsplitn(2, ' ');
    let last = parts.next()?;
    let rest = parts.next()?;
    let year = plausible_year(last.trim_end_matches('.'))?;
    if rest.trim().is_empty() {
        return None;
    }
    Some((rest.to_string(), year))
}

fn dotted_year(text: &str) -> Option<(String, i64)> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    // The year is the first part that is a plausible year and leaves a title.
    for (index, part) in parts.iter().enumerate() {
        if index == 0 {
            continue;
        }
        if let Some(year) = plausible_year(part.trim()) {
            let title = parts[..index].join(" ");
            if !title.trim().is_empty() {
                return Some((title, year));
            }
        }
    }
    None
}

fn series_parts(text: &str) -> Option<String> {
    // ASCII-only case folding over the original bytes keeps every slice offset
    // a real character boundary: Unicode uppercasing can lengthen a title
    // (ı -> I, ß -> SS) and shift the markers away from the original string.
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if (bytes[index] == b'S' || bytes[index] == b's') && bytes[index + 1].is_ascii_digit() {
            let mut cursor = index + 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            let mut gap = cursor;
            if gap < bytes.len() && (bytes[gap] == b'.' || bytes[gap] == b' ') {
                gap += 1;
            }
            if gap < bytes.len() && (bytes[gap] == b'E' || bytes[gap] == b'e') {
                let mut after = gap + 1;
                while after < bytes.len() && bytes[after].is_ascii_digit() {
                    after += 1;
                }
                if after > gap + 1 {
                    let title = text[..index].trim().trim_end_matches(['-', '.', '_', ' ']);
                    if !title.is_empty() {
                        return Some(title.to_string());
                    }
                    return None;
                }
            }
        }
        // 1x02
        if bytes[index].is_ascii_digit() {
            let mut cursor = index;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor < bytes.len() && (bytes[cursor] == b'X' || bytes[cursor] == b'x') {
                let mut after = cursor + 1;
                while after < bytes.len() && bytes[after].is_ascii_digit() {
                    after += 1;
                }
                if after > cursor + 1 {
                    let title = text[..index].trim().trim_end_matches(['-', '.', '_', ' ']);
                    if !title.is_empty() {
                        return Some(title.to_string());
                    }
                    return None;
                }
            }
        }
        index += 1;
    }
    None
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_millis() as i64)
        .unwrap_or(0)
}

fn hash_tree(
    folder: &Path,
    relative: &str,
    hasher: &mut Sha256,
) -> Option<()> {
    let meta = std::fs::metadata(folder).ok()?;
    if !meta.is_dir() {
        return None;
    }
    hasher.update(b"dir\0");
    hasher.update((relative.len() as u64).to_be_bytes());
    hasher.update(relative.as_bytes());
    hasher.update(modified_ms(&meta).to_be_bytes());
    let mut entries: Vec<(String, PathBuf, bool, i64, u64)> = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let meta = entry.metadata().ok()?;
        if hidden(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let is_dir = meta.is_dir();
        entries.push((name, path, is_dir, modified_ms(&meta), meta.len()));
    }
    entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then(a.0.cmp(&b.0)));
    for (name, child, is_dir, time, len) in entries {
        let child_relative = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        if is_dir {
            hash_tree(&child, &child_relative, hasher)?;
        } else {
            hasher.update(b"file\0");
            hasher.update((child_relative.len() as u64).to_be_bytes());
            hasher.update(child_relative.as_bytes());
            hasher.update((len as i64).to_be_bytes());
            hasher.update(time.to_be_bytes());
        }
    }
    Some(())
}

/// G4.1: the stamp of a source folder, `<mtime_ms>|<path>|<tree>`, kept in the
/// settings so opening the Library can tell whether anything in the tree
/// changed. The tree digest covers every nested directory and entry (excluding
/// hidden/system entries, exactly as the scan excludes them), so a file
/// restored or added in a subfolder invalidates a snapshot taken at the root.
pub fn folder_stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_dir() {
        return None;
    }
    let time = modified_ms(&meta);
    let mut hasher = Sha256::new();
    hasher.update(b"goose-library-stamp-v2\0");
    hash_tree(path, "", &mut hasher)?;
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(format!("{time}|{}|{digest}", path.to_string_lossy()))
}

/// G4.1: is a scan due? True when any source's stamp differs from the stored
/// one (a new source, a removed one, or a folder whose time moved). Returns
/// the stamps to keep.
pub fn due(stored: &[String], sources: &[String]) -> (bool, Vec<String>) {
    let mut stamps: Vec<String> = Vec::new();
    let mut changed = stored.len() != sources.len();
    for source in sources {
        let Some(stamp) = folder_stamp(Path::new(source)) else {
            // An unavailable source cannot be called current: a scan is due so
            // the library can retry instead of quietly accepting a partial view.
            changed = true;
            continue;
        };
        if !stored.iter().any(|kept| kept == &stamp) {
            changed = true;
        }
        stamps.push(stamp);
    }
    (changed, stamps)
}

#[cfg(windows)]
fn hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn hidden(_meta: &std::fs::Metadata) -> bool {
    false
}

/// One file a scan found.
#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    pub path: String,
    pub title: String,
    pub year: Option<i64>,
    pub kind: String,
    pub size: u64,
    pub file_time: i64,
}

/// What went wrong while reading a source folder. Hidden/system entries and
/// non-media files are deliberate exclusions, never failures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TraversalStatus {
    /// Folders that could not be opened (the root included).
    pub directory_errors: usize,
    /// Entries the directory iterator gave up on.
    pub iterator_errors: usize,
    /// Entries or media files whose metadata could not be read.
    pub metadata_errors: usize,
    /// The scan reached its per-folder file limit and stopped early.
    pub capped: bool,
}

impl TraversalStatus {
    pub fn incomplete(&self) -> bool {
        self.directory_errors > 0
            || self.iterator_errors > 0
            || self.metadata_errors > 0
            || self.capped
    }
}

/// One folder's scan result together with whether the traversal was complete.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderScan {
    pub files: Vec<Scanned>,
    pub status: TraversalStatus,
}

/// G4.1: read one source folder, folders first, in natural order, skipping
/// hidden folders and non-media files, and stopping at `limit` files. Any
/// failure or cap marks the traversal incomplete so callers keep old metadata.
pub fn scan_folder(folder: &Path, limit: usize) -> FolderScan {
    let mut out = Vec::new();
    let mut status = TraversalStatus::default();
    walk(folder, limit, &mut out, &mut status);
    out.sort_by(|a, b| library::natural_cmp(&a.path, &b.path));
    FolderScan { files: out, status }
}

fn walk(folder: &Path, limit: usize, out: &mut Vec<Scanned>, status: &mut TraversalStatus) {
    if out.len() >= limit {
        status.capped = true;
        return;
    }
    let read = match std::fs::read_dir(folder) {
        Ok(read) => read,
        Err(_) => {
            status.directory_errors += 1;
            return;
        }
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in read {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                status.iterator_errors += 1;
                continue;
            }
        };
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => {
                status.metadata_errors += 1;
                continue;
            }
        };
        if hidden(&meta) {
            continue;
        }
        if meta.is_dir() {
            folders.push(entry.path());
        } else if library::is_video(&entry.path()) {
            files.push(entry.path());
        }
    }
    folders.sort_by(|a, b| library::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    files.sort_by(|a, b| library::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    for file in files {
        if out.len() >= limit {
            status.capped = true;
            return;
        }
        let meta = match std::fs::metadata(&file) {
            Ok(meta) => meta,
            Err(_) => {
                status.metadata_errors += 1;
                continue;
            }
        };
        let stem = file
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let named = parse_name(&stem);
        let file_time = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        out.push(Scanned {
            path: file.to_string_lossy().to_string(),
            title: named.title,
            year: named.year,
            kind: named.kind,
            size: meta.len(),
            file_time,
        });
    }
    for folder in folders {
        if out.len() >= limit {
            status.capped = true;
            return;
        }
        walk(&folder, limit, out, status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(stem: &str) -> (String, Option<i64>, String) {
        let value = parse_name(stem);
        (value.title, value.year, value.kind)
    }

    #[test]
    fn the_name_patterns_of_the_guide() {
        let table: Vec<(&str, &str, Option<i64>, &str)> = vec![
            ("The.Matrix.1999.1080p.BluRay", "The Matrix", Some(1999), "film"),
            ("Arrival (2016)", "Arrival", Some(2016), "film"),
            ("Blade Runner 2049 (2017)", "Blade Runner 2049", Some(2017), "film"),
            ("Dune 2021", "Dune", Some(2021), "film"),
            ("Heat 1995", "Heat", Some(1995), "film"),
            ("Alien.1979", "Alien", Some(1979), "film"),
            ("Amelie.2001.REMASTERED", "Amelie", Some(2001), "film"),
            ("Breaking Bad S01E02", "Breaking Bad", None, "series"),
            ("Breaking.Bad.S01E02.720p", "Breaking Bad", None, "series"),
            ("The Wire s1e2", "The Wire", None, "series"),
            ("Dark S01.E02", "Dark", None, "series"),
            ("Friends 1x02", "Friends", None, "series"),
            ("Chernobyl.S01E05", "Chernobyl", None, "series"),
            ("My Clip", "My Clip", None, "other"),
            ("Holiday.2020.Trip", "Holiday", Some(2020), "film"),
            ("1917", "1917", None, "other"),
            ("2001 A Space Odyssey", "2001 A Space Odyssey", None, "other"),
            ("The 100 S02E03", "The 100", None, "series"),
            ("Se7en (1995)", "Se7en", Some(1995), "film"),
            ("Spirited Away 2001", "Spirited Away", Some(2001), "film"),
            ("A.Name.With.Many.Dots.2010", "A Name With Many Dots", Some(2010), "film"),
            ("Film.2020", "Film", Some(2020), "film"),
        ];
        for (stem, title, year, kind) in table {
            assert_eq!(
                named(stem),
                (title.to_string(), year, kind.to_string()),
                "the name {stem:?}"
            );
        }
    }

    #[test]
    fn a_year_has_to_be_plausible() {
        assert_eq!(parse_name("Clip 1234").year, None);
        assert_eq!(parse_name("Clip 3000").year, None);
        assert_eq!(parse_name("Clip (1888)").year, Some(1888));
    }

    #[test]
    fn one_title_is_one_title() {
        assert_eq!(parse_name("A.B  C").title, "A B C");
        assert_eq!(parse_name("  spaced  ").title, "spaced");
        assert_eq!(parse_name("").title, "Untitled");
    }

    #[test]
    fn unicode_episode_names_parse_and_scan_without_a_panic() {
        assert_eq!(named("AnlatıS01E01"), ("Anlatı".into(), None, "series".into()));
        assert_eq!(named("Kırık S01E01"), ("Kırık".into(), None, "series".into()));
        assert_eq!(named("Anlatı1x02"), ("Anlatı".into(), None, "series".into()));
        assert_eq!(named("Anlatı s01e02"), ("Anlatı".into(), None, "series".into()));
        assert_eq!(named("Kırık 1X02"), ("Kırık".into(), None, "series".into()));
        assert_eq!(named("日本語 S01E01"), ("日本語".into(), None, "series".into()));
        assert_eq!(named("Kırık Film"), ("Kırık Film".into(), None, "other".into()));
        assert_eq!(named("Breaking Bad S01E02"), ("Breaking Bad".into(), None, "series".into()));

        let dir = std::env::temp_dir().join(format!("gp5-unicode-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "AnlatıS01E01.mkv",
            "Kırık S01E01.mkv",
            "Anlatı1x02.mkv",
            "日本語 S01E01.mkv",
            "plain clip.mp4",
            "ZZ following.mkv",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let found = scan_folder(&dir, SCAN_LIMIT);
        assert!(!found.status.incomplete(), "{:?}", found.status);
        let found = found.files;
        let paths: Vec<String> = found.iter().map(|file| file.path.clone()).collect();
        assert!(paths.iter().any(|path| path.ends_with("ZZ following.mkv")), "the following file is indexed too");
        assert_eq!(found.len(), 6);
        let titles: Vec<&str> = found.iter().map(|file| file.title.as_str()).collect();
        assert!(titles.contains(&"Anlatı"), "{titles:?}");
        assert!(titles.contains(&"Kırık"), "{titles:?}");
        assert!(titles.contains(&"日本語"), "{titles:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_or_capped_source_reports_an_incomplete_scan() {
        let missing = std::env::temp_dir().join(format!("gp5-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&missing);
        let result = scan_folder(&missing, SCAN_LIMIT);
        assert!(result.files.is_empty());
        assert!(result.status.directory_errors >= 1);
        assert!(result.status.incomplete());

        let dir = std::env::temp_dir().join(format!("gp5-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("root clip.mkv"), b"x").unwrap();
        std::fs::write(dir.join("nested/inside clip.mkv"), b"x").unwrap();
        let clean = scan_folder(&dir, SCAN_LIMIT);
        assert!(!clean.status.incomplete(), "{:?}", clean.status);
        assert_eq!(clean.files.len(), 2);

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir.join("nested"))
                .unwrap();
            let partial = scan_folder(&dir, SCAN_LIMIT);
            assert!(partial.status.incomplete(), "a nested unreadable folder is counted: {:?}", partial.status);
            assert!(partial.files.iter().any(|file| file.title == "root clip"));
            drop(held);
        }
        let capped = scan_folder(&dir, 1);
        assert!(capped.status.capped);
        assert!(capped.status.incomplete());
        assert_eq!(capped.files.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scan_is_due_when_a_source_folder_moves() {
        let dir = std::env::temp_dir().join(format!("gp5-due-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sources = vec![dir.to_string_lossy().to_string()];
        let (changed, stamps) = due(&[], &sources);
        assert!(changed, "a new source is a reason to scan");
        assert_eq!(stamps.len(), 1);
        let (changed, again) = due(&stamps, &sources);
        assert!(!changed, "the same folder is not a reason");
        assert_eq!(again, stamps);
        // A file in the folder does not change its own time on NTFS; a folder
        // that disappears does.
        std::fs::remove_dir_all(&dir).unwrap();
        let (changed, stamps) = due(&again, &sources);
        assert!(changed, "a folder that cannot be read cannot stay current");
        assert!(stamps.is_empty());
        let (changed, _) = due(&again, &[]);
        assert!(changed, "removing a source is a reason");
    }

    #[test]
    fn a_scan_reads_a_tree_and_skips_what_it_should() {
        let dir = std::env::temp_dir().join(format!("gp5-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Show S01")).unwrap();
        std::fs::write(dir.join("Film One (2001).mkv"), b"x").unwrap();
        std::fs::write(dir.join("Film Two.2002.mp4"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("Show S01/Episode One S01E01.mkv"), b"x").unwrap();
        std::fs::write(dir.join("Show S01/Episode Two S01E02.mkv"), b"x").unwrap();
        let found = scan_folder(&dir, SCAN_LIMIT);
        assert!(!found.status.incomplete(), "{:?}", found.status);
        let found = found.files;
        let names: Vec<&str> = found.iter().map(|file| file.title.as_str()).collect();
        assert_eq!(names, vec!["Film One", "Film Two", "Episode One", "Episode Two"]);
        assert_eq!(found[0].year, Some(2001));
        assert_eq!(found[2].kind, "series");
        assert_eq!(found[3].title, "Episode Two");
        let limited = scan_folder(&dir, 2);
        assert_eq!(limited.files.len(), 2, "a scan stops at its limit");
        assert!(limited.status.capped, "a capped scan is incomplete");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
