//! SQLite-backed play history and queue for GoosePlayer.
//!
//! The database lives at `%LOCALAPPDATA%\GoosePlayer\history.sqlite3`.
//! All operations are synchronous: the commands that call them are expected
//! to run on Tauri's blocking pool when invoked from the UI.
//!
//! Two tables are owned here:
//!   * `history` — one row per played item (local file, link or station),
//!     keyed by a normalised source string. Upserting replaces the position,
//!     duration, title, kind and timestamp so "Continue watching" can resume.
//!   * `queue` — an ordered list of entries, with a `position` column so the
//!     exact order survives a save/reload cycle. Exported to m3u/m3u8 and read
//!     back with natural sorting preserved.
//!
//! Cross-process safety: this SQLite database may be opened by two
//! gooseplayer.exe processes at once ("open in new window" spawns a second
//! full process), so every connection runs `busy_timeout = 5000` and
//! `journal_mode = WAL` with `synchronous = NORMAL` (see `open`). The JSON
//! state files written elsewhere — settings.json, resume.json and window.json
//! — are written with `paths::write_atomic` (write-to-temp + atomic rename)
//! so a concurrent reader never sees a half-written file.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::recent_hidden;
use crate::resume::ResumeStore;
use tauri_plugin_libmpv::MpvExt;

/// The one in-progress predicate shared by the home list and the clears.
const IN_PROGRESS_WHERE: &str =
    "position > 0 AND duration > 0 AND position < duration * ?1";

/// Schema version. Bump when the DDL below changes; `init_schema` migrates.
/// v2 (H3) adds the video library's `library` table; v3 adds the TMDB fetch
/// time, so a match older than TMDB's six-month cache limit is asked again.
/// v5 reconciles the two independent v4s: the 0.8.1 candidate's
/// `library.source_key` (the path normalised by Rust `source_key`, the same
/// function history rows are keyed with, persisted so the watched join never
/// depends on SQLite's ASCII-only `lower()`) and 0.8.0 r2's queue
/// `kind`/`duration` columns. Migrating to v5 adds whichever columns a
/// v3, candidate-v4 or r2-v4 database still lacks (every step guarded).
pub const SCHEMA_VERSION: i32 = 5;

/// The last slice of an item that counts as finished, as a fraction of its
/// duration. A fixed number of seconds would mark a short clip (say 20 s) as
/// finished while most of it was still unplayed. 5% keeps the same rule for a
/// feature film and for a clip: only the last 5% is treated as the end.
pub const END_FRACTION: f64 = 0.05;

/// The history record returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub source: String,
    pub title: String,
    pub kind: String,
    pub position: f64,
    pub duration: f64,
    pub updated: i64,
    /// The disk the file was on (`disk.rs`); empty when it is not known.
    #[serde(default)]
    pub volume: String,
}

/// Input for an upsert.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRecord {
    pub source: String,
    pub title: String,
    pub kind: String,
    pub position: f64,
    pub duration: f64,
}

/// A queue entry with its stable ordering key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub id: i64,
    pub source: String,
    pub title: String,
    pub position: i64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub duration: Option<f64>,
}

/// Input for adding a queue entry.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueAdd {
    pub source: String,
    pub title: String,
    pub kind: String,
    pub duration: Option<f64>,
}

/// Response from a playlist save.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub path: String,
    pub count: usize,
}

/// Response from a playlist load.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadResult {
    pub entries: Vec<QueueEntry>,
    pub count: usize,
}

/// Normalise a source string so the same local file with different slash
/// directions or casing shares one history row. URLs are only trimmed.
pub fn source_key(source: &str) -> String {
    let trimmed = source.trim();
    if trimmed.contains("://") || trimmed.starts_with("mms:") || trimmed.starts_with("rtsp:") {
        return trimmed.to_string();
    }
    trimmed.replace('/', "\\").to_lowercase()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The database path. Tests pass their own temporary path to `open`.
pub fn database_path() -> PathBuf {
    crate::paths::ensure_data_dir().join("history.sqlite3")
}

/// Open (or create) the database and bring its schema up to date.
///
/// The pragmas below are set on *every* connection so two gooseplayer.exe
/// processes can share the database ("open in new window" spawns a second
/// full process): the second process waits on a locked database instead of
/// failing with "database is locked", and WAL lets readers and one writer
/// coexist.
pub fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create the history folder: {e}"))?;
    }
    let conn = Connection::open(path).map_err(|e| format!("Could not open the history database: {e}"))?;
    // Wait up to 5s for a lock held by another process instead of failing.
    // (rusqlite sets the same 5000ms default itself; stating it here keeps
    // the app from depending on that library default.)
    conn.pragma_update(None, "busy_timeout", 5000)
        .map_err(|e| format!("Could not set busy_timeout: {e}"))?;
    // WAL: readers and one writer can coexist across processes.
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("Could not set journal_mode: {e}"))?;
    // WAL-appropriate durability: the WAL is fsynced on each checkpoint, not
    // on every commit.
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(|e| format!("Could not set synchronous: {e}"))?;
    init_schema(&conn)?;
    Ok(conn)
}

pub fn open_default() -> Result<Connection, String> {
    open(&database_path())
}

/// Create tables and apply forward migrations. Safe to call on every open.
pub fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_key TEXT NOT NULL UNIQUE,
            source TEXT NOT NULL,
            title TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'file',
            position REAL NOT NULL DEFAULT 0,
            duration REAL NOT NULL DEFAULT 0,
            updated INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_history_updated ON history(updated DESC);
        CREATE TABLE IF NOT EXISTS queue (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source TEXT NOT NULL,
            title TEXT NOT NULL,
            position INTEGER NOT NULL,
            kind TEXT NOT NULL DEFAULT '',
            duration REAL
        );
        CREATE INDEX IF NOT EXISTS idx_queue_position ON queue(position);
        CREATE TABLE IF NOT EXISTS schema_meta (
            key TEXT PRIMARY KEY,
            value INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS subs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_key TEXT NOT NULL UNIQUE,
            video TEXT NOT NULL,
            path TEXT NOT NULL,
            language TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_subs_video ON subs(video);
        -- H3 / G4.2: one row per file the video library knows. `poster` names a
        -- file in the data folder's posters directory (empty when there is
        -- none), `tmdb_id` is TMDB's number once a match was made, `file_time`
        -- is the file's last write time in milliseconds since the epoch.
        CREATE TABLE IF NOT EXISTS library (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL UNIQUE,
            source_key TEXT NOT NULL DEFAULT '',
            title TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'other',
            year INTEGER,
            tmdb_id INTEGER,
            poster TEXT NOT NULL DEFAULT '',
            size INTEGER NOT NULL DEFAULT 0,
            file_time INTEGER NOT NULL DEFAULT 0,
            added INTEGER NOT NULL,
            tmdb_fetched_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_library_title ON library(title COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS idx_library_added ON library(added DESC);
        -- 0.8.2: the matches of files whose folder was untracked. A row goes
        -- back to `library` when the same file is scanned again. A new table
        -- needs no version step: an older build never reads it.
        CREATE TABLE IF NOT EXISTS library_saved_match (
            source_key TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            kind TEXT NOT NULL,
            year INTEGER,
            tmdb_id INTEGER NOT NULL,
            poster TEXT NOT NULL,
            size INTEGER NOT NULL,
            file_time INTEGER NOT NULL,
            tmdb_fetched_at INTEGER NOT NULL
        );",
    )
    .map_err(|e| format!("Could not create the history schema: {e}"))?;
    recent_hidden::ensure_schema(conn)?;
    let version: i32 = conn
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read the schema version: {e}"))?
        .unwrap_or(0);
    if version < SCHEMA_VERSION {
        migrate(conn, version, SCHEMA_VERSION)?;
    }
    // Rows written before v4 (or by an older build after a downgrade) carry
    // an empty key; refill them with the Rust normalisation on every open.
    // The scan touches only empty keys, so a migrated database costs one
    // indexed-by-default-empty lookup.
    backfill_library_source_keys(conn)?;
    // Here and not above: a table from before v5 gets the column in `migrate`.
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_library_source_key ON library(source_key)",
        [],
    )
    .map_err(|e| format!("Could not index the library: {e}"))?;
    Ok(())
}

/// Forward migrations. Each step is idempotent; v0 is a fresh database.
fn migrate(conn: &Connection, from: i32, to: i32) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    if from < 1 && to >= 1 {
        // v1 is the initial schema created above; nothing to alter yet.
    }
    if from < 2 && to >= 2 {
        // H3.1: v2 only adds the library table, which the DDL above has
        // already created with `IF NOT EXISTS`. Nothing is dropped or
        // rewritten, so an older database keeps every row it had.
    }
    if from < 5 && to >= 5 {
        // v5: the persisted Rust-normalised path key (see `source_key`).
        // SQLite `lower()` folds ASCII only, so the history join could never
        // match a path with an uppercase non-ASCII letter (`É`, `İ`, …).
        // The column starts empty and `backfill_library_source_keys` fills
        // it in Rust right after the migration (and on later opens for any
        // row an older build left empty).
        let has_column: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('library') WHERE name = 'source_key'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("Could not read the library columns: {e}"))?;
        if has_column == 0 {
            conn.execute(
                "ALTER TABLE library ADD COLUMN source_key TEXT NOT NULL DEFAULT ''",
                [],
            )
            .map_err(|e| format!("Could not add the library source key: {e}"))?;
        }
    }
    if from < 3 && to >= 3 {
        // v3: the TMDB fetch time on a library row. A v2 table made by
        // `CREATE TABLE IF NOT EXISTS` above keeps its columns, so the one new
        // column is added here, once.
        let has_column: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('library') WHERE name = 'tmdb_fetched_at'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("Could not read the library columns: {e}"))?;
        if has_column == 0 {
            conn.execute(
                "ALTER TABLE library ADD COLUMN tmdb_fetched_at INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .map_err(|e| format!("Could not add the TMDB fetch time: {e}"))?;
        }
    }
    if from < 5 && to >= 5 {
        // v5: queue entries keep playback kind/duration so a cold load can
        // reconstruct helper-backed entries. Older rows read as empty/None.
        for (name, ddl) in [
            ("kind", "ALTER TABLE queue ADD COLUMN kind TEXT NOT NULL DEFAULT ''"),
            ("duration", "ALTER TABLE queue ADD COLUMN duration REAL"),
        ] {
            let has_column: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('queue') WHERE name = ?1",
                    params![name],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Could not read the queue columns: {e}"))?;
            if has_column == 0 {
                tx.execute(ddl, [])
                    .map_err(|e| format!("Could not add the queue column {name}: {e}"))?;
            }
        }
    }
    tx.execute(
        "INSERT INTO schema_meta(key, value) VALUES('version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![to],
    )
    .map_err(|e| format!("Could not record the schema version: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

fn entry_from_row(row: &Row<'_>) -> Result<HistoryEntry, rusqlite::Error> {
    Ok(HistoryEntry {
        id: row.get("id")?,
        source: row.get("source")?,
        title: row.get("title")?,
        kind: row.get("kind")?,
        position: row.get("position")?,
        duration: row.get("duration")?,
        updated: row.get("updated")?,
        volume: crate::disk::named_in(&row.get::<_, String>("source_key")?).to_string(),
    })
}

/// Insert or update a played item. The source key is the identity; a second
/// play of the same file overwrites the position/duration/title so the latest
/// session always wins. Returns the affected entry.
#[allow(dead_code)]
pub fn record(conn: &Connection, record: &HistoryRecord) -> Result<HistoryEntry, String> {
    record_on(conn, record, &record.source, false)
}

/// As `record`, for the row of `source`: the path on one disk (`disk.rs`). A
/// row from before disks were recorded becomes this disk's row, if it may
/// (`legacy_ok`) and its video has the same length; otherwise it stays as it is.
pub fn record_on(
    conn: &Connection,
    record: &HistoryRecord,
    source: &str,
    legacy_ok: bool,
) -> Result<HistoryEntry, String> {
    if record.source.trim().is_empty() {
        return Err("A history entry needs a source.".into());
    }
    if !record.position.is_finite() || !record.duration.is_finite() {
        return Err("History positions and durations must be finite numbers.".into());
    }
    let key = source_key(source);
    if legacy_ok && !crate::disk::named_in(&key).is_empty() && !has_row(conn, source) {
        if let Some(old) = get_by_key(conn, &source_key(&record.source)) {
            // The length is not known yet: wait, or this video would get a row
            // of its own before the two can be compared.
            if record.duration <= 0.0 {
                return Ok(old);
            }
            if old.duration <= 0.0 || crate::disk::same_length(old.duration, record.duration) {
                conn.execute(
                    "UPDATE history SET source_key = ?1 WHERE id = ?2",
                    params![key, old.id],
                )
                .map_err(|e| format!("Could not update the history: {e}"))?;
            }
        }
    }
    let stamp = now();
    conn.execute(
        "INSERT INTO history(source_key, source, title, kind, position, duration, updated)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(source_key) DO UPDATE SET
             source = excluded.source,
             title = excluded.title,
             kind = excluded.kind,
             position = excluded.position,
             duration = excluded.duration,
             updated = excluded.updated",
        params![
            key,
            record.source.trim(),
            record.title,
            record.kind,
            record.position,
            record.duration,
            stamp
        ],
    )
    .map_err(|e| format!("Could not record history: {e}"))?;
    get_by_key(conn, &key).ok_or_else(|| "Could not read back the history entry.".into())
}

fn get_by_key(conn: &Connection, key: &str) -> Option<HistoryEntry> {
    conn.query_row(
        "SELECT id, source_key, source, title, kind, position, duration, updated FROM history WHERE source_key = ?1",
        params![key],
        entry_from_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn has_row(conn: &Connection, source: &str) -> bool {
    get_by_key(conn, &source_key(source)).is_some()
}

/// Position and duration of a row that was played at all.
pub fn point_of(conn: &Connection, source: &str) -> Option<(f64, f64)> {
    get_by_key(conn, &source_key(source))
        .filter(|entry| entry.position > 0.0)
        .map(|entry| (entry.position, entry.duration))
}

/// Look up the resume position for a source (used by A5 Continue watching).
/// A position of zero or one at/near the end means there is nothing to resume.
pub fn resume_position(conn: &Connection, source: &str, enabled: bool) -> Option<f64> {
    if !enabled {
        return None;
    }
    let entry = get_by_key(conn, &source_key(source))?;
    if entry.duration <= 0.0 || entry.position <= 0.0 {
        return None;
    }
    // The end is the last END_FRACTION of the item, whatever its length.
    if entry.position / entry.duration >= 1.0 - END_FRACTION {
        return None;
    }
    Some(entry.position)
}

/// List recent items, newest first.
pub fn recent(conn: &Connection, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, source_key, source, title, kind, position, duration, updated
             FROM history WHERE {} ORDER BY updated DESC LIMIT ?1",
            recent_hidden::VISIBLE
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![limit.max(1)], entry_from_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// List items that can be resumed: positive position, known duration, not
/// finished. Ordered by most recently played.
pub fn in_progress(conn: &Connection, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, source_key, source, title, kind, position, duration, updated
             FROM history
             WHERE {IN_PROGRESS_WHERE} AND {}
             ORDER BY updated DESC LIMIT ?2",
            recent_hidden::VISIBLE
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![1.0 - END_FRACTION, limit.max(1)], entry_from_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// A literal "contains" pattern for `LIKE ... ESCAPE '\'`: the escape
/// character itself is escaped first, then `%` and `_`, so a Windows path
/// such as `D:\Movies\A.mkv` matches literally instead of treating each
/// backslash as an escape for the next character (review #22).
pub fn like_contains_pattern(query: &str) -> String {
    let escaped = query
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Case-insensitive search over title and source.
pub fn search(conn: &Connection, query: &str, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let pattern = like_contains_pattern(query);
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, source_key, source, title, kind, position, duration, updated
             FROM history
             WHERE (title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR source LIKE ?1 ESCAPE '\\' COLLATE NOCASE)
               AND {}
             ORDER BY updated DESC LIMIT ?2",
            recent_hidden::VISIBLE
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![pattern, limit.max(1)], entry_from_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Delete every history row.
pub fn clear(conn: &Connection) -> Result<usize, String> {
    conn.execute("DELETE FROM history", [])
        .map_err(|e| format!("Could not clear history: {e}"))
}

/// Delete one history row by source.
pub fn clear_source(conn: &Connection, source: &str) -> Result<(), String> {
    conn.execute("DELETE FROM history WHERE source_key = ?1", params![source_key(source)])
        .map_err(|e| format!("Could not clear that history entry: {e}"))?;
    Ok(())
}

/// "Remove from Recent": hide one row from the Recent lists. Its resume point
/// and the library's watched state, which read the same row, stay.
pub fn remove_recent(conn: &Connection, store: &ResumeStore, id: i64) -> Result<(), String> {
    match recent_hidden::source_of(conn, id)? {
        Some(source) => recent_hidden::hide(conn, id, &store.live_sessions(&source)),
        None => Ok(()),
    }
}

/// Delete every in-progress history row using the same predicate as the home
/// list, without its 20-row display limit, and return the removed sources so
/// their resume entries can be cleared too.
pub fn clear_in_progress(conn: &Connection) -> Result<Vec<String>, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let sources: Vec<String> = {
        let mut stmt = tx
            .prepare(&format!(
                "SELECT source, source_key FROM history
                 WHERE {IN_PROGRESS_WHERE} ORDER BY updated DESC"
            ))
            .map_err(|e| format!("Could not list the recent videos: {e}"))?;
        let rows = stmt
            .query_map(params![1.0 - END_FRACTION], recent_hidden::stored_source)
            .map_err(|e| format!("Could not list the recent videos: {e}"))?;
        let mut listed = Vec::new();
        for row in rows {
            listed.push(row.map_err(|e| format!("Could not list the recent videos: {e}"))?);
        }
        listed
    };
    tx.execute(
        &format!("DELETE FROM history WHERE {IN_PROGRESS_WHERE}"),
        params![1.0 - END_FRACTION],
    )
    .map_err(|e| format!("Could not clear the recent videos: {e}"))?;
    tx.commit().map_err(|e| format!("Could not clear the recent videos: {e}"))?;
    Ok(sources)
}

fn save_resume_store(store: &mut ResumeStore) -> Result<(), String> {
    store
        .save()
        .map_err(|error| format!("Could not save the resume positions: {error}"))
}

/// Remove one normalized source from history and the resume store together.
pub fn clear_source_with_resume(
    conn: &Connection,
    store: &mut ResumeStore,
    source: &str,
) -> Result<(), String> {
    clear_source(conn, source)?;
    clear_resume_for_removed_row(conn, store, source);
    save_resume_store(store)
}

fn clear_resume_for_removed_row(conn: &Connection, store: &mut ResumeStore, source: &str) {
    store.clear(source);
    // A migrated row can still have a plain-path resume point. Keep it if
    // a separate history row still owns that path.
    let path = crate::disk::path_in(source);
    if path != source && !has_row(conn, path) {
        store.clear(path);
    }
}

/// Remove the selected in-progress history rows and their resume entries.
pub fn clear_in_progress_with_resume(
    conn: &Connection,
    store: &mut ResumeStore,
) -> Result<usize, String> {
    let sources = clear_in_progress(conn)?;
    for source in &sources {
        clear_resume_for_removed_row(conn, store, source);
    }
    save_resume_store(store)?;
    Ok(sources.len())
}

/// Remove all history rows and every resume entry, legacy-only entries included.
#[allow(dead_code)]
pub fn clear_all_with_resume(conn: &Connection, store: &mut ResumeStore) -> Result<(), String> {
    clear_all_with_resume_active(conn, store, None)
}

/// Bulk clear with the currently playing source (if any) blocked in this
/// process too. The profile-wide generation invalidates every old session
/// across processes without persisting any deleted source name.
pub fn clear_all_with_resume_active(
    conn: &Connection,
    store: &mut ResumeStore,
    active: Option<&str>,
) -> Result<(), String> {
    clear(conn)?;
    store.clear_all();
    if let Some(path) = active {
        store.suppress_active(path);
    }
    save_resume_store(store)
}

// ---------------------------------------------------------------------------
// Queue persistence
// ---------------------------------------------------------------------------

fn queue_from_row(row: &Row<'_>) -> Result<QueueEntry, rusqlite::Error> {
    Ok(QueueEntry {
        id: row.get("id")?,
        source: row.get("source")?,
        title: row.get("title")?,
        position: row.get("position")?,
        kind: row.get::<_, Option<String>>("kind")?.unwrap_or_default(),
        duration: row.get("duration")?,
    })
}

/// Replace the whole queue with the given sources. The array order is the
/// saved order; `position` is a dense 0-based integer.
pub fn queue_replace(conn: &Connection, items: &[QueueAdd]) -> Result<Vec<QueueEntry>, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM queue", []).map_err(|e| e.to_string())?;
    for (index, item) in items.iter().enumerate() {
        if item.source.trim().is_empty() {
            continue;
        }
        tx.execute(
            "INSERT INTO queue(source, title, position, kind, duration) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![item.source.trim(), item.title, index as i64, item.kind, item.duration],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    queue_list(conn)
}

/// Read the queue in saved order.
pub fn queue_list(conn: &Connection) -> Result<Vec<QueueEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, source, title, position, kind, duration FROM queue ORDER BY position, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], queue_from_row).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Move an item from one index to another and renumber so order stays dense.
pub fn queue_reorder(conn: &Connection, from: usize, to: usize) -> Result<Vec<QueueEntry>, String> {
    let mut items = queue_list(conn)?;
    if from >= items.len() || to >= items.len() {
        return Err("Queue position is out of range.".into());
    }
    let item = items.remove(from);
    items.insert(to, item);
    let adds: Vec<QueueAdd> = items
        .into_iter()
        .map(|e| QueueAdd {
            source: e.source,
            title: e.title,
            kind: e.kind,
            duration: e.duration,
        })
        .collect();
    queue_replace(conn, &adds)
}

/// Natural comparison used for m3u imports: "episode 2" before "episode 10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let left: Vec<char> = a.chars().collect();
    let right: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if left[i].is_ascii_digit() && right[j].is_ascii_digit() {
            let (ls, rs) = (i, j);
            while i < left.len() && left[i].is_ascii_digit() { i += 1; }
            while j < right.len() && right[j].is_ascii_digit() { j += 1; }
            let l: String = left[ls..i].iter().collect();
            let r: String = right[rs..j].iter().collect();
            let lt = l.trim_start_matches('0');
            let rt = r.trim_start_matches('0');
            let cmp = lt.len().cmp(&rt.len()).then_with(|| lt.cmp(rt));
            if cmp != Ordering::Equal { return cmp; }
            continue;
        }
        let cmp = left[i].to_lowercase().cmp(right[j].to_lowercase());
        if cmp != Ordering::Equal { return cmp; }
        i += 1;
        j += 1;
    }
    left.len().cmp(&right.len())
}

/// Write the queue to an m3u/m3u8 playlist. Uses `#EXTM3U` and `#EXTINF`
/// lines so titles survive a round-trip. Extension decides UTF-8 BOM: `.m3u8`
/// is UTF-8 by definition; `.m3u` gets a BOM for legacy players.
pub fn save_playlist(conn: &Connection, path: &Path) -> Result<SaveResult, String> {
    let items = queue_list(conn)?;
    let mut text = String::from("#EXTM3U\n");
    for item in &items {
        text.push_str(&format!("#EXTINF:-1,{}\n{}\n", item.title, item.source));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create the playlist folder: {e}"))?;
    }
    let is_utf8 = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("m3u8"))
        .unwrap_or(false);
    let mut bytes = Vec::new();
    if !is_utf8 {
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(path, bytes).map_err(|e| format!("Could not write the playlist: {e}"))?;
    Ok(SaveResult {
        path: path.to_string_lossy().to_string(),
        count: items.len(),
    })
}

/// Read an m3u/m3u8 file into queue entries, preserving the file's own order.
/// Lines starting with `#` are metadata (the preceding `#EXTINF` supplies the
/// title). Blank lines are skipped.
pub fn load_playlist_text(text: &str) -> Vec<(String, String)> {
    let text = text.trim_start_matches('\u{feff}');
    let mut out: Vec<(String, String)> = Vec::new();
    let mut pending_title: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if let Some(title) = line.strip_prefix("#EXTINF:") {
            pending_title = title
                .split_once(',')
                .map(|(_, t)| t.trim().to_string())
                .filter(|t| !t.is_empty());
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let title = pending_title
            .take()
            .unwrap_or_else(|| {
                Path::new(line)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| line.to_string())
            });
        out.push((line.to_string(), title));
    }
    out
}

/// Replace the queue from a playlist file. When `natural` is true the entries
/// are sorted with `natural_cmp` before storing; otherwise file order wins.
pub fn load_playlist(conn: &Connection, path: &Path, natural: bool) -> Result<LoadResult, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read the playlist: {e}"))?;
    let mut entries = load_playlist_text(&text);
    if natural {
        entries.sort_by(|a, b| natural_cmp(&a.1, &b.1).then_with(|| natural_cmp(&a.0, &b.0)));
    }
    let adds: Vec<QueueAdd> = entries
        .into_iter()
        .map(|(source, title)| QueueAdd { source, title, ..Default::default() })
        .collect();
    let saved = queue_replace(conn, &adds)?;
    Ok(LoadResult { count: saved.len(), entries: saved })
}

// ---------------------------------------------------------------------------
// Tauri commands (registered by lib.rs — see integration snippet in report)
// ---------------------------------------------------------------------------

/// Log a failed history command. The page only sees the returned string, so
/// the log is where two windows writing at once has to be visible; the H4
/// proof reads this log for "database is locked".
fn logged<T>(name: &str, result: Result<T, String>) -> Result<T, String> {
    if let Err(error) = &result {
        crate::paths::log(&format!("history: {name} failed: {error}"));
    }
    result
}

/// Record a page progress callback only if this process's playback session
/// is not older than the source's latest clear generation.
#[allow(dead_code)]
pub fn record_for_page(
    conn: &Connection,
    store: &ResumeStore,
    record: &HistoryRecord,
) -> Result<HistoryEntry, String> {
    record_for_page_session(conn, store, record, None)
}

pub fn record_for_page_session(
    conn: &Connection,
    store: &ResumeStore,
    record: &HistoryRecord,
    session: Option<u64>,
) -> Result<HistoryEntry, String> {
    record_for_page_source(conn, store, record, session, &record.source, false)
}

fn record_for_page_source(
    conn: &Connection,
    store: &ResumeStore,
    record: &HistoryRecord,
    session: Option<u64>,
    source: &str,
    legacy_ok: bool,
) -> Result<HistoryEntry, String> {
    if !store.progress_allowed_for(source, session) {
        return Err("The progress for this item was cleared.".into());
    }
    let entry = record_on(conn, record, source, legacy_ok)?;
    recent_hidden::note_played(conn, entry.id, store.session_id(source))?;
    Ok(entry)
}

#[tauri::command]
pub fn history_record(
    record: HistoryRecord,
    session: Option<u64>,
    resume: tauri::State<'_, Mutex<ResumeStore>>,
) -> Result<HistoryEntry, String> {
    if !crate::disk::may_save(&record.source, record.position, record.duration) {
        return Err("The disk of this video is gone; its last position stays.".into());
    }
    let source = crate::disk::playing(&record.source);
    let legacy_ok = crate::disk::legacy_allowed(&record.source);
    logged(
        "history_record",
        with_locked_resume_store(&resume, |store| {
            // The progress file lock serializes this write against clears in
            // every process; the session generation and originating page
            // session reject old callbacks.
            let conn = open_default()?;
            record_for_page_source(&conn, store, &record, session, &source, legacy_ok)
        }),
    )
}

#[tauri::command]
pub fn history_recent(limit: Option<i64>) -> Result<Vec<HistoryEntry>, String> {
    logged(
        "history_recent",
        open_default().and_then(|conn| recent(&conn, limit.unwrap_or(50))),
    )
}

#[tauri::command]
pub fn history_in_progress(limit: Option<i64>) -> Result<Vec<HistoryEntry>, String> {
    logged(
        "history_in_progress",
        open_default().and_then(|conn| in_progress(&conn, limit.unwrap_or(20))),
    )
}

#[tauri::command]
pub fn history_search(query: String, limit: Option<i64>) -> Result<Vec<HistoryEntry>, String> {
    logged(
        "history_search",
        open_default().and_then(|conn| search(&conn, &query, limit.unwrap_or(50))),
    )
}

#[tauri::command]
pub fn history_resume(source: String, enabled: bool, volume: Option<String>) -> Option<f64> {
    let source = crate::disk::wanted(&source, volume.as_deref());
    match open_default() {
        Ok(conn) => resume_position(&conn, &source, enabled),
        Err(error) => {
            crate::paths::log(&format!("history: history_resume failed: {error}"));
            None
        }
    }
}

fn with_locked_resume_store<T>(
    state: &tauri::State<'_, Mutex<ResumeStore>>,
    action: impl FnOnce(&mut ResumeStore) -> Result<T, String>,
) -> Result<T, String> {
    let mut store = state
        .inner()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = store.path().to_path_buf();
    crate::file_lock::with_file_lock(&path, || action(&mut store))
}

fn playing_source(app: &tauri::AppHandle) -> Option<String> {
    app.mpv()
        .get_property("path".to_string(), "string".to_string(), "main")
        .ok()
        .and_then(|value| value.as_str().map(|text| text.to_string()))
        .filter(|text| !text.is_empty())
}

#[tauri::command]
pub fn history_clear(
    app: tauri::AppHandle,
    state: tauri::State<'_, Mutex<ResumeStore>>,
) -> Result<(), String> {
    logged(
        "history_clear",
        (|| {
            let active = playing_source(&app).map(|path| crate::disk::playing(&path));
            with_locked_resume_store(&state, |store| {
                let conn = open_default()?;
                clear_all_with_resume_active(&conn, store, active.as_deref())
            })
        })(),
    )
}

#[tauri::command]
pub fn history_clear_one(
    source: String,
    volume: Option<String>,
    state: tauri::State<'_, Mutex<ResumeStore>>,
) -> Result<(), String> {
    // Without a disk it is the file that plays now ("Start over").
    let source = match &volume {
        Some(volume) => crate::disk::source_on(&source, Some(volume)),
        None => crate::disk::playing(&source),
    };
    logged(
        "history_clear_one",
        (|| {
            with_locked_resume_store(&state, |store| {
                let conn = open_default()?;
                clear_source_with_resume(&conn, store, &source)
            })
        })(),
    )
}

#[tauri::command]
pub fn history_remove_recent(
    id: i64,
    state: tauri::State<'_, Mutex<ResumeStore>>,
) -> Result<(), String> {
    logged(
        "history_remove_recent",
        // The lock keeps a progress write of another window out of this step.
        with_locked_resume_store(&state, |store| remove_recent(&open_default()?, store, id)),
    )
}

#[tauri::command]
pub fn history_clear_in_progress(
    state: tauri::State<'_, Mutex<ResumeStore>>,
) -> Result<usize, String> {
    logged(
        "history_clear_in_progress",
        (|| {
            with_locked_resume_store(&state, |store| {
                let conn = open_default()?;
                clear_in_progress_with_resume(&conn, store)
            })
        })(),
    )
}

#[tauri::command]
pub fn queue_get() -> Result<Vec<QueueEntry>, String> {
    logged("queue_get", open_default().and_then(|conn| queue_list(&conn)))
}

#[tauri::command]
pub fn queue_set(items: Vec<QueueAdd>) -> Result<Vec<QueueEntry>, String> {
    logged(
        "queue_set",
        open_default().and_then(|conn| queue_replace(&conn, &items)),
    )
}

#[tauri::command]
pub fn queue_reorder_cmd(from: usize, to: usize) -> Result<Vec<QueueEntry>, String> {
    logged(
        "queue_reorder_cmd",
        open_default().and_then(|conn| queue_reorder(&conn, from, to)),
    )
}

#[tauri::command]
pub fn queue_save(path: String) -> Result<SaveResult, String> {
    logged(
        "queue_save",
        open_default().and_then(|conn| {
            checked_playlist_path(&path)?;
            save_playlist(&conn, Path::new(&path))
        }),
    )
}

#[tauri::command]
pub fn queue_load(path: String, natural: bool) -> Result<LoadResult, String> {
    logged(
        "queue_load",
        open_default().and_then(|conn| {
            checked_playlist_path(&path)?;
            load_playlist(&conn, Path::new(&path), natural)
        }),
    )
}

/// S2: a queue may only be written to or read from an `.m3u`/`.m3u8` file.
/// A playlist saved as `x.bat` into a startup folder would run at sign-in.
/// H5.2: a colon after the drive part is refused too. `x.bat:.m3u` is an NTFS
/// stream name on `x.bat`, and `Path::extension` still read `.m3u`; the page
/// could create an empty file of any name, the guard's marker included. Only a
/// drive colon (`C:\...`) may appear.
pub fn checked_playlist_path(path: &str) -> Result<(), String> {
    let text = path.trim();
    if text.is_empty() {
        return Err("No playlist file was given.".into());
    }
    let bytes = text.as_bytes();
    if bytes
        .iter()
        .enumerate()
        .any(|(index, byte)| *byte == b':' && !(index == 1 && bytes[0].is_ascii_alphabetic()))
    {
        return Err("A queue path may not hold a colon after the drive part.".into());
    }
    let extension = Path::new(text)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    if matches!(extension.as_deref(), Some("m3u") | Some("m3u8")) {
        Ok(())
    } else {
        Err("A queue is only saved to or read from a .m3u or .m3u8 file.".into())
    }
}

/// F3.5: the subtitles downloaded for one video, so they load again with it.
pub fn remember_subtitle(video: &str, path: &str, language: &str) -> Result<(), String> {
    let conn = open_default()?;
    init_schema(&conn)?;
    conn.execute(
        "INSERT INTO subs(source_key, video, path, language) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(source_key) DO UPDATE SET path = excluded.path, language = excluded.language",
        rusqlite::params![path.to_ascii_lowercase(), video, path, language],
    )
    .map_err(|e| format!("Could not remember the subtitle: {e}"))?;
    Ok(())
}

/// F3.5: the downloaded subtitles of one video, oldest first.
pub fn subtitles_for(video: &str) -> Vec<(String, String)> {
    let Ok(conn) = open_default() else {
        return Vec::new();
    };
    let _ = init_schema(&conn);
    let mut statement = match conn.prepare("SELECT path, language FROM subs WHERE video = ?1 ORDER BY id")
    {
        Ok(statement) => statement,
        Err(_) => return Vec::new(),
    };
    let rows = statement.query_map([video], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    });
    match rows {
        Ok(rows) => rows.flatten().collect(),
        Err(_) => Vec::new(),
    }
}

/// F3.5: the downloaded subtitles of one video, as the page sees them.
#[tauri::command]
pub async fn subs_for_video(video: String) -> Result<serde_json::Value, String> {
    let list: Vec<serde_json::Value> = subtitles_for(&video)
        .into_iter()
        .map(|(path, language)| serde_json::json!({ "path": path, "language": language }))
        .collect();
    Ok(serde_json::json!({ "subtitles": list }))
}

// ---------------------------------------------------------------------------
// G4: the video library's table
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRow {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub kind: String,
    pub year: Option<i64>,
    pub tmdb_id: Option<i64>,
    /// The poster's file name in the data folder's posters directory.
    pub poster: String,
    pub size: i64,
    pub file_time: i64,
    pub added: i64,
    /// Watched status from play history: true once the file was played to
    /// its last `END_FRACTION` (the same end rule as resume and the
    /// Continue watching row).
    pub watched: bool,
    /// Fraction watched (0..=1) from play history; 0 when never played.
    pub progress: f64,
}

/// The watched status of one history position: `(watched, progress)`.
fn watch_state(position: Option<f64>, duration: Option<f64>) -> (bool, f64) {
    let (Some(position), Some(duration)) = (position, duration) else {
        return (false, 0.0);
    };
    if duration <= 0.0 || position <= 0.0 || !position.is_finite() || !duration.is_finite() {
        return (false, 0.0);
    }
    let fraction = (position / duration).clamp(0.0, 1.0);
    (fraction >= 1.0 - END_FRACTION, fraction)
}

fn library_from_row(row: &Row<'_>) -> Result<LibraryRow, rusqlite::Error> {
    // List queries join the history table under the `hist_*` aliases; a
    // plain by-id lookup has no such columns and simply reports unwatched.
    let (watched, progress) = watch_state(
        row.get("hist_position").unwrap_or(None),
        row.get("hist_duration").unwrap_or(None),
    );
    Ok(LibraryRow {
        id: row.get("id")?,
        path: row.get("path")?,
        title: row.get("title")?,
        kind: row.get("kind")?,
        year: row.get("year")?,
        tmdb_id: row.get("tmdb_id")?,
        poster: row.get("poster")?,
        size: row.get("size")?,
        file_time: row.get("file_time")?,
        added: row.get("added")?,
        watched,
        progress,
    })
}

/// G4.2: one file enters the table, or its row is brought up to date.
///
/// Review #11: a row that already carries a confirmed TMDB match keeps its
/// corrected title, year, kind and poster while the file itself is
/// unchanged (same size and same file time), so a rescan never overwrites
/// a manual correction with the filename-derived values. A file whose
/// size or file time moved counts as replaced under the same name: its
/// match is cleared and the parsed values return, ready to be matched
/// again.
pub fn library_upsert(
    conn: &Connection,
    path: &str,
    title: &str,
    kind: &str,
    year: Option<i64>,
    size: u64,
    file_time: i64,
) -> Result<i64, String> {
    // One file has one row. A folder tracked again in another spelling
    // (`c:\films`) gives the row its new path instead of a second row that
    // has lost the match.
    let key = source_key(path);
    conn.execute(
        "UPDATE library SET path = ?1
         WHERE id = (SELECT id FROM library WHERE source_key = ?2 LIMIT 1)
           AND NOT EXISTS (SELECT 1 FROM library WHERE path = ?1)",
        params![path, key],
    )
    .map_err(|error| format!("Could not write the library: {error}"))?;
    // `unchanged` is true only for a matched row describing the very same
    // file contents (size and write time both equal).
    // `source_key` is the Rust `source_key` normalisation — the exact key
    // history rows carry — persisted so `library_rows` joins on equality
    // instead of SQLite `lower()`, which folds ASCII only and so missed
    // paths with uppercase non-ASCII letters.
    conn.execute(
        "INSERT INTO library(path, source_key, title, kind, year, size, file_time, added)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(path) DO UPDATE SET
             source_key = excluded.source_key,
             title = CASE WHEN library.tmdb_id IS NOT NULL
                               AND library.size = excluded.size
                               AND library.file_time = excluded.file_time
                          THEN library.title ELSE excluded.title END,
             kind = CASE WHEN library.tmdb_id IS NOT NULL
                               AND library.size = excluded.size
                               AND library.file_time = excluded.file_time
                         THEN library.kind ELSE excluded.kind END,
             year = CASE WHEN library.tmdb_id IS NOT NULL
                               AND library.size = excluded.size
                               AND library.file_time = excluded.file_time
                         THEN library.year ELSE excluded.year END,
             tmdb_id = CASE WHEN library.tmdb_id IS NULL
                                 OR library.size = excluded.size
                                   AND library.file_time = excluded.file_time
                            THEN library.tmdb_id ELSE NULL END,
             poster = CASE WHEN library.tmdb_id IS NULL
                                OR library.size = excluded.size
                                  AND library.file_time = excluded.file_time
                           THEN library.poster ELSE '' END,
             tmdb_fetched_at = CASE WHEN library.tmdb_id IS NULL
                                         OR library.size = excluded.size
                                           AND library.file_time = excluded.file_time
                                    THEN library.tmdb_fetched_at ELSE 0 END,
             size = excluded.size,
             file_time = excluded.file_time",
        params![
            path,
            key,
            title,
            kind,
            year,
            size as i64,
            file_time,
            now()
        ],
    )
    .map_err(|error| format!("Could not write the library: {error}"))?;
    restore_saved_match(conn, path, &key)?;
    let id: i64 = conn
        .query_row("SELECT id FROM library WHERE path = ?1", [path], |row| row.get(0))
        .map_err(|error| format!("Could not read the library row back: {error}"))?;
    Ok(id)
}

/// Give a row the match it had before its folder was untracked, under the rule
/// of `library_upsert`: only while size and file time are the same. The saved
/// copy is used up either way.
fn restore_saved_match(conn: &Connection, path: &str, key: &str) -> Result<(), String> {
    let text = |error: rusqlite::Error| format!("Could not restore the match: {error}");
    conn.execute(
        "UPDATE library SET title = saved.title, kind = saved.kind, year = saved.year,
             tmdb_id = saved.tmdb_id, poster = saved.poster,
             tmdb_fetched_at = saved.tmdb_fetched_at
         FROM library_saved_match AS saved
         WHERE library.path = ?1 AND saved.source_key = ?2 AND library.tmdb_id IS NULL
           AND library.size = saved.size AND library.file_time = saved.file_time",
        params![path, key],
    )
    .map_err(text)?;
    conn.execute("DELETE FROM library_saved_match WHERE source_key = ?1", params![key])
        .map_err(text)?;
    Ok(())
}

/// The TMDB cache limit of the terms of use: a match older than this is asked
/// again at the next scan.
pub const TMDB_REFRESH_MS: i64 = 180 * 24 * 60 * 60 * 1000;

/// G4.2: a row that is already matched is not asked about again — unless its
/// match is older than the cache limit.
pub fn library_needing_match(
    conn: &Connection,
    limit: i64,
    refresh_before: i64,
) -> Result<Vec<(i64, String, String)>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, title, kind FROM library
             WHERE kind != 'other'
               AND (tmdb_id IS NULL OR (tmdb_fetched_at > 0 AND tmdb_fetched_at < ?2))
             ORDER BY id LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![limit.max(1), refresh_before], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|error| error.to_string())?;
    Ok(rows.flatten().collect())
}

pub fn library_set_match(
    conn: &Connection,
    id: i64,
    tmdb_id: i64,
    poster: &str,
    title: Option<&str>,
    year: Option<i64>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE library SET tmdb_id = ?2, poster = ?3, tmdb_fetched_at = ?4,
             title = COALESCE(?5, title), year = COALESCE(?6, year)
         WHERE id = ?1",
        params![id, tmdb_id, poster, now(), title, year],
    )
    .map_err(|error| format!("Could not record the match: {error}"))?;
    Ok(())
}

/// Refill `library.source_key` for rows that carry an empty one. The key is
/// computed by the Rust `source_key` — the same normalisation history rows
/// use — because SQL cannot reproduce it (`lower()` is ASCII-only, and
/// Rust's full Unicode case folding maps e.g. `İ` to `i` + combining dot).
/// Rows are updated inside one `BEGIN IMMEDIATE` transaction; two processes
/// backfilling at once serialise on the write lock and compute the same
/// keys, so the result is identical either way.
pub fn backfill_library_source_keys(conn: &Connection) -> Result<usize, String> {
    let has_column: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('library') WHERE name = 'source_key'",
            [],
            |row| row.get(0),
        )
        .map_err(|e| format!("Could not read the library columns: {e}"))?;
    if has_column == 0 {
        return Ok(0);
    }
    let rows: Vec<(i64, String)> = {
        let mut statement = conn
            .prepare("SELECT id, path FROM library WHERE source_key = ''")
            .map_err(|e| e.to_string())?;
        let found = statement
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        found.flatten().collect()
    };
    if rows.is_empty() {
        return Ok(0);
    }
    with_immediate_transaction(conn, |c| {
        let mut done = 0usize;
        for (id, path) in &rows {
            let key = source_key(path);
            if key.is_empty() {
                continue;
            }
            c.execute(
                "UPDATE library SET source_key = ?1 WHERE id = ?2",
                params![key, id],
            )
            .map_err(|e| e.to_string())?;
            done += 1;
        }
        Ok(done)
    })
}

// ---------------------------------------------------------------------------
// Cross-process library scan fencing
// ---------------------------------------------------------------------------
//
// Two gooseplayer.exe processes share this database ("open in new window"
// spawns a second full process), and each keeps its own in-memory settings
// and generation counter — an in-process counter can never stop the *other*
// process's scan. The fence therefore lives in `schema_meta`, shared
// storage every process reads and writes through SQLite:
//
//   * `library_source_revision` — bumped (in the same transaction that
//     prunes the removed rows) whenever the source list changes.
//   * `library_scan_sequence` — a monotonic counter; a scan takes the next
//     value as its epoch when it starts.
//   * `library_scan_committed_epoch` — the newest epoch whose scan has
//     committed.
//
// A scan enumerates files with no database lock held, then commits through
// `library_commit_scan`: one `BEGIN IMMEDIATE` transaction that re-reads
// the revision and the committed epoch, refuses to write when the revision
// moved (a source was added/removed mid-scan) or a newer scan already
// committed, and otherwise applies every upsert, the prune, and the epoch
// stamp atomically. `BEGIN IMMEDIATE` takes the write lock up front, so a
// source removal (bump + prune, also one immediate transaction) serialises
// strictly before or after the commit: commit-first means the removal's
// prune deletes the stale rows; removal-first means the scan sees the new
// revision and writes nothing. The epoch check gives the same guarantee
// between two scans of an unchanged source list, so an older enumeration
// can never prune rows a newer scan inserted.

const LIBRARY_SOURCE_REVISION_KEY: &str = "library_source_revision";
const LIBRARY_SCAN_SEQUENCE_KEY: &str = "library_scan_sequence";
const LIBRARY_SCAN_COMMITTED_KEY: &str = "library_scan_committed_epoch";

fn meta_value(conn: &Connection, key: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT value FROM schema_meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
    .map(|value| value.unwrap_or(0))
}

fn meta_set(conn: &Connection, key: &str, value: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO schema_meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Increment a `schema_meta` counter in a single statement (atomic on its
/// own) and return the new value.
fn meta_bump(conn: &Connection, key: &str) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO schema_meta(key, value) VALUES(?1, 1)
         ON CONFLICT(key) DO UPDATE SET value = value + 1",
        params![key],
    )
    .map_err(|e| e.to_string())?;
    meta_value(conn, key)
}

/// Run `body` inside one `BEGIN IMMEDIATE` transaction: the write lock is
/// taken before the first read inside, so the reads and writes are one
/// atomic unit against every other connection and process (`busy_timeout`
/// makes the contender wait instead of failing). Any error rolls back.
fn with_immediate_transaction<T>(
    conn: &Connection,
    body: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<T, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Could not begin the library transaction: {e}"))?;
    match body(conn) {
        Ok(value) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Could not commit the library transaction: {e}"))?;
            Ok(value)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

/// The persisted library source revision: 0 before the first change, then
/// one more per source add/remove in any process.
pub fn library_source_revision(conn: &Connection) -> Result<i64, String> {
    meta_value(conn, LIBRARY_SOURCE_REVISION_KEY)
}

/// Record a source-list change (a source was added) in shared storage.
/// Returns the new revision. Pair with saving the source list first: a
/// scan pairs the saved list with this revision, and any scan that started
/// earlier sees the mismatch at commit and retries.
pub fn library_bump_source_revision(conn: &Connection) -> Result<i64, String> {
    meta_bump(conn, LIBRARY_SOURCE_REVISION_KEY)
}

/// Start a scan: atomically take the next scan epoch and read the current
/// source revision. The caller pairs the revision with the source list it
/// loads next (and re-checks the revision after loading); freeing the lock
/// straight away is the point — enumeration happens unlocked, and the
/// commit re-validates under `BEGIN IMMEDIATE`.
pub fn library_allocate_scan(conn: &Connection) -> Result<(i64, i64), String> {
    with_immediate_transaction(conn, |c| {
        let epoch = meta_bump(c, LIBRARY_SCAN_SEQUENCE_KEY)?;
        let revision = meta_value(c, LIBRARY_SOURCE_REVISION_KEY)?;
        Ok((epoch, revision))
    })
}

/// One file a scan commit writes. Mirrors the scanned fields the library
/// table stores, so the commit needs no knowledge of the scanner.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryScanFile {
    pub path: String,
    pub title: String,
    pub kind: String,
    pub year: Option<i64>,
    pub size: u64,
    pub file_time: i64,
}

/// Commit one finished enumeration atomically: validate, upsert every
/// file, prune (on a complete pass), and stamp the committed epoch — all
/// in one `BEGIN IMMEDIATE` transaction. Returns the pruned count, or
/// `None` when the scan is stale: the source revision moved since the scan
/// allocated (a source was added/removed in this or another process), an
/// unallocated epoch was handed in, or a newer scan already committed. A
/// stale scan writes nothing at all, so it can neither re-insert rows for
/// a removed source nor prune rows a newer scan inserted; the caller
/// retries with a fresh epoch, revision and source list.
#[cfg(test)]
pub fn library_commit_scan(
    conn: &Connection,
    epoch: i64,
    source_revision: i64,
    files: &[LibraryScanFile],
    complete: bool,
) -> Result<Option<usize>, String> {
    commit_scan(conn, epoch, source_revision, files, |c, keep| {
        if complete { library_prune_inner(c, keep) } else { Ok(0) }
    })
}

/// `library_commit_scan` for a scan of several folders, where some may not have
/// been readable. `read` holds the folders that were read to the end, `unread`
/// the others. A missing file leaves the table only when a folder in `read`
/// holds it and none in `unread` does, so an unplugged drive keeps its rows and
/// the other folders stay up to date. `None` instead of the two lists prunes
/// nothing: the folders changed during the scan.
pub fn library_commit_folder_scan(
    conn: &Connection,
    epoch: i64,
    source_revision: i64,
    files: &[LibraryScanFile],
    folders: Option<(&[String], &[String])>,
) -> Result<Option<usize>, String> {
    commit_scan(conn, epoch, source_revision, files, |c, keep| {
        let Some((read, unread)) = folders else {
            return Ok(0);
        };
        // First, so that rows of a folder untracked meanwhile keep their match.
        let untracked = library_prune_uncovered_inner(c, &[read, unread].concat())?;
        let (read, unread) = (folder_roots(read), folder_roots(unread));
        let gone: Vec<i64> = library_paths_by_id(c)?
            .into_iter()
            .filter(|(_, path)| {
                !keep.contains(path) && covered_by(path, &read) && !covered_by(path, &unread)
            })
            .map(|(id, _)| id)
            .collect();
        for id in &gone {
            c.execute("DELETE FROM library WHERE id = ?1", params![id])
                .map_err(|error| error.to_string())?;
        }
        Ok(untracked + gone.len())
    })
}

fn commit_scan(
    conn: &Connection,
    epoch: i64,
    source_revision: i64,
    files: &[LibraryScanFile],
    prune: impl FnOnce(&Connection, &std::collections::HashSet<String>) -> Result<usize, String>,
) -> Result<Option<usize>, String> {
    with_immediate_transaction(conn, |c| {
        if meta_value(c, LIBRARY_SOURCE_REVISION_KEY)? != source_revision
            || epoch <= 0
            || epoch > meta_value(c, LIBRARY_SCAN_SEQUENCE_KEY)?
            || epoch <= meta_value(c, LIBRARY_SCAN_COMMITTED_KEY)?
        {
            return Ok(None);
        }
        let mut keep = std::collections::HashSet::new();
        for file in files {
            library_upsert(
                c,
                &file.path,
                &file.title,
                &file.kind,
                file.year,
                file.size,
                file.file_time,
            )?;
            keep.insert(file.path.clone());
        }
        let removed = prune(c, &keep)?;
        meta_set(c, LIBRARY_SCAN_COMMITTED_KEY, epoch)?;
        Ok(Some(removed))
    })
}

/// A source was removed in some process: bump the shared source revision
/// and delete every row no remaining source covers, in one transaction.
/// Serialised against scan commits by `BEGIN IMMEDIATE` — a scan that
/// committed just before is pruned here; a scan committing just after
/// sees the new revision and writes nothing. Returns the rows deleted.
pub fn library_source_removed(
    conn: &Connection,
    remaining_sources: &[String],
) -> Result<usize, String> {
    with_immediate_transaction(conn, |c| {
        meta_bump(c, LIBRARY_SOURCE_REVISION_KEY)?;
        library_prune_uncovered_inner(c, remaining_sources)
    })
}

/// Prune uncovered rows only if the source revision is still the one the
/// caller paired with `sources`. Used by the empty-sources scan path,
/// where there is no enumeration to fence. Returns false (and writes
/// nothing) when the revision moved.
pub fn library_prune_uncovered_at_revision(
    conn: &Connection,
    sources: &[String],
    source_revision: i64,
) -> Result<bool, String> {
    with_immediate_transaction(conn, |c| {
        if meta_value(c, LIBRARY_SOURCE_REVISION_KEY)? != source_revision {
            return Ok(false);
        }
        library_prune_uncovered_inner(c, sources)?;
        Ok(true)
    })
}

pub fn library_get(conn: &Connection, id: i64) -> Option<LibraryRow> {
    conn.query_row(
        "SELECT id, path, title, kind, year, tmdb_id, poster, size, file_time, added
         FROM library WHERE id = ?1",
        params![id],
        library_from_row,
    )
    .ok()
}

/// G4.7: one page of the grid, sorted, with a search over the local table.
pub fn library_rows(
    conn: &Connection,
    query: &str,
    sort: &str,
    limit: i64,
    offset: i64,
) -> Result<(Vec<LibraryRow>, i64), String> {
    let pattern = like_contains_pattern(query);
    let order = match sort {
        "year" => "library.year IS NULL, library.year DESC, library.title COLLATE NOCASE",
        "added" => "library.added DESC, library.title COLLATE NOCASE",
        _ => "library.title COLLATE NOCASE",
    };
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM library WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE",
            params![pattern],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let mut statement = conn
        .prepare(&format!(
            "SELECT library.id, library.path, library.title, library.kind, library.year,
                    library.tmdb_id, library.poster, library.size, library.file_time,
                    library.added, hist.position AS hist_position, hist.duration AS hist_duration
             FROM library
             LEFT JOIN history hist
               ON hist.source_key = library.source_key
             WHERE library.title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY {order} LIMIT ?2 OFFSET ?3"
        ))
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![pattern, limit.max(1), offset.max(0)], library_from_row)
        .map_err(|error| error.to_string())?;
    Ok((rows.flatten().collect(), total))
}

/// `library_rows`, with the watched state of the disk each file is tracked on.
/// `disk_of` names it; without a name the disk played last counts.
pub fn library_rows_on(
    conn: &Connection,
    query: &str,
    sort: &str,
    limit: i64,
    offset: i64,
    disk_of: impl Fn(&str) -> Option<String>,
) -> Result<(Vec<LibraryRow>, i64), String> {
    let (mut rows, total) = library_rows(conn, query, sort, limit, offset)?;
    for row in &mut rows {
        let point = match disk_of(&row.path) {
            Some(disk) => {
                get_by_key(conn, &source_key(&crate::disk::source_on(&row.path, Some(&disk))))
                    .map(|entry| (entry.position, entry.duration))
            }
            None => {
                let (from, to) = crate::disk::key_range(&row.path);
                conn.query_row(
                    "SELECT position, duration FROM history
                     WHERE source_key = ?1 OR (source_key >= ?2 AND source_key < ?3)
                     ORDER BY updated DESC LIMIT 1",
                    params![source_key(&row.path), from, to],
                    |found| Ok((found.get(0)?, found.get(1)?)),
                )
                .optional()
                .map_err(|error| error.to_string())?
            }
        };
        // Else the row of the plain path, from an older version, stands.
        if let Some((position, duration)) = point {
            (row.watched, row.progress) = watch_state(Some(position), Some(duration));
        }
    }
    Ok((rows, total))
}

/// Normalise a Windows path for component-wise comparison: forward
/// slashes become backslashes, trailing separators go, case folds.
fn normalized_windows_path(path: &str) -> String {
    path.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Review #13: delete every library row that no remaining source covers.
/// A row is covered when its path is one of the sources or sits under one
/// (`D:\Films\Series\…` under `D:\Films`), compared by whole path
/// components so `D:\Films2` never counts as covered by `D:\Films`. With
/// no sources left every row goes. Only library rows are deleted; media
/// files, subtitles and playback history are untouched. A match is kept in
/// `library_saved_match` for when the folder is tracked again.
pub fn library_prune_uncovered(conn: &Connection, sources: &[String]) -> Result<usize, String> {
    with_immediate_transaction(conn, |c| library_prune_uncovered_inner(c, sources))
}

/// The uncovered-row deletion itself, for callers that already hold the
/// write lock inside a larger transaction (a scan commit, a source
/// removal). The row scan and the deletes are one unit to every other
/// process.
pub(crate) fn folder_roots(sources: &[String]) -> Vec<String> {
    sources
        .iter()
        .map(|source| normalized_windows_path(source))
        .filter(|source| !source.is_empty())
        .collect()
}

pub(crate) fn covered_by(path: &str, roots: &[String]) -> bool {
    let candidate = normalized_windows_path(path);
    roots.iter().any(|root| {
        candidate == *root
            || candidate
                .strip_prefix(root.as_str())
                .is_some_and(|rest| rest.starts_with('\\'))
    })
}

fn library_paths_by_id(conn: &Connection) -> Result<Vec<(i64, String)>, String> {
    let mut statement = conn
        .prepare("SELECT id, path FROM library")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|error| error.to_string())
}

/// Whether a folder still looks like the one the library has entries for: it has
/// none, or at least one of its files is there with the same path and size. For
/// folders tracked before 0.8.2, whose disk was never recorded.
pub fn library_recognises<'a>(
    conn: &Connection,
    source: &str,
    files: impl Iterator<Item = (&'a str, u64)>,
) -> Result<bool, String> {
    let roots = folder_roots(&[source.to_string()]);
    let mut statement = conn
        .prepare("SELECT path, size FROM library")
        .map_err(|error| error.to_string())?;
    let known: std::collections::HashSet<(String, i64)> = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|(path, _)| covered_by(path, &roots))
        .map(|(path, size)| (source_key(&path), size))
        .collect();
    Ok(known.is_empty()
        || files.into_iter().any(|(path, size)| known.contains(&(source_key(path), size as i64))))
}

fn library_prune_uncovered_inner(
    conn: &Connection,
    sources: &[String],
) -> Result<usize, String> {
    let roots = folder_roots(sources);
    let mut gone = library_paths_by_id(conn)?;
    gone.retain(|(_, path)| !covered_by(path, &roots));
    for (id, path) in &gone {
        conn.execute(
            "INSERT OR REPLACE INTO library_saved_match
                 (source_key, title, kind, year, tmdb_id, poster, size, file_time, tmdb_fetched_at)
             SELECT ?2, title, kind, year, tmdb_id, poster, size, file_time, tmdb_fetched_at
             FROM library WHERE id = ?1 AND tmdb_id IS NOT NULL",
            params![id, source_key(path)],
        )
        .map_err(|error| format!("Could not keep the match: {error}"))?;
        conn.execute("DELETE FROM library WHERE id = ?1", params![id])
            .map_err(|error| error.to_string())?;
    }
    Ok(gone.len())
}

/// G4.2 (inner form): delete rows outside `keep`. Scan commits call this
/// inside their own immediate transaction; the standalone `library_prune`
/// below goes through the freshness-checked prune instead.
#[cfg(test)]
fn library_prune_inner(
    conn: &Connection,
    keep: &std::collections::HashSet<String>,
) -> Result<usize, String> {
    let mut gone: Vec<i64> = Vec::new();
    {
        let mut statement = conn
            .prepare("SELECT id, path FROM library")
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
            .map_err(|error| error.to_string())?;
        for row in rows.flatten() {
            if !keep.contains(&row.1) {
                gone.push(row.0);
            }
        }
    }
    for id in &gone {
        conn.execute("DELETE FROM library WHERE id = ?1", params![id])
            .map_err(|error| error.to_string())?;
    }
    Ok(gone.len())
}

#[derive(Clone)]
struct PrunedLibraryRow {
    id: i64,
    path: String,
    title: String,
    kind: String,
    year: Option<i64>,
    tmdb_id: Option<i64>,
    poster: String,
    size: i64,
    file_time: i64,
    added: i64,
    tmdb_fetched_at: i64,
}

/// G4.2: a file that is gone at the next scan leaves the table. The prune is
/// reversible and revalidates the scan freshness before commit and again after
/// commit; if the folders or sources changed, every removed row is restored
/// with its original ID, match and poster and the caller gets `fresh = false`.
pub fn library_prune_checked(
    conn: &Connection,
    keep: &std::collections::HashSet<String>,
    mut still_fresh: impl FnMut() -> bool,
) -> Result<(usize, bool), String> {
    let tx = conn.unchecked_transaction().map_err(|error| error.to_string())?;
    let gone: Vec<PrunedLibraryRow> = {
        let mut statement = tx
            .prepare(
                "SELECT id, path, title, kind, year, tmdb_id, poster, size, file_time, added, tmdb_fetched_at
                 FROM library",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok(PrunedLibraryRow {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    title: row.get(2)?,
                    kind: row.get(3)?,
                    year: row.get(4)?,
                    tmdb_id: row.get(5)?,
                    poster: row.get(6)?,
                    size: row.get(7)?,
                    file_time: row.get(8)?,
                    added: row.get(9)?,
                    tmdb_fetched_at: row.get(10)?,
                })
            })
            .map_err(|error| error.to_string())?;
        let mut listed = Vec::new();
        for row in rows {
            let row = row.map_err(|error| error.to_string())?;
            if !keep.contains(&row.path) {
                listed.push(row);
            }
        }
        listed
    };
    if gone.is_empty() {
        let fresh = still_fresh();
        drop(tx);
        return Ok((0, fresh));
    }
    if !still_fresh() {
        tx.rollback().map_err(|error| error.to_string())?;
        return Ok((0, false));
    }
    for row in &gone {
        tx.execute("DELETE FROM library WHERE id = ?1", params![row.id])
            .map_err(|error| error.to_string())?;
    }
    if !still_fresh() {
        tx.rollback().map_err(|error| error.to_string())?;
        return Ok((0, false));
    }
    tx.commit().map_err(|error| error.to_string())?;
    if !still_fresh() {
        // The folders/sources changed just after commit; put every deleted
        // row back exactly as it was (same ID, TMDB match and poster).
        let restore = conn.unchecked_transaction().map_err(|error| error.to_string())?;
        for row in &gone {
            restore
                .execute(
                    "INSERT OR REPLACE INTO library
                     (id, path, title, kind, year, tmdb_id, poster, size, file_time, added, tmdb_fetched_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        row.id,
                        row.path,
                        row.title,
                        row.kind,
                        row.year,
                        row.tmdb_id,
                        row.poster,
                        row.size,
                        row.file_time,
                        row.added,
                        row.tmdb_fetched_at
                    ],
                )
                .map_err(|error| error.to_string())?;
        }
        restore.commit().map_err(|error| error.to_string())?;
        return Ok((0, false));
    }
    Ok((gone.len(), true))
}

/// G4.2: a file that is gone at the next scan leaves the table.
#[allow(dead_code)]
pub fn library_prune(conn: &Connection, keep: &std::collections::HashSet<String>) -> Result<usize, String> {
    library_prune_checked(conn, keep, || true).map(|(removed, _)| removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// H3.2: a version-1 database, made from the old table texts, keeps every
    /// row when `init_schema` brings it to version 2 and gains the library table.
    #[test]
    fn a_version_one_database_migrates_and_keeps_its_rows() {
        let dir = std::env::temp_dir().join(format!(
            "goose-history-migrate-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.sqlite3");
        {
            // Exactly the v1 table texts, written by hand: no library table.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_key TEXT NOT NULL UNIQUE,
                    source TEXT NOT NULL,
                    title TEXT NOT NULL,
                    kind TEXT NOT NULL DEFAULT 'file',
                    position REAL NOT NULL DEFAULT 0,
                    duration REAL NOT NULL DEFAULT 0,
                    updated INTEGER NOT NULL
                );
                CREATE INDEX idx_history_updated ON history(updated DESC);
                CREATE TABLE queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source TEXT NOT NULL,
                    title TEXT NOT NULL,
                    position INTEGER NOT NULL
                );
                CREATE INDEX idx_queue_position ON queue(position);
                CREATE TABLE schema_meta (
                    key TEXT PRIMARY KEY,
                    value INTEGER NOT NULL
                );
                CREATE TABLE subs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_key TEXT NOT NULL UNIQUE,
                    video TEXT NOT NULL,
                    path TEXT NOT NULL,
                    language TEXT NOT NULL DEFAULT ''
                );
                CREATE INDEX idx_subs_video ON subs(video);
                INSERT INTO schema_meta(key, value) VALUES('version', 1);
                INSERT INTO history(source_key, source, title, kind, position, duration, updated)
                    VALUES('c:\\clips\\a.mkv', 'C:\\Clips\\a.mkv', 'A clip', 'file', 42.5, 100.0, 111);
                INSERT INTO queue(source, title, position)
                    VALUES('C:\\Clips\\a.mkv', 'A clip', 0);
                INSERT INTO subs(source_key, video, path, language)
                    VALUES('c:\\clips\\a.mkv', 'C:\\Clips\\a.mkv', 'C:\\Subs\\a.srt', 'en');",
            )
            .unwrap();
        }
        // Opening runs init_schema, which must migrate 1 -> 2.
        let conn = open(&path).unwrap();
        let version: i32 = conn
            .query_row("SELECT value FROM schema_meta WHERE key = 'version'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION, "the schema version is bumped");
        assert_eq!(version, 5, "the version is bumped to the reconciled schema (library source key + queue playback info)");
        let title: String = conn
            .query_row("SELECT title FROM history WHERE source_key = ?1", ["c:\\clips\\a.mkv"], |row| row.get(0))
            .unwrap();
        assert_eq!(title, "A clip", "the old history row survives");
        let queue: i64 = conn.query_row("SELECT COUNT(*) FROM queue", [], |row| row.get(0)).unwrap();
        assert_eq!(queue, 1, "the old queue row survives");
        let subs: i64 = conn.query_row("SELECT COUNT(*) FROM subs", [], |row| row.get(0)).unwrap();
        assert_eq!(subs, 1, "the old subtitle row survives");
        let columns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('library')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(columns, 12, "the library table exists with its twelve columns");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_conn() -> (Connection, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "goose-history-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("history.sqlite3");
        let conn = open(&path).unwrap();
        (conn, dir)
    }

    fn rec(source: &str, title: &str, position: f64, duration: f64) -> HistoryRecord {
        HistoryRecord {
            source: source.into(),
            title: title.into(),
            kind: "file".into(),
            position,
            duration,
        }
    }

    #[test]
    fn upsert_replaces_position_and_timestamp() {
        let (conn, dir) = temp_conn();
        let first = record(&conn, &rec(r"C:\Media\Film.mkv", "Film", 10.0, 100.0)).unwrap();
        assert_eq!(first.position, 10.0);
        let second = record(
            &conn,
            &rec("c:/media/FILM.mkv", "Film renamed", 42.0, 100.0),
        )
        .unwrap();
        assert_eq!(second.id, first.id, "upsert must not create a second row");
        assert_eq!(second.position, 42.0);
        assert_eq!(second.title, "Film renamed");
        assert_eq!(recent(&conn, 10).unwrap().len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn resume_position_returns_saved_point_and_skips_finished() {
        let (conn, dir) = temp_conn();
        record(&conn, &rec("episode.mkv", "Episode", 42.0, 100.0)).unwrap();
        assert_eq!(resume_position(&conn, "episode.mkv", true), Some(42.0));
        assert_eq!(resume_position(&conn, "EPISODE.MKV", true), Some(42.0));
        assert_eq!(resume_position(&conn, "episode.mkv", false), None);
        record(&conn, &rec("done.mkv", "Done", 99.0, 100.0)).unwrap();
        assert_eq!(resume_position(&conn, "done.mkv", true), None);
        let in_progress = in_progress(&conn, 10).unwrap();
        assert_eq!(in_progress.len(), 1);
        assert_eq!(in_progress[0].title, "Episode");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn short_clips_use_the_same_end_fraction_as_long_items() {
        let (conn, dir) = temp_conn();
        // A 20 s clip at 10 s must be resumable and earn a tile; the old
        // `duration - 15` rule needed more than 15 s still to play, so a clip
        // this short could never make a tile.
        record(&conn, &rec("short.mkv", "Short", 10.0, 20.0)).unwrap();
        assert_eq!(resume_position(&conn, "short.mkv", true), Some(10.0));
        assert!(in_progress(&conn, 10).unwrap().iter().any(|e| e.title == "Short"));

        // The last 5% of 20 s is 19 s onward: 19.5 s is finished.
        record(&conn, &rec("short.mkv", "Short", 19.5, 20.0)).unwrap();
        assert_eq!(resume_position(&conn, "short.mkv", true), None);
        assert!(in_progress(&conn, 10).unwrap().iter().all(|e| e.title != "Short"));

        // A 100 s item at 96 s is finished too (same 5% end rule).
        record(&conn, &rec("long.mkv", "Long", 96.0, 100.0)).unwrap();
        assert_eq!(resume_position(&conn, "long.mkv", true), None);
        assert!(in_progress(&conn, 10).unwrap().iter().all(|e| e.title != "Long"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn search_and_clear_work() {
        let (conn, dir) = temp_conn();
        record(&conn, &rec("a.mkv", "Alpha One", 5.0, 60.0)).unwrap();
        record(&conn, &rec("b.mkv", "Beta Two", 5.0, 60.0)).unwrap();
        assert_eq!(search(&conn, "alpha", 10).unwrap().len(), 1);
        assert_eq!(search(&conn, "BETA", 10).unwrap()[0].source, "b.mkv");
        assert_eq!(clear(&conn).unwrap(), 2);
        assert!(recent(&conn, 10).unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn queue_reorder_keeps_dense_order() {
        let (conn, dir) = temp_conn();
        queue_replace(
            &conn,
            &[
                QueueAdd { source: "a".into(), title: "A".into(), ..Default::default() },
                QueueAdd { source: "b".into(), title: "B".into(), ..Default::default() },
                QueueAdd { source: "c".into(), title: "C".into(), ..Default::default() },
            ],
        )
        .unwrap();
        let moved = queue_reorder(&conn, 2, 0).unwrap();
        let sources: Vec<&str> = moved.iter().map(|e| e.source.as_str()).collect();
        assert_eq!(sources, vec!["c", "a", "b"]);
        assert_eq!(moved.iter().map(|e| e.position).collect::<Vec<_>>(), vec![0, 1, 2]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn save_load_round_trip_and_natural_sort() {
        let (conn, dir) = temp_conn();
        queue_replace(
            &conn,
            &[
                QueueAdd { source: "ep10.mp4".into(), title: "Episode 10".into(), ..Default::default() },
                QueueAdd { source: "ep2.mp4".into(), title: "Episode 2".into(), ..Default::default() },
                QueueAdd { source: "ep1.mp4".into(), title: "Episode 1".into(), ..Default::default() },
            ],
        )
        .unwrap();
        let path = dir.join("queue.m3u8");
        let saved = save_playlist(&conn, &path).unwrap();
        assert_eq!(saved.count, 3);
        let loaded = load_playlist(&conn, &path, false).unwrap();
        let sources: Vec<&str> = loaded.entries.iter().map(|e| e.source.as_str()).collect();
        assert_eq!(sources, vec!["ep10.mp4", "ep2.mp4", "ep1.mp4"], "file order preserved");
        let sorted = load_playlist(&conn, &path, true).unwrap();
        let sorted_sources: Vec<&str> = sorted.entries.iter().map(|e| e.source.as_str()).collect();
        assert_eq!(sorted_sources, vec!["ep1.mp4", "ep2.mp4", "ep10.mp4"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn m3u_with_extinf_and_bom_is_parsed() {
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:-1,My Clip\r\nC:\\Videos\\clip.mp4\r\n";
        let entries = load_playlist_text(text);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1, "My Clip");
        assert_eq!(entries[0].0, r"C:\Videos\clip.mp4");
    }

    #[test]
    fn schema_migration_is_idempotent() {
        let (conn, dir) = temp_conn();
        init_schema(&conn).unwrap();
        init_schema(&conn).unwrap();
        let version: i32 = conn
            .query_row(
                "SELECT value FROM schema_meta WHERE key = 'version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Two connections opened by `open` to the same file (the two windows of
    /// the app) must both be in WAL mode with a busy timeout, and a second
    /// writer must not be refused while the first holds an open transaction.
    ///
    /// The WAL assertions are what `open` adds: on a plain `Connection::open`
    /// this fails at once because `journal_mode` reads back "delete". The
    /// writer-wait check guards the cross-process behaviour end to end (note
    /// rusqlite also installs a 5000ms busy timeout by default).
    #[test]
    fn two_connections_use_wal_busy_timeout_and_wait_for_the_writer() {
        let dir = std::env::temp_dir().join(format!(
            "goose-history-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("history.sqlite3");

        // 1. Both connections report the pragmas `open` applies.
        let a = open(&path).unwrap();
        let b = open(&path).unwrap();
        for (name, conn) in [("a", &a), ("b", &b)] {
            let journal_mode: String = conn
                .pragma_query_value(None, "journal_mode", |row| row.get(0))
                .unwrap();
            assert_eq!(journal_mode, "wal", "journal_mode on connection {name}");
            let busy_timeout: i64 = conn
                .pragma_query_value(None, "busy_timeout", |row| row.get(0))
                .unwrap();
            assert_eq!(busy_timeout, 5000, "busy_timeout on connection {name}");
        }

        // 2. A can hold an open read cursor while B writes and commits.
        let mut read_stmt = a.prepare("SELECT id FROM history").unwrap();
        let mut rows = read_stmt.query([]).unwrap();
        // Step the cursor so the statement has been run (the table is empty).
        assert!(rows.next().unwrap().is_none());
        record(&b, &rec("from-b.mkv", "From B", 1.0, 10.0)).unwrap();
        drop(rows);
        drop(read_stmt);

        // 3. A second *writer* is not refused while the first connection holds
        //    an open write transaction. A begins and inserts without
        //    committing; B writes on another thread and waits for A.
        a.execute_batch("BEGIN IMMEDIATE").unwrap();
        record(&a, &rec("from-a.mkv", "From A", 1.0, 10.0)).unwrap();

        let b_path = path.clone();
        let writer = std::thread::spawn(move || {
            let b_writer = open(&b_path).unwrap();
            record(&b_writer, &rec("from-b-waiting.mkv", "From B waiting", 1.0, 10.0))
        });

        // Give B time to reach the lock, then release it so B's wait can end.
        std::thread::sleep(std::time::Duration::from_millis(300));
        a.execute_batch("COMMIT").unwrap();

        // A refused writer would come back as Err("... database is locked").
        let from_b = writer.join().expect("writer thread panicked").unwrap();
        assert_eq!(from_b.title, "From B waiting");
        assert_eq!(recent(&a, 10).unwrap().len(), 3, "all three rows were committed");

        drop(b);
        drop(a);
        std::fs::remove_dir_all(dir).ok();
    }

    fn resume_seed(path: &Path, entries: &[(&str, f64)]) {
        let mut text = String::from("{\"entries\":{");
        for (index, (key, position)) in entries.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            let escaped = key.replace('\\', "\\\\");
            text.push_str(&format!(
                "\"{escaped}\":{{\"position\":{position},\"duration\":100.0,\"updated\":{}}}",
                index + 1
            ));
        }
        text.push_str("}}");
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn clearing_one_source_clears_history_and_resume_and_leaves_other_records() {
        let (conn, dir) = temp_conn();
        let a = record(&conn, &rec(r"C:\Media\A.mkv", "A", 45.0, 100.0)).unwrap();
        let _b = record(&conn, &rec(r"C:\Media\B.mkv", "B", 30.0, 100.0)).unwrap();
        let film = record(&conn, &rec(r"C:\Media\Film.mkv", "Finished film", 99.0, 100.0)).unwrap();
        queue_replace(
            &conn,
            &[QueueAdd { source: r"C:\Queue\one.mkv".into(), title: "Queue one".into(), ..Default::default() }],
        )
        .unwrap();
        let library_id = library_upsert(&conn, r"C:\Library\one.mkv", "Library one", "film", Some(2001), 10, 1).unwrap();
        conn.execute(
            "INSERT INTO subs(source_key, video, path, language) VALUES (?1, ?2, ?3, ?4)",
            params!["c:\\media\\a.mkv", r"C:\Media\A.mkv", r"C:\Subs\a.srt", "en"],
        )
        .unwrap();

        let resume_path = dir.join("resume.json");
        resume_seed(
            &resume_path,
            &[
                ("C:/Media/A.MKV", 45.0),
                (r"C:\Media\B.mkv", 30.0),
                (r"C:\Legacy\Only.mkv", 20.0),
            ],
        );
        let mut store = ResumeStore::load(resume_path.clone());
        assert_eq!(store.point_for(r"C:\Media\A.mkv"), Some(45.0));

        clear_source_with_resume(&conn, &mut store, "c:/media/a.MKV").unwrap();
        assert!(recent(&conn, 10).unwrap().iter().all(|entry| entry.id != a.id));
        assert!(recent(&conn, 10).unwrap().iter().any(|entry| entry.source == r"C:\Media\B.mkv"));
        assert!(recent(&conn, 10).unwrap().iter().any(|entry| entry.id == film.id));
        assert_eq!(store.point_for(r"C:\Media\A.mkv"), None);
        assert_eq!(store.point_for(r"C:\Media\B.mkv"), Some(30.0));
        assert_eq!(store.point_for(r"C:\Legacy\Only.mkv"), Some(20.0));

        // Reopening A after a restart finds no resume point; B and legacy still resume.
        let reloaded = ResumeStore::load(resume_path.clone());
        assert_eq!(reloaded.point_for(r"C:\Media\A.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\Media\B.mkv"), Some(30.0));
        assert_eq!(reloaded.point_for(r"C:\Legacy\Only.mkv"), Some(20.0));
        assert_eq!(history_resume_backend_free(&conn, r"C:\Media\A.mkv"), None);
        assert_eq!(history_resume_backend_free(&conn, r"C:\Media\B.mkv"), Some(30.0));

        // Queue, library and downloaded subtitle records are untouched.
        assert_eq!(queue_list(&conn).unwrap().len(), 1);
        assert_eq!(library_get(&conn, library_id).unwrap().title, "Library one");
        let subs: i64 = conn.query_row("SELECT COUNT(*) FROM subs", [], |row| row.get(0)).unwrap();
        assert_eq!(subs, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn history_resume_backend_free(conn: &Connection, source: &str) -> Option<f64> {
        resume_position(conn, source, true)
    }

    #[test]
    fn case_sensitive_url_rows_do_not_clear_each_other() {
        let (conn, dir) = temp_conn();
        let resume_path = dir.join("resume.json");
        let mut store = ResumeStore::load(resume_path);
        let upper = "http://127.0.0.1:9/B.mkv?item=Same";
        let lower = "http://127.0.0.1:9/b.mkv?item=Same";
        store.begin_session(upper);
        store.begin_session(lower);
        let page = |source: &str, position: f64| HistoryRecord {
            source: source.to_string(),
            title: "URL".into(),
            kind: "url".into(),
            position,
            duration: 75.0,
        };
        assert_eq!(record_for_page(&conn, &store, &page(upper, 25.0)).unwrap().position, 25.0);
        assert_eq!(record_for_page(&conn, &store, &page(lower, 16.0)).unwrap().position, 16.0);
        clear_source_with_resume(&conn, &mut store, lower).unwrap();
        assert_eq!(
            record_for_page(&conn, &store, &page(upper, 33.0)).unwrap().position,
            33.0,
            "clearing lowercase b must not block uppercase B"
        );
        let rows = recent(&conn, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, upper);
        assert_eq!(rows[0].position, 33.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn page_history_callbacks_must_match_their_originating_client_session() {
        let (conn, dir) = temp_conn();
        let resume_path = dir.join("resume.json");
        let page = |source: &str, position: f64| HistoryRecord {
            source: source.to_string(),
            title: "A".into(),
            kind: "file".into(),
            position,
            duration: 75.0,
        };
        let mut store = ResumeStore::load(resume_path);
        store.begin_session_for(r"C:\Media\A.mkv", Some(7));
        assert!(record_for_page_session(&conn, &store, &page(r"C:\Media\A.mkv", 25.0), Some(7)).is_ok());
        assert!(record_for_page_session(&conn, &store, &page(r"C:\Media\A.mkv", 44.0), Some(8)).is_err());
        // A fresh load of another source/ended old source rejects old page callbacks.
        store.begin_session_for(r"C:\Media\B.mkv", Some(8));
        assert!(record_for_page_session(&conn, &store, &page(r"C:\Media\A.mkv", 46.0), Some(7)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_large_bulk_clear_keeps_stale_sessions_blocked_in_both_stores() {
        let (conn, dir) = temp_conn();
        let resume_path = dir.join("resume.json");
        let a = r"C:\Media\A.mkv";
        let b = r"C:\Media\B.mkv";
        {
            let mut seed = ResumeStore::load(resume_path.clone());
            seed.begin_session(a);
            seed.record_for_session(a, 45.0, 75.0);
            seed.begin_session(b);
            seed.record_for_session(b, 30.0, 75.0);
            seed.save().unwrap();
        }
        let mut stale = ResumeStore::load(resume_path.clone());
        stale.begin_session(a);
        let mut unrelated = ResumeStore::load(resume_path.clone());
        unrelated.begin_session(b);
        let mut clearing = ResumeStore::load(resume_path.clone());
        clear_source_with_resume(&conn, &mut clearing, a).unwrap();
        {
            let tx = conn.unchecked_transaction().unwrap();
            for index in 0..1200 {
                let source = format!(r"C:\Media\Hidden Item {index}.mkv");
                record(
                    &tx,
                    &rec(&source, &format!("Item {index}"), 21.0, 75.0),
                )
                .unwrap();
            }
            record(&tx, &rec(r"C:\Media\Finished.mkv", "Finished", 74.0, 75.0)).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(clear_in_progress_with_resume(&conn, &mut clearing).unwrap(), 1200);
        let history = recent(&conn, 2000).unwrap();
        assert!(history.iter().all(|entry| entry.source != a));
        assert!(history.iter().any(|entry| entry.source == r"C:\Media\Finished.mkv"));
        let raw = std::fs::read_to_string(&resume_path).unwrap();
        let lower = raw.to_lowercase();
        assert!(!lower.contains("hidden item") && !lower.contains("finished.mkv"));
        assert!(!lower.contains("media\\finished"));
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed["cleared"].as_object().unwrap().len() <= 500);
        let entries = parsed["entries"].as_object().unwrap();
        assert!(entries.keys().any(|key| key.to_ascii_lowercase().ends_with("b.mkv")));
        assert!(!entries.keys().any(|key| key.to_ascii_lowercase().ends_with("a.mkv")));
        assert!(!entries.keys().any(|key| key.to_ascii_lowercase().contains("finished")));
        assert!(ResumeStore::load(resume_path.clone()).point_for(a).is_none());

        // The old session still cannot rewrite either store, while an
        // unrelated active session and a finished video are preserved.
        assert!(record_for_page(&conn, &stale, &rec(a, "A", 45.125, 75.0)).is_err());
        assert!(!stale.record_for_session(a, 45.125, 75.0));
        stale.save().unwrap();
        assert!(record_for_page(&conn, &unrelated, &rec(b, "B", 31.0, 75.0)).is_ok());
        assert!(unrelated.record_for_session(b, 31.0, 75.0));
        unrelated.save().unwrap();
        let reloaded = ResumeStore::load(resume_path.clone());
        assert_eq!(reloaded.point_for(a), None);
        assert_eq!(reloaded.point_for(b), Some(31.0));
        assert!(recent(&conn, 2000).unwrap().iter().all(|entry| entry.source != a));
        assert!(recent(&conn, 2000).unwrap().iter().any(|entry| entry.source == r"C:\Media\Finished.mkv"));

        // A genuine replay can save again and survives a cold restart.
        clearing.begin_session(a);
        assert!(record_for_page(&conn, &clearing, &rec(a, "A", 27.0, 75.0)).is_ok());
        assert!(clearing.record_for_session(a, 27.0, 75.0));
        clearing.save().unwrap();
        let cold = ResumeStore::load(resume_path.clone());
        assert_eq!(cold.point_for(a), Some(27.0));
        assert_eq!(cold.point_for(b), Some(31.0));
        assert_eq!(resume_position(&conn, a, true), Some(27.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_oversized_bulk_clear_protects_a_row_cleared_in_the_same_batch() {
        let (conn, dir) = temp_conn();
        let resume_path = dir.join("resume.json");
        let a = r"C:\Media\Batch A.mkv";
        let b = r"C:\Media\Batch B.mkv";
        {
            let mut seed = ResumeStore::load(resume_path.clone());
            seed.begin_session(a);
            seed.record_for_session(a, 45.0, 75.0);
            seed.begin_session(b);
            seed.record_for_session(b, 30.0, 75.0);
            seed.save().unwrap();
            record(&conn, &rec(a, "Batch A", 45.0, 75.0)).unwrap();
            record(&conn, &rec(b, "Batch B", 30.0, 75.0)).unwrap();
        }
        let mut stale = ResumeStore::load(resume_path.clone());
        stale.begin_session(a);
        let mut unrelated = ResumeStore::load(resume_path.clone());
        unrelated.begin_session(b);
        {
            let tx = conn.unchecked_transaction().unwrap();
            for index in 0..1100 {
                let source = format!(r"C:\Media\Batch Hidden {index}.mkv");
                record(&tx, &rec(&source, &format!("Hidden {index}"), 21.0, 75.0)).unwrap();
            }
            tx.commit().unwrap();
        }
        let mut clearing = ResumeStore::load(resume_path.clone());
        assert_eq!(clear_in_progress_with_resume(&conn, &mut clearing).unwrap(), 1102);
        let raw = std::fs::read_to_string(&resume_path).unwrap();
        let lower = raw.to_lowercase();
        assert!(!lower.contains("batch hidden"));
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed["cleared"].as_object().unwrap().len() <= 500);
        assert!(parsed["entries"].as_object().unwrap().is_empty());
        assert!(recent(&conn, 2000).unwrap().is_empty());
        assert!(record_for_page(&conn, &stale, &rec(a, "Batch A", 44.0, 75.0)).is_err());
        assert!(!stale.record_for_session(a, 44.0, 75.0));
        stale.save().unwrap();
        assert!(recent(&conn, 2000).unwrap().is_empty());
        assert!(ResumeStore::load(resume_path.clone()).point_for(a).is_none());
        // Unrelated B was cleared in this same batch, so the old B session is
        // blocked too; fresh sessions for both sources can save.
        assert!(!unrelated.record_for_session(b, 31.0, 75.0));
        unrelated.save().unwrap();
        assert!(ResumeStore::load(resume_path.clone()).point_for(b).is_none());
        let mut replay = ResumeStore::load(resume_path.clone());
        replay.begin_session(a);
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.begin_session(b);
        assert!(replay.record_for_session(b, 22.0, 75.0));
        replay.save().unwrap();
        let cold = ResumeStore::load(resume_path.clone());
        assert_eq!(cold.point_for(a), Some(27.0));
        assert_eq!(cold.point_for(b), Some(22.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_recent_removes_the_old_resume_point_of_a_migrated_row() {
        let (conn, dir) = temp_conn();
        let path = r"C:\Media\A.mkv";
        let disk = crate::disk::source_on(path, Some("0000000a"));
        let other = crate::disk::source_on(path, Some("0000000b"));
        let old = record(&conn, &rec(path, "A", 30.0, 100.0)).unwrap();
        let migrated = record_on(&conn, &rec(path, "A", 45.0, 100.0), &disk, true).unwrap();
        assert_eq!(old.id, migrated.id);
        assert!(!has_row(&conn, path));
        let resume_path = dir.join("resume.json");
        resume_seed(&resume_path, &[(path, 30.0), (&disk, 45.0), (&other, 60.0)]);
        let mut store = ResumeStore::load(resume_path.clone());

        assert_eq!(clear_in_progress_with_resume(&conn, &mut store).unwrap(), 1);
        let reloaded = ResumeStore::load(resume_path);
        assert_eq!(reloaded.entry(path), None, "legacy resume must not revive the cleared position");
        assert_eq!(reloaded.entry(&disk), None);
        assert_eq!(reloaded.point_for(&other), Some(60.0));
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn clear_in_progress_handles_every_size_without_a_display_limit() {
        for count in [0usize, 1, 20, 21, 40, 45, 1001] {
            let (conn, dir) = temp_conn();
            let resume_path = dir.join("resume.json");
            {
                let tx = conn.unchecked_transaction().unwrap();
                for index in 0..count {
                    let source = format!("C:\\Media\\Progress {index}.mkv");
                    let entry = HistoryRecord {
                        source: source.clone(),
                        title: format!("Progress {index}"),
                        kind: "file".into(),
                        position: 30.0,
                        duration: 100.0,
                    };
                    record(&tx, &entry).unwrap();
                }
                for index in 0..3 {
                    record(
                        &tx,
                        &rec(&format!("C:\\Media\\Finished {index}.mkv"), &format!("Finished {index}"), 96.0, 100.0),
                    )
                    .unwrap();
                }
                tx.commit().unwrap();
            }
            let mut store = ResumeStore::load(resume_path.clone());
            for index in 0..count {
                store.record(&format!("C:\\Media\\Progress {index}.mkv"), 30.0, 100.0);
            }
            store.record(r"C:\Keep\untouched.mkv", 30.0, 100.0);
            store.save().unwrap();
            assert_eq!(in_progress(&conn, 20).unwrap().len().min(20), count.min(20));

            let cleared = clear_in_progress_with_resume(&conn, &mut store).unwrap();
            assert_eq!(cleared, count, "every in-progress row is cleared for count {count}");
            assert!(in_progress(&conn, 20).unwrap().is_empty());
            assert!(in_progress(&conn, 5000).unwrap().is_empty());
            let remaining = recent(&conn, 5000).unwrap();
            assert_eq!(remaining.len(), 3, "finished videos remain for count {count}");
            assert!(remaining.iter().all(|entry| entry.title.starts_with("Finished")));
            for index in 0..count {
                assert_eq!(store.point_for(&format!("C:\\Media\\Progress {index}.mkv")), None);
            }
            assert_eq!(store.point_for(r"C:\Keep\untouched.mkv"), Some(30.0));
            let reloaded = ResumeStore::load(resume_path.clone());
            assert_eq!(reloaded.point_for(r"C:\Keep\untouched.mkv"), Some(30.0));
            if count > 0 {
                assert_eq!(reloaded.point_for(r"C:\Media\Progress 0.mkv"), None);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn clear_all_removes_history_and_legacy_only_resume_but_keeps_other_records() {
        let (conn, dir) = temp_conn();
        record(&conn, &rec(r"C:\Media\A.mkv", "A", 45.0, 100.0)).unwrap();
        record(&conn, &rec(r"C:\Media\Film.mkv", "Film", 99.0, 100.0)).unwrap();
        queue_replace(&conn, &[QueueAdd { source: "q".into(), title: "Q".into(), ..Default::default() }]).unwrap();
        let library_id = library_upsert(&conn, r"C:\Library\one.mkv", "Library one", "film", Some(2001), 10, 1).unwrap();
        conn.execute(
            "INSERT INTO subs(source_key, video, path, language) VALUES (?1, ?2, ?3, ?4)",
            params!["a", "A", "a.srt", "en"],
        )
        .unwrap();
        let resume_path = dir.join("resume.json");
        resume_seed(
            &resume_path,
            &[
                (r"C:\Media\A.mkv", 45.0),
                (r"C:\Media\B.mkv", 30.0),
                (r"C:\Legacy\Only.mkv", 20.0),
            ],
        );
        let mut store = ResumeStore::load(resume_path.clone());
        clear_all_with_resume(&conn, &mut store).unwrap();
        assert!(recent(&conn, 50).unwrap().is_empty());
        assert!(store.entries().is_empty());
        let reloaded = ResumeStore::load(resume_path.clone());
        assert!(reloaded.entries().is_empty(), "legacy-only resume entries are gone too");
        assert_eq!(reloaded.point_for(r"C:\Legacy\Only.mkv"), None);
        assert!(
            !store.is_suppressed("http://127.0.0.1:9/new-url.mkv"),
            "a brand new URL is not blocked by clear all"
        );
        assert_eq!(queue_list(&conn).unwrap().len(), 1);
        assert_eq!(library_get(&conn, library_id).unwrap().title, "Library one");
        let subs: i64 = conn.query_row("SELECT COUNT(*) FROM subs", [], |row| row.get(0)).unwrap();
        assert_eq!(subs, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_resume_save_propagates_and_a_later_save_finishes_the_clear() {
        let (conn, dir) = temp_conn();
        record(&conn, &rec(r"C:\Media\A.mkv", "A", 45.0, 100.0)).unwrap();
        let resume_path = dir.join("resume.json");
        resume_seed(&resume_path, &[(r"C:\Media\A.mkv", 45.0)]);
        let mut store = ResumeStore::load(resume_path.clone());
        let tmp = resume_path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        let failed = clear_source_with_resume(&conn, &mut store, r"C:\Media\A.mkv");
        assert!(failed.is_err(), "a failed resume save is reported");
        std::fs::remove_dir(&tmp).unwrap();
        store.save().unwrap();
        let reloaded = ResumeStore::load(resume_path.clone());
        assert_eq!(reloaded.point_for(r"C:\Media\A.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn queue_kind_and_duration_survive_cold_reload_and_older_rows_migrate() {
        let (conn, dir) = temp_conn();
        let saved = queue_replace(
            &conn,
            &[QueueAdd {
                source: "https://www.youtube.com/watch?v=yyyyyyyyyyy".into(),
                title: "Clip".into(),
                kind: "yt".into(),
                duration: Some(75.0),
            }],
        )
        .unwrap();
        assert_eq!(saved[0].kind, "yt");
        assert_eq!(saved[0].duration, Some(75.0));
        let db_path = dir.join("history.sqlite3");
        drop(conn);
        let conn = open(&db_path).unwrap();
        let rows = queue_list(&conn).unwrap();
        assert_eq!(rows[0].kind, "yt", "a cold restart keeps helper playback info");
        assert_eq!(rows[0].duration, Some(75.0));
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);

        // A v3 database with the old queue columns migrates and reads the old
        // row as an ordinary entry (empty kind, no duration).
        let dir = std::env::temp_dir().join(format!(
            "goose-history-queue-old-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.sqlite3");
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source TEXT NOT NULL,
                    title TEXT NOT NULL,
                    position INTEGER NOT NULL
                );
                CREATE TABLE schema_meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
                INSERT INTO schema_meta(key, value) VALUES('version', 1);
                INSERT INTO queue(source, title, position) VALUES('old.mkv', 'Old clip', 0);",
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        let rows = queue_list(&conn).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "");
        assert_eq!(rows[0].duration, None);
        let saved = queue_replace(
            &conn,
            &[
                QueueAdd { source: "old.mkv".into(), title: "Old clip".into(), ..Default::default() },
                QueueAdd {
                    source: "new-yt".into(),
                    title: "New".into(),
                    kind: "yt".into(),
                    duration: Some(42.0),
                },
            ],
        )
        .unwrap();
        assert_eq!(saved[1].kind, "yt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_session_history_records_are_rejected_but_fresh_session_is_allowed() {
        let (conn, dir) = temp_conn();
        record(&conn, &rec(r"C:\Media\A.mkv", "A", 45.0, 100.0)).unwrap();
        let resume_path = dir.join("resume.json");
        resume_seed(&resume_path, &[(r"C:\Media\A.mkv", 45.0)]);
        let mut old_session = ResumeStore::load(resume_path.clone());
        old_session.begin_session(r"C:\Media\A.mkv");
        let mut clearing = ResumeStore::load(resume_path.clone());
        clear_source_with_resume(&conn, &mut clearing, r"C:\Media\A.mkv").unwrap();
        let delayed = rec(r"C:\Media\A.mkv", "A", 44.0, 100.0);
        let rejected = record_for_page(&conn, &old_session, &delayed);
        assert!(rejected.is_err(), "a delayed record from the old session is rejected");
        assert!(recent(&conn, 10).unwrap().iter().all(|entry| entry.source != r"C:\Media\A.mkv"));
        // A genuine new load starts a fresh session and may record again.
        old_session.begin_session(r"C:\Media\A.mkv");
        let accepted = record_for_page(&conn, &old_session, &delayed).unwrap();
        assert_eq!(accepted.position, 44.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_all_tombstones_history_only_urls_but_allows_brand_new_url() {
        let (conn, dir) = temp_conn();
        let url = "https://example.invalid/old.mkv";
        record(&conn, &rec(url, "Old URL", 30.0, 100.0)).unwrap();
        let resume_path = dir.join("resume.json");
        let mut old_session = ResumeStore::load(resume_path.clone());
        old_session.begin_session(url);
        let mut clearing = ResumeStore::load(resume_path.clone());
        clear_all_with_resume(&conn, &mut clearing).unwrap();
        assert!(!old_session.progress_allowed(url), "old URL session is invalidated by clear-all");
        let fresh_url = "https://example.invalid/new.mkv";
        assert!(!old_session.progress_allowed(fresh_url), "every pre-clear session is blocked");
        let rejected = record_for_page(&conn, &old_session, &rec(url, "Old URL", 29.0, 100.0));
        assert!(rejected.is_err());
        let rejected_new = record_for_page(&conn, &old_session, &rec(fresh_url, "New URL", 24.0, 100.0));
        assert!(rejected_new.is_err(), "old session cannot write a source it had not opened yet");
        old_session.begin_session(fresh_url);
        assert!(old_session.progress_allowed(fresh_url));
        let accepted = record_for_page(&conn, &old_session, &rec(fresh_url, "New URL", 25.0, 100.0));
        assert!(accepted.is_ok(), "fresh playback of a brand new URL is accepted after clear-all");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_queue_file_must_end_in_m3u_or_m3u8() {
        assert!(checked_playlist_path(r"C:\Media\queue.m3u").is_ok());
        assert!(checked_playlist_path(r"C:\Media\queue.M3U8").is_ok());
        assert!(checked_playlist_path(r"C:\Media\queue.bat").is_err());
        assert!(checked_playlist_path(r"C:\Media\queue").is_err());
        assert!(checked_playlist_path("   ").is_err());
        // H5.2: only a drive colon may appear.
        assert!(checked_playlist_path(r"C:\Media\a\b.m3u").is_ok());
        assert!(checked_playlist_path("x.bat:.m3u").is_err());
        assert!(checked_playlist_path(r"C:\a:b.m3u").is_err());
        assert!(checked_playlist_path(r"\\server\share\queue.m3u").is_ok());
    }

    /// Review #11: a manual TMDB correction survives rescans of the
    /// unchanged file, and a genuinely replaced file (new size/time)
    /// starts over with the parsed values and no match.
    #[test]
    fn a_manual_match_survives_rescan_until_the_file_changes() {
        let (conn, dir) = temp_conn();
        let id = library_upsert(&conn, r"D:\Films\Wrong Name (2001).mkv", "Wrong Name", "film", Some(2001), 100, 5000).unwrap();
        library_set_match(&conn, id, 42, "poster42.jpg", Some("Right Title"), Some(1999)).unwrap();

        // Rescan with the same size and file time: the correction stays.
        let again = library_upsert(&conn, r"D:\Films\Wrong Name (2001).mkv", "Wrong Name", "film", Some(2001), 100, 5000).unwrap();
        assert_eq!(again, id);
        let row = library_get(&conn, id).unwrap();
        assert_eq!(row.title, "Right Title");
        assert_eq!(row.year, Some(1999));
        assert_eq!(row.tmdb_id, Some(42));
        assert_eq!(row.poster, "poster42.jpg");

        // The file is replaced under the same name: parsed values return
        // and the old match (and its poster reference) is cleared.
        library_upsert(&conn, r"D:\Films\Wrong Name (2001).mkv", "Wrong Name", "film", Some(2001), 200, 6000).unwrap();
        let row = library_get(&conn, id).unwrap();
        assert_eq!(row.title, "Wrong Name");
        assert_eq!(row.year, Some(2001));
        assert_eq!(row.tmdb_id, None);
        assert_eq!(row.poster, "");

        // An unmatched file still takes its parsed values on every scan,
        // and two files with the same title stay independent rows.
        library_upsert(&conn, r"D:\Films\Wrong Name (2001).mkv", "Wrong Name", "film", Some(2001), 200, 6000).unwrap();
        let other = library_upsert(&conn, r"D:\Films\Copy of Wrong Name (2001).mkv", "Wrong Name", "film", Some(2001), 200, 6000).unwrap();
        assert_ne!(other, id);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Review #13: removing a source deletes only the rows no remaining
    /// source covers, by whole path components.
    #[test]
    fn prune_uncovered_keeps_rows_under_remaining_sources() {
        let (conn, dir) = temp_conn();
        for path in [
            r"D:\Films\A.mkv",
            r"D:\Films\Series\B.mkv",
            r"D:\Films2\C.mkv",
            r"E:\Other\D.mkv",
        ] {
            library_upsert(&conn, path, "T", "film", None, 1, 1).unwrap();
        }
        // D:\Films2 is not covered by D:\Films.
        let removed = library_prune_uncovered(&conn, &[r"D:\Films".to_string(), r"D:\Films2".to_string()]).unwrap();
        assert_eq!(removed, 1, "only the E: row is uncovered");
        let (rows, total) = library_rows(&conn, "", "title", 50, 0).unwrap();
        assert_eq!(total, 3);
        assert!(rows.iter().all(|row| !row.path.starts_with("E:")));

        // Trailing separators and forward slashes still cover.
        let removed = library_prune_uncovered(&conn, &["d:/films/".to_string(), r"D:\Films2".to_string()]).unwrap();
        assert_eq!(removed, 0);

        // Removing the last source empties the table.
        let removed = library_prune_uncovered(&conn, &[]).unwrap();
        assert_eq!(removed, 3);
        assert_eq!(library_rows(&conn, "", "title", 50, 0).unwrap().1, 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn watched_status_comes_from_history() {
        let (conn, dir) = temp_conn();
        library_upsert(&conn, r"D:\Films\Half.mkv", "Half", "film", None, 1, 1).unwrap();
        library_upsert(&conn, r"D:\Films\Done.mkv", "Done", "film", None, 1, 1).unwrap();
        library_upsert(&conn, r"D:\Films\New.mkv", "New", "film", None, 1, 1).unwrap();
        record(&conn, &rec(r"D:\Films\Half.mkv", "Half", 50.0, 100.0)).unwrap();
        record(&conn, &rec(r"D:\Films\Done.mkv", "Done", 99.0, 100.0)).unwrap();
        let (rows, _) = library_rows(&conn, "", "title", 50, 0).unwrap();
        let by_title: std::collections::HashMap<&str, &LibraryRow> =
            rows.iter().map(|row| (row.title.as_str(), row)).collect();
        assert!(!by_title["Half"].watched);
        assert_eq!(by_title["Half"].progress, 0.5);
        assert!(by_title["Done"].watched, "the last 5% counts as watched");
        assert_eq!(by_title["New"].progress, 0.0);
        assert!(!by_title["New"].watched);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Review #22 (library side): a backslash in the query is literal.
    #[test]
    fn library_search_treats_backslashes_literally() {
        let (conn, dir) = temp_conn();
        library_upsert(&conn, r"D:\Films\A.mkv", r"Movies\A", "film", None, 1, 1).unwrap();
        library_upsert(&conn, r"D:\Films\B.mkv", "MoviesA", "film", None, 1, 1).unwrap();
        let (rows, total) = library_rows(&conn, r"Movies\A", "title", 50, 0).unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].title, r"Movies\A");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Watched status: history keys fold case in Rust (full Unicode), while
    /// SQLite `lower()` folds ASCII only. The library row must persist the
    /// Rust key (`source_key`) so `É`/`İ` paths join. `İ` is the longest
    /// reminder: Rust lowercases it to `i` + combining dot above, SQL
    /// `lower()` leaves it untouched and the old join never matched.
    #[test]
    fn watched_status_matches_uppercase_non_ascii_paths() {
        let (conn, dir) = temp_conn();
        let eternel = r"D:\Films\ÉTERNEL (2001).mkv";
        let istanbul = "D:\\Films\\İSTANBUL.mkv";
        library_upsert(&conn, eternel, "Éternel", "film", Some(2001), 1, 1).unwrap();
        library_upsert(&conn, istanbul, "Istanbul", "film", None, 1, 1).unwrap();

        // The persisted key is exactly the history normalisation.
        let stored: String = conn
            .query_row(
                "SELECT source_key FROM library WHERE path = ?1",
                [istanbul],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, "d:\\films\\i\u{307}stanbul.mkv");
        assert_eq!(stored, source_key(istanbul));

        // History was recorded under a differently-cased spelling; the Rust
        // keys still agree, so the watched join must find it.
        record(&conn, &rec(r"d:\films\éternel (2001).mkv", "Éternel", 99.0, 100.0)).unwrap();
        record(&conn, &rec(istanbul, "Istanbul", 50.0, 100.0)).unwrap();
        let (rows, total) = library_rows(&conn, "", "title", 50, 0).unwrap();
        assert_eq!(total, 2);
        let by_title: std::collections::HashMap<&str, &LibraryRow> =
            rows.iter().map(|row| (row.title.as_str(), row)).collect();
        assert!(by_title["Éternel"].watched, "uppercase É path joins its history row");
        assert_eq!(by_title["Éternel"].progress, 0.99);
        assert_eq!(by_title["Istanbul"].progress, 0.5, "İ path joins too (half watched)");
        assert!(!by_title["Istanbul"].watched);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Rows an older build left with an empty key are refilled on open,
    /// with the Rust normalisation, and then join history again.
    #[test]
    fn empty_library_source_keys_are_backfilled_on_open() {
        let (conn, dir) = temp_conn();
        let path = r"D:\Films\ÉTERNEL (2001).mkv";
        library_upsert(&conn, path, "Éternel", "film", Some(2001), 1, 1).unwrap();
        record(&conn, &rec(path, "Éternel", 99.0, 100.0)).unwrap();
        conn.execute("UPDATE library SET source_key = ''", []).unwrap();
        let (rows, _) = library_rows(&conn, "", "title", 50, 0).unwrap();
        assert_eq!(rows[0].progress, 0.0, "an empty key cannot join yet");

        init_schema(&conn).unwrap();
        let stored: String = conn
            .query_row("SELECT source_key FROM library WHERE path = ?1", [path], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, r"d:\films\éternel (2001).mkv");
        let (rows, _) = library_rows(&conn, "", "title", 50, 0).unwrap();
        assert!(rows[0].watched, "the backfilled key joins history again");
        std::fs::remove_dir_all(dir).ok();
    }

    /// A version-3 database (library table without `source_key`) migrates
    /// to v4: the column is added and existing rows are backfilled with the
    /// Rust key, so watched status survives the upgrade for É paths.
    #[test]
    fn a_version_three_database_gains_and_backfills_the_source_key() {
        let dir = std::env::temp_dir().join(format!(
            "goose-history-v3key-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.sqlite3");
        let eternel = r"D:\Films\ÉTERNEL (2001).mkv";
        {
            // Exactly the v3 library table: eleven columns, no source_key.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_key TEXT NOT NULL UNIQUE,
                    source TEXT NOT NULL,
                    title TEXT NOT NULL,
                    kind TEXT NOT NULL DEFAULT 'file',
                    position REAL NOT NULL DEFAULT 0,
                    duration REAL NOT NULL DEFAULT 0,
                    updated INTEGER NOT NULL
                );
                CREATE TABLE queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source TEXT NOT NULL,
                    title TEXT NOT NULL,
                    position INTEGER NOT NULL
                );
                CREATE TABLE schema_meta (
                    key TEXT PRIMARY KEY,
                    value INTEGER NOT NULL
                );
                CREATE TABLE subs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_key TEXT NOT NULL UNIQUE,
                    video TEXT NOT NULL,
                    path TEXT NOT NULL,
                    language TEXT NOT NULL DEFAULT ''
                );
                CREATE TABLE library (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    path TEXT NOT NULL UNIQUE,
                    title TEXT NOT NULL,
                    kind TEXT NOT NULL DEFAULT 'other',
                    year INTEGER,
                    tmdb_id INTEGER,
                    poster TEXT NOT NULL DEFAULT '',
                    size INTEGER NOT NULL DEFAULT 0,
                    file_time INTEGER NOT NULL DEFAULT 0,
                    added INTEGER NOT NULL,
                    tmdb_fetched_at INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO schema_meta(key, value) VALUES('version', 3);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history(source_key, source, title, kind, position, duration, updated)
                 VALUES(?1, ?2, 'Éternel', 'file', 99.0, 100.0, 111)",
                params![source_key(eternel), eternel],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO library(path, title, kind, year, size, file_time, added)
                 VALUES(?1, 'Éternel', 'film', 2001, 10, 20, 30)",
                params![eternel],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        let version: i32 = conn
            .query_row("SELECT value FROM schema_meta WHERE key = 'version'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 5, "the schema version is bumped to the reconciled schema");
        let columns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('library')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(columns, 12, "the library table gains its twelfth column");
        let stored: String = conn
            .query_row("SELECT source_key FROM library WHERE path = ?1", [eternel], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, r"d:\films\éternel (2001).mkv", "backfilled with the Rust key");
        let (rows, _) = library_rows(&conn, "", "title", 50, 0).unwrap();
        assert!(rows[0].watched, "watched status survives the migration");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scan_file(path: &str) -> LibraryScanFile {
        LibraryScanFile {
            path: path.into(),
            title: "T".into(),
            kind: "film".into(),
            year: None,
            size: 1,
            file_time: 1,
        }
    }

    fn library_paths(conn: &Connection) -> Vec<String> {
        let (rows, _) = library_rows(conn, "", "title", 50, 0).unwrap();
        rows.iter().map(|row| row.path.clone()).collect()
    }

    /// Cross-process race, simulated with two connections to one file (the
    /// two gooseplayer.exe windows): process A starts a scan of
    /// `D:\Films`, process B then removes that source (bump + prune in one
    /// transaction, as `library_source_removed` does), and A's finished
    /// enumeration must not re-insert the removed rows when it commits.
    #[test]
    fn a_stale_scan_cannot_reinsert_rows_after_another_process_removes_the_source() {
        let (conn_a, dir) = temp_conn();
        let conn_b = open(&dir.join("history.sqlite3")).unwrap();
        let old = r"D:\Films\Old.mkv";
        library_upsert(&conn_a, old, "Old", "film", None, 1, 1).unwrap();

        // A allocates its epoch and the revision its source list pairs with.
        let (epoch_a, revision_a) = library_allocate_scan(&conn_a).unwrap();

        // B removes the only source: revision bump and prune are atomic.
        let removed = library_source_removed(&conn_b, &[]).unwrap();
        assert_eq!(removed, 1, "B prunes the removed source's rows");
        assert_eq!(library_source_revision(&conn_b).unwrap(), revision_a + 1);
        assert!(library_paths(&conn_b).is_empty());

        // A's enumeration finishes after B's removal and tries to commit.
        let committed = library_commit_scan(
            &conn_a,
            epoch_a,
            revision_a,
            &[scan_file(old), scan_file(r"D:\Films\Other.mkv")],
            true,
        )
        .unwrap();
        assert_eq!(committed, None, "the stale scan is refused at commit");
        assert!(
            library_paths(&conn_a).is_empty(),
            "no removed-source row came back"
        );

        drop(conn_b);
        drop(conn_a);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Newer-scan race: process A starts scanning first, process B starts
    /// later (higher epoch) and commits first — its enumeration saw a new
    /// file A's missed. A's older commit, complete passes included, must
    /// be refused instead of pruning B's newer row. A scan allocated
    /// afterwards still commits normally, so fencing never wedges the
    /// library.
    #[test]
    fn an_older_scan_cannot_prune_rows_a_newer_scan_committed() {
        let (conn_a, dir) = temp_conn();
        let conn_b = open(&dir.join("history.sqlite3")).unwrap();
        let shared = r"D:\Films\Shared.mkv";
        let fresh = r"D:\Films\Fresh.mkv";
        library_upsert(&conn_a, shared, "Shared", "film", None, 1, 1).unwrap();

        let (epoch_a, revision_a) = library_allocate_scan(&conn_a).unwrap();
        let (epoch_b, revision_b) = library_allocate_scan(&conn_b).unwrap();
        assert!(epoch_b > epoch_a, "epochs are allocated monotonically across connections");
        assert_eq!(revision_a, revision_b, "the sources did not change");

        // B (newer) enumerates both files and commits first.
        let committed_b = library_commit_scan(
            &conn_b,
            epoch_b,
            revision_b,
            &[scan_file(shared), scan_file(fresh)],
            true,
        )
        .unwrap();
        assert_eq!(committed_b, Some(0));

        // A (older) enumerates only the shared file; its prune would eat Fresh.
        let committed_a = library_commit_scan(&conn_a, epoch_a, revision_a, &[scan_file(shared)], true)
            .unwrap();
        assert_eq!(committed_a, None, "the older scan is fenced out");
        let paths = library_paths(&conn_a);
        assert_eq!(paths.len(), 2, "the newer scan's row survives");
        assert!(paths.iter().any(|path| path == fresh));

        // A scan started after B commits normally — and may prune for real.
        let (epoch_c, revision_c) = library_allocate_scan(&conn_a).unwrap();
        let committed_c = library_commit_scan(&conn_a, epoch_c, revision_c, &[scan_file(shared)], true)
            .unwrap();
        assert_eq!(committed_c, Some(1), "the newest scan prunes Fresh for real");
        assert_eq!(library_paths(&conn_a), vec![shared.to_string()]);

        drop(conn_b);
        drop(conn_a);
        std::fs::remove_dir_all(dir).ok();
    }
}
