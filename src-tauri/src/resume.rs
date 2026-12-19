use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MIN_POSITION: f64 = 3.0;
pub const NEAR_END_SECONDS: f64 = 15.0;
pub const NEAR_END_RATIO: f64 = 0.95;
pub const MAX_ENTRIES: usize = 500;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResumeEntry {
    pub position: f64,
    pub duration: f64,
    pub updated: u64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ResumeFile {
    #[serde(default)]
    pub entries: HashMap<String, ResumeEntry>,
}

pub struct ResumeStore {
    path: PathBuf,
    file: ResumeFile,
    dirty: bool,
    /// Keys this store has seen (loaded, recorded, or merged from disk).
    /// The merge on save skips them: a cleared key must not come back, and a
    /// local position is newer than what the file held when we read it.
    known: std::collections::HashSet<String>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Windows paths are case-insensitive and may use either slash.
pub fn key_for(path: &str) -> String {
    path.trim().replace('/', "\\").to_lowercase()
}

fn is_finished(position: f64, duration: f64) -> bool {
    duration <= 0.0
        || position >= duration - NEAR_END_SECONDS
        || position / duration >= NEAR_END_RATIO
}

pub fn resume_point(entry: &ResumeEntry) -> Option<f64> {
    if entry.duration <= 0.0 {
        return None;
    }
    if entry.position < MIN_POSITION || is_finished(entry.position, entry.duration) {
        None
    } else {
        Some(entry.position)
    }
}

impl ResumeStore {
    pub fn load(path: PathBuf) -> Self {
        let file = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<ResumeFile>(&text).ok())
            .unwrap_or_default();
        let known = file.entries.keys().cloned().collect();
        Self { path, file, dirty: false, known }
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        // Two windows share this file. Merge only entries another process added
        // since this store was loaded: a key this store has seen is its own
        // (recorded, cleared, or pruned), so a clear must not be undone by the
        // copy still on disk. Write is an atomic rename.
        if let Ok(text) = std::fs::read_to_string(&self.path) {
            if let Ok(disk) = serde_json::from_str::<ResumeFile>(&text) {
                for (key, entry) in disk.entries {
                    if self.known.contains(&key) || resume_point(&entry).is_none() {
                        continue;
                    }
                    self.known.insert(key.clone());
                    self.file.entries.insert(key, entry);
                }
            }
        }
        let json = serde_json::to_string_pretty(&self.file).map_err(std::io::Error::other)?;
        crate::paths::write_atomic(&self.path, &json)?;
        self.dirty = false;
        Ok(())
    }

    pub fn point_for(&self, path: &str) -> Option<f64> {
        self.file
            .entries
            .get(&key_for(path))
            .and_then(resume_point)
    }

    /// Record a position. Returns true when the stored data changed.
    pub fn record(&mut self, path: &str, position: f64, duration: f64) -> bool {
        if path.trim().is_empty() || !position.is_finite() || !duration.is_finite() {
            return false;
        }
        let key = key_for(path);
        if position <= MIN_POSITION || is_finished(position, duration) {
            return self.clear(path);
        }
        self.known.insert(key.clone());
        let next = ResumeEntry {
            position,
            duration,
            updated: now(),
        };
        let changed = self.file.entries.get(&key) != Some(&next);
        if changed {
            self.file.entries.insert(key, next);
            self.dirty = true;
        }
        changed
    }

    pub fn clear(&mut self, path: &str) -> bool {
        let removed = self.file.entries.remove(&key_for(path)).is_some();
        if removed {
            self.dirty = true;
        }
        removed
    }

    /// Keep the newest MAX_ENTRIES entries.
    pub fn prune(&mut self) {
        if self.file.entries.len() <= MAX_ENTRIES {
            return;
        }
        let mut ordered: Vec<(String, u64)> = self
            .file
            .entries
            .iter()
            .map(|(key, entry)| (key.clone(), entry.updated))
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1));
        let keep: std::collections::HashSet<String> =
            ordered.into_iter().take(MAX_ENTRIES).map(|(k, _)| k).collect();
        let before = self.file.entries.len();
        self.file.entries.retain(|key, _| keep.contains(key));
        if self.file.entries.len() != before {
            self.dirty = true;
        }
    }

    #[cfg(test)]
    pub fn entries(&self) -> &HashMap<String, ResumeEntry> {
        &self.file.entries
    }
}

pub fn load_store() -> ResumeStore {
    ResumeStore::load(crate::paths::resume_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(position: f64, duration: f64) -> ResumeEntry {
        ResumeEntry { position, duration, updated: 0 }
    }

    #[test]
    fn resume_needs_a_real_position_and_not_the_end() {
        assert_eq!(resume_point(&entry(0.0, 100.0)), None);
        assert_eq!(resume_point(&entry(2.9, 100.0)), None);
        assert_eq!(resume_point(&entry(3.0, 100.0)), Some(3.0));
        assert_eq!(resume_point(&entry(80.0, 100.0)), Some(80.0));
        assert_eq!(resume_point(&entry(86.0, 100.0)), None);
        assert_eq!(resume_point(&entry(95.0, 100.0)), None);
        assert_eq!(resume_point(&entry(10.0, 0.0)), None);
    }

    #[test]
    fn keys_ignore_case_and_slashes() {
        assert_eq!(key_for(r"C:\Media\Film.MKV"), key_for("c:/media/film.mkv"));
    }

    #[test]
    fn recording_clears_near_the_end() {
        let dir = std::env::temp_dir().join(format!("goose-resume-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        assert!(store.record(r"C:\x\a.mkv", 42.0, 100.0));
        assert_eq!(store.point_for(r"C:\x\a.mkv"), Some(42.0));
        assert!(store.record(r"C:\x\a.mkv", 90.0, 100.0));
        assert_eq!(store.point_for(r"C:\x\a.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_then_loading_keeps_the_position() {
        let dir = std::env::temp_dir().join(format!("goose-resume-save-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let mut store = ResumeStore::load(path.clone());
            store.record(r"C:\x\b.mkv", 60.0, 600.0);
            store.save().unwrap();
        }
        let store = ResumeStore::load(path.clone());
        assert_eq!(store.point_for(r"C:\x\b.mkv"), Some(60.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_a_position_survives_a_save() {
        let dir = std::env::temp_dir().join(format!("goose-resume-clear-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        store.record(r"C:\x\c.mkv", 30.0, 300.0);
        store.save().unwrap();
        // The page's "Start over" / end-of-file path clears it; a save must
        // not merge the copy still on disk back in.
        assert!(store.clear(r"C:\x\c.mkv"));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recording_near_the_end_clears_the_saved_position() {
        let dir = std::env::temp_dir().join(format!("goose-resume-end-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        store.record(r"C:\x\d.mkv", 30.0, 100.0);
        store.save().unwrap();
        // Watching to the end removes the entry; the merge must not restore it.
        assert!(store.record(r"C:\x\d.mkv", 99.0, 100.0));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\d.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_windows_saving_keep_each_others_positions() {
        let dir = std::env::temp_dir().join(format!("goose-resume-merge-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        // Both windows load the same (empty) file, like two app processes.
        let mut first = ResumeStore::load(path.clone());
        let mut second = ResumeStore::load(path.clone());
        first.record(r"C:\x\one.mkv", 30.0, 300.0);
        first.save().unwrap();
        // The second store never saw that entry; its save must keep it.
        second.record(r"C:\x\two.mkv", 90.0, 300.0);
        second.save().unwrap();
        let merged = ResumeStore::load(path.clone());
        assert_eq!(merged.point_for(r"C:\x\one.mkv"), Some(30.0));
        assert_eq!(merged.point_for(r"C:\x\two.mkv"), Some(90.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_keeps_the_newest_entries() {
        let dir = std::env::temp_dir().join(format!("goose-resume-prune-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path);
        for i in 0..(MAX_ENTRIES + 20) {
            let key = format!("file{i}");
            store.file.entries.insert(
                key,
                ResumeEntry { position: 10.0, duration: 100.0, updated: i as u64 },
            );
        }
        store.prune();
        assert_eq!(store.entries().len(), MAX_ENTRIES);
        assert!(store.entries().contains_key(&format!("file{}", MAX_ENTRIES + 19)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
