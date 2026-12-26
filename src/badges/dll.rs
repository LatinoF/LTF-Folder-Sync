//! The part that Explorer loads to draw the badges. It is a library of its
//! own, made by `build.rs` and installed by `install.rs`.
//!
//! Explorer asks for every file it shows, in its own threads: answers have to
//! be quick, and no error may get out. So this file only reads what the app
//! left in shared memory, and never waits for the app.

mod status;

use status::{Badge, Root};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

type Handle = *mut c_void;
type Result = i32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);

const COM: [u8; 8] = [0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const UNKNOWN: Guid = Guid(0, 0, 0, COM);
const FACTORY: Guid = Guid(1, 0, 0, COM);
/// IShellIconOverlayIdentifier
const OVERLAY: Guid = Guid(
    0x0c6c_4200,
    0xc589,
    0x11d0,
    [0x99, 0x9a, 0, 0xc0, 0x4f, 0xd6, 0x55, 0xe1],
);

const S_OK: Result = 0;
const S_FALSE: Result = 1;
const E_NOINTERFACE: Result = 0x8000_4002_u32 as i32;
const E_POINTER: Result = 0x8000_4003_u32 as i32;
const E_FAIL: Result = 0x8000_4005_u32 as i32;
const CLASS_E_NOAGGREGATION: Result = 0x8004_0110_u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: Result = 0x8004_0111_u32 as i32;

const READ: u32 = 4;
const DIRECTORY: u32 = 0x10;
const REPARSE_POINT: u32 = 0x400;
/// More than any real one, against a damaged size.
const LARGEST: usize = 256 << 20;

#[repr(C)]
#[derive(Default)]
struct FileData {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    size: [u32; 2],
}

#[repr(C)]
struct Region {
    base: Handle,
    start: Handle,
    protection: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn MapViewOfFile(map: Handle, access: u32, high: u32, low: u32, size: usize) -> Handle;
    fn UnmapViewOfFile(view: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn VirtualQuery(address: Handle, region: *mut Region, size: usize) -> usize;
    fn GetFileAttributesExW(name: *const u16, level: i32, data: *mut FileData) -> i32;
    fn GetModuleFileNameW(module: Handle, name: *mut u16, size: u32) -> u32;
    fn GetTickCount64() -> u64;
}

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A copy of what is in shared memory, at most `most` bytes.
fn shared(name: &str, most: usize) -> Option<Vec<u8>> {
    unsafe {
        let map = OpenFileMappingW(READ, 0, wide(name).as_ptr());
        if map.is_null() {
            return None;
        }
        let view = MapViewOfFile(map, READ, 0, 0, 0);
        let mut data = None;
        if !view.is_null() {
            let mut region: Region = std::mem::zeroed();
            if VirtualQuery(view, &mut region, size_of::<Region>()) > 0 {
                let mut copy = vec![0u8; region.size.min(most)];
                std::ptr::copy_nonoverlapping(view.cast(), copy.as_mut_ptr(), copy.len());
                data = Some(copy);
            }
            UnmapViewOfFile(view);
        }
        CloseHandle(map);
        data
    }
}

struct Memory {
    round: u64,
    roots: Vec<Root>,
    /// Explorer asks four times for each file, once for each badge.
    last: Option<(String, u64, Option<Badge>)>,
}

static MEMORY: Mutex<Memory> = Mutex::new(Memory {
    round: 0,
    roots: Vec::new(),
    last: None,
});

impl Memory {
    /// Without the app there is nothing: nobody knows how the files are.
    fn renew(&mut self, name: &str) {
        for _ in 0..3 {
            let round = shared(name, 8)
                .and_then(|data| Some(u64::from_le_bytes(*data.first_chunk()?)))
                .unwrap_or(0);
            if round == self.round {
                return;
            }
            let roots = if round == 0 {
                Some(Vec::new())
            } else {
                shared(&format!("{name} {round}"), LARGEST).and_then(|data| status::read(&data))
            };
            // Without one, there is a newer one by now.
            if let Some(roots) = roots {
                (self.round, self.roots, self.last) = (round, roots, None);
                return;
            }
        }
    }
}

fn name() -> String {
    // Debug builds only: tests must not get into the way of the app.
    if cfg!(debug_assertions)
        && let Ok(name) = std::env::var("LTF_BADGES_SHARED")
    {
        return name;
    }
    status::SHARED.to_owned()
}

fn look(path: &[u16]) -> Option<(u64, i64)> {
    let mut data = FileData::default();
    if unsafe { GetFileAttributesExW(path.as_ptr(), 0, &mut data) } == 0 {
        return None;
    }
    let whole =
        |parts: [u32; 2], high: usize| (u64::from(parts[high]) << 32) | u64::from(parts[1 - high]);
    // From 100 nanoseconds since 1601 to seconds since 1970.
    let time = (whole(data.written, 1) / 10_000_000) as i64 - 11_644_473_600;
    Some((whole(data.size, 0), time))
}

fn badge(path: *const u16, attributes: u32) -> Option<Badge> {
    if path.is_null() {
        return None;
    }
    let length = (0..32_768).find(|at| unsafe { *path.add(*at) } == 0)?;
    // With the zero at its end.
    let path = unsafe { std::slice::from_raw_parts(path, length + 1) };
    let text = String::from_utf16_lossy(&path[..length]);
    let mut memory = MEMORY.lock().unwrap_or_else(|error| error.into_inner());
    memory.renew(&name());
    if memory.roots.is_empty() {
        return None;
    }
    let time = unsafe { GetTickCount64() };
    if let Some((last, since, badge)) = &memory.last
        && *last == text
        && time.saturating_sub(*since) < 200
    {
        return *badge;
    }
    let found = status::find(
        &memory.roots,
        &text,
        attributes & DIRECTORY != 0,
        attributes & REPARSE_POINT != 0,
        &mut || look(path),
    );
    memory.last = Some((text, time, found));
    found
}

fn icon(badge: Badge) -> Option<Vec<u16>> {
    let mut name = [0u16; 1024];
    let module = MODULE.load(Ordering::Relaxed);
    let length = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), 1024) } as usize;
    let name = String::from_utf16(name.get(..length)?).ok()?;
    Some(wide(&format!(
        "{}\\{}",
        name.rsplit_once('\\')?.0,
        badge.icon()
    )))
}

/// Nothing may get into Explorer that ends it.
fn safely(work: impl FnOnce() -> Result) -> Result {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(E_FAIL)
}

/// Every object here exists once and as long as the library.
#[repr(C)]
struct Object<T: 'static> {
    methods: &'static T,
    badge: Badge,
}

type Query = unsafe extern "system" fn(Handle, *const Guid, *mut Handle) -> Result;
type Count = unsafe extern "system" fn(Handle) -> u32;

#[repr(C)]
struct Overlay {
    query: Query,
    add: Count,
    release: Count,
    is_member: unsafe extern "system" fn(Handle, *const u16, u32) -> Result,
    info: unsafe extern "system" fn(Handle, *mut u16, i32, *mut i32, *mut u32) -> Result,
    priority: unsafe extern "system" fn(Handle, *mut i32) -> Result,
}

#[repr(C)]
struct Factory {
    query: Query,
    add: Count,
    release: Count,
    create: unsafe extern "system" fn(Handle, Handle, *const Guid, *mut Handle) -> Result,
    lock: unsafe extern "system" fn(Handle, i32) -> Result,
}

static OVERLAY_METHODS: Overlay = Overlay {
    query: query_overlay,
    add: one,
    release: one,
    is_member,
    info,
    priority,
};
static FACTORY_METHODS: Factory = Factory {
    query: query_factory,
    add: one,
    release: one,
    create,
    lock,
};
static OVERLAYS: [Object<Overlay>; 4] = {
    const fn of(badge: Badge) -> Object<Overlay> {
        Object {
            methods: &OVERLAY_METHODS,
            badge,
        }
    }
    [
        of(Badge::Off),
        of(Badge::InSync),
        of(Badge::Syncing),
        of(Badge::Problem),
    ]
};
static FACTORIES: [Object<Factory>; 4] = {
    const fn of(badge: Badge) -> Object<Factory> {
        Object {
            methods: &FACTORY_METHODS,
            badge,
        }
    }
    [
        of(Badge::Off),
        of(Badge::InSync),
        of(Badge::Syncing),
        of(Badge::Problem),
    ]
};

unsafe extern "system" fn one(_: Handle) -> u32 {
    1
}

unsafe fn query(this: Handle, id: *const Guid, out: *mut Handle, own: Guid) -> Result {
    if id.is_null() || out.is_null() {
        return E_POINTER;
    }
    let known = unsafe { *id == UNKNOWN || *id == own };
    unsafe { *out = if known { this } else { std::ptr::null_mut() } };
    if known { S_OK } else { E_NOINTERFACE }
}

unsafe extern "system" fn query_overlay(this: Handle, id: *const Guid, out: *mut Handle) -> Result {
    unsafe { query(this, id, out, OVERLAY) }
}

unsafe extern "system" fn query_factory(this: Handle, id: *const Guid, out: *mut Handle) -> Result {
    unsafe { query(this, id, out, FACTORY) }
}

unsafe extern "system" fn is_member(this: Handle, path: *const u16, attributes: u32) -> Result {
    safely(|| {
        let own = unsafe { (*this.cast::<Object<Overlay>>()).badge };
        if badge(path, attributes) == Some(own) {
            S_OK
        } else {
            S_FALSE
        }
    })
}

unsafe extern "system" fn info(
    this: Handle,
    file: *mut u16,
    size: i32,
    index: *mut i32,
    flags: *mut u32,
) -> Result {
    safely(|| {
        if file.is_null() || index.is_null() || flags.is_null() {
            return E_POINTER;
        }
        let own = unsafe { (*this.cast::<Object<Overlay>>()).badge };
        match icon(own) {
            Some(name) if name.len() <= size.max(0) as usize => unsafe {
                std::ptr::copy_nonoverlapping(name.as_ptr(), file, name.len());
                *index = 0;
                // The file is an icon.
                *flags = 1;
                S_OK
            },
            _ => E_FAIL,
        }
    })
}

unsafe extern "system" fn priority(_: Handle, priority: *mut i32) -> Result {
    if priority.is_null() {
        return E_POINTER;
    }
    // The highest.
    unsafe { *priority = 0 };
    S_OK
}

unsafe extern "system" fn create(
    this: Handle,
    outer: Handle,
    id: *const Guid,
    out: *mut Handle,
) -> Result {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = std::ptr::null_mut() };
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let badge = unsafe { (*this.cast::<Object<Factory>>()).badge };
    let object = &raw const OVERLAYS[badge as usize - 1];
    unsafe { query_overlay(object.cast_mut().cast(), id, out) }
}

unsafe extern "system" fn lock(_: Handle, _: i32) -> Result {
    S_OK
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(
    class: *const Guid,
    id: *const Guid,
    out: *mut Handle,
) -> Result {
    if class.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = std::ptr::null_mut() };
    match status::CLASSES
        .iter()
        .position(|(a, b, c, d)| unsafe { *class } == Guid(*a, *b, *c, *d))
    {
        Some(at) => {
            let object = &raw const FACTORIES[at];
            unsafe { query_factory(object.cast_mut().cast(), id, out) }
        }
        None => CLASS_E_CLASSNOTAVAILABLE,
    }
}

/// Its objects are never counted, so it stays.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> Result {
    S_FALSE
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: Handle, reason: u32, _: Handle) -> i32 {
    if reason == 1 {
        MODULE.store(module, Ordering::Relaxed);
    }
    1
}
