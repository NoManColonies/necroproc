//! The secret store's failures: the CLI's `secret` verbs raise them
//! against `main`'s dispatcher (through the transparent `Secret`
//! variant). keyring-core's own error is non-exhaustive and carries a
//! credential vector in one arm — it is read at ONE pure seat
//! ([`voice`]) and boxed into the variants. THE RAW ERROR never
//! crosses into `SpawnError` (the size lesson: its
//! `Ambiguous(Vec<Entry>)`); the boxed voices do — the injection's
//! raise carries a [`SecretError`] as its `SpawnError::Secret`
//! source (132).

use snafu::IntoError;
use snafu::Snafu;

/// Everything a keychain read can raise.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(crate)))]
pub enum SecretError {
    /// Only operator-facing text. Never propagate JSON diagnostics or payloads.
    #[snafu(display("{message}"))]
    Vault {
        message: String,
        backtrace: snafu::Backtrace,
    },

    /// The store could not be reached at all: no session bus behind
    /// the address (the Linux Secret Service), a locked keychain, or
    /// no store installed. The Linux voice names the remedy — a
    /// daemon restarted without its bus hands out nothing.
    #[cfg_attr(
        target_os = "linux",
        snafu(display("the secret store is unavailable: {source} — run `just keyring-unlock`"))
    )]
    #[cfg_attr(
        not(target_os = "linux"),
        snafu(display("the secret store is unavailable: {source}"))
    )]
    Unavailable {
        source: Box<keyring_core::Error>,
        backtrace: snafu::Backtrace,
    },

    /// No credential answers this name — the delete's warning face
    /// speaks these same words.
    #[snafu(display("no secret named {name}"))]
    NotFound {
        name: String,
        backtrace: snafu::Backtrace,
    },

    /// The store refused a parameter: the name's shape is the store's
    /// law (ours is only non-empty), a stored value that is not
    /// UTF-8, more than one credential for one name. The source tells
    /// which.
    #[snafu(display("the secret store refused the request: {source}"))]
    Invalid {
        source: Box<keyring_core::Error>,
        backtrace: snafu::Backtrace,
    },

    /// Reading a piped value off stdin failed.
    #[snafu(display("could not read the secret's value: {source}"))]
    Io {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },
}

/// The ONE seat keyring-core's error is read at: the classification
/// into our four voices, the name attached. Pure — pinned over
/// constructed errors, no store in a lib test. The non-exhaustive
/// enum's future variants land on the refused voice: the crate's own
/// docs ask for a default handling, and the source still tells the
/// whole story.
pub(crate) fn voice(error: keyring_core::Error, name: &str) -> SecretError {
    use keyring_core::Error as Keyring;
    match error {
        Keyring::NoEntry => NotFoundSnafu {
            name: name.to_owned(),
        }
        .build(),
        error @ (Keyring::NoStorageAccess(_)
        | Keyring::PlatformFailure(_)
        | Keyring::NoDefaultStore) => UnavailableSnafu.into_error(Box::new(error)),
        error => InvalidSnafu.into_error(Box::new(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::voice;
    use crate::error::secret::SecretError;

    /// The classification's pins, over constructed keyring errors:
    /// the missing name, the unreachable store, the refused
    /// parameter — and the non-exhaustive enum's catch-all.
    #[test]
    fn the_voice_classifies_the_constructed_errors() {
        assert_eq!(
            voice(keyring_core::Error::NoEntry, "db-pass").to_string(),
            "no secret named db-pass",
            "the missing name's words are the delete warning's"
        );

        let unavailable = voice(keyring_core::Error::NoDefaultStore, "db-pass");
        assert!(matches!(unavailable, SecretError::Unavailable { .. }));
        assert!(
            unavailable.to_string().contains("unavailable"),
            "the fact line: {unavailable}"
        );

        let refused = voice(
            keyring_core::Error::Invalid("user".to_owned(), "empty".to_owned()),
            "db-pass",
        );
        assert!(matches!(refused, SecretError::Invalid { .. }));
        assert!(
            refused.to_string().contains("refused the request"),
            "the fact line: {refused}"
        );

        // A constructed arm of the non-exhaustive enum lands on the
        // refused voice, the source riding through.
        let future = voice(keyring_core::Error::Ambiguous(Vec::new()), "db-pass");
        assert!(matches!(future, SecretError::Invalid { .. }));
    }

    /// The Linux voice names the remedy — a store that cannot be
    /// reached teaches its own rescue.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_linux_voice_names_the_remedy() {
        let unavailable = voice(keyring_core::Error::NoDefaultStore, "db-pass");
        assert!(
            unavailable.to_string().contains("just keyring-unlock"),
            "{unavailable}"
        );
    }

    /// The raise's verdict names the secret over the voice (132):
    /// the `SpawnError::Secret` display is the secret's name, then
    /// the store's words — never a value.
    #[test]
    fn the_spawn_verdict_names_the_secret_over_the_voice() {
        use super::NotFoundSnafu;
        use snafu::IntoError as _;
        let missing = crate::error::spawn::SecretSnafu {
            name: String::from("db-pass").into_boxed_str(),
        }
        .into_error(
            NotFoundSnafu {
                name: String::from("db-pass"),
            }
            .build(),
        );
        assert_eq!(
            missing.to_string(),
            "secret db-pass: no secret named db-pass",
            "the raise names the secret, then the store's voice"
        );
    }
}
