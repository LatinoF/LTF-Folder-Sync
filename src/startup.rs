//! Starting together with Windows, through the list of the current user.

use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_WRITE},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes programs switched off in Task Manager.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "LTF Folder Sync";
/// Tells a start by Windows from one by the user.
pub const ARGUMENT: &str = "--startup";

fn command() -> Result<String, String> {
    let program = std::env::current_exe().map_err(|_| "Cannot locate the executable")?;
    Ok(format!("\"{}\" {ARGUMENT}", program.display()))
}

pub fn is_enabled() -> bool {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let listed = user
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>(NAME))
        .is_ok();
    // An odd first byte means switched off.
    let blocked = user
        .open_subkey(APPROVED)
        .and_then(|key| key.get_raw_value(NAME))
        .is_ok_and(|value| value.bytes.first().is_some_and(|byte| byte % 2 == 1));
    listed && !blocked
}

pub fn set(enabled: bool) -> Result<(), String> {
    const FAILED: &str = "Cannot change the programs that start with Windows";
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let remove = |path: &str| match user
        .open_subkey_with_flags(path, KEY_WRITE)
        .and_then(|key| key.delete_value(NAME))
    {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(FAILED.to_owned()),
        _ => Ok(()),
    };
    remove(APPROVED)?;
    if !enabled {
        return remove(RUN);
    }
    let (key, _) = user
        .create_subkey_with_flags(RUN, KEY_WRITE)
        .map_err(|_| FAILED)?;
    key.set_value(NAME, &command()?).map_err(|_| FAILED.into())
}

/// Corrects the entry after the program was moved.
pub fn update() {
    if is_enabled() {
        let _ = set(true);
    }
}
