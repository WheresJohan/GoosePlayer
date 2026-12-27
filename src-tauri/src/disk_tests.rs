//! One path on two disks: each keeps its own row, resume point and watched
//! state, and rows from before disks were recorded are neither lost nor mixed.

use super::disk::*;
use super::*;
use crate::history::*;
use rusqlite::Connection;

const A: &str = r"V:\Films\A.mkv";
const ONE: &str = "0000000a";
const TWO: &str = "0000000b";

fn scratch(tag: &str) -> (Connection, PathBuf) {
    let name = format!("gp-disk-{tag}-{}-{}", std::process::id(), now_ms());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    (history::open(&dir.join("history.sqlite3")).unwrap(), dir)
}

fn rec(position: f64, duration: f64) -> HistoryRecord {
    HistoryRecord { source: A.into(), title: "A".into(), kind: "file".into(), position, duration }
}

fn on(disk: &str) -> String {
    source_on(A, Some(disk))
}

fn listed(conn: &Connection) -> Vec<(String, String, f64)> {
    recent(conn, 9).unwrap().into_iter().map(|e| (e.source, e.volume, e.position)).collect()
}

#[test]
fn two_disks_at_one_path_keep_their_own_progress() {
    let (conn, dir) = scratch("two");
    // Also with the same length, which nothing but the disk can tell apart.
    record_on(&conn, &rec(70.0, 120.0), &on(ONE), true).unwrap();
    record_on(&conn, &rec(5.0, 120.0), &on(TWO), true).unwrap();
    record_on(&conn, &rec(120.0, 120.0), &on(TWO), true).unwrap();
    assert_eq!(resume_position(&conn, &on(ONE), true), Some(70.0));
    assert_eq!(resume_position(&conn, &on(TWO), true), None, "finished");
    let mut rows = listed(&conn);
    rows.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(rows, [(A.into(), ONE.into(), 70.0), (A.into(), TWO.into(), 120.0)]);

    library_upsert(&conn, A, "A", "film", None, 1, 1).unwrap();
    let shown = |disk: Option<&str>| {
        let row = library_rows_on(&conn, "", "title", 9, 0, |_| disk.map(str::to_string));
        let row = row.unwrap().0.remove(0);
        (row.watched, row.progress)
    };
    assert_eq!(shown(Some(ONE)), (false, 70.0 / 120.0));
    assert_eq!(shown(Some(TWO)), (true, 1.0));
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_old_row_becomes_the_disk_s_row_only_for_a_video_of_its_length() {
    let (conn, dir) = scratch("old");
    let old = record(&conn, &rec(70.0, 120.0)).unwrap();
    // The length is not known yet: nothing is written.
    assert_eq!(record_on(&conn, &rec(0.1, 0.0), &on(TWO), true).unwrap().id, old.id);
    // Another video: a row of its own, and the old one stays.
    record_on(&conn, &rec(4.0, 60.0), &on(TWO), true).unwrap();
    assert_eq!(resume_position(&conn, A, true), Some(70.0));
    // A disk the library knows not to be the tracked one never takes it.
    let other = record_on(&conn, &rec(9.0, 120.0), &on("0000000c"), false).unwrap();
    assert_ne!(other.id, old.id);
    // The same video: the row, its id and a removal from Recent go along.
    let store = ResumeStore::load(dir.join("resume.json"));
    remove_recent(&conn, &store, old.id).unwrap();
    let taken = record_on(&conn, &rec(71.0, 120.2), &on(ONE), true).unwrap();
    assert_eq!((taken.id, taken.volume.as_str()), (old.id, ONE));
    assert_eq!(resume_position(&conn, A, true), None);
    assert!(!listed(&conn).iter().any(|row| row.1 == ONE), "still hidden");
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_old_position_is_used_only_for_a_video_of_its_length() {
    let old = Legacy { position: 70.0, duration: 120.0, only: true };
    let answer = |legacy, duration, asked| {
        let answer = legacy_answer(legacy, duration, asked);
        (answer.position, answer.different)
    };
    assert_eq!(answer(Some(old), 120.4, false), (Some(70.0), false));
    assert_eq!(answer(Some(old), 60.0, false), (None, false));
    assert_eq!(answer(Some(old), 60.0, true), (None, true));
    assert_eq!(answer(Some(Legacy { position: 118.0, ..old }), 120.0, true), (None, false));
    // Something was saved for this disk since: only the old entry itself asks.
    let since = Legacy { only: false, ..old };
    assert_eq!(answer(Some(since), 120.0, false), (None, false));
    assert_eq!(answer(Some(since), 120.0, true), (Some(70.0), false));
    assert_eq!(answer(None, 120.0, true), (None, false));
}

#[test]
fn removing_and_clearing_touch_one_disk_only() {
    let (conn, dir) = scratch("clear");
    let mut store = ResumeStore::load(dir.join("resume.json"));
    let mut ids = Vec::new();
    for (disk, position) in [(ONE, 70.0), (TWO, 30.0)] {
        store.begin_session_for(&on(disk), Some(1));
        store.record(&on(disk), position, 120.0);
        ids.push(record_on(&conn, &rec(position, 120.0), &on(disk), true).unwrap().id);
    }
    store.save().unwrap();
    remove_recent(&conn, &store, ids[0]).unwrap();
    assert_eq!(listed(&conn), [(A.into(), TWO.into(), 30.0)]);
    assert_eq!(resume_position(&conn, &on(ONE), true), Some(70.0), "only hidden");

    clear_source_with_resume(&conn, &mut store, &on(TWO)).unwrap();
    assert_eq!(resume_position(&conn, &on(TWO), true), None);
    assert_eq!((store.point_for(&on(ONE)), store.point_for(&on(TWO))), (Some(70.0), None));
    clear_in_progress_with_resume(&conn, &mut store).unwrap();
    assert_eq!(store.point_for(&on(ONE)), None);
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tracked_disk_of_a_path_is_that_of_its_folder() {
    let mut settings = Settings::default();
    settings.library_sources = vec![r"V:\Films".into(), r"V:\Films2".into()];
    settings.remember_volume(r"V:\Films", ONE.into());
    assert_eq!(tracked(&settings, A).as_deref(), Some(ONE));
    assert_eq!(tracked(&settings, r"V:\Films2\A.mkv"), None);
    assert_eq!(tracked(&settings, r"V:\Else\A.mkv"), None);
}

#[test]
fn a_file_that_is_there_is_not_lost_and_a_missing_one_has_its_folder_s_disk() {
    let (conn, dir) = scratch("there");
    let file = dir.join("A.mkv");
    std::fs::write(&file, vec![1u8; 4096]).unwrap();
    let path = file.to_string_lossy().to_string();
    let disk = of(&path);
    assert_eq!(of(&dir.join("gone.mkv").to_string_lossy()), disk);
    for other in ["https://x.example/a.mkv", r"\\server\share\a.mkv", "a.mkv", ""] {
        assert_eq!(of(other), None, "{other}");
    }
    let store = ResumeStore::load(dir.join("resume.json"));
    assert_eq!(begin(&path, &store), source_on(&path, disk.as_deref()));
    assert_eq!(playing(&path.to_uppercase()), source_on(&path, disk.as_deref()));
    assert!(!lost(&path) && may_save(&path, 120.0, 120.0));
    // Deleting or renaming a file that plays still works.
    std::fs::rename(&file, dir.join("B.mkv")).unwrap();
    assert!(!lost(&path));
    finish();
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}
