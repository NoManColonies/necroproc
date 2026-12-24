//! The only on-disk format lives inside the OS credential store.
use std::fmt;

use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::de::Error;
use serde::de::MapAccess;
use serde::de::Visitor;
use zeroize::Zeroizing;

use super::SecretError;
use super::Values;
use super::failure;

// A common application budget, measured after escaping. Write into a
// fixed slice: neither growth nor an error can leave an old allocation.
pub(super) const LIMIT: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vault {
    pub version: u64,
    #[serde(default = "super::default_namespace")]
    pub namespace: String,
    #[serde(deserialize_with = "unique_names")]
    pub secrets: Values,
}

fn unique_names<'de, D: Deserializer<'de>>(decoder: D) -> Result<Values, D::Error> {
    struct Names;
    impl<'de> Visitor<'de> for Names {
        type Value = Values;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map of unique secret names")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Values, M::Error> {
            let mut values = Values::new();
            while let Some(name) = map.next_key::<String>()? {
                if name.is_empty() || values.contains_key(&name) {
                    return Err(M::Error::custom("invalid secret name"));
                }
                values.insert(name, map.next_value()?);
            }
            Ok(values)
        }
    }
    decoder.deserialize_map(Names)
}

impl Vault {
    pub fn new(namespace: &str, secrets: Values) -> Self {
        Self {
            version: 2,
            namespace: namespace.to_owned(),
            secrets,
        }
    }

    pub fn decode(raw: Zeroizing<String>) -> Result<Self, SecretError> {
        let malformed = || failure("malformed secret vault");
        // Serde also accepts positional arrays for structs.
        if !raw.trim_start().starts_with('{') {
            return Err(malformed());
        }
        let vault: Self = serde_json::from_str(&raw).map_err(|_| malformed())?;
        if vault.namespace.is_empty() || (vault.version == 1 && vault.namespace != super::DEFAULT) {
            return Err(malformed());
        }
        if !matches!(vault.version, 1 | 2) {
            return Err(failure("unsupported secret vault version"));
        }
        Ok(vault)
    }

    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        let mut bytes = Zeroizing::new(vec![0; LIMIT]);
        let mut remaining = bytes.as_mut_slice();
        if self.namespace.is_empty() || self.secrets.keys().any(String::is_empty) {
            return Err(failure("malformed secret vault"));
        }
        // A decoded v1 retains its source version only for cutover.
        #[derive(Serialize)]
        struct Output<'a> {
            version: u64,
            namespace: &'a str,
            secrets: &'a Values,
        }
        serde_json::to_writer(
            &mut remaining,
            &Output {
                version: 2,
                namespace: &self.namespace,
                secrets: &self.secrets,
            },
        )
        .map_err(|_| failure("encoded secret vault exceeds 64 KiB"))?;
        let used = LIMIT - remaining.len();
        bytes.truncate(used);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_reencodes_as_one_default_namespace() {
        let vault = Vault::decode(Zeroizing::new(
            r#"{"version":1,"secrets":{"a":"one"}}"#.into(),
        ))
        .unwrap();
        assert_eq!(vault.namespace, "default");
        assert_eq!(
            &**vault.encode().unwrap(),
            br#"{"version":2,"namespace":"default","secrets":{"a":"one"}}"#
        );
    }

    #[test]
    fn escaped_values_round_trip_and_size_counts_escaping() {
        let mut vault = Vault::new("prod", Values::new());
        vault
            .secrets
            .insert("a\"b".into(), Zeroizing::new("雪\n\\\"".into()));
        let raw = Zeroizing::new(
            std::str::from_utf8(&vault.encode().unwrap())
                .unwrap()
                .to_owned(),
        );
        assert!(Vault::decode(raw).unwrap().secrets == vault.secrets);
        vault
            .secrets
            .insert("big".into(), Zeroizing::new("\n".repeat(LIMIT / 2)));
        assert!(vault.encode().is_err());
    }

    #[test]
    fn invalid_payloads_are_redacted() {
        for raw in [
            r#"{"version":1,"secrets":{"x":"private","\u0078":"other"}}"#,
            r#"{"version":3,"secrets":{"x":"private"}}"#,
            r#"{"version":2,"namespace":"","secrets":{"x":"private"}}"#,
            r#"{"version":2,"namespace":"a","namespace":"b","secrets":{"x":"private"}}"#,
            r#"{"version":2,"namespace":"a","secrets":{"x":"private","x":"other"}}"#,
            r#"{"version":2,"secrets":{"prod":{"x":"private"}}}"#,
            r#"{"version":1,"namespace":"prod","secrets":{"x":"private"}}"#,
            r#"{"version":1,"secrets":{"x":{"private":true}}}"#,
            r#"{"version":1,"secrets":{},"private":0}"#,
            r#"{"version":1,"secrets":{"":"private"}}"#,
            r#"[1,{"x":"private"}]"#,
            "private",
        ] {
            let error = Vault::decode(Zeroizing::new(raw.into())).err().unwrap();
            assert!(!format!("{error:?}").contains("private"));
        }
    }
}
