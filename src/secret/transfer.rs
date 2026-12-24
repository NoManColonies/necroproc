//! Transfer plaintext only at the CLI boundary. Consent covers exactly
//! the imported names, so unrelated concurrent changes can still merge.
use super::*;

pub(crate) fn export(
    namespace: &str,
    names: Vec<String>,
) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    let mut vault = Keychain.vault(namespace)?;
    let mut selected = Values::new();
    for name in names {
        if selected.contains_key(&name) {
            continue;
        }
        let key = Key {
            namespace: namespace.into(),
            name,
        };
        let value = take(&Keychain, &mut vault, &key)?;
        selected.insert(key.name, value);
    }
    Vault::new(namespace, selected).encode()
}

pub(crate) struct Import {
    updates: Vault,
    previous: Values,
}

impl Import {
    pub(crate) fn prepare(raw: Value) -> Result<Self, SecretError> {
        let updates = Vault::decode(raw)?;
        if updates.secrets.is_empty()
            || updates.namespace.chars().any(char::is_control)
            || updates
                .secrets
                .keys()
                .any(|name| name.chars().any(char::is_control))
        {
            return Err(failure("expected one or more valid secret names"));
        }
        install_store()?;
        let _lock = writer()?;
        Self::inspect(&Keychain, updates)
    }

    pub(super) fn inspect(store: &impl Store, updates: Vault) -> Result<Self, SecretError> {
        let mut previous = match store.vault(&updates.namespace)? {
            Some(vault) => vault.secrets,
            None if updates.namespace != DEFAULT || store.names()?.is_empty() => Values::new(),
            None => {
                migration::cutover(store)?;
                store
                    .vault(DEFAULT)?
                    .ok_or_else(|| failure("vault missing after migration"))?
                    .secrets
            }
        };
        previous.retain(|name, _| updates.secrets.contains_key(name));
        Ok(Self { updates, previous })
    }

    pub(crate) fn conflicts(&self) -> Vec<Key> {
        self.previous
            .keys()
            .map(|name| Key {
                namespace: self.updates.namespace.clone(),
                name: name.clone(),
            })
            .collect()
    }

    pub(crate) fn commit(self) -> Result<(), SecretError> {
        let _lock = writer()?;
        merge_all(&Keychain, self.updates, &self.previous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::tests::Fake;
    use crate::secret::tests::value;

    #[test]
    fn changed_destination_blocks_the_entire_import() {
        let store = Fake::default();
        merge(&store, &"z".into(), value("old"), None).unwrap();
        let plan = Import::inspect(
            &store,
            Vault::new(
                DEFAULT,
                Values::from([("a".into(), value("first")), ("z".into(), value("last"))]),
            ),
        )
        .unwrap();
        assert_eq!(labels(&plan.conflicts()), ["z"]);
        merge(&store, &"z".into(), value("other"), Some(value("old"))).unwrap();
        assert!(merge_all(&store, plan.updates, &plan.previous).is_err());
        let stored = store.vault(DEFAULT).unwrap().unwrap().secrets;
        assert!(stored.len() == 1 && *stored["z"] == "other");
    }
}
