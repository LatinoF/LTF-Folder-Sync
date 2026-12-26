//! The sync as a whole, on folders and on servers.

use super::baseline::Baseline;
use super::local::Local;
use super::plan::Mode;
use super::run::{Conflicts, Event, Job, Outcome, What, run};
use super::*;
use crate::drive::tests as drive;
use std::collections::BTreeMap;

struct Bench {
    folder: tempfile::TempDir,
    mode: Mode,
    conflicts: Conflicts,
    exclude: &'static str,
    approved: bool,
    events: Mutex<Vec<Event>>,
}

fn bench(mode: Mode) -> Bench {
    let folder = tempfile::tempdir().unwrap();
    for side in ["l", "r"] {
        std::fs::create_dir(folder.path().join(side)).unwrap();
    }
    Bench {
        folder,
        mode,
        conflicts: Conflicts::KeepBoth,
        exclude: "",
        approved: false,
        events: Mutex::default(),
    }
}

fn write(root: &Path, path: &str, text: &str, time: i64) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    let time = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + time as u64);
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

use std::time::Duration;

/// All files with their content, and folders with a slash at the end.
fn tree(root: &Path) -> BTreeMap<String, String> {
    fn look(root: &Path, at: &str, found: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(root.join(at)).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            if name == OWN_FOLDER {
                continue;
            }
            let path = join(at, &name);
            if entry.path().is_dir() {
                found.insert(format!("{path}/"), String::new());
                look(root, &path, found);
            } else {
                found.insert(path, std::fs::read_to_string(entry.path()).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    look(root, "", &mut found);
    found
}

impl Bench {
    fn l(&self) -> PathBuf {
        self.folder.path().join("l")
    }
    fn r(&self) -> PathBuf {
        self.folder.path().join("r")
    }
    fn between(&self, left: &dyn Store, right: &dyn Store) -> Outcome {
        self.events.lock().unwrap().clear();
        let job = Job {
            mode: self.mode,
            conflicts: self.conflicts,
            exclude: self.exclude,
            left,
            right,
            threads: 4,
            approved: self.approved,
            state: &self.folder.path().join("state.json"),
            places: "test",
            report: &|event| self.events.lock().unwrap().push(event),
        };
        run(&job, &Arc::default())
    }
    fn sync(&self) -> Outcome {
        self.between(&Local::new(self.l(), true), &Local::new(self.r(), true))
    }
    fn good(&self) -> Outcome {
        let outcome = self.sync();
        assert!(
            outcome.error.is_none() && outcome.failed == 0 && outcome.approval.is_none(),
            "{outcome:?} {:?}",
            self.events
        );
        outcome
    }
    fn same(&self) {
        assert_eq!(tree(&self.l()), tree(&self.r()));
        let again = self.good();
        assert_eq!((again.copied, again.deleted), (0, 0), "{:?}", self.events);
    }
}

#[test]
fn two_way_carries_changes_and_deletions_in_both_directions() {
    let b = bench(Mode::TwoWay);
    write(&b.l(), "a.txt", "a", 0);
    write(&b.l(), "Docs/one.txt", "one", 0);
    write(&b.r(), "docs/two.txt", "two", 0);
    write(&b.r(), "empty/x", "", 0);
    b.good();
    assert_eq!(tree(&b.l()).len(), 6);
    // A folder keeps the way it is written on each side.
    assert!(tree(&b.l()).contains_key("Docs/two.txt") && tree(&b.r()).contains_key("docs/one.txt"));

    write(&b.l(), "a.txt", "changed", 50);
    std::fs::remove_dir_all(b.r().join("empty")).unwrap();
    std::fs::remove_file(b.l().join("Docs/two.txt")).unwrap();
    let outcome = b.good();
    assert_eq!((outcome.copied, outcome.deleted), (1, 2));
    assert_eq!(
        std::fs::read_to_string(b.r().join("a.txt")).unwrap(),
        "changed"
    );
    assert!(!b.l().join("empty").exists() && !b.r().join("docs/two.txt").exists());
    // Deleted and replaced files can be found again.
    let kept = std::fs::read_dir(b.r().join(OWN_FOLDER).join("deleted"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(std::fs::read_to_string(kept.join("a.txt")).unwrap(), "a");
    assert!(kept.join("docs/two.txt").exists());
    assert_eq!(b.good().copied, 0);
}

#[test]
fn a_change_is_worth_more_than_a_deletion() {
    let b = bench(Mode::TwoWay);
    write(&b.l(), "f/a", "a", 0);
    write(&b.l(), "f/b", "b", 0);
    b.good();
    std::fs::remove_dir_all(b.l().join("f")).unwrap();
    write(&b.r(), "f/a", "new", 100);
    b.good();
    assert_eq!(
        tree(&b.l()),
        BTreeMap::from([("f/".into(), String::new()), ("f/a".into(), "new".into())])
    );
    b.same();
}

#[test]
fn conflicts_lose_nothing() {
    let b = bench(Mode::TwoWay);
    write(&b.l(), "d/a.txt", "a", 0);
    b.good();
    write(&b.l(), "d/a.txt", "left", 100);
    write(&b.r(), "d/a.txt", "right!", 200);
    b.good();
    let left = tree(&b.l());
    assert_eq!(left["d/a.txt"], "right!");
    assert_eq!(
        left.iter()
            .find(|(name, _)| name.contains("(conflict"))
            .unwrap()
            .1,
        "left"
    );
    b.same();

    for (conflicts, expected) in [
        (Conflicts::Left, "1"),
        (Conflicts::Right, "22"),
        (Conflicts::Newest, "22"),
    ] {
        let mut b = bench(Mode::TwoWay);
        b.conflicts = conflicts;
        write(&b.l(), "a", "1", 100);
        write(&b.r(), "a", "22", 200);
        b.good();
        assert_eq!(tree(&b.l())["a"], expected);
        b.same();
    }
}

#[test]
fn files_that_are_already_the_same_are_not_copied() {
    let b = bench(Mode::TwoWay);
    write(&b.l(), "same", "content", 0);
    write(&b.r(), "same", "content", 5000);
    write(&b.l(), "other", "1234567", 0);
    write(&b.r(), "other", "7654321", 5000);
    let outcome = b.good();
    assert_eq!(outcome.copied, 1);
    assert_eq!(b.events.lock().unwrap()[0].what, What::Conflict);
    b.same();
}

#[test]
fn mirror_and_backup_go_one_way() {
    let mut b = bench(Mode::Mirror);
    write(&b.l(), "a", "a", 0);
    write(&b.r(), "old/b", "b", 0);
    // It would delete what was there before: ask first.
    assert_eq!(b.sync().approval, Some(1));
    assert!(b.r().join("old/b").exists() && !b.r().join("a").exists());
    b.approved = true;
    b.good();
    b.approved = false;
    b.same();
    // Changes on the right are undone.
    write(&b.r(), "a", "changed", 100);
    write(&b.r(), "new", "x", 100);
    b.good();
    assert_eq!(tree(&b.r()), BTreeMap::from([("a".into(), "a".into())]));

    let b = bench(Mode::Backup);
    write(&b.l(), "a", "a", 0);
    write(&b.l(), "d/b", "b", 0);
    write(&b.r(), "mine", "m", 0);
    b.good();
    std::fs::remove_dir_all(b.l().join("d")).unwrap();
    write(&b.l(), "a", "aa", 100);
    b.good();
    assert_eq!(
        tree(&b.r()).keys().collect::<Vec<_>>(),
        ["a", "d/", "d/b", "mine"]
    );
    assert_eq!(tree(&b.r())["a"], "aa");
    assert_eq!(tree(&b.l()).len(), 1);
}

#[test]
fn a_missing_or_empty_drive_deletes_nothing() {
    let b = bench(Mode::TwoWay);
    for number in 0..5 {
        write(&b.l(), &format!("f{number}"), "x", 0);
    }
    b.good();
    std::fs::rename(b.r(), b.folder.path().join("away")).unwrap();
    assert!(b.sync().error.is_some());
    assert!(!b.r().exists());
    std::fs::create_dir(b.r()).unwrap();
    assert_eq!(b.sync().approval, Some(5));
    assert_eq!(tree(&b.l()).len(), 5);
}

#[test]
fn excluded_files_stay_where_they_are() {
    let mut b = bench(Mode::TwoWay);
    b.exclude = "*.tmp; node_modules; sub/secret";
    write(&b.l(), "sub/a.tmp", "x", 0);
    write(&b.l(), "sub/node_modules/x/y", "x", 0);
    write(&b.l(), "sub/secret", "x", 0);
    write(&b.l(), "sub/keep", "x", 0);
    b.good();
    assert_eq!(
        tree(&b.r()).keys().collect::<Vec<_>>(),
        ["sub/", "sub/keep"]
    );
    std::fs::remove_dir_all(b.r().join("sub")).unwrap();
    b.good();
    assert!(b.l().join("sub/a.tmp").exists() && !b.l().join("sub/keep").exists());
}

#[test]
fn a_file_and_a_folder_of_the_same_name_are_reported() {
    let b = bench(Mode::TwoWay);
    write(&b.l(), "x/inside", "1", 0);
    write(&b.r(), "x", "2", 0);
    write(&b.r(), "y", "3", 0);
    let outcome = b.sync();
    assert_eq!((outcome.failed, outcome.copied), (1, 1));
    assert!(b.l().join("x/inside").exists() && b.r().join("x").is_file());
}

#[test]
fn files_in_use_and_read_only_ones() {
    use std::os::windows::fs::OpenOptionsExt;
    let b = bench(Mode::TwoWay);
    write(&b.l(), "locked", "1", 0);
    write(&b.l(), "fixed", "1", 0);
    let mut rights = std::fs::metadata(b.l().join("fixed"))
        .unwrap()
        .permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(b.l().join("fixed"), rights).unwrap();
    let lock = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(b.l().join("locked"))
        .unwrap();
    let outcome = b.sync();
    assert_eq!((outcome.failed, outcome.copied), (1, 1), "{:?}", b.events);
    assert!(
        b.events
            .lock()
            .unwrap()
            .iter()
            .any(|event| event.note == "In use by another program")
    );
    drop(lock);
    b.good();
    std::fs::remove_file(b.r().join("fixed"))
        .or_else(|_| {
            super::local::Local::new(b.r(), false).delete(
                &Local::new(b.r(), false)
                    .list(&Rules::default(), &Arc::default())
                    .unwrap()
                    .entries["fixed"],
            )
        })
        .unwrap();
    b.good();
    b.same();
}

#[test]
fn names_that_would_lead_elsewhere_or_that_windows_refuses_are_left_out() {
    let mut listing = Listing::default();
    let rules = Rules::new("", true);
    let mut add = |path: &str| {
        listing.add(
            &rules,
            Entry {
                path: path.into(),
                dir: false,
                mark: Mark::default(),
                id: String::new(),
            },
        )
    };
    for bad in [
        "..",
        "a/..",
        "a\\b",
        "a/b\\..\\..\\c",
        "x:y",
        "con",
        "COM1.txt",
        "end.",
        "end ",
        "a?",
        "",
    ] {
        assert!(!add(bad), "{bad}");
    }
    for good in ["a", "conny", "com10", ".git", "ä.txt", "a b"] {
        assert!(add(good), "{good}");
    }
    assert!(!add("A"));
    assert_eq!(listing.skipped.len(), 12);
}

#[test]
fn long_paths_work() {
    let b = bench(Mode::TwoWay);
    let deep = ["a folder with a rather long name"; 12].join("/");
    std::fs::create_dir_all(b.l().join(&deep)).unwrap();
    std::fs::write(b.l().join(&deep).join("file"), "x").unwrap();
    b.good();
    assert!(b.r().join(&deep).join("file").exists());
    b.same();
}

/// Small numbers without a dependency.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Changes things at random on both sides, again and again. Afterwards both
/// must be the same, and nothing that was written may be lost.
fn shake(seed: u64, b: &Bench, sync: impl Fn() -> Outcome, rounds: u64) {
    let mut dice = Dice(seed * 7919 + 1);
    let folders = ["", "a/", "a/b/", "c/"];
    for round in 0..rounds {
        let mut fresh: BTreeMap<(String, bool), String> = BTreeMap::new();
        for step in 0..dice.roll(8) {
            let left = dice.roll(2) == 0;
            let root = if left { b.l() } else { b.r() };
            let folder = folders[dice.roll(4) as usize];
            let path = format!("{folder}f{}", dice.roll(4));
            match dice.roll(5) {
                0 => {
                    let _ = std::fs::remove_file(root.join(&path));
                    fresh.remove(&(path, left));
                }
                1 if !folder.is_empty() => {
                    let _ = std::fs::remove_dir_all(root.join(folder));
                    fresh.retain(|(path, side), _| *side != left || !path.starts_with(folder));
                }
                _ => {
                    let text = format!("{round}-{step}-{}", "x".repeat(dice.roll(3) as usize));
                    write(
                        &root,
                        &path,
                        &text,
                        (round * 100 + step * 3 + dice.roll(3)) as i64,
                    );
                    fresh.insert((path, left), text);
                }
            }
        }
        let mut outcome = sync();
        if outcome.approval.is_some() {
            outcome = b.agree();
        }
        assert!(
            outcome.error.is_none() && outcome.failed == 0,
            "seed {seed}: {outcome:?} {:?}",
            b.events
        );
        let (left, right) = (tree(&b.l()), tree(&b.r()));
        assert_eq!(left, right, "seed {seed}, round {round}");
        for text in fresh.values() {
            assert!(
                left.values().any(|there| there == text),
                "seed {seed}, round {round}: {text} is lost"
            );
        }
        let again = sync();
        assert_eq!(
            (again.copied, again.deleted, again.failed),
            (0, 0, 0),
            "seed {seed}, round {round}: {:?}",
            b.events
        );
    }
}

impl Bench {
    fn agree(&self) -> Outcome {
        let job = Job {
            mode: self.mode,
            conflicts: self.conflicts,
            exclude: "",
            left: &Local::new(self.l(), true),
            right: &Local::new(self.r(), true),
            threads: 4,
            approved: true,
            state: &self.folder.path().join("state.json"),
            places: "test",
            report: &|event| self.events.lock().unwrap().push(event),
        };
        run(&job, &Arc::default())
    }
}

#[test]
fn random_changes_always_end_the_same_on_both_sides() {
    for seed in 1..=200 {
        let b = bench(Mode::TwoWay);
        shake(seed, &b, || b.sync(), 6);
    }
}

#[test]
fn a_damaged_or_foreign_state_is_not_used() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("s.json");
    let mut base = Baseline::load(&file, "one").unwrap();
    base.files
        .insert("a".into(), super::baseline::Pair::folder());
    base.save(&file).unwrap();
    assert_eq!(Baseline::load(&file, "one").unwrap(), base);
    assert!(Baseline::load(&file, "two").unwrap().files.is_empty());
    std::fs::write(&file, "{").unwrap();
    assert!(Baseline::load(&file, "one").unwrap().files.is_empty());
}

/// What every place has to do right. The folder is a new one.
/// `strict` is for those that notice each change on the way.
fn exercise(store: &dyn Store, strict: bool) {
    let control: Arc<Control> = Arc::default();
    let rules = Rules::default();
    let folder = tempfile::tempdir().unwrap();
    let list = || store.list(&rules, &control).unwrap().entries;
    assert_eq!(
        store.list(&rules, &control).unwrap_err().kind,
        Kind::Missing
    );
    store.make_root().unwrap();
    store.make_root().unwrap();
    assert!(list().is_empty());

    store.make_folder("Ünï & co #1").unwrap();
    store.make_folder("Ünï & co #1/100% + more").unwrap();
    store.make_folder("Ünï & co #1").unwrap();
    assert_eq!(store.folders("").unwrap(), ["Ünï & co #1"]);
    let path = "Ünï & co #1/100% + more/fi'le (1);,=.txt";
    let content: Vec<u8> = (0..700_000u32).map(|n| (n * 31 % 251) as u8).collect();
    let file = folder.path().join("up");
    std::fs::write(&file, &content).unwrap();
    let mark = store
        .put(path, &file, 1_600_000_000, None, &control)
        .unwrap();
    let there = list();
    assert_eq!(there.len(), 3);
    let entry = &there[&key(path)];
    assert_eq!((entry.path.as_str(), entry.mark.size), (path, 700_000));
    assert!(
        store.unchanged(&mark, &entry.mark),
        "{mark:?} {:?}",
        entry.mark
    );
    let down = folder.path().join("down");
    store.get(entry, &down, &control).unwrap();
    assert_eq!(std::fs::read(&down).unwrap(), content);

    // Something is there that nobody knew about.
    assert_eq!(
        store.put(path, &file, 1, None, &control).unwrap_err().kind,
        Kind::Changed
    );
    std::fs::write(&file, "").unwrap();
    let mark = store
        .put(path, &file, 1_600_000_100, Some(entry), &control)
        .unwrap();
    assert_eq!(mark.size, 0);
    // It is another one by now.
    if strict {
        assert_eq!(store.delete(entry).unwrap_err().kind, Kind::Changed);
        std::fs::write(&file, "again").unwrap();
        assert_eq!(
            store
                .put(path, &file, 1, Some(entry), &control)
                .unwrap_err()
                .kind,
            Kind::Changed
        );
    }

    let there = list();
    let entry = &there[&key(path)];
    let renamed = store
        .rename(entry, "Ünï & co #1/100% + more/new name.txt")
        .unwrap();
    let there = list();
    let entry = &there[&key("Ünï & co #1/100% + more/new name.txt")];
    assert!(store.unchanged(&renamed, &entry.mark));
    let full = &there[&key("Ünï & co #1/100% + more")];
    assert!(
        store.delete(full).is_err(),
        "a folder with files is not deleted"
    );
    store.delete(entry).unwrap();
    store.delete(full).unwrap();
    store.delete(&there[&key("Ünï & co #1")]).unwrap();
    assert!(list().is_empty());
}

#[test]
fn a_local_folder_does_what_every_place_must() {
    let folder = tempfile::tempdir().unwrap();
    exercise(&Local::new(folder.path().join("one/two"), false), true);
}

fn server(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}, see tests/servers.py"))
}

/// The left side is a server; `l` holds what is put there and read back.
fn shake_remote(open: &dyn Fn(&str) -> Box<dyn Store>, tag: &str) {
    for seed in 1..=3 {
        // The server between two local folders: left - server - right.
        let (one, two) = (bench(Mode::TwoWay), bench(Mode::TwoWay));
        let remote = open(&format!("{tag}{seed}{}", unique()));
        let b = &one;
        let sync = || {
            let (l, r) = (Local::new(b.l(), true), Local::new(b.r(), true));
            let steps: [(&Bench, &dyn Store); 3] = [(&one, &l), (&two, &r), (&one, &l)];
            let mut total = Outcome::default();
            for (bench, local) in steps {
                let mut done = bench.between(local, &*remote);
                if done.approval.is_some() {
                    let job = Job {
                        mode: Mode::TwoWay,
                        conflicts: Conflicts::KeepBoth,
                        exclude: "",
                        left: local,
                        right: &*remote,
                        threads: 4,
                        approved: true,
                        state: &bench.folder.path().join("state.json"),
                        places: "test",
                        report: &|_| {},
                    };
                    done = run(&job, &Arc::default());
                }
                total.copied += done.copied;
                total.deleted += done.deleted;
                total.failed += done.failed;
                total.error = total.error.or(done.error);
            }
            total
        };
        shake(seed, b, sync, 4);
    }
}

#[test]
#[ignore = "needs tests/servers.py"]
fn webdav_server() {
    let url = server("TEST_WEBDAV");
    let open = |root: &str| webdav::WebDav::new(&url, "user", "secret", false, root).unwrap();
    exercise(&open("new/folder"), true);
    shake_remote(&|root| Box::new(open(root)), "w");
    drive::exercise(Box::new(open("drive")), &|| Box::new(open("drive")));
    let wrong = webdav::WebDav::new(&url, "user", "wrong", false, "").unwrap();
    assert_eq!(
        wrong
            .list(&Rules::default(), &Arc::default())
            .unwrap_err()
            .kind,
        Kind::Fatal
    );
}

#[test]
#[ignore = "needs tests/servers.py"]
fn nextcloud_server() {
    let url = server("TEST_NEXTCLOUD");
    let opened = Mutex::new(String::new());
    let login = webdav::sign_in(&url, false, &Control::default(), |page| {
        *opened.lock().unwrap() = page.to_owned()
    })
    .unwrap();
    assert!(opened.lock().unwrap().contains("/login/v2/flow/"));
    // Found from one of its own addresses, and told apart from WebDAV.
    assert!(webdav::is_nextcloud(
        &format!("{url}/remote.php/dav/files/user"),
        false
    ));
    assert!(!webdav::is_nextcloud(
        &std::env::var("TEST_WEBDAV").unwrap(),
        false
    ));
    assert_eq!(
        (login.id.as_str(), login.user.as_str()),
        ("user", "me@example.com")
    );
    let open = |root: &str| {
        webdav::WebDav::nextcloud(
            &login.server,
            &login.id,
            &login.user,
            &login.password,
            false,
            root,
        )
        .unwrap()
    };
    exercise(&open("new/folder"), true);
    exercise(&open("new/parts").with_parts_of(300_000), true);
    shake_remote(&|root| Box::new(open(root)), "n");
    drive::exercise(Box::new(open("drive")), &|| Box::new(open("drive")));
    assert_eq!(
        open("").space().unwrap(),
        Some(Space::new(10_000_000_000, 1_000_000_000, 9_000_000_000))
    );
}

#[test]
#[ignore = "needs tests/servers.py"]
fn mega_server() {
    server("LTF_MEGA_URL");
    let refused = |password: &str, code: &str| {
        mega::sign_in("user@example.com", password, code)
            .unwrap_err()
            .text
    };
    assert_eq!(
        refused("wrong", "123456"),
        "Wrong e-mail address or password"
    );
    assert_eq!(refused("secret", ""), "Enter the two-factor code");
    let session = mega::sign_in("User@example.com", "secret", "123456").unwrap();
    let open = |root: &str| mega::Mega::new(&session, root).unwrap();
    exercise(&open("new/folder"), false);
    shake_remote(&|root| Box::new(open(root)), "m");
    drive::exercise(Box::new(open("drive")), &|| Box::new(open("drive")));
    assert_eq!(
        open("").space().unwrap(),
        Some(Space::new(10_000_000_000, 1_000_000_000, 9_000_000_000))
    );
}
/// Asks the real server, which may want its puzzle solved first.
#[test]
#[ignore = "asks MEGA"]
fn mega_refuses_an_unknown_account() {
    assert!(std::env::var("LTF_MEGA_URL").is_err());
    let started = std::time::Instant::now();
    let error = mega::sign_in("nobody@example.invalid", "wrong password", "").unwrap_err();
    println!("{} ({:?})", error.text, started.elapsed());
    assert_eq!(error.text, "Wrong e-mail address or password");
}

#[test]
#[ignore = "needs tests/servers.py"]
fn onedrive_server() {
    // LTF_GRAPH_URL and LTF_LOGIN_URL lead to the test server.
    server("LTF_GRAPH_URL");
    let browser = |page: &str| {
        let page = page.to_owned();
        std::thread::spawn(move || reqwest::blocking::get(page).unwrap().text().unwrap());
    };
    let login = onedrive::sign_in("client", "tenant", &Control::default(), browser).unwrap();
    assert_eq!(login.user, "user@example.com");
    // Each token works once, so the next one has to come from here.
    let refresh = Arc::new(Mutex::new(login.refresh));
    let open = |root: &str| {
        let kept = refresh.clone();
        let tokens = onedrive::Tokens {
            client_id: "client".into(),
            tenant: "tenant".into(),
            refresh: refresh.lock().unwrap().clone(),
            renewed: Box::new(move |new| *kept.lock().unwrap() = new.to_owned()),
        };
        onedrive::OneDrive::new(tokens, root).unwrap()
    };
    exercise(&open("new/folder"), true);
    shake_remote(&|root| Box::new(open(root)), "o");
    drive::exercise(Box::new(open("drive")), &|| Box::new(open("drive")));
    assert_eq!(
        open("").space().unwrap(),
        Some(Space::new(10_000_000_000, 1_000_000_000, 9_000_000_000))
    );
}

/// With a real account, in a new folder of it that is thrown away at the end.
/// The page to sign in on is written to the file in `LTF_GOOGLE_PAGE`.
#[test]
#[ignore = "needs a Google account and somebody to sign in"]
fn google_account() {
    let file = std::env::var("LTF_GOOGLE_PAGE").expect("set LTF_GOOGLE_PAGE");
    let ask = || {
        google::sign_in(&Control::default(), |page| {
            std::fs::write(&file, page).unwrap()
        })
    };
    // Each page waits for 15 minutes.
    let login = (0..4).find_map(|_| match ask() {
        Err(error) if error.text.starts_with("Nobody") => None,
        done => Some(done.unwrap()),
    });
    let login = login.expect("nobody signed in");
    let open = |root: &str| google::Google::new(login.refresh.clone(), root).unwrap();
    let top = format!("LTF Folder Sync test {}", unique());
    let control = Arc::default();
    let step = |name: &str, work: &dyn Fn()| {
        let start = std::time::Instant::now();
        let good = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_ok();
        let state = if good { "ok" } else { "FAIL" };
        println!("{state} {name}, {:.0?}", start.elapsed());
        good
    };
    let mut good = step("space and folders", &|| {
        let space = open("").space().unwrap();
        let folders = open("").folders("").unwrap();
        let shared = folders.iter().any(|one| one == google::SHARED);
        println!(
            "size known: {}, folders: {}, shared drives: {shared}, shown: {}",
            space.is_some(),
            folders.len(),
            open("").inside("").unwrap().len()
        );
    });
    good &= step("store", &|| exercise(&open(&format!("{top}/store")), true));
    good &= step("drive", &|| {
        let place = format!("{top}/drive");
        drive::exercise(Box::new(open(&place)), &|| Box::new(open(&place)));
    });
    good &= step("large file", &|| {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        let large: Vec<u8> = (0..25_000_000u32).map(|at| (at % 251) as u8).collect();
        std::fs::write(&from, &large).unwrap();
        let store = open(&format!("{top}/large"));
        store.make_root().unwrap();
        store
            .put("it's \\ here", &from, 1_700_000_000, None, &control)
            .unwrap();
        let entry = store.single("it's \\ here").unwrap();
        assert_eq!(
            (entry.mark.size, entry.mark.time),
            (25_000_000, 1_700_000_000)
        );
        store.get(&entry, &to, &control).unwrap();
        assert!(std::fs::read(&to).unwrap() == large);
        // Lists leave out such a name, so cleaning up would not find it.
        store.delete(&entry).unwrap();
    });
    good &= step("cleaning up", &|| {
        let store = open(&top);
        let listing = store.list(&Rules::default(), &control).unwrap();
        let mut all: Vec<_> = listing.entries.into_values().collect();
        // What is deepest goes first.
        all.sort_by_key(|entry| std::cmp::Reverse(entry.path.matches('/').count()));
        for entry in &all {
            store.delete(entry).unwrap();
        }
        let whole = open("");
        whole.delete(&whole.single(&top).unwrap()).unwrap();
    });
    let taken_back = reqwest::blocking::Client::new()
        .post("https://oauth2.googleapis.com/revoke")
        .form(&[("token", &login.refresh)])
        .send();
    println!("access taken back: {}", taken_back.unwrap().status());
    assert!(good);
}

#[test]
#[ignore = "needs tests/servers.py"]
fn google_server() {
    server("LTF_GOOGLE_API");
    let browser = |page: &str| {
        let page = page.to_owned();
        std::thread::spawn(move || reqwest::blocking::get(page).unwrap().text().unwrap());
    };
    let login = google::sign_in(&Control::default(), browser).unwrap();
    assert_eq!(login.user, "user@example.com");
    let open = |root: &str| google::Google::new(login.refresh.clone(), root).unwrap();
    exercise(&open("new/folder"), true);
    exercise(&open("Shared drives/Team/new"), true);
    shake_remote(&|root| Box::new(open(root)), "g");
    drive::exercise(Box::new(open("drive")), &|| Box::new(open("drive")));
    drive::exercise(Box::new(open("Shared drives/Team/drive")), &|| {
        Box::new(open("Shared drives/Team/drive"))
    });
    assert_eq!(
        open("").space().unwrap(),
        Some(Space::new(10_000_000_000, 1_000_000_000, 9_000_000_000))
    );
    assert_eq!(open("Shared drives/Team").space().unwrap(), None);

    // Shared drives are there to choose, but not in the whole account.
    let whole = open("");
    assert!(whole.folders("").unwrap().contains(&"Shared drives".into()));
    assert!(
        whole
            .inside("")
            .unwrap()
            .iter()
            .all(|one| one.path != "Shared drives")
    );
    assert_eq!(open("Shared drives").folders("").unwrap(), ["Team"]);
    assert!(open("Shared drives").inside("").is_err());
    let none = open("Shared drives/Other").inside("").unwrap_err();
    assert_eq!(none.kind, Kind::Missing);

    // Sent in several parts, one of which arrives only by half.
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    let large: Vec<u8> = (0..25_000_000u32).map(|at| (at % 251) as u8).collect();
    std::fs::write(&from, &large).unwrap();
    let store = open("large");
    let control = Arc::default();
    store.make_root().unwrap();
    store
        .put("it's \\ here", &from, 1_700_000_000, None, &control)
        .unwrap();
    let entry = store.single("it's \\ here").unwrap();
    assert_eq!(
        (entry.mark.size, entry.mark.time),
        (25_000_000, 1_700_000_000)
    );
    store.get(&entry, &to, &control).unwrap();
    assert!(std::fs::read(&to).unwrap() == large);
    // Documents and links are not files, and the older of two is the one.
    let odd = open("odd");
    let listing = odd.list(&Rules::default(), &control).unwrap();
    let mut names: Vec<_> = listing.entries.values().map(|one| &one.path).collect();
    names.sort();
    assert_eq!(names, ["only", "twice.txt"]);
    let mut told: Vec<_> = listing
        .skipped
        .iter()
        .map(|one| (one.path.as_str(), one.reason.is_some()))
        .collect();
    told.sort();
    assert_eq!(
        told,
        [
            ("A document", false),
            ("A link", false),
            ("one_two.txt", true),
            ("only/Hidden", false),
            ("twice.txt", true)
        ]
    );
    let twice = odd.single("twice.txt").unwrap();
    assert_eq!(odd.read(&twice, 0, 10).unwrap(), b"first");
    assert_eq!(odd.inside("").unwrap().len(), 2);
    // A folder with something that is not shown stays.
    let only = odd.single("only").unwrap();
    assert_eq!(
        odd.delete(&only).unwrap_err().text,
        "The folder is not empty"
    );
    // Wrong permissions are told apart from being offline.
    let wrong = google::Google::new("1//other".into(), "").unwrap();
    assert_eq!(
        wrong.inside("").unwrap_err().text,
        "Google wants you to sign in again"
    );
}

#[test]
fn an_account_over_its_limit_is_full() {
    let space = Space::new(10, 384, 0);
    assert_eq!((space.total, space.free, space.limit), (384, 0, Some(10)));
    let space = Space::new(100, 40, 60);
    assert_eq!((space.total, space.free, space.limit), (100, 60, None));
}
