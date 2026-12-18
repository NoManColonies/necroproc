//! The secret store's seat: the platform keychain behind five thin
//! reads, under necroproc's one service name. A secret is a value in
//! the OS keychain — nothing of it lives in the tree, the config, or
//! a state file, and a value never lingers here: the reads hand it
//! straight to their caller and drop it. THE STORE IS INSTALLED, NOT
//! ASSUMED: keyring-core ships the API alone, and [`install_store`]
//! makes the platform store the default — at the daemon's boot and
//! at the head of every `secret` verb (a daemon-less verb installs
//! its own seat).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::OnceLock;

use keyring_core::CredentialStore;
use keyring_core::Entry;
use zeroize::Zeroizing;

use crate::error::secret::SecretError;
use crate::error::secret::voice;

/// Every secret of ours lives under this service: the store's
/// `service` attribute names it, and `list` searches by it.
pub const SERVICE: &str = "necroproc";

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

/// The one entry constructor: every read goes through this name's
/// seat under our service.
fn entry(name: &str) -> Result<Entry, SecretError> {
    Entry::new(SERVICE, name).map_err(|error| voice(error, name))
}

/// Store `value` under `name` — create and overwrite are one call:
/// the store updates a matching credential in place.
pub fn set(name: &str, value: &str) -> Result<(), SecretError> {
    entry(name)?
        .set_password(value)
        .map_err(|error| voice(error, name))
}

/// Read `name`'s value. THE VALUE LIVES ONLY IN THE CALLER'S HANDS:
/// this seat keeps no copy and caches nothing — the injection's
/// spawn read hands it straight to the child's environment and
/// drops it.
pub fn get(name: &str) -> Result<Zeroizing<String>, SecretError> {
    entry(name)?
        .get_password()
        .map_err(|error| voice(error, name))
        .map(Zeroizing::new)
}

/// Remove `name`'s credential. A missing name is the `NotFound`
/// voice — the verb warns, the caller decides.
pub fn delete(name: &str) -> Result<(), SecretError> {
    entry(name)?
        .delete_credential()
        .map_err(|error| voice(error, name))
}

/// The stored names, sorted: the store's own order is unspecified,
/// so the list imposes ours. `search` by the service alone asks the
/// store itself — no registry file, no state.
pub fn list() -> Result<Vec<String>, SecretError> {
    let spec: HashMap<&str, &str> = HashMap::from([("service", SERVICE)]);
    let entries = Entry::search(&spec).map_err(|error| voice(error, SERVICE))?;
    let names = entries
        .into_iter()
        .filter_map(|entry| entry.get_specifiers().map(|(_, user)| user))
        .collect();
    Ok(sorted(names))
}

/// Presence alone: the credential is asked for by its wrapper — the
/// type itself hands no value back, and whatever the store fetched
/// to answer drops at this call's return.
pub fn present(name: &str) -> Result<(), SecretError> {
    entry(name)?
        .get_credential()
        .map_err(|error| voice(error, name))?;
    Ok(())
}

/// The list's one law of ours: sorted.
fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::sorted;

    /// The store's order is unspecified; the list's is not — and the
    /// empty world sorts to itself.
    #[test]
    fn the_list_sorts_the_names() {
        assert_eq!(
            sorted(vec![
                "tunnel".to_owned(),
                "db-pass".to_owned(),
                "api".to_owned()
            ]),
            vec!["api".to_owned(), "db-pass".to_owned(), "tunnel".to_owned()]
        );
        assert_eq!(sorted(Vec::new()), Vec::<String>::new());
    }
}
