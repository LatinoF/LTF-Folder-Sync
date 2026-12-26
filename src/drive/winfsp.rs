//! Shows `Files` as a drive with WinFsp, which has to be installed. Its DLL is
//! found through the registry and loaded when the first drive needs it.
//!
//! WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
//! https://github.com/winfsp/winfsp. The declarations follow its winfsp.h and
//! fsctl.h.

use super::files::{Files, Handle, Info, Refusal};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::HMODULE;

type Status = i32;
type System = c_void;

const SUCCESS: Status = 0;
const BUFFER_OVERFLOW: Status = 0x8000_0005_u32 as i32;
const INVALID_REQUEST: Status = 0xC000_0010_u32 as i32;
const INTERNAL_ERROR: Status = 0xC000_00E5_u32 as i32;
const DIRECTORY: u32 = 0x10;
const ARCHIVE: u32 = 0x20;
const CREATE_DIRECTORY: u32 = 1;
const CLEANUP_DELETE: u32 = 1;
const UNIT: u64 = 4096;
/// What is shown for an account that does not tell its size.
const UNKNOWN_SIZE: u64 = 1 << 40;
/// Threads that answer Windows. Each can wait for the network.
const THREADS: u32 = 24;

impl Refusal {
    fn status(&self) -> Status {
        let code: u32 = match self {
            Refusal::Missing => 0xC000_0034,
            Refusal::NoFolder => 0xC000_003A,
            Refusal::Exists => 0xC000_0035,
            Refusal::NotEmpty => 0xC000_0101,
            Refusal::Denied => 0xC000_0022,
            Refusal::EndOfFile => 0xC000_0011,
            Refusal::Full => 0xC000_007F,
            Refusal::Offline => 0xC000_023C,
            Refusal::Failed => 0xC000_0185,
        };
        code as i32
    }
}

#[repr(C)]
struct VolumeParams {
    version: u16,
    sector_size: u16,
    sectors_per_unit: u16,
    max_name: u16,
    creation_time: u64,
    serial: u32,
    transact_timeout: u32,
    irp_timeout: u32,
    irp_capacity: u32,
    file_info_timeout: u32,
    flags: u32,
    prefix: [u16; 192],
    system_name: [u16; 16],
    more_flags: u32,
    timeouts: [u32; 5],
    control_code: u32,
    reserved: u32,
    more_reserved: [u64; 2],
}
const _: () = assert!(size_of::<VolumeParams>() == 504);

const CASE_PRESERVED: u32 = 1 << 1;
const UNICODE: u32 = 1 << 2;
const CLEANUP_WHEN_MODIFIED: u32 = 1 << 10;
const PURGE_ON_CLEANUP: u32 = 1 << 14;
/// The context belongs to each handle and not to the file.
const CONTEXT_OF_HANDLE: u32 = 1 << 16;

#[repr(C)]
struct VolumeInfo {
    total: u64,
    free: u64,
    label_length: u16,
    label: [u16; 32],
}
const _: () = assert!(size_of::<VolumeInfo>() == 88);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileInfo {
    attributes: u32,
    reparse_tag: u32,
    allocation: u64,
    size: u64,
    creation_time: u64,
    access_time: u64,
    write_time: u64,
    change_time: u64,
    index: u64,
    hard_links: u32,
    ea_size: u32,
}
const _: () = assert!(size_of::<FileInfo>() == 72);

/// A name of a folder, with room for the longest one.
#[repr(C)]
struct DirInfo {
    size: u16,
    info: FileInfo,
    next: [u64; 3],
    name: [u16; 256],
}
const DIR_INFO: usize = 104;
const _: () = assert!(std::mem::offset_of!(DirInfo, name) == DIR_INFO);

type Name = *const u16;
type Context = *mut c_void;

/// `FSP_FILE_SYSTEM_INTERFACE`: always 64 places, empty where there is nothing
/// to do.
#[repr(C)]
struct Interface {
    get_volume_info: Option<extern "C" fn(*mut System, *mut VolumeInfo) -> Status>,
    set_volume_label: Option<extern "C" fn()>,
    get_security_by_name:
        Option<extern "C" fn(*mut System, Name, *mut u32, *mut c_void, *mut usize) -> Status>,
    create: Option<
        extern "C" fn(
            *mut System,
            Name,
            u32,
            u32,
            u32,
            *mut c_void,
            u64,
            *mut Context,
            *mut FileInfo,
        ) -> Status,
    >,
    open: Option<extern "C" fn(*mut System, Name, u32, u32, *mut Context, *mut FileInfo) -> Status>,
    overwrite: Option<extern "C" fn(*mut System, Context, u32, u8, u64, *mut FileInfo) -> Status>,
    cleanup: Option<extern "C" fn(*mut System, Context, Name, u32)>,
    close: Option<extern "C" fn(*mut System, Context)>,
    read: Option<extern "C" fn(*mut System, Context, *mut u8, u64, u32, *mut u32) -> Status>,
    write: Option<
        extern "C" fn(
            *mut System,
            Context,
            *const u8,
            u64,
            u32,
            u8,
            u8,
            *mut u32,
            *mut FileInfo,
        ) -> Status,
    >,
    flush: Option<extern "C" fn(*mut System, Context, *mut FileInfo) -> Status>,
    get_file_info: Option<extern "C" fn(*mut System, Context, *mut FileInfo) -> Status>,
    set_basic_info: Option<
        extern "C" fn(*mut System, Context, u32, u64, u64, u64, u64, *mut FileInfo) -> Status,
    >,
    set_file_size: Option<extern "C" fn(*mut System, Context, u64, u8, *mut FileInfo) -> Status>,
    can_delete: Option<extern "C" fn(*mut System, Context, Name) -> Status>,
    rename: Option<extern "C" fn(*mut System, Context, Name, Name, u8) -> Status>,
    get_security: Option<extern "C" fn()>,
    set_security: Option<extern "C" fn()>,
    read_directory: Option<
        extern "C" fn(*mut System, Context, Name, Name, *mut c_void, u32, *mut u32) -> Status,
    >,
    others: [usize; 45],
}
const _: () = assert!(size_of::<Interface>() == 64 * size_of::<usize>());

static INTERFACE: Interface = Interface {
    get_volume_info: Some(get_volume_info),
    set_volume_label: None,
    get_security_by_name: Some(get_security_by_name),
    create: Some(create),
    open: Some(open),
    overwrite: Some(overwrite),
    cleanup: Some(cleanup),
    close: Some(close),
    read: Some(read),
    write: Some(write),
    flush: Some(flush),
    get_file_info: Some(get_file_info),
    set_basic_info: Some(set_basic_info),
    set_file_size: Some(set_file_size),
    can_delete: Some(can_delete),
    rename: Some(rename),
    get_security: None,
    set_security: None,
    read_directory: Some(read_directory),
    others: [0; 45],
};

/// The functions of the DLL that are used here.
struct Library {
    create: extern "C" fn(Name, *const VolumeParams, *const Interface, *mut *mut System) -> Status,
    delete: extern "C" fn(*mut System),
    set_mount_point: extern "C" fn(*mut System, Name) -> Status,
    remove_mount_point: extern "C" fn(*mut System),
    start: extern "C" fn(*mut System, u32) -> Status,
    stop: extern "C" fn(*mut System),
    add_dir_info: extern "C" fn(*const DirInfo, *mut c_void, u32, *mut u32) -> u8,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Where the DLL is, when WinFsp is installed.
fn dll() -> Option<PathBuf> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY};
    let folder: String = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\WinFsp", KEY_READ | KEY_WOW64_32KEY)
        .and_then(|key| key.get_value("InstallDir"))
        .ok()?;
    let name = if cfg!(target_arch = "aarch64") {
        "winfsp-a64.dll"
    } else {
        "winfsp-x64.dll"
    };
    Some(PathBuf::from(folder).join("bin").join(name)).filter(|file| file.exists())
}

pub fn installed() -> bool {
    dll().is_some()
}

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    if let Some(library) = LIBRARY.get() {
        return Some(library);
    }
    let found = unsafe { load() }?;
    Some(LIBRARY.get_or_init(|| found))
}

#[allow(clippy::missing_transmute_annotations)]
unsafe fn load() -> Option<Library> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let file = wide(&dll()?.to_string_lossy());
    let module: HMODULE = unsafe { LoadLibraryW(file.as_ptr()) };
    if module.is_null() {
        return None;
    }
    macro_rules! find {
        ($name:literal) => {
            // The type is the one of the field it is for.
            unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(
                    module,
                    concat!($name, "\0").as_ptr(),
                )?)
            }
        };
    }
    Some(Library {
        create: find!("FspFileSystemCreate"),
        delete: find!("FspFileSystemDelete"),
        set_mount_point: find!("FspFileSystemSetMountPoint"),
        remove_mount_point: find!("FspFileSystemRemoveMountPoint"),
        start: find!("FspFileSystemStartDispatcher"),
        stop: find!("FspFileSystemStopDispatcher"),
        add_dir_info: find!("FspFileSystemAddDirInfo"),
    })
}

/// What the callbacks need. `FSP_FILE_SYSTEM.UserContext` leads to it.
struct Shown {
    files: Arc<Files>,
    label: Vec<u16>,
    security: Vec<u8>,
    since: u64,
}

/// A drive that is there until this is dropped.
pub struct Mounted {
    system: *mut System,
    shown: *mut Shown,
    library: &'static Library,
}

// WinFsp allows its functions in every thread.
unsafe impl Send for Mounted {}

/// Full access for the user, the system, and administrators.
fn security() -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // Aligned for the pointers in it.
        let mut buffer = [0u64; 64];
        let mut size = 0;
        let known = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut size,
        );
        CloseHandle(token);
        let user = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut text = std::ptr::null_mut();
        if known == 0 || ConvertSidToStringSidW(user, &mut text) == 0 {
            return None;
        }
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        let user = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        let rules = wide(&format!(
            "O:{user}G:{user}D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{user})"
        ));
        let (mut descriptor, mut size) = (std::ptr::null_mut(), 0);
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            &mut size,
        ) == 0
        {
            return None;
        }
        let bytes = std::slice::from_raw_parts(descriptor.cast::<u8>(), size as usize).to_vec();
        LocalFree(descriptor);
        Some(bytes)
    }
}

/// Seconds since 1970 as Windows counts them.
fn file_time(time: i64) -> u64 {
    (time.max(0) as u64 + 11_644_473_600) * 10_000_000
}

impl Mounted {
    /// `place` is a letter with a colon, or a folder that does not exist yet.
    pub fn new(files: Arc<Files>, place: &str, label: &str) -> Result<Self, String> {
        let library = library().ok_or("Install WinFsp to show accounts as drives")?;
        let failed = |what: &str, status: Status| format!("{what} ({:#010X})", status as u32);
        let since = file_time(crate::sync::now());
        let mut params: VolumeParams = unsafe { std::mem::zeroed() };
        params.version = size_of::<VolumeParams>() as u16;
        params.sector_size = 512;
        params.sectors_per_unit = (UNIT / 512) as u16;
        params.max_name = 255;
        params.creation_time = since;
        params.serial = label.bytes().chain(place.bytes()).fold(5381, |sum, byte| {
            u32::wrapping_add(u32::wrapping_mul(sum, 33), byte.into())
        });
        // Ten minutes, the most it allows: files come through the network.
        params.irp_timeout = 600_000;
        params.file_info_timeout = 1000;
        params.flags =
            CASE_PRESERVED | UNICODE | CLEANUP_WHEN_MODIFIED | PURGE_ON_CLEANUP | CONTEXT_OF_HANDLE;
        // Explorer writes any other name under the drive and leaves out the bar.
        for (to, from) in params.system_name.iter_mut().zip(wide("NTFS")) {
            *to = from;
        }
        let shown = Box::into_raw(Box::new(Shown {
            files,
            label: label.encode_utf16().take(31).collect(),
            security: security().ok_or("The rights of the drive could not be set")?,
            since,
        }));
        let mut system = std::ptr::null_mut();
        let device = wide("WinFsp.Disk");
        let status = (library.create)(device.as_ptr(), &params, &INTERFACE, &mut system);
        if status != SUCCESS {
            drop(unsafe { Box::from_raw(shown) });
            return Err(failed("WinFsp could not create the drive", status));
        }
        // From here on dropping it takes everything down again.
        let mounted = Self {
            system,
            shown,
            library,
        };
        // The second field, after a number and what aligns the pointer.
        unsafe { *system.cast::<*mut Shown>().add(1) = shown };
        let status = (library.set_mount_point)(system, wide(place).as_ptr());
        if status != SUCCESS {
            return Err(failed(&format!("{place} is already in use"), status));
        }
        let status = (library.start)(system, THREADS);
        if status != SUCCESS {
            return Err(failed("WinFsp could not start the drive", status));
        }
        Ok(mounted)
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        (self.library.remove_mount_point)(self.system);
        (self.library.stop)(self.system);
        (self.library.delete)(self.system);
        drop(unsafe { Box::from_raw(self.shown) });
    }
}

// ------------------------------------------------------------- Callbacks

fn shown<'a>(system: *mut System) -> &'a Shown {
    unsafe { &**system.cast::<*const Shown>().add(1) }
}

fn handle<'a>(context: Context) -> &'a Handle {
    unsafe { &*context.cast::<Handle>() }
}

/// A panic must not go through WinFsp.
fn guarded(work: impl FnOnce() -> Result<(), Refusal>) -> Status {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(Ok(())) => SUCCESS,
        Ok(Err(refusal)) => refusal.status(),
        Err(_) => INTERNAL_ERROR,
    }
}

/// `\Folder\File` as `Folder/File`.
fn path(name: Name) -> String {
    let mut length = 0;
    let text = unsafe {
        while *name.add(length) != 0 {
            length += 1;
        }
        std::slice::from_raw_parts(name, length)
    };
    String::from_utf16_lossy(text)
        .replace('\\', "/")
        .trim_matches('/')
        .to_owned()
}

fn describe(shown: &Shown, info: &Info) -> FileInfo {
    let time = if info.time > 0 {
        file_time(info.time)
    } else {
        shown.since
    };
    // The same for the same name, which is what programs compare.
    let index = crate::sync::key(&info.path)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    FileInfo {
        attributes: if info.dir { DIRECTORY } else { ARCHIVE },
        allocation: info.size.next_multiple_of(UNIT),
        size: info.size,
        creation_time: time,
        access_time: time,
        write_time: time,
        change_time: time,
        index,
        ..FileInfo::default()
    }
}

fn tell(system: *mut System, context: Context, to: *mut FileInfo) {
    let shown = shown(system);
    unsafe { *to = describe(shown, &shown.files.info(handle(context))) };
}

extern "C" fn get_volume_info(system: *mut System, to: *mut VolumeInfo) -> Status {
    guarded(|| {
        let shown = shown(system);
        let (total, free) = shown
            .files
            .space()
            .map_or((UNKNOWN_SIZE, UNKNOWN_SIZE), |space| {
                // Explorer leaves the bar out when nothing at all is free.
                (space.total, space.free.max(UNIT))
            });
        let to = unsafe { &mut *to };
        (to.total, to.free) = (total, free);
        to.label_length = (shown.label.len() * 2) as u16;
        to.label[..shown.label.len()].copy_from_slice(&shown.label);
        Ok(())
    })
}

extern "C" fn get_security_by_name(
    system: *mut System,
    name: Name,
    attributes: *mut u32,
    descriptor: *mut c_void,
    size: *mut usize,
) -> Status {
    let mut overflow = false;
    let status = guarded(|| {
        let shown = shown(system);
        let info = shown.files.look(&path(name))?;
        unsafe {
            if !attributes.is_null() {
                *attributes = describe(shown, &info).attributes;
            }
            if !size.is_null() {
                let room = std::mem::replace(&mut *size, shown.security.len());
                if room < shown.security.len() {
                    overflow = true;
                } else if !descriptor.is_null() {
                    let from = shown.security.as_ptr();
                    from.copy_to_nonoverlapping(descriptor.cast(), shown.security.len());
                }
            }
        }
        Ok(())
    });
    if overflow { BUFFER_OVERFLOW } else { status }
}

fn give(system: *mut System, opened: Handle, context: *mut Context, info: *mut FileInfo) {
    unsafe { *context = Box::into_raw(Box::new(opened)).cast() };
    tell(system, unsafe { *context }, info);
}

#[allow(clippy::too_many_arguments)]
extern "C" fn create(
    system: *mut System,
    name: Name,
    options: u32,
    _access: u32,
    _attributes: u32,
    _security: *mut c_void,
    _allocation: u64,
    context: *mut Context,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        let files = &shown(system).files;
        let made = files.create(&path(name), options & CREATE_DIRECTORY != 0)?;
        give(system, made, context, info);
        Ok(())
    })
}

extern "C" fn open(
    system: *mut System,
    name: Name,
    _options: u32,
    _access: u32,
    context: *mut Context,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        let opened = shown(system).files.open_path(&path(name))?;
        give(system, opened, context, info);
        Ok(())
    })
}

extern "C" fn overwrite(
    system: *mut System,
    context: Context,
    _attributes: u32,
    _replace: u8,
    _allocation: u64,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        shown(system).files.set_size(handle(context), 0)?;
        tell(system, context, info);
        Ok(())
    })
}

extern "C" fn cleanup(system: *mut System, context: Context, name: Name, flags: u32) {
    if flags & CLEANUP_DELETE != 0 && !name.is_null() {
        // Nobody can be told any more; what is still there shows up again.
        guarded(|| {
            let files = &shown(system).files;
            let _ = files.delete(&files.info(handle(context)).path);
            Ok(())
        });
    }
}

extern "C" fn close(system: *mut System, context: Context) {
    guarded(|| {
        let opened = unsafe { Box::from_raw(context.cast::<Handle>()) };
        shown(system).files.close(*opened);
        Ok(())
    });
}

extern "C" fn read(
    system: *mut System,
    context: Context,
    buffer: *mut u8,
    offset: u64,
    length: u32,
    done: *mut u32,
) -> Status {
    guarded(|| {
        let buffer = unsafe { std::slice::from_raw_parts_mut(buffer, length as usize) };
        let read = shown(system).files.read(handle(context), offset, buffer)?;
        unsafe { *done = read as u32 };
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
extern "C" fn write(
    system: *mut System,
    context: Context,
    buffer: *const u8,
    offset: u64,
    length: u32,
    at_end: u8,
    inside: u8,
    done: *mut u32,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        let bytes = unsafe { std::slice::from_raw_parts(buffer, length as usize) };
        let start = (at_end == 0).then_some(offset);
        let files = &shown(system).files;
        let written = files.write(handle(context), start, inside != 0, bytes)?;
        unsafe { *done = written as u32 };
        tell(system, context, info);
        Ok(())
    })
}

extern "C" fn flush(system: *mut System, context: Context, info: *mut FileInfo) -> Status {
    guarded(|| {
        // Without a file it is about the whole drive.
        if !context.is_null() && !info.is_null() {
            tell(system, context, info);
        }
        Ok(())
    })
}

extern "C" fn get_file_info(system: *mut System, context: Context, info: *mut FileInfo) -> Status {
    guarded(|| {
        tell(system, context, info);
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
extern "C" fn set_basic_info(
    system: *mut System,
    context: Context,
    _attributes: u32,
    _creation: u64,
    _access: u64,
    written: u64,
    _change: u64,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        let seconds = (written / 10_000_000) as i64 - 11_644_473_600;
        if written != 0 && seconds > 0 {
            shown(system).files.set_time(handle(context), seconds);
        }
        tell(system, context, info);
        Ok(())
    })
}

extern "C" fn set_file_size(
    system: *mut System,
    context: Context,
    size: u64,
    only_allocation: u8,
    info: *mut FileInfo,
) -> Status {
    guarded(|| {
        let files = &shown(system).files;
        let opened = handle(context);
        // More room is not needed ahead, less cuts the file.
        if only_allocation == 0 || size < files.info(opened).size {
            files.set_size(opened, size)?;
        }
        tell(system, context, info);
        Ok(())
    })
}

extern "C" fn can_delete(system: *mut System, context: Context, _name: Name) -> Status {
    guarded(|| {
        let files = &shown(system).files;
        files.can_delete(&files.info(handle(context)).path)
    })
}

extern "C" fn rename(
    system: *mut System,
    context: Context,
    _from: Name,
    to: Name,
    replace: u8,
) -> Status {
    guarded(|| {
        let files = &shown(system).files;
        files.rename(handle(context), &path(to), replace != 0)
    })
}

extern "C" fn read_directory(
    system: *mut System,
    context: Context,
    _pattern: Name,
    marker: Name,
    buffer: *mut c_void,
    length: u32,
    done: *mut u32,
) -> Status {
    if context.is_null() {
        return INVALID_REQUEST;
    }
    guarded(|| {
        let shown = shown(system);
        let opened = handle(context);
        let here = shown.files.info(opened);
        let list = {
            let mut kept = opened.list.lock().unwrap_or_else(|e| e.into_inner());
            match &*kept {
                // The rest of a long list comes from the same one.
                Some(list) if !marker.is_null() => list.clone(),
                _ => {
                    let mut list = shown.files.list(&here.path)?;
                    if !here.path.is_empty() {
                        for name in ["..", "."] {
                            let dots = Info {
                                path: name.to_owned(),
                                ..here.clone()
                            };
                            list.insert(0, dots);
                        }
                    }
                    kept.insert(Arc::new(list)).clone()
                }
            }
        };
        let from = if marker.is_null() {
            0
        } else {
            let last = path(marker);
            let place = list
                .iter()
                .position(|info| crate::sync::name(&info.path) == last);
            place.map_or(list.len(), |place| place + 1)
        };
        let library = library().ok_or(Refusal::Failed)?;
        for info in &list[from..] {
            let mut entry = DirInfo {
                size: 0,
                info: describe(shown, info),
                next: [0; 3],
                name: [0; 256],
            };
            let mut count = 0;
            for (to, from) in entry
                .name
                .iter_mut()
                .zip(crate::sync::name(&info.path).encode_utf16())
            {
                *to = from;
                count += 1;
            }
            entry.size = (DIR_INFO + count * 2) as u16;
            if (library.add_dir_info)(&entry, buffer, length, done) == 0 {
                return Ok(());
            }
        }
        (library.add_dir_info)(std::ptr::null(), buffer, length, done);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::local::Local;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::time::{Duration, Instant};

    /// Windows itself uses the drive, shown as a folder so that nothing
    /// appears in Explorer.
    #[test]
    fn windows_works_with_it() {
        if !installed() {
            println!("WinFsp is not installed");
            return;
        }
        let base = tempfile::tempdir().unwrap();
        let (real, cache, place) = (
            base.path().join("real"),
            base.path().join("cache"),
            base.path().join("drive"),
        );
        std::fs::create_dir(&real).unwrap();
        for number in 0..700 {
            let name = format!("a file with quite a long name {number:04}.txt");
            std::fs::write(real.join(name), "x").unwrap();
        }
        let store = Box::new(Local::new(&real, false));
        let files = Files::open(store, &cache, Box::new(|| {})).unwrap();
        let files = Arc::new(files.settling(Duration::from_millis(20)));
        let threads = files.threads();
        let mounted = Mounted::new(files.clone(), &place.to_string_lossy(), "Test").unwrap();

        // Long lists arrive in parts.
        assert_eq!(std::fs::read_dir(&place).unwrap().count(), 700);
        std::fs::create_dir_all(place.join("one/two")).unwrap();
        assert!(std::fs::create_dir(place.join("ONE")).is_err());
        let file = place.join("one/two/Ünïcode.txt");
        std::fs::write(&file, "hello").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello");
        let mut open = std::fs::File::options()
            .read(true)
            .append(true)
            .open(&file)
            .unwrap();
        open.write_all(b" world").unwrap();
        open.seek(SeekFrom::Start(3)).unwrap();
        let mut text = String::new();
        open.read_to_string(&mut text).unwrap();
        assert_eq!(text, "lo world");
        drop(open);
        let open = std::fs::File::options().write(true).open(&file).unwrap();
        open.set_len(4).unwrap();
        drop(open);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hell");

        // Copied by Windows, with its date.
        let large: Vec<u8> = (0..3_000_000u32).map(|at| (at % 253) as u8).collect();
        let source = base.path().join("large");
        std::fs::write(&source, &large).unwrap();
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        let stamp = std::fs::File::options().write(true).open(&source).unwrap();
        stamp.set_modified(old).unwrap();
        drop(stamp);
        std::fs::copy(&source, place.join("large")).unwrap();
        assert!(std::fs::read(place.join("large")).unwrap() == large);

        assert!(std::fs::remove_dir(place.join("one")).is_err());
        std::fs::rename(place.join("one/two"), place.join("three")).unwrap();
        std::fs::write(place.join("new"), "new").unwrap();
        std::fs::rename(place.join("new"), place.join("three/Ünïcode.txt")).unwrap();
        std::fs::remove_dir(place.join("one")).unwrap();
        std::fs::remove_file(place.join("a file with quite a long name 0000.txt")).unwrap();
        assert!(
            !place
                .join("a file with quite a long name 0000.txt")
                .exists()
        );
        let missing = std::fs::read(place.join("none")).unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
        // What Explorer would use as the recycle bin.
        assert!(std::fs::create_dir(place.join("$RECYCLE.BIN")).is_err());

        let end = Instant::now() + Duration::from_secs(20);
        while files.progress().waiting > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(mounted);
        files.stop();
        threads
            .into_iter()
            .for_each(|thread| thread.join().unwrap());
        assert!(!place.exists());
        let there = std::fs::read_to_string(real.join("three/Ünïcode.txt"));
        assert_eq!(there.unwrap(), "new");
        assert!(std::fs::read(real.join("large")).unwrap() == large);
        let date = std::fs::metadata(real.join("large")).unwrap().modified();
        assert_eq!(date.unwrap(), old);
        assert!(!real.join("one").exists());
        // With the folder that the local store uses for unfinished files.
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 702);
    }
}
