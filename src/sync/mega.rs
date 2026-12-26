//! MEGA. Its files are encrypted on this PC; the `mega` crate does that.

use super::{
    Control, Entry, Error, Kind, Listing, Mark, Metered, Result, Rules, Space, Store, join, key,
    name, parent,
};
use futures::io::AllowStdIo;
use mega::{Client, ErrorCode, LastModified, Node, NodeKind, Nodes};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct Mega {
    client: Client,
    root: String,
    known: Mutex<Option<Known>>,
    /// Where files can be read for a while, by their handle.
    addresses: Mutex<HashMap<String, (String, Instant)>>,
}

/// All files of the account, as MEGA only gives them out together.
struct Known {
    nodes: Nodes,
    /// Handles of the things in each folder.
    children: HashMap<String, Vec<String>>,
}

impl Known {
    fn new(nodes: Nodes) -> Self {
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        for node in nodes.iter() {
            if let Some(parent) = node.parent() {
                children
                    .entry(parent.to_owned())
                    .or_default()
                    .push(node.handle().to_owned());
            }
        }
        Self { nodes, children }
    }

    /// The newest of each name: MEGA allows the same one several times.
    fn inside(&self, handle: &str) -> Vec<&Node> {
        let mut found: HashMap<&str, &Node> = HashMap::new();
        for node in self
            .children
            .get(handle)
            .into_iter()
            .flatten()
            .filter_map(|child| self.nodes.get_node_by_handle(child))
        {
            let place = found.entry(node.name()).or_insert(node);
            if (node.created_at(), node.handle()) > (place.created_at(), place.handle()) {
                *place = node;
            }
        }
        found.into_values().collect()
    }

    fn find(&self, path: &str) -> Option<&Node> {
        let mut node = self.nodes.cloud_drive()?;
        for part in path.split('/').filter(|part| !part.is_empty()) {
            let inside = self.inside(node.handle());
            node = inside
                .iter()
                .find(|node| node.name() == part)
                .or_else(|| inside.iter().find(|node| key(node.name()) == key(part)))
                .copied()?;
        }
        Some(node)
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("the network runtime starts")
    })
}

fn wait<T>(work: impl Future<Output = mega::Result<T>>) -> Result<T> {
    runtime().block_on(work).map_err(explain)
}

fn explain(error: mega::Error) -> Error {
    match error {
        mega::Error::MegaError { code } => match code {
            ErrorCode::ESID => Error::fatal("MEGA wants you to sign in again"),
            ErrorCode::EBLOCKED => Error::fatal("MEGA blocked this account"),
            ErrorCode::EOVERQUOTA | ErrorCode::EGOINGOVERQUOTA | ErrorCode::EPAYWALL => {
                Error::fatal("The account is full or its transfer limit is reached")
            }
            ErrorCode::ENOENT => Error::new(Kind::Missing, "Not found"),
            code => Error::other(format!("MEGA answered: {code}")),
        },
        mega::Error::MaxRetriesReached => Error::fatal("MEGA cannot be reached"),
        mega::Error::ReqwestError { source }
            if source.status().is_some_and(|status| status.as_u16() == 509) =>
        {
            Error::fatal("The transfer limit of the account is reached")
        }
        mega::Error::ReqwestError { .. } | mega::Error::IoError { .. } => {
            Error::other("The transfer was interrupted")
        }
        error => Error::other(format!("MEGA: {error}")),
    }
}

fn client() -> Result<Client> {
    let http = reqwest::Client::builder()
        .user_agent(concat!("LTF Folder Sync/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| Error::fatal(error.to_string()))?;
    let mut builder = Client::builder()
        .https(true)
        .max_retries(8)
        .timeout(Some(Duration::from_secs(180)));
    if cfg!(debug_assertions)
        && let Some(url) = std::env::var("LTF_MEGA_URL")
            .ok()
            .and_then(|url| reqwest::Url::parse(&url).ok())
    {
        builder = builder.origin(url).https(false);
    }
    builder.build(http).map_err(explain)
}

/// Tries a transfer again if its server is busy, which the `mega` crate only
/// does for other requests.
fn patient(control: &Control, mut transfer: impl FnMut() -> mega::Result<()>) -> Result<()> {
    for pause in [1, 4, 10] {
        control.check()?;
        match transfer() {
            Err(mega::Error::ReqwestError { source })
                if source.status().is_some_and(|status| {
                    matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504)
                }) =>
            {
                control.sleep(Duration::from_secs(pause))?;
            }
            done => return done.map_err(explain),
        }
    }
    transfer().map_err(explain)
}

/// Signs in and returns the session, which is kept instead of the password.
pub fn sign_in(email: &str, password: &str, code: &str) -> Result<String> {
    let mut client = client()?;
    let code = (!code.trim().is_empty()).then(|| code.trim());
    runtime()
        .block_on(client.login(email.trim(), password, code))
        .map_err(|error| match error {
            mega::Error::MegaError {
                code: ErrorCode::ENOENT,
            } => Error::other("Wrong e-mail address or password"),
            mega::Error::MegaError {
                code: ErrorCode::EMFAREQUIRED,
            } => Error::other("Enter the two-factor code"),
            mega::Error::MegaError {
                code: ErrorCode::EFAILED | ErrorCode::EEXPIRED,
            } => Error::other("The two-factor code is wrong"),
            error => explain(error),
        })?;
    wait(client.serialize_session())
}

impl Mega {
    pub fn new(session: &str, root: &str) -> Result<Self> {
        let mut client = client()?;
        wait(client.resume_session(session))?;
        Ok(Self {
            client,
            root: root.trim_matches('/').to_owned(),
            known: Mutex::new(None),
            addresses: Mutex::default(),
        })
    }

    fn load(&self) -> Result<()> {
        let nodes = wait(self.client.fetch_own_nodes())?;
        if nodes.cloud_drive().is_none() {
            return Err(Error::fatal("MEGA did not list the files of the account"));
        }
        *self.known.lock().unwrap() = Some(Known::new(nodes));
        Ok(())
    }

    /// Asks only for what changed, and for everything when that does not work.
    fn refresh(&self) -> Result<()> {
        // The others wait for the result.
        let mut place = self.known.lock().unwrap();
        if let Some(mut known) = place.take() {
            for _ in 0..100 {
                match runtime().block_on(self.client.poll_events(&known.nodes)) {
                    Ok(None) => {
                        *place = Some(Known::new(known.nodes));
                        return Ok(());
                    }
                    Ok(Some(events)) => {
                        if known.nodes.apply_events(events).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        drop(place);
        self.load()
    }

    fn entry(&self, folder: &str, node: &Node) -> Entry {
        let dir = !node.kind().is_file();
        Entry {
            // A slash in a name would be taken for a folder.
            path: join(folder, &node.name().replace('/', "\\")),
            dir,
            mark: if dir {
                Mark::default()
            } else {
                let time = node.modified_at().or(node.created_at());
                Mark {
                    size: node.size(),
                    time: time.map_or(0, |time| time.timestamp()),
                    tag: String::new(),
                }
            },
            id: node.handle().to_owned(),
        }
    }

    fn ready(&self) -> Result<()> {
        let missing = self.known.lock().unwrap().is_none();
        if missing { self.load() } else { Ok(()) }
    }

    fn known<T>(&self, look: impl FnOnce(&Known) -> T) -> Result<T> {
        self.ready()?;
        Ok(look(
            self.known.lock().unwrap().as_ref().expect("loaded before"),
        ))
    }

    fn folder(&self, path: &str) -> Result<Node> {
        let full = join(&self.root, path);
        self.known(|known| {
            known
                .find(&full)
                .filter(|node| !node.kind().is_file())
                .cloned()
        })?
        .ok_or_else(|| Error::new(Kind::Missing, format!("The folder /{full} was not found")))
    }

    /// It is not in its folder any more.
    fn gone(&self, handle: &str) {
        if let Some(known) = self.known.lock().unwrap().as_mut() {
            known
                .children
                .values_mut()
                .for_each(|children| children.retain(|child| child != handle));
        }
    }

    fn node(&self, entry: &Entry) -> Result<Node> {
        self.known(|known| known.nodes.get_node_by_handle(&entry.id).cloned())?
            .ok_or_else(|| Error::new(Kind::Missing, "Not found"))
    }

    fn create(&self, above: &Node, name: &str) -> Result<()> {
        wait(self.client.create_folder(above, name))?;
        // Its key is needed to put something in it.
        self.refresh()
    }
}

impl Store for Mega {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing> {
        self.load()?;
        control.check()?;
        let top = self.folder("")?;
        self.known(|known| {
            let mut listing = Listing::default();
            let mut waiting = vec![(String::new(), top.handle().to_owned())];
            while let Some((folder, handle)) = waiting.pop() {
                for node in known.inside(&handle) {
                    let entry = self.entry(&folder, node);
                    let (path, dir) = (entry.path.clone(), entry.dir);
                    if listing.add(rules, entry) && dir {
                        waiting.push((path, node.handle().to_owned()));
                    }
                }
            }
            listing
        })
    }

    fn folders(&self, path: &str) -> Result<Vec<String>> {
        let handle = self.folder(path)?.handle().to_owned();
        self.known(|known| {
            let folders = known
                .inside(&handle)
                .into_iter()
                .filter(|node| node.kind() == NodeKind::Folder);
            folders.map(|node| node.name().to_owned()).collect()
        })
    }

    fn make_root(&self) -> Result<()> {
        let mut above = String::new();
        for part in self.root.split('/').filter(|part| !part.is_empty()) {
            let here = join(&above, part);
            if self.known(|known| known.find(&here).is_none())? {
                let node = self.known(|known| known.find(&above).cloned())?;
                self.create(
                    &node.ok_or_else(|| Error::fatal("MEGA did not create the folder"))?,
                    part,
                )?;
            }
            above = here;
        }
        Ok(())
    }

    fn make_folder(&self, path: &str) -> Result<()> {
        // MEGA would make a second one with the same name.
        if self.folder(path).is_ok() {
            return Ok(());
        }
        let above = self.folder(parent(path))?;
        self.create(&above, name(path))
    }

    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()> {
        let node = self.node(entry)?;
        if entry.mark.size == 0 {
            std::fs::File::create(to)?;
            return Ok(());
        }
        let got = patient(control, || {
            let mut file = Metered::new(std::fs::File::create(to)?, control);
            runtime().block_on(self.client.download_node(&node, AllowStdIo::new(&mut file)))?;
            std::io::Write::flush(&mut file)?;
            file.keep();
            Ok(())
        });
        control.check()?;
        got
    }

    fn put(
        &self,
        path: &str,
        from: &Path,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Result<Mark> {
        let above = self.folder(parent(path))?;
        // MEGA would keep both with the same name.
        if old.is_none() && self.known(|known| known.find(&join(&self.root, path)).is_some())? {
            return Err(Error::changed());
        }
        let size = std::fs::metadata(from)?.len();
        let date = chrono::DateTime::from_timestamp(time.max(0), 0).unwrap_or_default();
        let sent = patient(control, || {
            let file = AllowStdIo::new(Metered::new(std::fs::File::open(from)?, control));
            runtime().block_on(self.client.upload_node(
                &above,
                name(path),
                size,
                file,
                LastModified::Set(date),
            ))
        });
        control.check()?;
        sent?;
        if let Some(old) = old {
            // The new one is there, so the old one can go to the rubbish bin.
            self.delete(old)?;
        }
        Ok(Mark {
            size,
            time: date.timestamp(),
            tag: String::new(),
        })
    }

    fn delete(&self, entry: &Entry) -> Result<()> {
        let node = match self.node(entry) {
            Err(error) if error.kind == Kind::Missing => return Ok(()),
            node => node?,
        };
        if entry.dir && self.known(|known| !known.inside(node.handle()).is_empty())? {
            return Err(Error::other("The folder is not empty"));
        }
        let bin = self
            .known(|known| known.nodes.rubbish_bin().cloned())?
            .ok_or_else(|| Error::other("MEGA did not show its rubbish bin"))?;
        wait(self.client.move_node(&node, &bin))?;
        self.gone(node.handle());
        Ok(())
    }

    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark> {
        wait(self.client.rename_node(&self.node(entry)?, name(to)))?;
        self.load()?;
        Ok(entry.mark.clone())
    }

    fn inside(&self, path: &str) -> Result<Vec<Entry>> {
        self.refresh()?;
        let handle = self.folder(path)?.handle().to_owned();
        self.known(|known| {
            let nodes = known.inside(&handle).into_iter();
            nodes.map(|node| self.entry(path, node)).collect()
        })
    }

    fn single(&self, path: &str) -> Result<Entry> {
        self.refresh()?;
        let full = join(&self.root, path);
        let find =
            || self.known(|known| known.find(&full).map(|node| self.entry(parent(path), node)));
        if let Some(found) = find()? {
            return Ok(found);
        }
        // News about what was just uploaded can take a moment.
        self.load()?;
        find()?.ok_or_else(|| Error::new(Kind::Missing, "Not found"))
    }

    fn read(&self, entry: &Entry, start: u64, length: u64) -> Result<Vec<u8>> {
        const VALID: Duration = Duration::from_secs(600);
        let node = self.node(entry)?;
        let kept = self.addresses.lock().unwrap().get(&entry.id).cloned();
        if let Some((address, since)) = kept
            && since.elapsed() < VALID
            && let Ok(data) =
                runtime().block_on(self.client.download_part(&node, &address, start, length))
        {
            return Ok(data);
        }
        let address = wait(self.client.download_address(&node))?;
        let mut data = Vec::new();
        patient(&Control::default(), || {
            data = runtime().block_on(self.client.download_part(&node, &address, start, length))?;
            Ok(())
        })?;
        let mut addresses = self.addresses.lock().unwrap();
        addresses.retain(|_, (_, since)| since.elapsed() < VALID);
        addresses.insert(entry.id.clone(), (address, Instant::now()));
        Ok(data)
    }

    fn shift(&self, entry: &Entry, to: &str) -> Result<()> {
        let node = self.node(entry)?;
        if parent(to) != parent(&entry.path) {
            let above = self.folder(parent(to))?;
            wait(self.client.move_node(&node, &above))?;
        }
        if name(to) != name(&entry.path) {
            wait(self.client.rename_node(&node, name(to)))?;
        }
        self.refresh()
    }

    fn space(&self) -> Result<Option<Space>> {
        let quota = wait(self.client.get_storage_quotas())?;
        Ok((quota.memory_total > 0).then(|| Space {
            total: quota.memory_total,
            free: quota.memory_total.saturating_sub(quota.memory_used),
        }))
    }
}
