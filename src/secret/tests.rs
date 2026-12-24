use std::cell::Cell;
use std::cell::RefCell;

use super::*;

#[derive(Default)]
pub(super) struct Fake {
    raw: RefCell<Option<Value>>,
    accounts: RefCell<HashMap<String, Value>>,
    legacy: RefCell<HashMap<String, Value>>,
    reads: Cell<usize>,
    legacy_reads: Cell<usize>,
    deny: bool,
    broken_write: bool,
    deny_legacy: bool,
    interrupt: Cell<bool>,
}

pub(super) fn value(s: &str) -> Value {
    Zeroizing::new(s.to_owned())
}

impl Store for Fake {
    fn read(&self, account: &str) -> Result<Option<Value>, SecretError> {
        if account != ACCOUNT {
            self.reads.set(self.reads.get() + 1);
        }
        if self.deny {
            return Err(failure("denied"));
        }
        if account == ACCOUNT {
            Ok(self.raw.borrow().clone())
        } else {
            Ok(self.accounts.borrow().get(account).cloned())
        }
    }
    fn write(&self, account: &str, bytes: &[u8]) -> Result<(), SecretError> {
        self.accounts.borrow_mut().insert(
            account.into(),
            if self.broken_write {
                value(r#"{"version":2,"namespace":"default","secrets":{}}"#)
            } else {
                text(bytes.to_vec())?
            },
        );
        Ok(())
    }
    fn erase(&self, account: &str) -> Result<(), SecretError> {
        if account == ACCOUNT {
            self.raw.take();
        } else {
            self.accounts.borrow_mut().remove(account);
        }
        Ok(())
    }
    fn accounts(&self) -> Result<Vec<String>, SecretError> {
        let mut names: Vec<_> = self.accounts.borrow().keys().cloned().collect();
        if self.raw.borrow().is_some() {
            names.push(ACCOUNT.into());
        }
        Ok(names)
    }

    fn names(&self) -> Result<Vec<String>, SecretError> {
        Ok(sorted(self.legacy.borrow().keys().cloned().collect()))
    }

    fn legacy(&self, name: &str) -> Result<Value, SecretError> {
        self.legacy_reads.set(self.legacy_reads.get() + 1);
        if self.deny_legacy && name == "b" {
            return Err(failure("denied"));
        }
        self.legacy
            .borrow()
            .get(name)
            .cloned()
            .ok_or_else(|| missing(name))
    }

    fn remove(&self, name: &str) -> Result<(), SecretError> {
        if self.interrupt.get() {
            return Err(failure("interrupted"));
        }
        self.legacy.borrow_mut().remove(name);
        Ok(())
    }
}

fn reference(name: &str) -> SecretRef {
    SecretRef {
        namespace: "default".into(),
        name: name.into(),
        env: "KEY".into(),
    }
}

#[test]
fn one_read_per_consumer_and_only_requested_values_survive() {
    let store = Fake::default();
    let refs = [reference("a"), reference("b"), reference("a")];
    assert!(select(&store, &[]).unwrap().is_empty());
    assert_eq!(store.reads.get(), 0);
    store.raw.replace(Some(value(
        r#"{"version":1,"secrets":{"a":"old","b":"two","c":"extra"}}"#,
    )));
    let first = select(&store, &refs).unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(store.reads.get(), 1);
    store.raw.replace(Some(value(
        r#"{"version":1,"secrets":{"a":"new","b":"two"}}"#,
    )));
    let second = select(&store, &refs).unwrap();
    assert_eq!(store.reads.get(), 2);
    assert!(first[&"a".into()].as_str() == "old" && second[&"a".into()].as_str() == "new");
}

#[test]
fn namespace_is_part_of_selection_consent_and_removal() {
    let store = Fake::default();
    let prod = SecretRef {
        namespace: "prod".into(),
        ..reference("db")
    };
    let key = prod.key();
    store
        .legacy
        .borrow_mut()
        .insert("db".into(), value("plain"));
    assert!(select(&store, std::slice::from_ref(&prod)).is_err());
    assert!(remove(&store, &key).is_err());
    assert_eq!(store.legacy_reads.get(), 0);
    migration::cutover(&store).unwrap();
    assert!(matches!(inspect(&store, &key), Ok(Create::Ready(None))));
    merge(&store, &key, value("live"), None).unwrap();
    assert!(merge(&store, &key, value("wrong"), Some(value("plain"))).is_err());
    assert_eq!(list_in(&store).unwrap(), ["db", "prod/db"]);
    let reads = store.reads.get();
    let picked = select(&store, &[prod.clone(), reference("db"), prod]).unwrap();
    assert_eq!(store.reads.get(), reads + 2);
    assert_eq!(picked.len(), 2);
    assert!(picked[&key].as_str() == "live" && picked[&"db".into()].as_str() == "plain");
    remove(&store, &key).unwrap();
    assert_eq!(
        store.accounts.borrow()["default:default"].as_str(),
        r#"{"version":2,"namespace":"default","secrets":{"db":"plain"}}"#
    );
    let literal = Key::from("prod/db");
    assert_ne!(key, literal);
    assert_eq!(key.to_string(), literal.to_string());
}

#[test]
fn a_failed_default_cutover_keeps_the_original_and_never_reads_it_for_prod() {
    let original = r#"{"version":1,"secrets":{"db":"old"}}"#;
    let store = Fake {
        raw: RefCell::new(Some(value(original))),
        broken_write: true,
        ..Fake::default()
    };
    assert!(merge(&store, &"token".into(), value("private"), None).is_err());
    assert!(store.raw.borrow().as_ref().unwrap().as_str() == original);
    let prod = SecretRef {
        namespace: "prod".into(),
        ..reference("db")
    };
    assert!(select(&store, std::slice::from_ref(&prod)).is_err());
    store.accounts.borrow_mut().insert(
        account("prod"),
        value(r#"{"version":2,"namespace":"default","secrets":{"db":"private"}}"#),
    );
    let error = select(&store, &[prod]).err().unwrap();
    assert_eq!(error.0, "prod/db");
    assert!(!error.1.to_string().contains("private"));
}

#[test]
fn only_absence_reaches_legacy() {
    for store in [
        Fake {
            deny: true,
            ..Fake::default()
        },
        Fake {
            raw: RefCell::new(Some(value("corrupt"))),
            ..Fake::default()
        },
        Fake {
            raw: RefCell::new(Some(value(r#"{"version":1,"secrets":{}}"#))),
            ..Fake::default()
        },
    ] {
        store.legacy.borrow_mut().insert("a".into(), value("old"));
        assert!(select(&store, &[reference("a")]).is_err());
        assert_eq!(store.legacy_reads.get(), 0);
    }
    let store = Fake::default();
    store.legacy.borrow_mut().insert("a".into(), value("old"));
    assert!(select(&store, &[reference("a"), reference("a")]).is_ok());
    assert_eq!(store.legacy_reads.get(), 1);
}

#[test]
fn consent_is_for_the_observed_value_only() {
    let store = Fake::default();
    merge(&store, &"a".into(), value("first"), None).unwrap();
    assert!(merge(&store, &"a".into(), value("second"), None).is_err());
    merge(&store, &"b".into(), value("other"), None).unwrap();
    merge(&store, &"a".into(), value("second"), Some(value("first"))).unwrap();
    assert!(merge(&store, &"a".into(), value("third"), Some(value("first"))).is_err());
    let current = store.vault(DEFAULT).unwrap().unwrap();
    assert!(current.secrets["a"].as_str() == "second");
    assert!(current.secrets.contains_key("b"));
}

#[test]
fn failed_cutover_verification_stops_import_before_consent() {
    let store = Fake {
        broken_write: true,
        ..Fake::default()
    };
    store
        .legacy
        .borrow_mut()
        .insert("old".into(), value("private"));
    let result = Import::inspect(
        &store,
        Vault::new(DEFAULT, Values::from([("new".into(), value("private"))])),
    );
    assert!(result.is_err());
    assert_eq!(store.names().unwrap(), ["old"]);
    assert!(store.vault(DEFAULT).unwrap().unwrap().secrets.is_empty());
}

#[test]
fn failed_legacy_read_or_verification_keeps_every_original() {
    for store in [
        Fake {
            deny_legacy: true,
            ..Fake::default()
        },
        Fake {
            broken_write: true,
            ..Fake::default()
        },
    ] {
        for name in ["b", "a"] {
            store
                .legacy
                .borrow_mut()
                .insert(name.into(), value("private"));
        }
        let err = migration::cutover(&store).unwrap_err().to_string();
        assert!(!err.contains("private"));
        assert_eq!(err.contains("uncertain"), store.broken_write);
        assert_eq!(!store.accounts.borrow().is_empty(), store.broken_write);
        assert_eq!(store.names().unwrap(), ["a", "b"]);
    }
}

#[test]
fn retry_only_removes_verified_matches() {
    let store = Fake::default();
    assert_eq!(migration::cutover(&store).unwrap(), 0);
    assert!(store.raw.borrow().is_none());
    for name in ["a", "b"] {
        store
            .legacy
            .borrow_mut()
            .insert(name.into(), value("private"));
    }
    store.interrupt.set(true);
    assert!(migration::cutover(&store).is_err());
    store.interrupt.set(false);
    store
        .legacy
        .borrow_mut()
        .insert("c".into(), value("deleted"));
    merge(
        &store,
        &"b".into(),
        value("rotated"),
        Some(value("private")),
    )
    .unwrap();
    let err = migration::cutover(&store).unwrap_err().to_string();
    assert!(err.ends_with("b, c"));
    assert_eq!(store.names().unwrap(), ["b", "c"]);
    let vault = store.vault(DEFAULT).unwrap().unwrap();
    assert!(!vault.secrets.contains_key("c"));
    assert!(vault.secrets["b"].as_str() == "rotated");
}
