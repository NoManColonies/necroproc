//! Only the store handle persists. Each operation resolves the vault
//! anew; only a missing credential opens the legacy path.

mod migration;
mod transfer;
pub(crate) use transfer::Import;
pub(crate) use transfer::export;
#[cfg(test)]
mod tests;
mod vault;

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
type Values = HashMap<String, Value>;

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

trait Store {
    fn vault(&self) -> Result<Option<Vault>, SecretError>;
    fn write(&self, payload: &[u8]) -> Result<(), SecretError>;
    fn names(&self) -> Result<Vec<String>, SecretError>;
    fn legacy(&self, name: &str) -> Result<Value, SecretError>;
    fn remove(&self, name: &str) -> Result<(), SecretError>;
}

struct Keychain;

impl Store for Keychain {
    fn vault(&self) -> Result<Option<Vault>, SecretError> {
        match entry(VAULT, ACCOUNT)?.get_secret() {
            Ok(bytes) => Vault::decode(text(bytes)?).map(Some),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(voice(error, VAULT)),
        }
    }

    fn write(&self, payload: &[u8]) -> Result<(), SecretError> {
        // Both backends update a matching credential in place.
        entry(VAULT, ACCOUNT)?
            .set_password(
                std::str::from_utf8(payload).map_err(|_| failure("invalid vault encoding"))?,
            )
            .map_err(|error| voice(error, VAULT))
    }

    fn names(&self) -> Result<Vec<String>, SecretError> {
        let entries = Entry::search(&HashMap::from([("service", SERVICE)]))
            .map_err(|error| voice(error, SERVICE))?;
        let mut names = Vec::with_capacity(entries.len());
        for entry in entries {
            let (_, name) = entry
                .get_specifiers()
                .filter(|(service, name)| service == SERVICE && !name.is_empty())
                .ok_or_else(|| failure("incomplete legacy secret listing"))?;
            names.push(name);
        }
        let names = sorted(names);
        if names.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(failure("duplicate legacy secret names"));
        }
        Ok(names)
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

pub(crate) fn snapshot(refs: &[SecretRef]) -> Result<Values, (&str, SecretError)> {
    select(&Keychain, refs)
}

fn select<'a>(store: &impl Store, refs: &'a [SecretRef]) -> Result<Values, (&'a str, SecretError)> {
    select_names(store, refs.iter().map(|reference| reference.name.as_str()))
}

fn select_names<'a>(
    store: &impl Store,
    names: impl Iterator<Item = &'a str>,
) -> Result<Values, (&'a str, SecretError)> {
    let mut selected = Values::new();
    let mut names = names.peekable();
    let Some(&first) = names.peek() else {
        return Ok(selected);
    };
    let mut vault = store.vault().map_err(|error| (first, error))?;
    for name in names {
        if !selected.contains_key(name) {
            let value = match &mut vault {
                Some(v) => v.secrets.remove(name).ok_or_else(|| missing(name)),
                None => store.legacy(name),
            }
            .map_err(|error| (name, error))?;
            selected.insert(name.to_owned(), value);
        }
    }
    Ok(selected)
}

pub enum Create {
    Migrate,
    Ready(Option<Value>),
}

pub fn prepare(name: &str) -> Result<Create, SecretError> {
    match Keychain.vault()? {
        Some(mut vault) => Ok(Create::Ready(vault.secrets.remove(name))),
        None if Keychain.names()?.is_empty() => Ok(Create::Ready(None)),
        None => Ok(Create::Migrate),
    }
}

pub fn set(name: &str, value: Value, expected: Option<Value>) -> Result<(), SecretError> {
    let _lock = writer()?;
    merge(&Keychain, name, value, expected)
}

fn merge(
    store: &impl Store,
    name: &str,
    value: Value,
    expected: Option<Value>,
) -> Result<(), SecretError> {
    let updates = Values::from([(name.to_owned(), value)]);
    let previous = expected.into_iter().map(|v| (name.to_owned(), v)).collect();
    merge_all(store, updates, &previous)
}

fn merge_all(store: &impl Store, updates: Values, previous: &Values) -> Result<(), SecretError> {
    let mut vault = match store.vault()? {
        Some(vault) => vault,
        None if store.names()?.is_empty() => Vault::new(Values::new()),
        None => {
            return Err(failure(
                "run `necroproc secret migrate` before creating secrets",
            ));
        }
    };
    if updates
        .keys()
        .any(|name| vault.secrets.get(name) != previous.get(name))
    {
        return Err(failure(
            "secret changed during creation; retry to confirm the current value",
        ));
    }
    vault.secrets.extend(updates);
    store.write(&vault.encode()?)
}

pub fn delete(name: &str) -> Result<(), SecretError> {
    let _lock = writer()?;
    let Some(mut vault) = Keychain.vault()? else {
        return Keychain.remove(name);
    };
    vault.secrets.remove(name).ok_or_else(|| missing(name))?;
    Keychain.write(&vault.encode()?)
}

pub fn list() -> Result<Vec<String>, SecretError> {
    match Keychain.vault()? {
        Some(vault) => Ok(sorted(vault.secrets.into_keys().collect())),
        None => Keychain.names(),
    }
}

/// The list's one law of ours: sorted.
fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}
