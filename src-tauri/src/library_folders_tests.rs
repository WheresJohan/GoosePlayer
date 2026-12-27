//! 0.8.2: the library's tracked folders, over real folders in `%TEMP%`.

use super::*;
use std::path::Path;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "gp-folders-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, relative: &str) -> PathBuf {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, relative).unwrap();
        path
    }

    fn text(&self, relative: &str) -> String {
        self.0.join(relative).to_string_lossy().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn listed(conn: &rusqlite::Connection) -> Vec<String> {
    let mut paths: Vec<String> = history::library_rows(conn, "", "title", 100, 0)
        .unwrap()
        .0
        .into_iter()
        .map(|row| row.path)
        .collect();
    paths.sort();
    paths
}

#[test]
fn one_folder_in_two_spellings_is_tracked_once_and_the_owner_is_told() {
    let mut settings = Settings::default();
    add_new_library_source(&mut settings, r"C:\Media\").unwrap();
    assert_eq!(settings.library_sources, vec![r"C:\Media"]);
    for again in [r"C:\Media", r"c:\media\", "C:/MEDIA"] {
        let text = add_new_library_source(&mut settings, again).unwrap_err();
        assert_eq!(text, "That folder is already in the library.", "{again}");
    }
    add_new_library_source(&mut settings, r"C:\Media2").unwrap();
    add_new_library_source(&mut settings, r"D:\").unwrap();
    assert_eq!(
        settings.library_sources,
        vec![r"C:\Media", r"C:\Media2", r"D:\"],
        "a drive keeps its slash"
    );
}

#[test]
fn a_folder_on_a_share_is_tracked_and_can_be_browsed() {
    let mut settings = Settings::default();
    add_new_library_source(&mut settings, r"\\NAS\Films\Series").unwrap();
    settings.validate();
    assert_eq!(settings.library_sources, vec![r"\\NAS\Films\Series"]);
    let shares = browsable_shares(&settings);
    assert!(browse::checked_folder(r"\\NAS\Films\Series\One", &shares).is_ok());
    assert!(browse::checked_folder(r"\\NAS\Films", &shares).is_err());
    assert!(settings.shares.is_empty(), "the side list gains no share");
    // A device path and a web address are not folders to keep.
    assert!(add_new_library_source(&mut settings, r"\\.\PhysicalDrive0").is_err());
    assert!(add_new_library_source(&mut settings, "https://example.invalid/films").is_err());
}

#[test]
fn a_full_library_says_so_instead_of_dropping_the_folder() {
    let mut settings = Settings::default();
    for index in 0..settings::MAX_SOURCES {
        add_new_library_source(&mut settings, &format!(r"C:\Library{index}")).unwrap();
    }
    let text = add_new_library_source(&mut settings, r"C:\OneMore").unwrap_err();
    assert!(text.contains("Untrack one first"), "{text}");
}

#[test]
fn tracked_folders_survive_a_disconnect_and_untracking_leaves_the_files() {
    let scratch = Scratch::new("life");
    let first = scratch.file(r"A\Same.mkv");
    let second = scratch.file(r"B\Same.mkv");
    let file = scratch.0.join("settings.json");
    let state = Mutex::new(Settings::default());
    let (a, b) = (scratch.text("A"), scratch.text("B"));
    for folder in [&a, &b] {
        with_settings_locked(&file, &state, |next| add_new_library_source(next, folder)).unwrap();
    }

    let conn = rusqlite::Connection::open_in_memory().unwrap();
    history::init_schema(&conn).unwrap();
    let both = vec![
        first.to_string_lossy().to_string(),
        second.to_string_lossy().to_string(),
    ];
    // A restart reads the list from the file.
    let restarted = settings::load_from(&file).library_sources;
    assert_eq!(restarted, vec![a.clone(), b.clone()]);
    scan_library_sources(&conn, &restarted).unwrap();
    assert_eq!(listed(&conn), both, "two files with one name are two rows");

    // B goes away: still tracked, still listed, marked as offline.
    std::fs::rename(&b, scratch.text("B-unplugged")).unwrap();
    let restarted = settings::load_from(&file).library_sources;
    assert_eq!(restarted, vec![a.clone(), b.clone()]);
    assert_eq!(offline_sources(restarted.clone()), vec![b.clone()]);
    assert!(scan_library_sources(&conn, &restarted).unwrap().incomplete);
    assert_eq!(listed(&conn), both);
    std::fs::rename(scratch.text("B-unplugged"), &b).unwrap();
    assert!(offline_sources(restarted).is_empty());

    // Untrack A, in another spelling: B stays, and A's file stays on disk.
    let (saved, ()) = with_settings_locked(&file, &state, |next| {
        next.library_sources
            .retain(|kept| !settings::same_source(kept, &format!(r"{}\", a.to_uppercase())));
        Ok(())
    })
    .unwrap();
    history::library_source_removed(&conn, &saved.library_sources).unwrap();
    assert_eq!(settings::load_from(&file).library_sources, vec![b.clone()]);
    assert_eq!(listed(&conn), both[1..]);
    assert!(first.is_file() && second.is_file());

    // Adding it again brings its files back.
    let (saved, ()) =
        with_settings_locked(&file, &state, |next| add_new_library_source(next, &a)).unwrap();
    scan_library_sources(&conn, &saved.library_sources).unwrap();
    assert_eq!(listed(&conn), both);
}

#[test]
fn a_folder_that_will_not_open_says_why() {
    let scratch = Scratch::new("why");
    let file = scratch.file("clip.mkv");
    assert_eq!(
        browse::list_folder(&file, 10).unwrap_err(),
        "That is a file, not a folder."
    );
    let denied = std::io::Error::from_raw_os_error(5);
    assert_eq!(
        browse::folder_error(&scratch.0, &denied),
        "Windows did not let GoosePlayer read that folder."
    );
    assert!(browse::folder_error(Path::new(r"\\NAS\Films"), &denied).contains("sign-in"));
    let Some(free) = ('D'..='Z')
        .map(|letter| format!(r"{letter}:\"))
        .find(|root| !Path::new(root).exists())
    else {
        return;
    };
    assert_eq!(
        browse::list_folder(&Path::new(&free).join("Films"), 10).unwrap_err(),
        "That drive is not connected."
    );
}

fn database() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    history::init_schema(&conn).unwrap();
    conn
}

/// One scan the way `library_scan` commits it.
fn scan(conn: &rusqlite::Connection, sources: &[String]) -> usize {
    let (epoch, revision) = history::library_allocate_scan(conn).unwrap();
    let (mut read, mut unread, mut files) = (Vec::new(), Vec::new(), Vec::new());
    for source in sources {
        let outcome = library_scan::scan_folder_full(Path::new(source));
        if outcome.complete { &mut read } else { &mut unread }.push(source.clone());
        files.extend(outcome.files.into_iter().map(|file| history::LibraryScanFile {
            path: file.path,
            title: file.title,
            kind: file.kind,
            year: file.year,
            size: file.size,
            file_time: file.file_time,
        }));
    }
    history::library_commit_folder_scan(conn, epoch, revision, &files, Some((&read, &unread)))
        .unwrap()
        .expect("the scan is current")
}

fn row(conn: &rusqlite::Connection, path: &str) -> history::LibraryRow {
    let (rows, _) = history::library_rows(conn, "", "title", 100, 0).unwrap();
    rows.into_iter().find(|row| row.path == path).expect(path)
}

fn fix_match(conn: &rusqlite::Connection, path: &str, tmdb: i64) {
    let id = row(conn, path).id;
    history::library_set_match(conn, id, tmdb, &format!("{tmdb}.jpg"), Some("Chosen"), Some(1999))
        .unwrap();
}

fn is_chosen(conn: &rusqlite::Connection, path: &str, tmdb: i64) -> bool {
    let row = row(conn, path);
    row.tmdb_id == Some(tmdb)
        && row.title == "Chosen"
        && row.year == Some(1999)
        && row.poster == format!("{tmdb}.jpg")
}

#[test]
fn a_chosen_match_comes_back_with_its_folder_in_any_spelling() {
    let scratch = Scratch::new("match");
    let film = scratch.file(r"A\Film.mkv").to_string_lossy().to_string();
    let changed = scratch.file(r"A\Changed.mkv").to_string_lossy().to_string();
    let conn = database();
    let a = vec![scratch.text("A")];
    scan(&conn, &a);
    fix_match(&conn, &film, 7);
    fix_match(&conn, &changed, 8);

    history::library_source_removed(&conn, &[]).unwrap();
    assert!(listed(&conn).is_empty());
    std::fs::write(&changed, "another film under the same name").unwrap();

    let spelled = vec![a[0].to_uppercase()];
    scan(&conn, &spelled);
    let film_now = listed(&conn).into_iter().find(|path| path.ends_with("Film.mkv")).unwrap();
    assert!(is_chosen(&conn, &film_now, 7));
    let changed_now = listed(&conn).into_iter().find(|path| path.ends_with("Changed.mkv")).unwrap();
    assert_eq!(row(&conn, &changed_now).tmdb_id, None, "a replaced file is matched anew");

    // Untracked and added again a second time, then back to the first spelling
    // while it is tracked: still one row, still the same match.
    history::library_source_removed(&conn, &[]).unwrap();
    scan(&conn, &spelled);
    scan(&conn, &a);
    assert_eq!(listed(&conn).len(), 2);
    assert!(is_chosen(&conn, &film, 7));
}

#[test]
fn an_overlapping_folder_keeps_its_rows_history_and_resume_position() {
    let scratch = Scratch::new("overlap");
    let outer = scratch.file(r"A\One.mkv").to_string_lossy().to_string();
    let inner = scratch.file(r"A\Sub\Two.mkv").to_string_lossy().to_string();
    let conn = database();
    let (a, sub) = (scratch.text("A"), scratch.text(r"A\Sub"));
    scan(&conn, &[a.clone(), sub.clone()]);
    fix_match(&conn, &outer, 1);
    fix_match(&conn, &inner, 2);
    let id = row(&conn, &inner).id;
    for path in [&outer, &inner] {
        let record = history::HistoryRecord {
            source: path.clone(),
            title: "Watched".into(),
            kind: "file".into(),
            position: 30.0,
            duration: 100.0,
        };
        history::record(&conn, &record).unwrap();
    }

    history::library_source_removed(&conn, &[sub.clone()]).unwrap();
    assert_eq!(listed(&conn), vec![inner.clone()]);
    assert_eq!(row(&conn, &inner).id, id, "the covered row was never touched");
    scan(&conn, &[sub.clone()]);
    assert!(is_chosen(&conn, &inner, 2));
    assert_eq!(history::recent(&conn, 10).unwrap().len(), 2, "history stays");

    scan(&conn, &[sub, a]);
    assert!(is_chosen(&conn, &outer, 1));
    assert!((row(&conn, &outer).progress - 0.3).abs() < 0.001, "and so does the progress");
    assert!(Path::new(&outer).is_file() && Path::new(&inner).is_file());
}

#[test]
fn an_offline_folder_keeps_its_rows_while_the_others_stay_up_to_date() {
    let scratch = Scratch::new("offline");
    let keep = scratch.file(r"A\Keep.mkv").to_string_lossy().to_string();
    let gone = scratch.file(r"A\Gone.mkv").to_string_lossy().to_string();
    let away = scratch.file(r"B\Away.mkv").to_string_lossy().to_string();
    let conn = database();
    let sources = vec![scratch.text("A"), scratch.text("B")];
    scan(&conn, &sources);
    fix_match(&conn, &away, 5);

    std::fs::rename(&sources[1], scratch.text("B-unplugged")).unwrap();
    std::fs::remove_file(&gone).unwrap();
    assert_eq!(scan(&conn, &sources), 1);
    assert_eq!(listed(&conn), vec![keep.clone(), away.clone()]);
    assert!(is_chosen(&conn, &away, 5));

    // Untracked while it is away, connected again, tracked again.
    history::library_source_removed(&conn, &sources[..1]).unwrap();
    assert_eq!(listed(&conn), vec![keep.clone()]);
    std::fs::rename(scratch.text("B-unplugged"), &sources[1]).unwrap();
    scan(&conn, &sources);
    assert!(is_chosen(&conn, &away, 5));
}

#[test]
fn a_file_is_kept_when_any_folder_over_it_could_not_be_read() {
    let conn = database();
    for path in [r"D:\Films\Sub\A.mkv", r"D:\Films\B.mkv", r"D:\Films2\C.mkv"] {
        history::library_upsert(&conn, path, "T", "film", None, 1, 1).unwrap();
    }
    let commit = |read: &[String], unread: &[String], current: bool| {
        let (epoch, revision) = history::library_allocate_scan(&conn).unwrap();
        history::library_commit_folder_scan(
            &conn, epoch, revision, &[], current.then_some((read, unread)),
        )
        .unwrap()
    };
    let films = vec![r"D:\Films".to_string()];
    let others = vec![r"D:\Films\Sub".to_string(), r"D:\Films2".to_string()];
    assert_eq!(commit(&films, &others, false), Some(0), "a scan out of date removes nothing");
    assert_eq!(commit(&films, &others, true), Some(1));
    assert_eq!(listed(&conn), vec![r"D:\Films2\C.mkv", r"D:\Films\Sub\A.mkv"]);
}

#[test]
fn a_scan_that_notices_the_untracked_folder_first_keeps_its_matches_too() {
    // Another window saved the shorter list; its own clean-up has not run yet.
    let scratch = Scratch::new("race");
    let film = scratch.file(r"A\Film.mkv").to_string_lossy().to_string();
    scratch.file(r"B\Other.mkv");
    let conn = database();
    let sources = vec![scratch.text("A"), scratch.text("B")];
    scan(&conn, &sources);
    fix_match(&conn, &film, 3);
    assert_eq!(scan(&conn, &sources[1..]), 1);
    scan(&conn, &sources);
    assert!(is_chosen(&conn, &film, 3));
}

#[test]
fn untracking_and_remove_from_recent_do_not_touch_each_other() {
    let scratch = Scratch::new("recent");
    let first = scratch.file(r"A\Same.mkv").to_string_lossy().to_string();
    let second = scratch.file(r"B\Same.mkv").to_string_lossy().to_string();
    let conn = database();
    let both = vec![scratch.text("A"), scratch.text("B")];
    scan(&conn, &both);
    fix_match(&conn, &first, 7);
    let play = |source: &str, position: f64| {
        let record = history::HistoryRecord {
            source: source.into(),
            title: "Same".into(),
            kind: "file".into(),
            position,
            duration: 100.0,
        };
        history::record(&conn, &record).unwrap().id
    };
    let hidden = play(&first, 99.0);
    play(&second, 40.0);
    let watched = row(&conn, &first).watched;
    assert!(watched);
    let store = resume::ResumeStore::load(scratch.0.join("resume.json"));
    history::remove_recent(&conn, &store, hidden).unwrap();

    let recent = || -> Vec<String> {
        history::recent(&conn, 10).unwrap().into_iter().map(|entry| entry.source).collect()
    };
    assert_eq!(listed(&conn).len(), 2, "removing from Recent leaves the library alone");
    history::library_source_removed(&conn, &both[1..]).unwrap();
    assert_eq!(listed(&conn), [second.clone()]);
    assert_eq!(recent(), [second.clone()], "untracking does not change Recent");

    scan(&conn, &both);
    assert!(is_chosen(&conn, &first, 7));
    assert!(row(&conn, &first).watched, "the watched state comes back with the folder");
    assert_eq!(recent(), [second], "tracking again does not bring the entry back");
}
