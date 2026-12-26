use super::status::*;
use super::*;
use crate::sync::Mark;
use crate::sync::baseline::Pair;
use std::ffi::c_void;

fn plain(paths: &[&str], known: &[(&str, u64, i64)]) -> Root {
    let mut known: Vec<Known> = known
        .iter()
        .map(|(path, size, time)| Known {
            hash: hash(path.as_bytes()),
            size: *size,
            time: *time,
        })
        .collect();
    known.sort_by_key(|known| known.hash);
    Root {
        paths: paths.iter().map(|path| normal(path)).collect(),
        badge: Badge::InSync,
        near: true,
        extras: false,
        exclude: vec!["*.tmp".into(), "cache/old".into()],
        known,
        failed: Vec::new(),
        pending: Vec::new(),
    }
}

#[test]
fn a_badge_tells_the_truth() {
    let mut root = plain(
        &[r"D:\Work", r"\\nas\work"],
        &[("sub", FOLDER, 0), ("sub/a.txt", 5, 100), ("b.txt", 1, 1)],
    );
    let ask = |root: &Root, path: &str, dir: bool, now: (u64, i64)| {
        find(std::slice::from_ref(root), path, dir, false, &mut || {
            Some(now)
        })
    };
    let file = |root: &Root, path: &str| ask(root, path, false, (5, 101));
    assert_eq!(file(&root, r"d:\work\SUB\A.txt"), Some(Badge::InSync));
    assert_eq!(file(&root, r"\\NAS\Work\sub\a.txt"), Some(Badge::InSync));
    assert_eq!(file(&root, r"\\?\D:\Work\sub\a.txt"), Some(Badge::InSync));
    let folder = |root: &Root, path: &str| ask(root, path, true, (0, 0));
    for path in [r"D:\Work", r"D:\Work\", r"D:\Work\sub"] {
        assert_eq!(folder(&root, path), Some(Badge::InSync), "{path}");
    }
    // Not in it, or left out of it.
    for path in [
        r"D:\Workshop",
        r"D:\",
        r"E:\Work\sub",
        r"D:\Work\x.TMP",
        r"D:\Work\cache\old\one",
        r"D:\Work\.LTF Folder Sync\one",
        r"D:\Work\.ltf-1.tmp",
    ] {
        assert_eq!(folder(&root, path), None, "{path}");
    }
    // Changed since, new, and a folder instead of a file.
    assert_eq!(
        ask(&root, r"D:\Work\sub\a.txt", false, (6, 100)),
        Some(Badge::Syncing)
    );
    assert_eq!(
        ask(&root, r"D:\Work\sub\a.txt", false, (5, 200)),
        Some(Badge::Syncing)
    );
    assert_eq!(file(&root, r"D:\Work\new.txt"), Some(Badge::Syncing));
    assert_eq!(folder(&root, r"D:\Work\b.txt"), Some(Badge::Syncing));
    // Links are never synced.
    let link = find(
        std::slice::from_ref(&root),
        r"D:\Work\link",
        true,
        true,
        &mut || None,
    );
    assert_eq!(link, None);

    root.pending = vec![hash(b"sub")];
    assert_eq!(folder(&root, r"D:\Work\sub"), Some(Badge::Syncing));
    root.failed = vec![hash(b"sub")];
    assert_eq!(folder(&root, r"D:\Work\sub"), Some(Badge::Problem));
    root.extras = true;
    assert_eq!(file(&root, r"D:\Work\new.txt"), None);

    // In two syncs, the one that runs counts more than one that is off.
    let off = Root {
        badge: Badge::Off,
        extras: false,
        ..root.clone()
    };
    assert_eq!(file(&off, r"D:\Work\new.txt"), Some(Badge::Off));
    let both = [off, root];
    let found = find(&both, r"D:\Work\b.txt", false, false, &mut || Some((1, 1)));
    assert_eq!(found, Some(Badge::InSync));
}

#[test]
fn damaged_data_is_refused() {
    let roots = [plain(&[r"D:\Work"], &[("a", 1, -5)]), plain(&["E:"], &[])];
    let mut data = write(&roots);
    data.extend([0; 100]);
    assert_eq!(read(&data).unwrap(), roots);
    data.truncate(data.len() - 100);
    for length in 0..data.len() {
        assert_eq!(read(&data[..length]), None);
    }
    for at in 0..data.len() - 8 {
        let mut wrong = data.clone();
        wrong[at..at + 8].fill(0xff);
        // Whatever comes out: no panic, and no memory without an end.
        let _ = read(&wrong);
    }
}

fn save(sync: &Sync, files: &[(&str, bool, u64, i64)]) {
    let mark = |size, time| Mark {
        size,
        time,
        tag: String::new(),
    };
    let files = files.iter().map(|(path, dir, size, time)| {
        let pair = Pair {
            dir: *dir,
            left: mark(*size, *time),
            right: mark(*size, *time),
        };
        ((*path).to_owned(), pair)
    });
    Baseline {
        places: sync.places.clone(),
        files: files.collect(),
    }
    .save(&sync.state)
    .unwrap();
}

/// The library itself, asked like Explorer does.
struct Library([*mut c_void; 4]);

impl Library {
    fn load(folder: &Path) -> Self {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        type Get = unsafe extern "system" fn(
            *const (u32, u16, u16, [u8; 8]),
            *const (u32, u16, u16, [u8; 8]),
            *mut *mut c_void,
        ) -> i32;
        let file = folder.join("badges.dll");
        std::fs::write(&file, install::library()).unwrap();
        let end = [0xc0, 0, 0, 0, 0, 0, 0, 0x46];
        let factory = (1, 0, 0, end);
        let overlay = (
            0x0c6c_4200,
            0xc589,
            0x11d0,
            [0x99, 0x9a, 0, 0xc0, 0x4f, 0xd6, 0x55, 0xe1],
        );
        unsafe {
            let module = LoadLibraryW(wide(&file).as_ptr());
            assert!(!module.is_null());
            let get: Get = std::mem::transmute(
                GetProcAddress(module, c"DllGetClassObject".as_ptr().cast()).unwrap(),
            );
            let mut none = std::ptr::null_mut();
            assert!(get(&overlay, &factory, &mut none) < 0 && none.is_null());
            Self(CLASSES.map(|class| {
                let (mut maker, mut object) = (std::ptr::null_mut(), std::ptr::null_mut());
                assert_eq!(get(&class, &factory, &mut maker), 0);
                type Make = unsafe extern "system" fn(
                    *mut c_void,
                    *mut c_void,
                    *const (u32, u16, u16, [u8; 8]),
                    *mut *mut c_void,
                ) -> i32;
                let methods = *maker.cast::<*const *const c_void>();
                let make: Make = std::mem::transmute(*methods.add(3));
                assert_eq!(make(maker, std::ptr::null_mut(), &overlay, &mut object), 0);
                object
            }))
        }
    }

    fn method(object: *mut c_void, number: usize) -> *const c_void {
        unsafe { *(*object.cast::<*const *const c_void>()).add(number) }
    }

    fn badge(&self, path: &Path) -> Option<Badge> {
        type Ask = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32;
        use std::os::windows::fs::MetadataExt;
        // Longer than an answer is kept.
        std::thread::sleep(Duration::from_millis(250));
        let kind = std::fs::metadata(path).map_or(0x80, |data| data.file_attributes());
        let mut all = self.0.iter().zip(Badge::ALL).filter(|(object, _)| unsafe {
            let ask: Ask = std::mem::transmute(Self::method(**object, 3));
            ask(**object, wide(path).as_ptr(), kind) == 0
        });
        let found = all.next().map(|(_, badge)| badge);
        assert!(all.next().is_none(), "two badges at once");
        found
    }

    fn icons(&self) -> Vec<String> {
        type Info =
            unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32, *mut u32) -> i32;
        let one = |object: &*mut c_void| unsafe {
            let info: Info = std::mem::transmute(Self::method(*object, 4));
            let (mut name, mut index, mut flags) = ([0u16; 260], 5, 0);
            assert!(info(*object, name.as_mut_ptr(), 3, &mut index, &mut flags) < 0);
            assert_eq!(
                info(*object, name.as_mut_ptr(), 260, &mut index, &mut flags),
                0
            );
            assert_eq!((index, flags), (0, 1));
            let end = name.iter().position(|unit| *unit == 0).unwrap();
            String::from_utf16(&name[..end]).unwrap()
        };
        self.0.iter().map(one).collect()
    }
}

#[test]
fn explorer_sees_what_the_app_knows() {
    let folder = tempfile::tempdir().unwrap();
    let name = format!("{SHARED} unit {}", std::process::id());
    // Only this test uses it, and before any other thread could.
    unsafe { std::env::set_var("LTF_BADGES_SHARED", &name) };
    let work = folder.path().join("Work");
    std::fs::create_dir_all(work.join("Sub")).unwrap();
    for (file, text) in [("Sub/a.txt", "12345"), ("b.txt", "1"), ("note.tmp", "")] {
        std::fs::write(work.join(file), text).unwrap();
    }
    let time = |file: &str| {
        let time = std::fs::metadata(work.join(file)).unwrap().modified();
        let time = time.unwrap().duration_since(SystemTime::UNIX_EPOCH);
        time.unwrap().as_secs() as i64
    };
    let library = Library::load(folder.path());
    let icons = library.icons();
    assert!(icons[1].ends_with(r"\in-sync.ico"), "{icons:?}");
    // The app does not run.
    assert_eq!(library.badge(&work), None);

    let mut sync = Sync {
        id: "one".into(),
        state: folder.path().join("one.json"),
        places: "here".into(),
        left: Some(work.clone()),
        right: None,
        extras: false,
        badge: Badge::Syncing,
        exclude: "*.tmp".into(),
        failed: Vec::new(),
        pending: Vec::new(),
    };
    let mut publisher = Publisher::new(name.clone());
    assert_eq!(
        publisher.show(std::slice::from_ref(&sync), Uploads::new()),
        Changed::Everything
    );
    assert_eq!(library.badge(&work), Some(Badge::Syncing));
    assert_eq!(library.badge(&work.join("b.txt")), Some(Badge::Syncing));

    save(
        &sync,
        &[
            ("sub", true, 0, 0),
            ("sub/a.txt", false, 5, time("Sub/a.txt")),
            ("b.txt", false, 1, time("b.txt")),
        ],
    );
    sync.badge = Badge::InSync;
    let Changed::Paths(mut paths) = publisher.show(std::slice::from_ref(&sync), Uploads::new())
    else {
        panic!("too much");
    };
    paths.sort();
    let expected = ["", "b.txt", "sub", r"sub\a.txt"];
    let expected = expected.map(|path| {
        if path.is_empty() {
            work.clone()
        } else {
            work.join(path)
        }
    });
    assert_eq!(paths, expected);
    for path in ["", "Sub", r"Sub\a.txt", "b.txt"] {
        assert_eq!(library.badge(&work.join(path)), Some(Badge::InSync));
    }
    assert_eq!(library.badge(&work.join("note.tmp")), None);
    assert_eq!(library.badge(folder.path()), None);
    // Nothing new.
    assert_eq!(
        publisher.show(std::slice::from_ref(&sync), Uploads::new()),
        Changed::Paths(Vec::new())
    );

    // Edited after the sync, and told by nobody.
    std::fs::write(work.join("b.txt"), "longer").unwrap();
    assert_eq!(library.badge(&work.join("b.txt")), Some(Badge::Syncing));

    sync.badge = Badge::Problem;
    sync.failed = vec!["Sub/a.txt".into()];
    let Changed::Paths(paths) = publisher.show(std::slice::from_ref(&sync), Uploads::new()) else {
        panic!("too much");
    };
    assert_eq!(paths.len(), 3);
    assert_eq!(library.badge(&work.join("Sub")), Some(Badge::Problem));
    assert_eq!(library.badge(&work), Some(Badge::Problem));

    sync.badge = Badge::Off;
    sync.failed.clear();
    assert_eq!(
        publisher.show(std::slice::from_ref(&sync), Uploads::new()),
        Changed::Everything
    );
    assert_eq!(library.badge(&work.join("Sub")), Some(Badge::Off));

    // A file on its way to an account, next to one that is there.
    let up = folder.path().join("Drive").join("Film.mkv");
    std::fs::create_dir_all(up.parent().unwrap()).unwrap();
    std::fs::write(&up, "").unwrap();
    let mut tell = |uploads: Uploads| publisher.show(std::slice::from_ref(&sync), uploads);
    let changed = Changed::Paths(vec![up.clone()]);
    assert_eq!(tell(vec![(up.clone(), Badge::Syncing)]), changed);
    assert_eq!(library.badge(&up), Some(Badge::Syncing));
    assert_eq!(library.badge(up.parent().unwrap()), None);
    assert_eq!(library.badge(&up.with_extension("txt")), None);
    assert_eq!(library.badge(&work), Some(Badge::Off));
    assert_eq!(tell(vec![(up.clone(), Badge::Problem)]), changed);
    assert_eq!(library.badge(&up), Some(Badge::Problem));
    assert_eq!(tell(Vec::new()), changed);
    assert_eq!(library.badge(&up), None);

    // The app ended, and another one started.
    drop(publisher);
    assert_eq!(library.badge(&work), None);
    let mut publisher = Publisher::new(name);
    sync.badge = Badge::InSync;
    publisher.show(std::slice::from_ref(&sync), Uploads::new());
    assert_eq!(library.badge(&work.join("Sub")), Some(Badge::InSync));
}
