//! "Remove from Recent": hides one history row from the Recent lists.
//!
//! The history row itself has to stay. The video library reads its watched
//! state and progress from it, and the next open reads the resume point from
//! it. A marker keyed by the row's id hides that row only. Ids are never
//! reused (`AUTOINCREMENT`), and the marker stores no name or path.
//!
//! Playing the item again brings it back. The marker therefore keeps the
//! playback sessions that were live at the removal: their ongoing progress
//! writes must not undo it, while a write from any later session does.

use rusqlite::{params, Connection, OptionalExtension};

/// SQL condition for the `history` rows the Recent lists may show.
pub const VISIBLE: &str = "id NOT IN (SELECT history_id FROM recent_hidden)";

/// An extra table instead of a schema version: older builds ignore it.
pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS recent_hidden (
            history_id INTEGER PRIMARY KEY,
            sessions TEXT NOT NULL DEFAULT '[]'
        );
        CREATE TRIGGER IF NOT EXISTS recent_hidden_cleanup AFTER DELETE ON history
        BEGIN
            DELETE FROM recent_hidden WHERE history_id = OLD.id;
        END;",
    )
    .map_err(|e| format!("Could not create the recent list table: {e}"))
}

/// The source a row's sessions and resume point are kept under: its key when
/// that names a disk. Reads the columns `source` and `source_key`.
pub fn stored_source(row: &rusqlite::Row<'_>) -> rusqlite::Result<String> {
    let key: String = row.get("source_key")?;
    if crate::disk::named_in(&key).is_empty() { row.get("source") } else { Ok(key) }
}

/// The source of a history row, or `None` when the row is already gone.
pub fn source_of(conn: &Connection, id: i64) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT source, source_key FROM history WHERE id = ?1",
        params![id],
        stored_source,
    )
        .optional()
        .map_err(|e| format!("Could not read that recent entry: {e}"))
}

/// Hide one row. `live_sessions` are the sessions playing it right now.
pub fn hide(conn: &Connection, id: i64, live_sessions: &[u64]) -> Result<(), String> {
    let sessions = serde_json::to_string(live_sessions).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO recent_hidden(history_id, sessions)
         SELECT id, ?2 FROM history WHERE id = ?1",
        params![id, sessions],
    )
    .map_err(|e| format!("Could not remove that entry from Recent: {e}"))?;
    Ok(())
}

/// Progress was written for a row: show it again if a new session played it.
pub fn note_played(conn: &Connection, id: i64, session: u64) -> Result<(), String> {
    let hidden_for: Option<String> = conn
        .query_row(
            "SELECT sessions FROM recent_hidden WHERE history_id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read the recent list: {e}"))?;
    let Some(sessions) = hidden_for else {
        return Ok(());
    };
    let sessions: Vec<u64> = serde_json::from_str(&sessions).unwrap_or_default();
    if sessions.contains(&session) {
        return Ok(());
    }
    conn.execute("DELETE FROM recent_hidden WHERE history_id = ?1", params![id])
        .map_err(|e| format!("Could not update the recent list: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::history::*;
    use crate::resume::ResumeStore;
    use rusqlite::Connection;
    use std::path::PathBuf;

    const A: &str = r"C:\One\Same.mkv";
    const B: &str = r"C:\Two\Same.mkv";

    fn temp(name: &str) -> (Connection, PathBuf) {
        let dir = std::env::temp_dir().join(format!("goose-recent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (open(&dir.join("history.sqlite3")).unwrap(), dir)
    }

    fn rec(source: &str, position: f64) -> HistoryRecord {
        HistoryRecord {
            source: source.into(),
            title: "Same".into(),
            kind: "file".into(),
            position,
            duration: 100.0,
        }
    }

    fn sources(entries: Vec<HistoryEntry>) -> Vec<String> {
        entries.into_iter().map(|entry| entry.source).collect()
    }

    #[test]
    fn hides_only_the_chosen_same_named_entry_and_keeps_its_data() {
        let (conn, dir) = temp("chosen");
        let a = record(&conn, &rec(A, 40.0)).unwrap();
        record(&conn, &rec(B, 30.0)).unwrap();
        library_upsert(&conn, A, "Same", "film", None, 10, 1).unwrap();
        let mut store = ResumeStore::load(dir.join("resume.json"));
        store.record(A, 40.0, 100.0);
        store.save().unwrap();

        remove_recent(&conn, &store, a.id).unwrap();
        drop(conn);

        // A restart: every list leaves out A only.
        let conn = open(&dir.join("history.sqlite3")).unwrap();
        assert_eq!(sources(recent(&conn, 10).unwrap()), [B]);
        assert_eq!(sources(in_progress(&conn, 10).unwrap()), [B]);
        assert_eq!(sources(search(&conn, "Same", 10).unwrap()), [B]);
        // Resume points and the library's progress stay.
        assert_eq!(resume_position(&conn, A, true), Some(40.0));
        assert_eq!(ResumeStore::load(dir.join("resume.json")).point_for(A), Some(40.0));
        let (rows, total) = library_rows(&conn, "", "title", 10, 0).unwrap();
        assert_eq!(total, 1);
        assert!((rows[0].progress - 0.4).abs() < 1e-9);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hidden_rows_do_not_use_up_the_list_limit() {
        let (conn, dir) = temp("limit");
        record(&conn, &rec(A, 40.0)).unwrap();
        let b = record(&conn, &rec(B, 30.0)).unwrap();
        super::hide(&conn, b.id, &[]).unwrap();
        assert_eq!(sources(recent(&conn, 1).unwrap()), [A]);
        assert_eq!(sources(in_progress(&conn, 1).unwrap()), [A]);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_running_playback_does_not_bring_it_back_but_a_replay_does() {
        let (conn, dir) = temp("replay");
        let path = dir.join("resume.json");
        let mut store = ResumeStore::load(path.clone());
        store.begin_session_for(A, Some(1));
        // A second window plays the same file.
        let mut other = ResumeStore::load(path.clone());
        other.begin_session_for(A, Some(1));
        let a = record_for_page_session(&conn, &store, &rec(A, 20.0), Some(1)).unwrap();
        remove_recent(&conn, &store, a.id).unwrap();

        record_for_page_session(&conn, &store, &rec(A, 25.0), Some(1)).unwrap();
        record_for_page_session(&conn, &other, &rec(A, 26.0), Some(1)).unwrap();
        assert!(recent(&conn, 10).unwrap().is_empty());
        assert_eq!(resume_position(&conn, A, true), Some(26.0), "progress is still saved");

        store.begin_session_for(A, Some(2));
        record_for_page_session(&conn, &store, &rec(A, 27.0), Some(2)).unwrap();
        assert_eq!(sources(recent(&conn, 10).unwrap()), [A]);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cleared_row_takes_its_marker_along_and_a_missing_id_is_harmless() {
        let (conn, dir) = temp("cleared");
        let store = ResumeStore::load(dir.join("resume.json"));
        let a = record(&conn, &rec(A, 40.0)).unwrap();
        remove_recent(&conn, &store, a.id).unwrap();
        clear_source(&conn, A).unwrap();
        let count = |conn: &Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM recent_hidden", [], |row| row.get(0)).unwrap()
        };
        assert_eq!(count(&conn), 0);
        remove_recent(&conn, &store, a.id).unwrap();
        assert_eq!(count(&conn), 0);
        record(&conn, &rec(A, 10.0)).unwrap();
        assert_eq!(sources(recent(&conn, 10).unwrap()), [A]);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }
}
