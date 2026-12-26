//! Accounts and shares. Only the background process has their secrets, which
//! are encrypted for the current Windows user.

use crate::sync::local::{self, Local};
use crate::sync::{Control, Error, Result, Store, google, mega, onedrive, unique, webdav};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Share,
    Nextcloud,
    WebDav,
    OneDrive,
    Mega,
    Google,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Share,
        Kind::Nextcloud,
        Kind::WebDav,
        Kind::OneDrive,
        Kind::Mega,
        Kind::Google,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Share => "Network share",
            Kind::Nextcloud => "Nextcloud",
            Kind::WebDav => "WebDAV",
            Kind::OneDrive => "OneDrive",
            Kind::Mega => "MEGA",
            Kind::Google => "Google Drive",
        }
    }
}

/// Told when a WebDAV address belongs to Nextcloud, which signs in better.
pub const NEXTCLOUD_FOUND: &str = "This is a Nextcloud server: sign in with Nextcloud instead";

/// A share as Windows wants it, from what the user typed, such as
/// `server/share` or `smb://server/share`.
pub fn share_address(text: &str) -> String {
    let text = text.trim();
    let text = match text.get(..6) {
        Some(start) if start.eq_ignore_ascii_case("smb://") => &text[6..],
        _ => text,
    };
    let text = text.replace('/', "\\");
    let text = text.trim_matches('\\');
    if text.is_empty() {
        String::new()
    } else {
        format!("\\\\{text}")
    }
}

/// What the window may know about an account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub kind: Kind,
    /// Address of the server, or the share.
    pub server: String,
    pub user: String,
    /// OneDrive: the organization and the registered app.
    pub tenant: String,
    pub client_id: String,
    pub any_certificate: bool,
}

impl Account {
    /// How it is called in lists.
    pub fn title(&self) -> String {
        let server = self
            .server
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        match self.kind {
            Kind::Share => server.to_owned(),
            Kind::Nextcloud | Kind::WebDav => format!("{} ({server})", self.kind.name()),
            Kind::OneDrive | Kind::Mega | Kind::Google => {
                format!("{} ({})", self.kind.name(), self.user)
            }
        }
    }
}

/// What the user typed to sign in.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SignIn {
    pub account: Account,
    pub password: String,
    /// Two-factor code of MEGA.
    pub code: String,
    /// OneDrive: the user signs in through an app registration of their own.
    #[serde(skip)]
    pub own_app: bool,
}

// Never write the password anywhere by accident.
impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "SignIn({:?})", self.account.kind)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    account: Account,
    /// Password, refresh token, or session.
    secret: String,
    /// Nextcloud: the name of the account in addresses.
    path_name: String,
}

static ALL: Mutex<Vec<Saved>> = Mutex::new(Vec::new());

fn path() -> std::result::Result<PathBuf, String> {
    Ok(crate::settings::config_path()?.with_file_name("accounts.dat"))
}

/// Encrypts or decrypts with the data protection key of the Windows account.
fn protect(data: &[u8], encrypt: bool) -> std::result::Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| "Too many accounts")?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        let done = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                flags,
                &mut output,
            )
        };
        if done == 0 || output.pbData.is_null() {
            return Err("The saved accounts belong to another Windows user or are damaged".into());
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

fn read(path: &Path) -> std::result::Result<Vec<Saved>, String> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err("Cannot read the saved accounts".into()),
    };
    serde_json::from_slice(&protect(&data, false)?)
        .map_err(|_| "The saved accounts are damaged".into())
}

fn write(path: &Path, all: &[Saved]) -> std::result::Result<(), String> {
    let data = serde_json::to_vec(all).map_err(|_| "Cannot store the accounts")?;
    let data = protect(&data, true)?;
    std::fs::create_dir_all(path.parent().ok_or("Invalid path")?)
        .map_err(|_| "Cannot create the data folder")?;
    atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
        .write(|file| std::io::Write::write_all(file, &data))
        .map_err(|_| "Cannot save the accounts".into())
}

/// Reads the accounts at the start. A file that cannot be used is set aside.
pub fn load() -> std::result::Result<(), String> {
    let path = path()?;
    match read(&path) {
        Ok(found) => {
            *ALL.lock().unwrap() = found;
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&path, path.with_extension("damaged"));
            Err(error)
        }
    }
}

pub fn list() -> Vec<Account> {
    ALL.lock()
        .unwrap()
        .iter()
        .map(|saved| saved.account.clone())
        .collect()
}

fn change(work: impl FnOnce(&mut Vec<Saved>)) -> std::result::Result<(), String> {
    let mut all = ALL.lock().unwrap();
    work(&mut all);
    write(&path()?, &all)
}

pub fn remove(id: &str) -> std::result::Result<(), String> {
    change(|all| all.retain(|saved| saved.account.id != id))
}

/// Signs in, which can take until the user is done in the browser, and saves
/// the account. One with an id is replaced and keeps it.
pub fn sign_in(form: SignIn, control: &Control) -> Result<()> {
    let SignIn {
        mut account,
        password,
        code,
        ..
    } = form;
    for text in [
        &mut account.server,
        &mut account.user,
        &mut account.tenant,
        &mut account.client_id,
    ] {
        *text = text.trim().to_owned();
    }
    let browser = |page: &str| {
        let _ = open::that(page);
    };
    let mut path_name = String::new();
    let secret = match account.kind {
        Kind::Share => {
            account.server = share_address(&account.server);
            let parts = account
                .server
                .strip_prefix(r"\\")
                .map(|rest| rest.split('\\').filter(|part| !part.is_empty()).count());
            if parts.is_none_or(|parts| parts < 2) {
                return Err(Error::other(r"Write the share like \\server\share"));
            }
            local::connect(&account.server, &account.user, &password)?;
            Local::new(&account.server, false).folders("")?;
            password
        }
        Kind::Nextcloud => {
            let login =
                webdav::sign_in(&account.server, account.any_certificate, control, browser)?;
            account.server = login.server;
            account.user = login.user;
            path_name = login.id;
            login.password
        }
        Kind::WebDav => {
            account.server = webdav::address(&account.server)?;
            let tried = webdav::WebDav::new(
                &account.server,
                &account.user,
                &password,
                account.any_certificate,
                "",
            )
            .and_then(|server| server.folders(""));
            if let Err(error) = tried {
                return Err(
                    if webdav::is_nextcloud(&account.server, account.any_certificate) {
                        Error::other(NEXTCLOUD_FOUND)
                    } else {
                        error
                    },
                );
            }
            password
        }
        Kind::OneDrive => {
            // Without a registration of their own, the app's, which takes
            // work, school, and personal accounts.
            if account.client_id.is_empty() {
                account.client_id = onedrive::CLIENT_ID.to_owned();
                if account.tenant.is_empty() {
                    account.tenant = "common".to_owned();
                }
            }
            let login = onedrive::sign_in(&account.client_id, &account.tenant, control, browser)?;
            account.user = login.user;
            login.refresh
        }
        Kind::Google => {
            let login = google::sign_in(control, browser)?;
            account.user = login.user;
            login.refresh
        }
        Kind::Mega => {
            let session = mega::sign_in(&account.user, &password, &code)?;
            account.user = account.user.to_lowercase();
            session
        }
    };
    control.check()?;
    if account.id.is_empty() {
        account.id = unique();
    }
    let saved = Saved {
        account,
        secret,
        path_name,
    };
    change(|all| {
        match all
            .iter_mut()
            .find(|other| other.account.id == saved.account.id)
        {
            Some(other) => *other = saved,
            None => all.push(saved),
        }
    })
    .map_err(Error::other)
}

/// Opens a folder. An empty account means this PC and its drives. `keep`
/// saves deleted files for a while, where the place does not do that itself.
pub fn open_store(account: &str, path: &str, keep: bool) -> Result<Box<dyn Store>> {
    if account.is_empty() {
        let path = path.trim();
        // Something relative would depend on where the app was started.
        if !Path::new(path).is_absolute() {
            return Err(Error::fatal(format!("{path} is not a full path")));
        }
        return Ok(Box::new(Local::new(path, keep)));
    }
    let saved = ALL
        .lock()
        .unwrap()
        .iter()
        .find(|saved| saved.account.id == account)
        .cloned();
    let Saved {
        account,
        secret,
        path_name,
    } = saved.ok_or_else(|| Error::fatal("The account was removed"))?;
    Ok(match account.kind {
        Kind::Share => {
            local::connect(&account.server, &account.user, &secret)?;
            let inside = path.replace('/', "\\");
            if inside.split('\\').any(|part| part == "..") {
                return Err(Error::fatal("The folder is not valid"));
            }
            Box::new(Local::new(
                format!("{}\\{}", account.server, inside.trim_matches('\\')),
                keep,
            ))
        }
        Kind::Nextcloud => Box::new(webdav::WebDav::nextcloud(
            &account.server,
            &path_name,
            &account.user,
            &secret,
            account.any_certificate,
            path,
        )?),
        Kind::WebDav => Box::new(webdav::WebDav::new(
            &account.server,
            &account.user,
            &secret,
            account.any_certificate,
            path,
        )?),
        Kind::OneDrive => {
            let id = account.id.clone();
            let tokens = onedrive::Tokens {
                client_id: account.client_id,
                tenant: account.tenant,
                refresh: secret,
                renewed: Box::new(move |new| {
                    let _ = change(|all| {
                        if let Some(saved) = all.iter_mut().find(|saved| saved.account.id == id) {
                            saved.secret = new.to_owned();
                        }
                    });
                }),
            };
            Box::new(onedrive::OneDrive::new(tokens, path)?)
        }
        Kind::Google => Box::new(google::Google::new(secret, path)?),
        Kind::Mega => Box::new(mega::Mega::new(&secret, path)?),
    })
}

/// The folder on this PC or in the network that can be watched for changes.
pub fn watchable(account: &str, path: &str) -> Option<PathBuf> {
    if account.is_empty() {
        return Some(PathBuf::from(path));
    }
    let all = ALL.lock().unwrap();
    let account = &all
        .iter()
        .find(|saved| saved.account.id == account)?
        .account;
    (account.kind == Kind::Share)
        .then(|| Path::new(&account.server).join(path.replace('/', "\\").trim_matches('\\')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_stored_encrypted() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("accounts.dat");
        assert!(read(&file).unwrap().is_empty());
        let account = Account {
            id: "1".into(),
            user: "somebody".into(),
            ..Account::default()
        };
        write(
            &file,
            &[Saved {
                account: account.clone(),
                secret: "hidden".into(),
                path_name: String::new(),
            }],
        )
        .unwrap();
        let data = std::fs::read(&file).unwrap();
        assert!(!data.windows(6).any(|part| part == b"hidden"));
        let found = read(&file).unwrap();
        assert_eq!(
            (&found[0].account, found[0].secret.as_str()),
            (&account, "hidden")
        );
        std::fs::write(&file, "broken").unwrap();
        assert!(read(&file).is_err());
    }

    #[test]
    fn shares_are_understood_however_they_are_written() {
        for text in [
            r"\\nas\media",
            "nas/media",
            "//nas/media/",
            "SMB://nas/media",
            r" nas\media\ ",
        ] {
            assert_eq!(share_address(text), r"\\nas\media");
        }
        assert_eq!(share_address(""), "");
    }

    #[test]
    fn a_password_is_never_shown() {
        let form = SignIn {
            password: "hidden".into(),
            ..SignIn::default()
        };
        assert!(!format!("{form:?}").contains("hidden"));
    }

    #[test]
    fn only_full_paths_are_opened() {
        assert!(open_store("", "folder", false).is_err());
        assert!(open_store("", r"C:\folder", false).is_ok());
        assert!(open_store("gone", "", false).is_err());
    }
}
