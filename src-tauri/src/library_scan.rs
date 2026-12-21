//! G4: the video library's scan.
//!
//! A scan reads the owner's source folders, in the background, one at a time,
//! and never writes outside the data folder. A file's title and year come from
//! its name (`<title> (<year>)`, `<title>.<year>.…`, `<series> S01E02`); the
//! network is only asked when a key is set, and only for files without a match.
//!
//! Nothing here logs a path of the owner's beyond what the page shows, and
//! nothing here touches the network.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::library;

/// G4.1: a bound for one `scan_folder` call. A library scan no longer
/// stops here (review #12): it enumerates every source completely, in
/// batches, so files past the first 5,000 — and later roots — are not
/// starved by the same ordered prefix on every pass.
#[allow(dead_code)]
pub const SCAN_LIMIT: usize = 5000;

/// The result of one complete enumeration of a folder tree.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanOutcome {
    pub files: Vec<Scanned>,
    /// False when any part of the tree could not be read; the caller must
    /// then keep the rows it already has instead of pruning.
    pub complete: bool,
}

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
    visited: &mut HashSet<PathBuf>,
) -> Option<()> {
    let meta = std::fs::metadata(folder).ok()?;
    if !meta.is_dir() {
        return None;
    }
    if let Ok(real) = folder.canonicalize() {
        if !visited.insert(real) {
            return Some(());
        }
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
            hash_tree(&child, &child_relative, hasher, visited)?;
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
    hash_tree(path, "", &mut hasher, &mut HashSet::new())?;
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
    let mut visited: Vec<PathBuf> = Vec::new();
    walk(folder, limit, &mut out, &mut visited, &mut status);
    out.sort_by(|a, b| library::natural_cmp(&a.path, &b.path));
    FolderScan { files: out, status }
}

/// Review #12: read one source folder completely -- no file count cap -- so
/// every file appears once however large the tree is. `complete` is false
/// when part of the tree could not be read.
pub fn scan_folder_full(folder: &Path) -> ScanOutcome {
    let result = scan_folder(folder, usize::MAX);
    ScanOutcome {
        files: result.files,
        complete: !result.status.incomplete(),
    }
}

fn walk(
    folder: &Path,
    limit: usize,
    out: &mut Vec<Scanned>,
    visited: &mut Vec<PathBuf>,
    status: &mut TraversalStatus,
) {
    if out.len() >= limit {
        status.capped = true;
        return;
    }
    // A linked folder that points back into the tree must not loop.
    if let Ok(real) = folder.canonicalize() {
        if visited.contains(&real) {
            return;
        }
        visited.push(real);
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
        let named = name_for_file(&file, &stem);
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
        walk(&folder, limit, out, visited, status);
    }
}

/// The name a scanned file gets. A file whose own name is only an episode
/// marker (`S01E02`, `02`, `Episode 2`) carries no series name of its own,
/// so an episode nested in its show folder — or in a `Season 1` folder
/// inside the show folder — takes the series title from the folder it
/// sits in, the same way `Breaking Bad S01E02.mkv` is titled from its
/// file name.
fn name_for_file(file: &Path, stem: &str) -> Named {
    let named = parse_name(stem);
    if named.kind == "series" || !generic_episode_stem(stem) {
        return named;
    }
    match folder_series_title(file) {
        Some(title) => Named {
            title,
            year: None,
            kind: "series".into(),
        },
        None => named,
    }
}

/// Is this file stem nothing but an episode marker?
fn generic_episode_stem(stem: &str) -> bool {
    let compact: String = stem
        .to_uppercase()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect();
    if compact.is_empty() {
        return false;
    }
    if compact.chars().all(|character| character.is_ascii_digit()) {
        return true;
    }
    for prefix in ["EPISODE", "EP", "E", "PART"] {
        if let Some(rest) = compact.strip_prefix(prefix) {
            if !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit()) {
                return true;
            }
        }
    }
    // S01E02 with nothing around it.
    let Some(season_end) = compact[1..].find('E') else {
        return false;
    };
    let season_end = season_end + 1;
    compact.starts_with('S')
        && compact[1..season_end].chars().all(|c| c.is_ascii_digit())
        && !compact[1..season_end].is_empty()
        && compact[season_end + 1..]
            .chars()
            .all(|character| character.is_ascii_digit())
        && compact.len() > season_end + 1
}

/// The series title a folder chain names: the file's own folder first,
/// then its parent (for a `Season 1` folder). A trailing season word
/// (`Show S01`, `Show Season 1`) is not part of the title.
fn folder_series_title(file: &Path) -> Option<String> {
    let parent = file.parent()?;
    for folder in [Some(parent), parent.parent()] {
        let Some(folder) = folder else { continue };
        let Some(name) = folder.file_name().map(|name| name.to_string_lossy().to_string()) else {
            continue;
        };
        let parsed = parse_name(&name);
        if parsed.kind == "series" {
            return Some(parsed.title);
        }
        if let Some(title) = without_season_suffix(&tidy(&name)) {
            return Some(title);
        }
    }
    None
}

/// `Breaking Bad S01` and `Breaking Bad Season 1` name the series
/// `Breaking Bad`; a folder that is only a season word names nothing.
fn without_season_suffix(title: &str) -> Option<String> {
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let is_number = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
    let is_season_word = |word: &str| {
        word.eq_ignore_ascii_case("season")
            || word.eq_ignore_ascii_case("series")
            || (word.len() > 1
                && (word.starts_with('S') || word.starts_with('s'))
                && is_number(&word[1..]))
    };
    let mut kept = words.len();
    if kept > 0 && is_number(words[kept - 1]) && kept > 1 && is_season_word(words[kept - 2]) {
        kept -= 2;
    } else if kept > 0 && is_season_word(words[kept - 1]) {
        kept -= 1;
    }
    let title = words[..kept].join(" ");
    if title.is_empty() || is_number(&title) {
        return None;
    }
    Some(title)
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

    #[cfg(any(unix, windows))]
    #[test]
    fn folder_stamp_hashes_ordinary_trees_and_terminates_directory_cycles() {
        #[cfg(unix)]
        fn make_cycle(target: &Path, link: &Path) -> std::io::Result<()> {
            std::os::unix::fs::symlink(target, link)
        }

        #[cfg(windows)]
        fn make_cycle(target: &Path, link: &Path) -> std::io::Result<()> {
            // `cmd` re-parses a split argument list in a way that turns the
            // link path into a switch, and std's backslash quoting is not what
            // cmd expects, so the whole `mklink` command goes as raw text.
            use std::os::windows::process::CommandExt;
            let mut command = std::process::Command::new("cmd");
            command.arg("/C").raw_arg(format!(
                "mklink /J \"{}\" \"{}\"",
                link.display(),
                target.display()
            ));
            let output = command.output()?;
            if output.status.success() {
                Ok(())
            } else {
                Err(std::io::Error::other(format!(
                    "mklink /J failed: {} {}",
                    String::from_utf8_lossy(&output.stdout).trim(),
                    String::from_utf8_lossy(&output.stderr).trim()
                )))
            }
        }

        let dir = std::env::temp_dir().join(format!("gp-hash-cycle-{}", std::process::id()));
        let link = dir.join("nested/back-to-root");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("root.mkv"), b"root").unwrap();
        std::fs::write(dir.join("nested/inside.mkv"), b"inside").unwrap();

        let ordinary_stamp = folder_stamp(&dir).expect("ordinary tree should be hashable");
        assert_eq!(
            folder_stamp(&dir),
            Some(ordinary_stamp.clone()),
            "an unchanged tree keeps its stamp"
        );

        // The reasoning below is only exercised for real when the linked
        // folder exists, so a host that cannot create one must fail loudly
        // instead of passing as if the cycle had been covered.
        make_cycle(&dir, &link).expect("the test must create a directory cycle");
        assert!(
            link.join("root.mkv").is_file(),
            "the linked folder must resolve back to the tree root"
        );
        eprintln!(
            "directory cycle created: {} -> {}",
            link.display(),
            dir.display()
        );

        let cyclic_stamp = folder_stamp(&dir).expect("a directory cycle should be skipped");
        assert_eq!(
            folder_stamp(&dir),
            Some(cyclic_stamp.clone()),
            "repeated visits of a cyclic tree terminate with the same stamp"
        );

        // A change anywhere in the tree still has to invalidate the stamp,
        // so a skipped cycle cannot hide later media additions.
        std::fs::write(dir.join("nested/later.mkv"), b"later").unwrap();
        let changed = folder_stamp(&dir).expect("a cyclic tree stays hashable after a change");
        assert_ne!(
            changed, cyclic_stamp,
            "a nested media change must change the stamp"
        );
        assert_eq!(folder_stamp(&dir), Some(changed), "the new stamp is stable");

        let _ = std::fs::remove_dir_all(&dir);
        assert!(!dir.exists(), "the junction-bearing test tree must be cleaned up");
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

    /// Review #12: the full enumeration is not capped, and a folder that
    /// cannot be read reports the pass as incomplete.
    #[test]
    fn a_full_scan_reads_every_file_and_reports_unreadable_trees() {
        let dir = std::env::temp_dir().join(format!("gp12-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        for index in 0..6 {
            std::fs::write(dir.join(format!("a/Film {index} ({}) .mkv", 2000 + index)).with_extension("mkv"), b"x").unwrap();
            std::fs::write(dir.join(format!("b/Film {}.mkv", index + 6)), b"x").unwrap();
        }
        let outcome = scan_folder_full(&dir);
        assert!(outcome.complete);
        assert_eq!(outcome.files.len(), 12, "both subtrees are read in full");
        let missing = scan_folder_full(&dir.join("gone"));
        assert!(!missing.complete, "an unreadable root is an incomplete pass");
        assert!(missing.files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Episodes whose file names are only episode markers take their
    /// series title from the folder they are nested in.
    #[test]
    fn nested_episodes_take_the_series_name_from_their_folder() {
        let dir = std::env::temp_dir().join(format!("gp-nested-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Breaking Bad").join("Season 1")).unwrap();
        std::fs::create_dir_all(dir.join("Dark")).unwrap();
        std::fs::create_dir_all(dir.join("Weird Show S01")).unwrap();
        std::fs::write(dir.join("Breaking Bad/Season 1/S01E01.mkv"), b"x").unwrap();
        std::fs::write(dir.join("Breaking Bad/Season 1/S01E02.mkv"), b"x").unwrap();
        std::fs::write(dir.join("Dark/S01E01.mkv"), b"x").unwrap();
        std::fs::write(dir.join("Weird Show S01/01.mkv"), b"x").unwrap();
        std::fs::write(dir.join("Plain Film (2003).mkv"), b"x").unwrap();
        let found = scan_folder_full(&dir);
        assert!(found.complete);
        let brief: Vec<(&str, &str)> = found
            .files
            .iter()
            .map(|file| (file.title.as_str(), file.kind.as_str()))
            .collect();
        assert_eq!(
            brief,
            vec![
                ("Breaking Bad", "series"),
                ("Breaking Bad", "series"),
                ("Dark", "series"),
                ("Plain Film", "film"),
                ("Weird Show", "series"),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
