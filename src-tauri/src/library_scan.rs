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
    let upper = text.to_uppercase();
    // S01E02 / S1E2 / S01.E02 / S01 E02
    let bytes = upper.as_bytes();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if bytes[index] == b'S' && bytes[index + 1].is_ascii_digit() {
            let mut cursor = index + 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            let mut gap = cursor;
            if gap < bytes.len() && (bytes[gap] == b'.' || bytes[gap] == b' ') {
                gap += 1;
            }
            if gap < bytes.len() && bytes[gap] == b'E' {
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

/// G4.1: the stamp of a source folder, `<mtime_ms>|<path>`, kept in the
/// settings so opening the Library can tell whether a folder changed.
pub fn folder_stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let time = meta
        .modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_millis() as i64)
        .unwrap_or(0);
    Some(format!("{time}|{}", path.to_string_lossy()))
}

/// G4.1: is a scan due? True when any source's stamp differs from the stored
/// one (a new source, a removed one, or a folder whose time moved). Returns
/// the stamps to keep.
pub fn due(stored: &[String], sources: &[String]) -> (bool, Vec<String>) {
    let mut stamps: Vec<String> = Vec::new();
    let mut changed = stored.len() != sources.len();
    for source in sources {
        let Some(stamp) = folder_stamp(Path::new(source)) else {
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

/// G4.1: read one source folder, folders first, in natural order, skipping
/// hidden folders and non-media files, and stopping at `limit` files.
pub fn scan_folder(folder: &Path, limit: usize) -> Vec<Scanned> {
    let mut out = Vec::new();
    walk(folder, limit, &mut out);
    out.sort_by(|a, b| library::natural_cmp(&a.path, &b.path));
    out
}

fn walk(folder: &Path, limit: usize, out: &mut Vec<Scanned>) {
    if out.len() >= limit {
        return;
    }
    let Ok(read) = std::fs::read_dir(folder) else {
        return;
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in read.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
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
            return;
        }
        let Ok(meta) = std::fs::metadata(&file) else { continue };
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
            return;
        }
        walk(&folder, limit, out);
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
        assert!(!changed, "a folder that cannot be read is not a change");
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
        let names: Vec<&str> = found.iter().map(|file| file.title.as_str()).collect();
        assert_eq!(names, vec!["Film One", "Film Two", "Episode One", "Episode Two"]);
        assert_eq!(found[0].year, Some(2001));
        assert_eq!(found[2].kind, "series");
        assert_eq!(found[3].title, "Episode Two");
        let limited = scan_folder(&dir, 2);
        assert_eq!(limited.len(), 2, "a scan stops at its limit");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
