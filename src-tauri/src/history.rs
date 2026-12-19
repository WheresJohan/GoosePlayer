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

/// Schema version. Bump when the DDL below changes; `init_schema` migrates.
/// v2 (H3) adds the video library's `library` table; v3 adds the TMDB fetch
/// time, so a match older than TMDB's six-month cache limit is asked again.
pub const SCHEMA_VERSION: i32 = 3;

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
}

/// Input for adding a queue entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueAdd {
    pub source: String,
    pub title: String,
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
            position INTEGER NOT NULL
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
        CREATE INDEX IF NOT EXISTS idx_library_added ON library(added DESC);",
    )
    .map_err(|e| format!("Could not create the history schema: {e}"))?;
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
    })
}

/// Insert or update a played item. The source key is the identity; a second
/// play of the same file overwrites the position/duration/title so the latest
/// session always wins. Returns the affected entry.
pub fn record(conn: &Connection, record: &HistoryRecord) -> Result<HistoryEntry, String> {
    if record.source.trim().is_empty() {
        return Err("A history entry needs a source.".into());
    }
    if !record.position.is_finite() || !record.duration.is_finite() {
        return Err("History positions and durations must be finite numbers.".into());
    }
    let key = source_key(&record.source);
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
        "SELECT id, source, title, kind, position, duration, updated FROM history WHERE source_key = ?1",
        params![key],
        entry_from_row,
    )
    .optional()
    .ok()
    .flatten()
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
        .prepare(
            "SELECT id, source, title, kind, position, duration, updated
             FROM history ORDER BY updated DESC LIMIT ?1",
        )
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
        .prepare(
            "SELECT id, source, title, kind, position, duration, updated
             FROM history
             WHERE position > 0 AND duration > 0 AND position < duration * ?1
             ORDER BY updated DESC LIMIT ?2",
        )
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

/// Case-insensitive search over title and source.
pub fn search(conn: &Connection, query: &str, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let pattern = format!("%{}%", query.trim().replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = conn
        .prepare(
            "SELECT id, source, title, kind, position, duration, updated
             FROM history
             WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR source LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY updated DESC LIMIT ?2",
        )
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

// ---------------------------------------------------------------------------
// Queue persistence
// ---------------------------------------------------------------------------

fn queue_from_row(row: &Row<'_>) -> Result<QueueEntry, rusqlite::Error> {
    Ok(QueueEntry {
        id: row.get("id")?,
        source: row.get("source")?,
        title: row.get("title")?,
        position: row.get("position")?,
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
            "INSERT INTO queue(source, title, position) VALUES(?1, ?2, ?3)",
            params![item.source.trim(), item.title, index as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    queue_list(conn)
}

/// Read the queue in saved order.
pub fn queue_list(conn: &Connection) -> Result<Vec<QueueEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, source, title, position FROM queue ORDER BY position, id")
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
        .map(|e| QueueAdd { source: e.source, title: e.title })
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
        .map(|(source, title)| QueueAdd { source, title })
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

#[tauri::command]
pub fn history_record(record: HistoryRecord) -> Result<HistoryEntry, String> {
    logged(
        "history_record",
        open_default().and_then(|conn| self::record(&conn, &record)),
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
pub fn history_resume(source: String, enabled: bool) -> Option<f64> {
    match open_default() {
        Ok(conn) => resume_position(&conn, &source, enabled),
        Err(error) => {
            crate::paths::log(&format!("history: history_resume failed: {error}"));
            None
        }
    }
}

#[tauri::command]
pub fn history_clear() -> Result<(), String> {
    logged(
        "history_clear",
        open_default().and_then(|conn| clear(&conn).map(|_| ())),
    )
}

#[tauri::command]
pub fn history_clear_one(source: String) -> Result<(), String> {
    logged(
        "history_clear_one",
        open_default().and_then(|conn| clear_source(&conn, &source)),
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
}

fn library_from_row(row: &Row<'_>) -> Result<LibraryRow, rusqlite::Error> {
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
    })
}

/// G4.2: one file enters the table, or its row is brought up to date.
pub fn library_upsert(
    conn: &Connection,
    path: &str,
    title: &str,
    kind: &str,
    year: Option<i64>,
    size: u64,
    file_time: i64,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO library(path, title, kind, year, size, file_time, added)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(path) DO UPDATE SET
             title = excluded.title,
             kind = excluded.kind,
             year = excluded.year,
             size = excluded.size,
             file_time = excluded.file_time",
        params![
            path,
            title,
            kind,
            year,
            size as i64,
            file_time,
            now()
        ],
    )
    .map_err(|error| format!("Could not write the library: {error}"))?;
    let id: i64 = conn
        .query_row("SELECT id FROM library WHERE path = ?1", [path], |row| row.get(0))
        .map_err(|error| format!("Could not read the library row back: {error}"))?;
    Ok(id)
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
    let pattern = format!("%{}%", query.trim().replace('%', "\\%").replace('_', "\\_"));
    let order = match sort {
        "year" => "year IS NULL, year DESC, title COLLATE NOCASE",
        "added" => "added DESC, title COLLATE NOCASE",
        _ => "title COLLATE NOCASE",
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
            "SELECT id, path, title, kind, year, tmdb_id, poster, size, file_time, added
             FROM library WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY {order} LIMIT ?2 OFFSET ?3"
        ))
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![pattern, limit.max(1), offset.max(0)], library_from_row)
        .map_err(|error| error.to_string())?;
    Ok((rows.flatten().collect(), total))
}

/// G4.2: a file that is gone at the next scan leaves the table.
pub fn library_prune(conn: &Connection, keep: &std::collections::HashSet<String>) -> Result<usize, String> {
    let mut statement = conn
        .prepare("SELECT id, path FROM library")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        .map_err(|error| error.to_string())?;
    let mut gone: Vec<i64> = Vec::new();
    for row in rows.flatten() {
        if !keep.contains(&row.1) {
            gone.push(row.0);
        }
    }
    for id in &gone {
        conn.execute("DELETE FROM library WHERE id = ?1", params![id])
            .map_err(|error| error.to_string())?;
    }
    Ok(gone.len())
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
        assert_eq!(version, 3, "the version is bumped to the TMDB fetch time");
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
        assert_eq!(columns, 11, "the library table exists with its eleven columns");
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
                QueueAdd { source: "a".into(), title: "A".into() },
                QueueAdd { source: "b".into(), title: "B".into() },
                QueueAdd { source: "c".into(), title: "C".into() },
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
                QueueAdd { source: "ep10.mp4".into(), title: "Episode 10".into() },
                QueueAdd { source: "ep2.mp4".into(), title: "Episode 2".into() },
                QueueAdd { source: "ep1.mp4".into(), title: "Episode 1".into() },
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
}
