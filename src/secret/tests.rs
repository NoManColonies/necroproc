use std::cell::Cell;
use std::cell::RefCell;

use super::*;

#[derive(Default)]
pub(super) struct Fake {
    raw: RefCell<Option<Value>>,
    legacy: RefCell<Values>,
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
    fn vault(&self) -> Result<Option<Vault>, SecretError> {
        self.reads.set(self.reads.get() + 1);
        if self.deny {
            return Err(failure("denied"));
        }
        self.raw.borrow().clone().map(Vault::decode).transpose()
    }

    fn write(&self, bytes: &[u8]) -> Result<(), SecretError> {
        self.raw.replace(Some(if self.broken_write {
            value(r#"{"version":1,"secrets":{}}"#)
        } else {
            text(bytes.to_vec())?
        }));
        Ok(())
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
    assert!(first["a"].as_str() == "old" && second["a"].as_str() == "new");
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
    merge(&store, "a", value("first"), None).unwrap();
    assert!(merge(&store, "a", value("second"), None).is_err());
    merge(&store, "b", value("other"), None).unwrap();
    merge(&store, "a", value("second"), Some(value("first"))).unwrap();
    assert!(merge(&store, "a", value("third"), Some(value("first"))).is_err());
    let current = store.vault().unwrap().unwrap();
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
    let result = Import::inspect(&store, Values::from([("new".into(), value("private"))]));
    assert!(result.is_err());
    assert_eq!(store.names().unwrap(), ["old"]);
    assert!(store.vault().unwrap().unwrap().secrets.is_empty());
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
        assert_eq!(store.raw.borrow().is_some(), store.broken_write);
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
    merge(&store, "b", value("rotated"), Some(value("private"))).unwrap();
    let err = migration::cutover(&store).unwrap_err().to_string();
    assert!(err.ends_with("b, c"));
    assert_eq!(store.names().unwrap(), ["b", "c"]);
    let vault = store.vault().unwrap().unwrap();
    assert!(!vault.secrets.contains_key("c"));
    assert!(vault.secrets["b"].as_str() == "rotated");
}
