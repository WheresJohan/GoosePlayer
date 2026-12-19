use std::cmp::Ordering;
use std::path::{Path, PathBuf};

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "mpg", "mpeg", "mpe", "ts", "m2ts", "mts",
    "wmv", "flv", "ogv", "3gp", "3g2", "vob", "iso", "mxf", "divx", "rm", "rmvb", "asf",
];

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "m4a", "aac", "ogg", "oga", "opus", "wma", "alac", "aiff", "aif",
    "ape", "wv", "dsf", "dff", "mp2", "mpa", "mka", "ac3", "dts", "m4b",
];

pub const SUBTITLE_EXTENSIONS: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "txt", "mpl2", "jss",
];

pub const PLAYLIST_EXTENSIONS: &[&str] = &["m3u", "m3u8", "pls", "xspf"];

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_video(path: &Path) -> bool {
    VIDEO_EXTENSIONS.contains(&extension(path).as_str())
}

pub fn is_audio(path: &Path) -> bool {
    AUDIO_EXTENSIONS.contains(&extension(path).as_str())
}

pub fn is_media(path: &Path) -> bool {
    is_video(path) || is_audio(path)
}

pub fn is_subtitle(path: &Path) -> bool {
    SUBTITLE_EXTENSIONS.contains(&extension(path).as_str())
}

pub fn is_playlist(path: &Path) -> bool {
    PLAYLIST_EXTENSIONS.contains(&extension(path).as_str())
}

/// Natural ordering: "episode 2" sorts before "episode 10", case matters only
/// as a last tie-breaker.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let left: Vec<char> = a.chars().collect();
    let right: Vec<char> = b.chars().collect();
    let mut i = 0;
    let mut j = 0;

    while i < left.len() && j < right.len() {
        let lc = left[i];
        let rc = right[j];

        if lc.is_ascii_digit() && rc.is_ascii_digit() {
            let start_l = i;
            let start_r = j;
            while i < left.len() && left[i].is_ascii_digit() {
                i += 1;
            }
            while j < right.len() && right[j].is_ascii_digit() {
                j += 1;
            }
            let number_l: String = left[start_l..i].iter().collect();
            let number_r: String = right[start_r..j].iter().collect();
            let trimmed_l = number_l.trim_start_matches('0');
            let trimmed_r = number_r.trim_start_matches('0');
            let len_cmp = trimmed_l.len().cmp(&trimmed_r.len());
            if len_cmp != Ordering::Equal {
                return len_cmp;
            }
            let digit_cmp = trimmed_l.cmp(trimmed_r);
            if digit_cmp != Ordering::Equal {
                return digit_cmp;
            }
            // 1 vs 01: fewer leading zeros first, then shorter run.
            let zeros_cmp = (number_l.len() - trimmed_l.len()).cmp(&(number_r.len() - trimmed_r.len()));
            if zeros_cmp != Ordering::Equal {
                return zeros_cmp.reverse();
            }
            continue;
        }

        let lower_l = lc.to_lowercase().next().unwrap_or(lc);
        let lower_r = rc.to_lowercase().next().unwrap_or(rc);
        if lower_l != lower_r {
            return lower_l.cmp(&lower_r);
        }
        i += 1;
        j += 1;
    }

    if i >= left.len() && j >= right.len() {
        a.cmp(b)
    } else {
        (left.len() - i).cmp(&(right.len() - j))
    }
}

pub fn sort_by_natural_name(paths: &mut [PathBuf]) {
    paths.sort_by(|a, b| {
        let an = a.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let bn = b.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        natural_cmp(&an, &bn)
    });
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub path: String,
    pub name: String,
    pub duration: Option<f64>,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenPlan {
    pub kind: String,
    pub queue: Vec<QueueItem>,
    pub index: usize,
    pub folder: Option<String>,
}

fn item(path: &Path) -> QueueItem {
    QueueItem {
        path: path.to_string_lossy().to_string(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string()),
        duration: None,
    }
}

/// All playable siblings of `target`, in natural order, with the index of target.
pub fn plan_for_path(target: &Path) -> OpenPlan {
    if is_subtitle(target) {
        return OpenPlan {
            kind: "subtitle".into(),
            queue: vec![item(target)],
            index: 0,
            folder: target.parent().map(|p| p.to_string_lossy().to_string()),
        };
    }
    if is_playlist(target) {
        return OpenPlan {
            kind: "playlist".into(),
            queue: vec![item(target)],
            index: 0,
            folder: target.parent().map(|p| p.to_string_lossy().to_string()),
        };
    }

    let folder = if target.is_dir() {
        target.to_path_buf()
    } else {
        target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    };

    let video_target = target.is_dir() || is_video(target);
    let mut siblings: Vec<PathBuf> = std::fs::read_dir(&folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file())
                .filter(|path| {
                    if video_target {
                        is_video(path)
                    } else {
                        is_audio(path)
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    if !target.is_dir() && !siblings.iter().any(|p| p == target) {
        siblings.push(target.to_path_buf());
    }
    sort_by_natural_name(&mut siblings);

    let index = if target.is_dir() {
        0
    } else {
        siblings
            .iter()
            .position(|p| same_file_key(p) == same_file_key(target))
            .unwrap_or(0)
    };

    OpenPlan {
        kind: if video_target { "video".into() } else { "audio".into() },
        queue: siblings.iter().map(|p| item(p)).collect(),
        index,
        folder: Some(folder.to_string_lossy().to_string()),
    }
}

/// A queue from an explicit list of files (drag and drop of several files).
pub fn plan_for_paths(paths: &[PathBuf]) -> OpenPlan {
    let mut media: Vec<PathBuf> = paths.iter().filter(|p| is_media(p)).cloned().collect();
    sort_by_natural_name(&mut media);
    let first = media.first().cloned();
    let kind = if first.as_deref().map(is_video).unwrap_or(false) {
        "video"
    } else {
        "audio"
    };
    OpenPlan {
        kind: kind.into(),
        queue: media.iter().map(|p| item(p)).collect(),
        index: 0,
        folder: first
            .as_deref()
            .and_then(Path::parent)
            .map(|p| p.to_string_lossy().to_string()),
    }
}

/// Windows paths are case-insensitive; compare them that way.
pub fn same_file_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        let mut values: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        values.sort_by(|a, b| natural_cmp(a, b));
        values
    }

    #[test]
    fn natural_sort_orders_numbers_by_value() {
        assert_eq!(
            names(&["Episode 10.mkv", "Episode 2.mkv", "Episode 1.mkv"]),
            vec!["Episode 1.mkv", "Episode 2.mkv", "Episode 10.mkv"]
        );
        assert_eq!(
            names(&["S01E10", "S01E2", "S01E09"]),
            vec!["S01E2", "S01E09", "S01E10"]
        );
    }

    #[test]
    fn natural_sort_ignores_case_until_the_end() {
        assert_eq!(
            names(&["b file", "A file", "a file"]),
            vec!["A file", "a file", "b file"]
        );
    }

    #[test]
    fn natural_sort_handles_numbers_at_the_start() {
        assert_eq!(
            names(&["02 - Two", "10 - Ten", "1 - One"]),
            vec!["1 - One", "02 - Two", "10 - Ten"]
        );
    }

    #[test]
    fn media_extensions_are_case_insensitive() {
        assert!(is_video(Path::new(r"C:\x\Movie.MKV")));
        assert!(is_audio(Path::new(r"C:\x\Song.FLAC")));
        assert!(is_subtitle(Path::new(r"C:\x\Movie.en.SRT")));
        assert!(is_playlist(Path::new(r"C:\x\radio.m3u")));
        assert!(!is_media(Path::new(r"C:\x\notes.txt")));
    }

    #[test]
    fn explicit_paths_are_naturally_sorted() {
        let plan = plan_for_paths(&[
            PathBuf::from(r"C:\Shows\Ep 10.mkv"),
            PathBuf::from(r"C:\Shows\Ep 2.mkv"),
            PathBuf::from(r"C:\Shows\notes.txt"),
        ]);
        assert_eq!(plan.queue.len(), 2);
        assert!(plan.queue[0].name.contains("Ep 2"));
        assert_eq!(plan.index, 0);
    }

    #[test]
    fn same_file_key_is_case_insensitive() {
        assert_eq!(
            same_file_key(Path::new(r"C:\Media\Film.MKV")),
            same_file_key(Path::new(r"c:/media/film.mkv"))
        );
    }
}
