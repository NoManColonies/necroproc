//! Only migration can inspect legacy entries alongside an existing vault.
use super::*;

pub fn migrate() -> Result<usize, SecretError> {
    let _lock = writer()?;
    cutover(&Keychain)
}

pub(super) fn cutover(store: &impl Store) -> Result<usize, SecretError> {
    let existing = store.vault(DEFAULT)?;
    let names = store.names()?;
    if names.is_empty() {
        return Ok(0);
    }
    let vault = if let Some(existing) = existing {
        existing
    } else {
        let mut values = Values::new();
        for name in &names {
            values.insert(name.clone(), store.legacy(name)?);
        }
        let candidate = Vault::new(DEFAULT, values);
        let uncertain = || {
            failure(
                "vault cutover uncertain; originals retained — check access and retry `necroproc secret migrate`",
            )
        };
        store.save(&candidate).map_err(|_| uncertain())?;
        let verified = store.vault(DEFAULT).ok().flatten().ok_or_else(uncertain)?;
        if candidate.secrets != verified.secrets {
            return Err(uncertain());
        }
        verified
    };

    // Re-read before removal, including on a cleanup-only retry. Never
    // infer a match from the name, or import a leftover into a live vault.
    let mut retained = Vec::new();
    for name in &names {
        let matches = vault
            .secrets
            .get(name)
            .is_some_and(|value| store.legacy(name).is_ok_and(|legacy| &legacy == value));
        if !matches || store.remove(name).is_err() {
            retained.push(name.as_str());
        }
    }
    if !retained.is_empty() {
        return Err(failure(format!(
            "vault active; legacy cleanup incomplete — retained: {}",
            retained.join(", ")
        )));
    }
    Ok(names.len())
}
