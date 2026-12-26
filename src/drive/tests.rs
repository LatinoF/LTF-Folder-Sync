//! The files of a drive, without the drive itself.

use super::files::{Files, Handle, Refusal};
use crate::sync::local::Local;
use crate::sync::{Control, Entry, Error, Listing, Mark, Result as Done, Rules, Store};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

type Drive = Arc<Files>;

fn drive(store: Box<dyn Store>, cache: &Path) -> Drive {
    let files = Files::open(store, cache, Box::new(|| {})).unwrap();
    Arc::new(files.settling(Duration::from_millis(20)))
}

/// Uploads run while `work` does.
fn running<T>(files: &Drive, work: impl FnOnce() -> T) -> T {
    let threads = files.threads();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    files.stop();
    threads
        .into_iter()
        .for_each(|thread| thread.join().unwrap());
    files.clear();
    done.unwrap_or_else(|error| std::panic::resume_unwind(error))
}

fn settled(files: &Files) {
    let end = Instant::now() + Duration::from_secs(60);
    while files.progress().waiting > 0 {
        assert!(Instant::now() < end, "{:?}", files.progress());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn save(files: &Files, path: &str, text: &[u8]) {
    let handle = match files.create(path, false) {
        Err(Refusal::Exists) => {
            let handle = files.open_path(path).unwrap();
            files.set_size(&handle, 0).unwrap();
            handle
        }
        created => created.unwrap(),
    };
    for (index, part) in text.chunks(70_000).enumerate() {
        let at = index as u64 * 70_000;
        assert_eq!(files.write(&handle, Some(at), false, part), Ok(part.len()));
    }
    files.close(handle);
}

fn read(files: &Files, handle: &Handle, start: u64, length: usize) -> Vec<u8> {
    let mut data = vec![0; length];
    let read = files.read(handle, start, &mut data).unwrap();
    data.truncate(read);
    data
}

fn text(files: &Files, path: &str) -> Vec<u8> {
    let handle = files.open_path(path).unwrap();
    let mut all = Vec::new();
    while (all.len() as u64) < files.info(&handle).size {
        all.extend(read(files, &handle, all.len() as u64, 100_000));
    }
    files.close(handle);
    all
}

fn names(files: &Files, path: &str) -> Vec<String> {
    let found = files.list(path).unwrap().into_iter();
    found
        .map(|info| info.path + if info.dir { "/" } else { "" })
        .collect()
}

fn rename(files: &Files, from: &str, to: &str, replace: bool) -> Result<(), Refusal> {
    let handle = files.open_path(from).unwrap();
    let done = files.rename(&handle, to, replace);
    files.close(handle);
    done
}

/// Whatever programs do with a drive, on any kind of place. `again` opens the
/// same place without the drive, to see what is really there.
pub fn exercise(store: Box<dyn Store>, again: &dyn Fn() -> Box<dyn Store>) {
    let cache = tempfile::tempdir().unwrap();
    store.make_root().unwrap();
    let files = drive(store, cache.path());
    let there = |path: &str| -> Option<Vec<u8>> {
        let store = again();
        let entry = store.single(path).ok()?;
        if entry.mark.size == 0 {
            return Some(Vec::new());
        }
        Some(store.read(&entry, 0, entry.mark.size).unwrap())
    };
    let large: Vec<u8> = (0..5_300_000u32).map(|at| (at / 7 % 251) as u8).collect();
    running(&files, || {
        files.close(files.create("Docs", true).unwrap());
        files.close(files.create("Docs/Sub", true).unwrap());
        assert_eq!(files.create("docs", true).err(), Some(Refusal::Exists));
        assert_eq!(files.create("none/x", false).err(), Some(Refusal::NoFolder));
        save(&files, "Docs/a.txt", b"first");
        save(&files, "Docs/empty", b"");
        save(&files, "Docs/large.bin", &large);
        // Seen at once, before they are uploaded.
        assert_eq!(
            names(&files, "docs"),
            ["Docs/a.txt", "Docs/empty", "Docs/large.bin", "Docs/Sub/"]
        );
        assert_eq!(text(&files, "DOCS/A.TXT"), b"first");
        settled(&files);
        assert_eq!(there("Docs/a.txt").unwrap(), b"first");
        assert_eq!(there("Docs/empty").unwrap(), b"");
        assert!(there("Docs/large.bin").unwrap() == large);
    });

    // Another start: nothing is on this PC any more.
    let files = drive(again(), cache.path());
    running(&files, || {
        let handle = files.open_path("Docs/large.bin").unwrap();
        for start in [5_299_990, 3_000_001, 0, 1_048_570, 2_097_152] {
            let end = large.len().min(start + 65_536);
            assert!(read(&files, &handle, start as u64, 65_536) == large[start..end]);
        }
        let mut more = [0; 10];
        let end = files.read(&handle, large.len() as u64, &mut more);
        assert_eq!(end, Err(Refusal::EndOfFile));
        files.close(handle);
        assert!(text(&files, "Docs/large.bin") == large);

        // A change in the middle keeps the rest, one at the end adds.
        let mut expected = large.clone();
        let handle = files.open_path("Docs/large.bin").unwrap();
        files
            .write(&handle, Some(2_000_000), false, b"here")
            .unwrap();
        files.write(&handle, None, false, b"end").unwrap();
        files.close(handle);
        expected[2_000_000..2_000_004].copy_from_slice(b"here");
        expected.extend(b"end");
        settled(&files);
        assert!(there("Docs/large.bin").unwrap() == expected);

        // The way Office saves: a new file takes the place of the old one.
        save(&files, "Docs/~new.tmp", b"second version");
        rename(&files, "Docs/a.txt", "Docs/~old.tmp", false).unwrap();
        rename(&files, "Docs/~new.tmp", "Docs/a.txt", false).unwrap();
        files.can_delete("Docs/~old.tmp").unwrap();
        files.delete("Docs/~old.tmp").unwrap();
        settled(&files);
        assert_eq!(there("Docs/a.txt").unwrap(), b"second version");
        // And the way others do, with one step.
        save(&files, "Docs/new", b"third");
        assert_eq!(
            rename(&files, "Docs/new", "Docs/a.txt", false),
            Err(Refusal::Exists)
        );
        rename(&files, "Docs/new", "Docs/a.txt", true).unwrap();
        settled(&files);
        assert_eq!(there("Docs/a.txt").unwrap(), b"third");
        assert!(there("Docs/new").is_none());

        // To another folder, and a folder with a file that is on its way.
        rename(&files, "Docs/a.txt", "Docs/Sub/b.txt", false).unwrap();
        save(&files, "Docs/Sub/late", b"late");
        rename(&files, "Docs/Sub", "Moved", false).unwrap();
        rename(&files, "Moved", "moved", false).unwrap();
        assert_eq!(names(&files, "moved"), ["moved/b.txt", "moved/late"]);
        settled(&files);
        assert_eq!(there("moved/b.txt").unwrap(), b"third");
        assert_eq!(there("moved/late").unwrap(), b"late");

        assert_eq!(files.can_delete("moved"), Err(Refusal::NotEmpty));
        for path in ["moved/b.txt", "moved/late", "moved"] {
            files.can_delete(path).unwrap();
            files.delete(path).unwrap();
        }
        assert_eq!(names(&files, ""), ["Docs/"]);
        assert_eq!(files.look("moved").err(), Some(Refusal::Missing));
        assert!(there("moved").is_none());
    });
}

#[test]
fn a_folder_works_as_a_drive() {
    let folder = tempfile::tempdir().unwrap();
    let open = || -> Box<dyn Store> { Box::new(Local::new(folder.path(), false)) };
    exercise(open(), &open);
}

fn local() -> (tempfile::TempDir, tempfile::TempDir, Drive) {
    let (folder, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let files = drive(Box::new(Local::new(folder.path(), false)), cache.path());
    (folder, cache, files)
}

fn inside(folder: &Path) -> Vec<(String, String)> {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            (entry.file_name().into_string().unwrap(), text)
        })
        .collect();
    found.sort();
    found
}

#[test]
fn what_was_not_uploaded_survives_the_end() {
    let (folder, cache, files) = local();
    save(&files, "a", b"kept");
    // Still being written when everything ends: half a file is worth nothing.
    let open = files.create("half", false).unwrap();
    files.write(&open, Some(0), false, b"ha").unwrap();
    assert!(files.busy());
    files.clear();
    drop((open, files));
    assert!(inside(folder.path()).is_empty());

    let files = drive(Box::new(Local::new(folder.path(), false)), cache.path());
    assert_eq!(text(&files, "a"), b"kept");
    running(&files, || settled(&files));
    assert_eq!(inside(folder.path()), [("a".into(), "kept".into())]);
    drop(files);
    assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
}

#[test]
fn a_change_by_somebody_else_is_not_lost() {
    let (folder, cache, _) = local();
    std::fs::write(folder.path().join("a.txt"), "old").unwrap();
    std::fs::write(folder.path().join("b.txt"), "old").unwrap();
    std::fs::create_dir(folder.path().join("d")).unwrap();
    std::fs::write(folder.path().join("d/c.txt"), "old").unwrap();
    let files = drive(Box::new(Local::new(folder.path(), false)), cache.path());
    let late = |path: &str| {
        let handle = files.open_path(path).unwrap();
        files
            .write(&handle, Some(0), false, b"mine, longer")
            .unwrap();
        handle
    };
    let handles = ["a.txt", "b.txt", "d/c.txt"].map(late);
    std::fs::write(folder.path().join("a.txt"), "theirs").unwrap();
    std::fs::remove_file(folder.path().join("b.txt")).unwrap();
    std::fs::remove_dir_all(folder.path().join("d")).unwrap();
    handles.into_iter().for_each(|handle| files.close(handle));
    running(&files, || settled(&files));
    let found = inside(folder.path());
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].0.starts_with("a (conflict ") && found[0].0.ends_with(").txt"));
    assert_eq!(found[0].1, "mine, longer");
    assert_eq!(found[1], ("a.txt".into(), "theirs".into()));
    assert_eq!(found[2], ("b.txt".into(), "mine, longer".into()));
    let deep = std::fs::read_to_string(folder.path().join("d/c.txt")).unwrap();
    assert_eq!(deep, "mine, longer");
}

#[test]
fn deleted_files_are_not_moved_to_a_bin_in_the_account() {
    let (_folder, _cache, files) = local();
    let bin = files.create("$RECYCLE.BIN", true);
    assert_eq!(bin.err(), Some(Refusal::Denied));
}

#[test]
fn many_programs_at_once() {
    let (folder, _cache, files) = local();
    running(&files, || {
        std::thread::scope(|scope| {
            for worker in 0..8 {
                let files = &files;
                scope.spawn(move || {
                    for round in 0..15 {
                        let path = format!("{}", (worker + round) % 5);
                        let content = format!("{worker} {round}").repeat(200);
                        match worker % 4 {
                            0 | 1 => {
                                let handle = match files.create(&path, false) {
                                    Ok(handle) => handle,
                                    Err(_) => match files.open_path(&path) {
                                        Ok(handle) => handle,
                                        Err(_) => continue,
                                    },
                                };
                                let _ = files.write(&handle, Some(0), false, content.as_bytes());
                                files.close(handle);
                            }
                            2 => {
                                if let Ok(handle) = files.open_path(&path) {
                                    let _ = files.read(&handle, 0, &mut [0; 5000]);
                                    let _ = files.rename(&handle, &format!("{path}x"), true);
                                    files.close(handle);
                                }
                            }
                            _ => {
                                let _ = files.list("");
                                let _ = files.delete(&path);
                            }
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
            }
        });
        settled(&files);
        let shown: Vec<_> = names(&files, "");
        let real: Vec<_> = inside(folder.path())
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| !name.contains("(conflict"))
            .collect();
        let shown: Vec<_> = shown
            .into_iter()
            .filter(|name| !name.contains("(conflict") && !name.ends_with('/'))
            .collect();
        assert_eq!(shown, real);
    });
}

#[test]
fn entries_can_be_written_down() {
    let entry = Entry {
        path: "a".into(),
        dir: false,
        mark: Default::default(),
        id: "1".into(),
    };
    let text = serde_json::to_string(&entry).unwrap();
    assert_eq!(serde_json::from_str::<Entry>(&text).unwrap(), entry);
}

/// A place far away that gives each connection a part of the speed, and
/// sometimes breaks off.
struct Slow {
    place: Local,
    reads: AtomicU32,
    sent: Arc<AtomicU64>,
    /// Until it answers.
    wait: Duration,
    breaks: bool,
}

impl Store for Slow {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Done<Listing> {
        self.place.list(rules, control)
    }
    fn folders(&self, path: &str) -> Done<Vec<String>> {
        self.place.folders(path)
    }
    fn make_root(&self) -> Done<()> {
        self.place.make_root()
    }
    fn make_folder(&self, path: &str) -> Done<()> {
        self.place.make_folder(path)
    }
    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Done<()> {
        self.place.get(entry, to, control)
    }
    fn put(
        &self,
        path: &str,
        from: &Path,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Done<Mark> {
        self.place.put(path, from, time, old, control)
    }
    fn delete(&self, entry: &Entry) -> Done<()> {
        self.place.delete(entry)
    }
    fn rename(&self, entry: &Entry, to: &str) -> Done<Mark> {
        self.place.rename(entry, to)
    }
    fn inside(&self, path: &str) -> Done<Vec<Entry>> {
        self.place.inside(path)
    }
    fn single(&self, path: &str) -> Done<Entry> {
        self.place.single(path)
    }
    fn read(&self, entry: &Entry, start: u64, length: u64) -> Done<Vec<u8>> {
        self.place.read(entry, start, length)
    }
    fn stream(
        &self,
        entry: &Entry,
        start: u64,
        length: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Done<()> {
        const PIECE: usize = 60_000;
        std::thread::sleep(self.wait);
        let breaks = self.breaks && self.reads.fetch_add(1, Ordering::Relaxed) % 7 == 3;
        let all = self.place.read(entry, start, length)?;
        for (index, piece) in all.chunks(PIECE).enumerate() {
            // 3 MB per second.
            std::thread::sleep(Duration::from_millis(20));
            if breaks && index == 10 {
                return Err(Error::other("broken off"));
            }
            self.sent.fetch_add(piece.len() as u64, Ordering::Relaxed);
            if !take(piece) {
                break;
            }
        }
        Ok(())
    }
    fn shift(&self, entry: &Entry, to: &str) -> Done<()> {
        self.place.shift(entry, to)
    }
}

/// A film that needs twice the speed of one connection.
fn play(wait: u64, breaks: bool) {
    const SPEED: u64 = 6_000_000;
    const STEP: usize = 250_000;
    let (folder, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let film: Vec<u8> = (0..120_000_000u32).map(|at| (at / 9 % 241) as u8).collect();
    std::fs::write(folder.path().join("film.mkv"), &film).unwrap();
    let slow = Slow {
        breaks,
        ..far(folder.path(), wait)
    };
    let files = drive(Box::new(slow), cache.path());
    running(&files, || {
        let handle = files.open_path("film.mkv").unwrap();
        // Players look at the end first, where the index of many films is.
        read(&files, &handle, film.len() as u64 - 50_000, 50_000);
        // From the start, then after a jump.
        for from in [0, 70_000_000] {
            let mut late = Duration::ZERO;
            let mut begin = None;
            for step in 0..(36_000_000 / STEP) {
                let at = from + step * STEP;
                assert!(read(&files, &handle, at as u64, STEP) == film[at..at + STEP]);
                // Players have some seconds ready before they show anything.
                if at - from < 9_000_000 {
                    continue;
                }
                let begin = *begin.get_or_insert_with(Instant::now);
                let due =
                    begin + Duration::from_secs_f64((at - from - 9_000_000) as f64 / SPEED as f64);
                late = late.max(Instant::now().saturating_duration_since(due));
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
            assert!(late < Duration::from_millis(1_000), "{late:?} late");
        }
        files.close(handle);
    });
}

#[test]
fn a_video_plays_when_downloads_break_off() {
    play(100, true);
}

#[test]
fn a_video_plays_when_the_server_answers_late() {
    play(1_500, false);
}

/// Reads like a program that copies, 256 KB at a time.
fn copy(files: &Files, path: &str) -> Vec<u8> {
    let handle = files.open_path(path).unwrap();
    let size = files.info(&handle).size;
    let mut all = Vec::new();
    while (all.len() as u64) < size {
        all.extend(read(files, &handle, all.len() as u64, 262_144));
    }
    files.close(handle);
    all
}

fn far(folder: &Path, wait: u64) -> Slow {
    Slow {
        place: Local::new(folder, false),
        reads: Default::default(),
        sent: Default::default(),
        wait: Duration::from_millis(wait),
        breaks: false,
    }
}

#[test]
fn a_large_file_is_copied_over_several_connections() {
    let (folder, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let large: Vec<u8> = (0..90_000_000u32).map(|at| (at / 9 % 241) as u8).collect();
    std::fs::write(folder.path().join("large"), &large).unwrap();
    let files = drive(Box::new(far(folder.path(), 1_500)), cache.path());
    running(&files, || {
        let begin = Instant::now();
        assert!(copy(&files, "large") == large);
        // One connection needs more than 30 seconds.
        let time = begin.elapsed();
        assert!(time < Duration::from_secs(12), "{time:?}");
    });
}

#[test]
fn small_files_are_loaded_ahead() {
    let (folder, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for at in 0..40 {
        std::fs::write(folder.path().join(format!("{at:02}")), [at; 100_000]).unwrap();
    }
    let files = drive(Box::new(far(folder.path(), 500)), cache.path());
    running(&files, || {
        let begin = Instant::now();
        for at in 0..40 {
            assert!(copy(&files, &format!("{at:02}")) == [at; 100_000]);
        }
        // One after the other needs more than 20 seconds.
        let time = begin.elapsed();
        assert!(time < Duration::from_secs(6), "{time:?}");
        // One of them changes, and another one is deleted.
        std::fs::write(folder.path().join("05"), "new").unwrap();
        files.delete("06").unwrap();
        files.list("").unwrap();
        assert!(!folder.path().join("06").exists());
        assert_eq!(files.open_path("06").err(), Some(Refusal::Missing));
    });
}

#[test]
fn a_file_that_was_closed_is_not_loaded_any_more() {
    let (folder, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(folder.path().join("film"), vec![7; 200_000_000]).unwrap();
    let store = far(folder.path(), 100);
    let sent = store.sent.clone();
    let files = drive(Box::new(store), cache.path());
    running(&files, || {
        let handle = files.open_path("film").unwrap();
        for at in 0..24 {
            read(&files, &handle, at * 262_144, 262_144);
        }
        files.close(handle);
        std::thread::sleep(Duration::from_millis(800));
        let then = sent.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!(sent.load(Ordering::Relaxed), then);
        assert!(then < 60_000_000, "{then}");
    });
}

#[test]
fn it_is_known_what_waits() {
    let (_folder, _cache, files) = local();
    save(&files, "a.txt", b"one");
    let handle = files.create("b.txt", false).unwrap();
    let mut waiting = files.waiting();
    waiting.sort();
    assert_eq!(waiting, [("a.txt".into(), false), ("b.txt".into(), false)]);
    files.close(handle);
    running(&files, || {
        settled(&files);
        assert_eq!(files.waiting(), []);
    });
}
