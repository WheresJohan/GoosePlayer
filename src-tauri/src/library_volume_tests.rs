//! 0.8.2: another disk under the drive letter of a tracked folder. The folders
//! are real ones in `%TEMP%`; the disk's identity is given by the test.

use super::*;
use std::cell::Cell;
use std::path::Path;

const OURS: &str = "0000000a";
const OTHER: &str = "0000000b";

struct Bench {
    dir: PathBuf,
    conn: rusqlite::Connection,
    settings: Settings,
}

impl Bench {
    fn new(tag: &str, folders: &[&str]) -> Self {
        let name = format!("gp-volume-{tag}-{}-{}", std::process::id(), now_ms());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        history::init_schema(&conn).unwrap();
        let mut settings = Settings::default();
        for folder in folders {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            add_new_library_source(&mut settings, &dir.join(folder).to_string_lossy()).unwrap();
        }
        Self { dir, conn, settings }
    }

    fn path(&self, relative: &str) -> String {
        self.dir.join(relative).to_string_lossy().to_string()
    }

    fn write(&self, relative: &str, text: &str) -> String {
        let path = self.dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        self.path(relative)
    }

    fn swap(&self, a: &str, b: &str) {
        std::fs::rename(self.dir.join(a), self.dir.join("moving")).unwrap();
        std::fs::rename(self.dir.join(b), self.dir.join(a)).unwrap();
        std::fs::rename(self.dir.join("moving"), self.dir.join(b)).unwrap();
    }

    /// The way `library_scan` reads, commits and remembers.
    fn scan(&mut self, disk: impl Fn(&Path) -> Option<String>) -> SourcesRead {
        let (epoch, revision) = history::library_allocate_scan(&self.conn).unwrap();
        let pass = read_library_sources(&self.conn, &self.settings, disk, || true)
            .unwrap()
            .unwrap();
        let files: Vec<_> = pass
            .files
            .iter()
            .map(|file| history::LibraryScanFile {
                path: file.path.clone(),
                title: file.title.clone(),
                kind: file.kind.clone(),
                year: file.year,
                size: file.size,
                file_time: file.file_time,
            })
            .collect();
        let folders = Some((&pass.read[..], &pass.unread[..]));
        history::library_commit_folder_scan(&self.conn, epoch, revision, &files, folders)
            .unwrap()
            .expect("the scan is current");
        for (source, volume) in &pass.volumes {
            self.settings.remember_volume(source, volume.clone());
        }
        pass
    }

    /// Settings go through the file, as at a restart.
    fn restart(&mut self) {
        let file = self.dir.join("settings.json");
        settings::save_to(&file, &self.settings).unwrap();
        self.settings = settings::load_from(&file);
    }

    fn rows(&self) -> Vec<history::LibraryRow> {
        let mut rows = history::library_rows(&self.conn, "", "title", 100, 0).unwrap().0;
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        rows
    }

    fn paths(&self) -> Vec<String> {
        self.rows().into_iter().map(|row| row.path).collect()
    }

    fn fix(&self, path: &str, tmdb: i64) {
        let id = self.rows().into_iter().find(|row| row.path == path).unwrap().id;
        history::library_set_match(&self.conn, id, tmdb, "p.jpg", Some("Chosen"), Some(1999))
            .unwrap();
    }

    fn matched(&self, path: &str) -> Option<i64> {
        self.rows().into_iter().find(|row| row.path == path).and_then(|row| row.tmdb_id)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn on(disk: &'static str) -> impl Fn(&Path) -> Option<String> {
    move |_| Some(disk.to_string())
}

#[test]
fn another_disk_under_the_same_letter_changes_nothing_and_the_first_one_can_return() {
    let mut bench = Bench::new("swap", &["E"]);
    let same = bench.write(r"E\Same.mkv", "ours");
    let only = bench.write(r"E\Only here.mkv", "ours");
    bench.write(r"other\Same.mkv", "a longer film of somebody else");
    bench.write(r"other\Stranger.mkv", "stranger");
    bench.scan(on(OURS));
    bench.fix(&same, 7);
    bench.fix(&only, 8);
    let before = serde_json::to_value(bench.rows()).unwrap();

    bench.swap("E", "other");
    for _ in 0..2 {
        bench.restart();
        let pass = bench.scan(on(OTHER));
        assert_eq!(pass.refused, bench.settings.library_sources);
        assert!(pass.files.is_empty());
        assert_eq!(serde_json::to_value(bench.rows()).unwrap(), before);
        assert_eq!(bench.settings.volume_of(&bench.path("E")), Some(OURS));
    }

    // Back again: readable, and a file deleted there leaves as always.
    bench.swap("E", "other");
    std::fs::remove_file(&only).unwrap();
    let pass = bench.scan(on(OURS));
    assert!(pass.refused.is_empty() && pass.unread.is_empty());
    assert_eq!(bench.paths(), [same.clone()]);
    assert_eq!(bench.matched(&same), Some(7));
}

#[test]
fn a_disk_changed_during_the_scan_is_not_taken_over() {
    let mut bench = Bench::new("during", &["E"]);
    let film = bench.write(r"E\Film.mkv", "ours");
    bench.scan(on(OURS));
    std::fs::rename(&film, bench.path(r"E\Other.mkv")).unwrap();
    let asked = Cell::new(0);
    let pass = bench.scan(|_| {
        asked.set(asked.get() + 1);
        Some(if asked.get() == 1 { OURS } else { OTHER }.to_string())
    });
    assert_eq!(pass.refused.len(), 1);
    assert_eq!(bench.paths(), [film]);
}

#[test]
fn a_known_disk_without_an_answer_keeps_its_entries() {
    let mut bench = Bench::new("silent", &["E"]);
    let film = bench.write(r"E\Film.mkv", "ours");
    bench.scan(on(OURS));
    std::fs::remove_file(&film).unwrap();
    assert_eq!(bench.scan(|_| None).refused.len(), 1);
    assert_eq!(bench.paths(), [film.clone()]);
    // Unplugged: offline, not another disk.
    std::fs::rename(bench.path("E"), bench.path("gone")).unwrap();
    let pass = bench.scan(|_| None);
    assert_eq!((pass.refused.len(), pass.unread.len()), (0, 1));
    assert_eq!(bench.paths(), [film]);
}

#[test]
fn a_share_without_an_identity_works_as_before() {
    let mut bench = Bench::new("share", &["S"]);
    bench.write(r"S\One.mkv", "1");
    bench.scan(|_| None);
    std::fs::remove_file(bench.path(r"S\One.mkv")).unwrap();
    let two = bench.write(r"S\Two.mkv", "2");
    let pass = bench.scan(|_| None);
    assert!(pass.unread.is_empty() && pass.volumes.is_empty());
    assert_eq!(bench.paths(), [two]);
}

#[test]
fn a_folder_from_an_older_version_gets_its_disk_only_when_its_files_are_there() {
    let mut bench = Bench::new("legacy", &["E"]);
    let same = bench.write(r"E\Same.mkv", "ours");
    let old = bench.write(r"E\Old.mkv", "ours");
    bench.write(r"other\Same.mkv", "a longer film of somebody else");
    bench.scan(|_| None);
    bench.fix(&same, 7);
    assert!(bench.settings.library_volumes.is_empty());

    // The wrong disk is there at the first start of the new version.
    bench.swap("E", "other");
    let pass = bench.scan(on(OTHER));
    assert_eq!((pass.refused.len(), pass.volumes.len()), (1, 0));
    assert_eq!(bench.matched(&same), Some(7));
    assert_eq!(bench.paths().len(), 2);

    // The right one: remembered, and an ordinary deletion counts at once.
    bench.swap("E", "other");
    std::fs::remove_file(&old).unwrap();
    bench.scan(on(OURS));
    bench.restart();
    assert_eq!(bench.settings.volume_of(&bench.path("E")), Some(OURS));
    assert_eq!(bench.paths(), [same.clone()]);
    bench.swap("E", "other");
    assert_eq!(bench.scan(on(OTHER)).refused.len(), 1);
    assert_eq!(bench.matched(&same), Some(7));
}

#[test]
fn untracking_forgets_the_disk_and_a_stale_page_cannot_change_it() {
    let mut bench = Bench::new("again", &["E", "F"]);
    let film = bench.write(r"E\Film.mkv", "film");
    bench.scan(on(OURS));
    bench.fix(&film, 7);
    let page = Settings::default();
    let merged = settings_with_current_native_fields(page, &bench.settings);
    assert_eq!(merged.library_volumes, bench.settings.library_volumes);

    let folder = bench.path("E");
    bench.settings.library_sources.retain(|kept| *kept != folder);
    bench.settings.validate();
    history::library_source_removed(&bench.conn, &bench.settings.library_sources).unwrap();
    assert_eq!(bench.settings.volume_of(&folder), None);
    assert_eq!(bench.settings.volume_of(&bench.path("F")), Some(OURS));

    // The owner's own choice: the folder is taken as it is now.
    add_new_library_source(&mut bench.settings, &folder.to_uppercase()).unwrap();
    assert!(bench.scan(on(OTHER)).refused.len() == 1, "F is still on the first disk");
    assert_eq!(bench.settings.volume_of(&folder), Some(OTHER));
    assert_eq!(bench.rows()[0].tmdb_id, Some(7), "the saved match is back");
}

#[test]
fn a_refused_folder_inside_a_readable_one_is_left_alone() {
    let mut bench = Bench::new("nested", &["E", r"E\Disk"]);
    let outer = bench.write(r"E\Outer.mkv", "outer");
    let inner = bench.write(r"E\Disk\Inner.mkv", "inner");
    bench.scan(on(OURS));
    bench.fix(&inner, 7);
    std::fs::remove_file(&outer).unwrap();
    std::fs::write(&inner, "another film").unwrap();
    bench.write(r"E\Disk\Stranger.mkv", "stranger");
    let mounted = bench.path(r"E\Disk");
    bench.scan(|folder| Some(if folder == Path::new(&mounted) { OTHER } else { OURS }.into()));
    assert_eq!(bench.paths(), [inner.clone()]);
    assert_eq!(bench.matched(&inner), Some(7));
}

#[test]
fn the_page_is_told_about_a_folder_on_another_disk() {
    let mut bench = Bench::new("page", &["E", "F"]);
    let (e, f) = (bench.path("E"), bench.path("F"));
    bench.settings.remember_volume(&e, OURS.into());
    bench.settings.remember_volume(&f, OTHER.into());
    assert_eq!(away_sources(&bench.settings, |_| Some(OURS.into())), [f]);
    assert_eq!(away_sources(&bench.settings, |_| None).len(), 2);
    bench.settings.library_volumes.clear();
    assert!(away_sources(&bench.settings, |_| None).is_empty());
}

#[cfg(windows)]
#[test]
fn windows_names_the_disk_of_a_folder() {
    let bench = Bench::new("real", &[r"E\Deep"]);
    let disk = volume::id(&bench.dir).expect("a local disk has a number");
    assert_eq!(volume::id(bench.path(r"E\Deep").as_ref()), Some(disk));
    assert_eq!(volume::id(bench.path("missing").as_ref()), None);
    assert_eq!(volume::id(Path::new(r"\\localhost\share\Films")), None);
    assert_eq!(volume::id(Path::new("//localhost/share")), None);
}

/// The question asked before a Library file starts or is queued.
fn away_for(bench: &Bench, path: &str, volume: fn(&Path) -> Option<String>) -> Vec<String> {
    let mut settings = bench.settings.clone();
    keep_sources_holding(&mut settings, path);
    away_sources(&settings, volume)
}

#[test]
fn a_file_is_refused_only_while_its_own_folder_is_on_another_disk() {
    let ours = |_: &Path| Some(OURS.to_string());
    let mut bench = Bench::new("start", &["Films", "Films2"]);
    let film = bench.write("Films\\Same.mkv", "ours");
    let near = bench.write("Films2\\Same.mkv", "near");
    bench.scan(ours);
    bench.restart();
    let folder = bench.path("Films");
    let swapped: fn(&Path) -> Option<String> =
        |path| Some(if path.ends_with("Films") { OTHER } else { OURS }.to_string());

    assert!(away_for(&bench, &film, |_| Some(OURS.into())).is_empty());
    // No scan in between: the disk is read at the question itself.
    assert_eq!(away_for(&bench, &film, swapped), [folder.clone()]);
    assert_eq!(away_for(&bench, &film.to_uppercase(), swapped), [folder.clone()]);
    assert!(away_for(&bench, &near, swapped).is_empty());
    assert!(away_for(&bench, &bench.path("Elsewhere\\Same.mkv"), swapped).is_empty());
    assert!(away_for(&bench, &film, |_| Some(OURS.into())).is_empty());

    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(away_for(&bench, &film, |_| Some(OURS.into())), [folder]);
}
