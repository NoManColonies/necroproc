//! Transfer plaintext only at the CLI boundary. Consent covers exactly
//! the imported names, so unrelated concurrent changes can still merge.
use super::*;

pub(crate) fn export(names: Vec<String>) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    let selected =
        select_names(&Keychain, names.iter().map(String::as_str)).map_err(|(_, error)| error)?;
    Vault::new(selected).encode()
}

pub(crate) struct Import {
    updates: Values,
    previous: Values,
}

impl Import {
    pub(crate) fn prepare(raw: Value) -> Result<Self, SecretError> {
        let updates = Vault::decode(raw)?.secrets;
        if updates.is_empty() || updates.keys().any(|key| key.chars().any(char::is_control)) {
            return Err(failure("expected one or more valid secret names"));
        }
        install_store()?;
        let _lock = writer()?;
        Self::inspect(&Keychain, updates)
    }

    pub(super) fn inspect(store: &impl Store, updates: Values) -> Result<Self, SecretError> {
        let mut previous = match store.vault()? {
            Some(vault) => vault.secrets,
            None if store.names()?.is_empty() => Values::new(),
            None => {
                migration::cutover(store)?;
                store
                    .vault()?
                    .ok_or_else(|| failure("vault missing after migration"))?
                    .secrets
            }
        };
        previous.retain(|name, _| updates.contains_key(name));
        Ok(Self { updates, previous })
    }

    pub(crate) fn conflicts(&self) -> Vec<String> {
        sorted(self.previous.keys().cloned().collect())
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
        merge(&store, "z", value("old"), None).unwrap();
        let plan = Import::inspect(
            &store,
            Values::from([("a".into(), value("first")), ("z".into(), value("last"))]),
        )
        .unwrap();
        assert_eq!(plan.conflicts(), ["z"]);
        merge(&store, "z", value("other"), Some(value("old"))).unwrap();
        assert!(merge_all(&store, plan.updates, &plan.previous).is_err());
        let stored = store.vault().unwrap().unwrap().secrets;
        assert!(stored.len() == 1 && *stored["z"] == "other");
    }
}
