//! F9.4: the timing fix the player applied to one (video, subtitle) pair.
//!
//! The row lives in the same SQLite database as the play history, so it is
//! owned by the app's data folder. `video` and `subtitle` are normalised path
//! keys; the pair is the primary key, so a new fix replaces the old row and
//! Undo deletes it. The page never sends a path: the two commands read the
//! playing video and the selected subtitle file from the engine.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};

fn open_at(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open(path).map_err(|e| format!("The timing store could not be opened: {e}"))?;
    connection
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS timing_fix (
                 video TEXT NOT NULL,
                 subtitle TEXT NOT NULL,
                 delay REAL NOT NULL,
                 speed REAL NOT NULL,
                 updated INTEGER NOT NULL,
                 PRIMARY KEY (video, subtitle)
             );",
        )
        .map_err(|e| format!("The timing store could not be made: {e}"))?;
    Ok(connection)
}

fn database_path() -> PathBuf {
    crate::paths::ensure_data_dir().join("history.sqlite3")
}

fn key(path: &str) -> String {
    crate::history::source_key(path)
}

fn save_at(path: &Path, video: &str, subtitle: &str, delay: f64, speed: f64) -> Result<(), String> {
    let connection = open_at(path)?;
    connection
        .execute(
            "INSERT INTO timing_fix (video, subtitle, delay, speed, updated)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(video, subtitle) DO UPDATE SET
                 delay = excluded.delay,
                 speed = excluded.speed,
                 updated = excluded.updated",
            params![key(video), key(subtitle), delay, speed, now()],
        )
        .map_err(|e| format!("The timing fix could not be saved: {e}"))?;
    Ok(())
}

fn load_at(path: &Path, video: &str, subtitle: &str) -> Result<Option<(f64, f64)>, String> {
    let connection = open_at(path)?;
    connection
        .query_row(
            "SELECT delay, speed FROM timing_fix WHERE video = ?1 AND subtitle = ?2",
            params![key(video), key(subtitle)],
            |row| Ok((row.get::<_, f64>(0)?, row.get::<_, f64>(1)?)),
        )
        .optional()
        .map_err(|e| format!("The timing store could not be read: {e}"))
}

fn clear_at(path: &Path, video: &str, subtitle: &str) -> Result<(), String> {
    let connection = open_at(path)?;
    connection
        .execute(
            "DELETE FROM timing_fix WHERE video = ?1 AND subtitle = ?2",
            params![key(video), key(subtitle)],
        )
        .map_err(|e| format!("The timing store could not be cleared: {e}"))?;
    Ok(())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn save(video: &str, subtitle: &str, delay: f64, speed: f64) -> Result<(), String> {
    save_at(&database_path(), video, subtitle, delay, speed)
}

pub fn load(video: &str, subtitle: &str) -> Result<Option<(f64, f64)>, String> {
    load_at(&database_path(), video, subtitle)
}

pub fn clear(video: &str, subtitle: &str) -> Result<(), String> {
    clear_at(&database_path(), video, subtitle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "goose-timing-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("history.sqlite3")
    }

    #[test]
    fn a_pair_is_saved_looked_up_updated_and_cleared() {
        let path = temp_db("pair");
        let video = r"C:\Media\Film.mkv";
        let subtitle = r"C:\Media\Film.srt";
        assert!(load_at(&path, video, subtitle).unwrap().is_none());

        save_at(&path, video, subtitle, -2.4, 1.0427).unwrap();
        let found = load_at(&path, video, subtitle).unwrap().expect("the row exists");
        assert!((found.0 + 2.4).abs() < 1e-9);
        assert!((found.1 - 1.0427).abs() < 1e-9);

        // A new fix replaces the pair, not adds one.
        save_at(&path, video, subtitle, -1.25, 1.01).unwrap();
        let found = load_at(&path, video, subtitle).unwrap().expect("the row exists");
        assert!((found.0 + 1.25).abs() < 1e-9);
        assert!((found.1 - 1.01).abs() < 1e-9);
        assert_eq!(load_at(&path, video, r"C:\Media\Other.srt").unwrap(), None);

        clear_at(&path, video, subtitle).unwrap();
        assert!(load_at(&path, video, subtitle).unwrap().is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_pair_key_is_normalised() {
        assert_eq!(key(r"C:\Media\Film.mkv"), key(r"c:/media/film.mkv"));
        assert_eq!(key("https://example.com/a"), "https://example.com/a");
    }
}
