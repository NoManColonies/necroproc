//! Only the store handle persists. Each operation resolves the vault
//! anew; only a missing credential opens the legacy path.

mod migration;
mod transfer;
pub(crate) use transfer::Import;
pub(crate) use transfer::export;
#[cfg(test)]
mod tests;
mod vault;
pub(crate) use vault::LIMIT as VAULT_LIMIT;

pub use migration::migrate;

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::sync::OnceLock;

use keyring_core::CredentialStore;
use keyring_core::Entry;
use zeroize::Zeroize;
use zeroize::Zeroizing;

use self::vault::Vault;
use crate::entity::SecretRef;
use crate::error::secret::NotFoundSnafu;
use crate::error::secret::SecretError;
use crate::error::secret::VaultSnafu;
use crate::error::secret::voice;

/// Legacy credentials, one per name.
pub const SERVICE: &str = "necroproc";
const VAULT: &str = "necroproc.vault";
const ACCOUNT: &str = "default";
type Value = Zeroizing<String>;
type Values = std::collections::BTreeMap<String, Value>;
type Snapshot = std::collections::BTreeMap<Key, Value>;

pub(crate) const DEFAULT: &str = "default";
pub(crate) fn default_namespace() -> String {
    DEFAULT.into()
}

/// Identity never depends on the display spelling: either component may contain `/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub namespace: String,
    pub name: String,
}

impl From<&str> for Key {
    fn from(name: &str) -> Self {
        Self {
            namespace: DEFAULT.into(),
            name: name.into(),
        }
    }
}
impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.namespace != DEFAULT {
            write!(f, "{}/", self.namespace)?;
        }
        f.write_str(&self.name)
    }
}
impl SecretRef {
    pub(crate) fn key(&self) -> Key {
        Key {
            namespace: self.namespace.clone(),
            name: self.name.clone(),
        }
    }
}

pub(crate) fn labels(keys: &[Key]) -> Vec<String> {
    keys.iter().map(ToString::to_string).collect()
}

fn failure(message: impl Into<String>) -> SecretError {
    VaultSnafu {
        message: message.into(),
    }
    .build()
}

/// The install's latch: one store per process, the first success
/// sticks. A FAILED install latches nothing — the next call retries,
/// so a store whose bus came up late is picked up on the next verb.
static INSTALLED: OnceLock<()> = OnceLock::new();

/// Make the platform store the keychain API's default. Idempotent:
/// the first success latches, later calls are free. The error is the
/// caller's voice — the daemon warns and boots, the verbs refuse.
pub fn install_store() -> Result<(), SecretError> {
    if INSTALLED.get().is_some() {
        return Ok(());
    }
    let store = platform_store()?;
    keyring_core::set_default_store(store);
    let _ = INSTALLED.set(());
    Ok(())
}

/// The platform's own store, per the store table: the login Keychain
/// on macOS, the freedesktop Secret Service on Linux.
#[cfg(target_os = "macos")]
fn platform_store() -> Result<Arc<CredentialStore>, SecretError> {
    let store: Arc<CredentialStore> = apple_native_keyring_store::keychain::Store::new()
        .map_err(|error| voice(error, SERVICE))?;
    Ok(store)
}

#[cfg(target_os = "linux")]
fn platform_store() -> Result<Arc<CredentialStore>, SecretError> {
    let store: Arc<CredentialStore> =
        dbus_secret_service_keyring_store::Store::new().map_err(|error| voice(error, SERVICE))?;
    Ok(store)
}

fn entry(service: &str, name: &str) -> Result<Entry, SecretError> {
    Entry::new(service, name).map_err(|error| voice(error, name))
}

fn text(bytes: Vec<u8>) -> Result<Value, SecretError> {
    String::from_utf8(bytes)
        .map(Zeroizing::new)
        .map_err(|error| {
            error.into_bytes().zeroize();
            failure("invalid UTF-8 in secret storage")
        })
}

fn account(namespace: &str) -> String {
    format!("{ACCOUNT}:{namespace}")
}

trait Store {
    fn read(&self, account: &str) -> Result<Option<Value>, SecretError>;
    fn write(&self, account: &str, payload: &[u8]) -> Result<(), SecretError>;
    fn erase(&self, account: &str) -> Result<(), SecretError>;
    fn accounts(&self) -> Result<Vec<String>, SecretError>;
    fn names(&self) -> Result<Vec<String>, SecretError>;
    fn legacy(&self, name: &str) -> Result<Value, SecretError>;
    fn remove(&self, name: &str) -> Result<(), SecretError>;

    fn vault(&self, namespace: &str) -> Result<Option<Vault>, SecretError> {
        let (raw, version) = match self.read(&account(namespace))? {
            Some(raw) => (raw, 2),
            None if namespace == DEFAULT => match self.read(ACCOUNT)? {
                Some(raw) => (raw, 1),
                None => return Ok(None),
            },
            None => return Ok(None),
        };
        let vault = Vault::decode(raw)?;
        if vault.version != version || vault.namespace != namespace {
            return Err(failure("malformed secret vault"));
        }
        Ok(Some(vault))
    }

    // Under the writer lock. A v1 cutover never removes the old account
    // until the complete replacement has been read back and compared.
    fn save(&self, vault: &Vault) -> Result<(), SecretError> {
        let target = account(&vault.namespace);
        self.write(&target, &vault.encode()?)?;
        if vault.version == 1 {
            let uncertain = || failure("vault cutover uncertain; original retained");
            let verified = self.vault(DEFAULT).ok().flatten().ok_or_else(uncertain)?;
            if verified.version != 2 || verified.secrets != vault.secrets {
                return Err(uncertain());
            }
            self.erase(ACCOUNT)
                .map_err(|_| failure("vault active; could not remove the old version 1 account"))?;
        }
        Ok(())
    }
}

struct Keychain;

fn accounts_for(service: &str) -> Result<Vec<String>, SecretError> {
    let entries = Entry::search(&HashMap::from([("service", service)]))
        .map_err(|error| voice(error, service))?;
    let mut names = Vec::with_capacity(entries.len());
    for entry in entries {
        let (_, name) = entry
            .get_specifiers()
            .filter(|(s, n)| s == service && !n.is_empty())
            .ok_or_else(|| failure("incomplete secret listing"))?;
        names.push(name);
    }
    let names = sorted(names);
    if names.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(failure("duplicate secret accounts"));
    }
    Ok(names)
}
impl Store for Keychain {
    fn read(&self, account: &str) -> Result<Option<Value>, SecretError> {
        match entry(VAULT, account)?.get_secret() {
            Ok(bytes) => text(bytes).map(Some),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(voice(error, VAULT)),
        }
    }
    fn write(&self, account: &str, payload: &[u8]) -> Result<(), SecretError> {
        entry(VAULT, account)?
            .set_password(
                std::str::from_utf8(payload).map_err(|_| failure("invalid vault encoding"))?,
            )
            .map_err(|error| voice(error, VAULT))
    }
    fn erase(&self, account: &str) -> Result<(), SecretError> {
        entry(VAULT, account)?
            .delete_credential()
            .map_err(|error| voice(error, VAULT))
    }
    fn accounts(&self) -> Result<Vec<String>, SecretError> {
        accounts_for(VAULT)
    }
    fn names(&self) -> Result<Vec<String>, SecretError> {
        accounts_for(SERVICE)
    }

    fn legacy(&self, name: &str) -> Result<Value, SecretError> {
        text(
            entry(SERVICE, name)?
                .get_secret()
                .map_err(|error| voice(error, name))?,
        )
    }

    fn remove(&self, name: &str) -> Result<(), SecretError> {
        entry(SERVICE, name)?
            .delete_credential()
            .map_err(|error| voice(error, name))
    }
}

// Neither HOME, TMPDIR nor the project's config identifies the OS user.
// Never unlink a lock: queued writers must all use the same inode.
fn writer() -> Result<File, SecretError> {
    // SAFETY: geteuid takes no arguments and has no preconditions.
    #[allow(unsafe_code)]
    let uid = unsafe { libc::geteuid() };
    let refused = |_| failure("could not lock the secret vault");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(format!("/tmp/necroproc.vault.{uid}.lock"))
        .map_err(refused)?;
    let metadata = file.metadata().map_err(refused)?;
    if !metadata.is_file() || metadata.uid() != uid || metadata.nlink() != 1 {
        return Err(failure("invalid secret vault lock"));
    }
    file.lock().map_err(refused)?;
    Ok(file)
}

fn missing(name: &str) -> SecretError {
    NotFoundSnafu {
        name: name.to_owned(),
    }
    .build()
}

pub(crate) fn snapshot(refs: &[SecretRef]) -> Result<Snapshot, (String, SecretError)> {
    select(&Keychain, refs)
}

fn select(store: &impl Store, refs: &[SecretRef]) -> Result<Snapshot, (String, SecretError)> {
    let mut selected = Snapshot::new();
    let mut loaded = HashMap::new();
    for reference in refs {
        let key = reference.key();
        if selected.contains_key(&key) {
            continue;
        }
        // Open in declaration order so the first failing reference keeps its voice.
        let vault = match loaded.entry(reference.namespace.as_str()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                store
                    .vault(&key.namespace)
                    .map_err(|e| (key.to_string(), e))?,
            ),
        };
        let value = take(store, vault, &key).map_err(|error| (key.to_string(), error))?;
        selected.insert(key, value);
    }
    Ok(selected)
}

fn take(store: &impl Store, vault: &mut Option<Vault>, key: &Key) -> Result<Value, SecretError> {
    match vault {
        Some(v) => v
            .secrets
            .remove(&key.name)
            .ok_or_else(|| missing(&key.to_string())),
        None if key.namespace == DEFAULT => store.legacy(&key.name),
        None => Err(missing(&key.to_string())),
    }
}

pub enum Create {
    Migrate,
    Ready(Option<Value>),
}

pub fn prepare(name: &Key) -> Result<Create, SecretError> {
    inspect(&Keychain, name)
}
fn inspect(store: &impl Store, key: &Key) -> Result<Create, SecretError> {
    match store.vault(&key.namespace)? {
        Some(mut vault) => Ok(Create::Ready(vault.secrets.remove(&key.name))),
        None if key.namespace != DEFAULT || store.names()?.is_empty() => Ok(Create::Ready(None)),
        None => Ok(Create::Migrate),
    }
}

pub fn set(key: &Key, value: Value, expected: Option<Value>) -> Result<(), SecretError> {
    let _lock = writer()?;
    merge(&Keychain, key, value, expected)
}

fn merge(
    store: &impl Store,
    key: &Key,
    value: Value,
    expected: Option<Value>,
) -> Result<(), SecretError> {
    let updates = Vault::new(&key.namespace, Values::from([(key.name.clone(), value)]));
    let previous = expected
        .into_iter()
        .map(|v| (key.name.clone(), v))
        .collect();
    merge_all(store, updates, &previous)
}

fn merge_all(store: &impl Store, updates: Vault, previous: &Values) -> Result<(), SecretError> {
    let mut vault = match store.vault(&updates.namespace)? {
        Some(vault) => vault,
        None if updates.namespace != DEFAULT || store.names()?.is_empty() => {
            Vault::new(&updates.namespace, Values::new())
        }
        None => {
            return Err(failure(
                "run `necroproc secret migrate` before creating secrets",
            ));
        }
    };
    if updates
        .secrets
        .keys()
        .any(|name| vault.secrets.get(name) != previous.get(name))
    {
        return Err(failure(
            "secret changed during creation; retry to confirm the current value",
        ));
    }
    vault.secrets.extend(updates.secrets);
    store.save(&vault)
}

pub fn delete(key: &Key) -> Result<(), SecretError> {
    let _lock = writer()?;
    remove(&Keychain, key)
}

fn remove(store: &impl Store, key: &Key) -> Result<(), SecretError> {
    let Some(mut vault) = store.vault(&key.namespace)? else {
        return if key.namespace == DEFAULT {
            store.remove(&key.name)
        } else {
            Err(missing(&key.to_string()))
        };
    };
    vault
        .secrets
        .remove(&key.name)
        .ok_or_else(|| missing(&key.to_string()))?;
    // The empty default credential prevents stale legacy entries resurfacing.
    if vault.secrets.is_empty() && key.namespace != DEFAULT {
        store.erase(&account(&key.namespace))
    } else {
        store.save(&vault)
    }
}

pub(crate) fn namespaces() -> Result<Vec<String>, SecretError> {
    spaces(&Keychain)
}

fn spaces(store: &impl Store) -> Result<Vec<String>, SecretError> {
    let mut spaces = std::collections::BTreeSet::new();
    let prefix = format!("{ACCOUNT}:");
    for name in store.accounts()? {
        if name == ACCOUNT {
            spaces.insert(default_namespace());
        } else if let Some(ns) = name.strip_prefix(&prefix).filter(|s| !s.is_empty()) {
            spaces.insert(ns.to_owned());
        }
    }
    if !spaces.contains(DEFAULT) && !store.names()?.is_empty() {
        spaces.insert(default_namespace());
    }
    Ok(spaces.into_iter().collect())
}

pub(crate) fn names_in(namespace: &str) -> Result<Vec<String>, SecretError> {
    stored_names(&Keychain, namespace)
}

fn stored_names(store: &impl Store, namespace: &str) -> Result<Vec<String>, SecretError> {
    match store.vault(namespace)? {
        Some(vault) => Ok(vault.secrets.into_keys().collect()),
        None if namespace == DEFAULT => store.names(),
        None => Ok(Vec::new()),
    }
}

pub fn list() -> Result<Vec<String>, SecretError> {
    list_in(&Keychain)
}
fn list_in(store: &impl Store) -> Result<Vec<String>, SecretError> {
    let mut names = Vec::new();
    for namespace in spaces(store)? {
        for name in stored_names(store, &namespace)? {
            names.push(
                Key {
                    namespace: namespace.clone(),
                    name,
                }
                .to_string(),
            );
        }
    }
    Ok(sorted(names))
}

/// The list's one law of ours: sorted.
fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}
