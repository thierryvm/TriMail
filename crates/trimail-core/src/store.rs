//! Refresh token storage in the operating system's credential store
//! (Windows Credential Manager, macOS Keychain, Secret Service on Linux).
//!
//! Only the refresh token is stored. Access tokens live in memory for the
//! duration of one command and are never written anywhere.

use crate::jwt::is_valid_account_id;
use crate::secret::{Secret, wipe_bytes};

/// Service name under which TriMail entries are filed in the keyring.
pub const KEYRING_SERVICE: &str = "trimail";

/// Prefix of the entry name for Microsoft Graph accounts
/// (`<provider>:<stable id>`, see ADR 0006).
const GRAPH_PREFIX: &str = "graph:";

/// Why the keyring could not be used. Variants never carry secret data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// No credential store is available on this system.
    #[error("aucun trousseau système n'est disponible sur cette machine")]
    NoBackend,
    /// The store exists but is locked or access was refused.
    #[error("le trousseau système est verrouillé ou l'accès a été refusé")]
    Locked,
    /// The stored value is not valid text.
    #[error("l'entrée du trousseau est illisible ; reconnecte le compte")]
    Corrupt,
    /// The value is too long for this platform's store.
    #[error("le jeton est trop long pour le trousseau de ce système")]
    TooLong,
    /// The account identifier is not safe to use in an entry name.
    #[error("identifiant de compte invalide")]
    InvalidAccount,
    /// The platform store reported a failure.
    #[error("le trousseau système a renvoyé une erreur")]
    Platform,
    /// Any other keyring error.
    #[error("erreur inattendue du trousseau système")]
    Other,
}

/// Where refresh tokens are kept, keyed by stable account identifier.
pub trait TokenStore {
    /// Stores (or replaces) the refresh token of an account.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the store cannot be written.
    fn save(&self, account_id: &str, refresh_token: &str) -> Result<(), StoreError>;

    /// Loads the refresh token of an account, `None` when there is none.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the store cannot be read.
    fn load(&self, account_id: &str) -> Result<Option<Secret>, StoreError>;

    /// Deletes the refresh token of an account. Deleting a missing entry is
    /// not an error.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the store cannot be written.
    fn delete(&self, account_id: &str) -> Result<(), StoreError>;
}

/// The system keyring, through the `keyring` crate.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(account_id: &str) -> Result<keyring::Entry, StoreError> {
        let user = entry_name(account_id)?;
        keyring::Entry::new(KEYRING_SERVICE, &user).map_err(map_error)
    }
}

impl TokenStore for KeyringStore {
    fn save(&self, account_id: &str, refresh_token: &str) -> Result<(), StoreError> {
        // Stored as raw UTF-8 bytes: `set_password` encodes UTF-16 on
        // Windows, which halves the room left for long refresh tokens.
        Self::entry(account_id)?
            .set_secret(refresh_token.as_bytes())
            .map_err(map_error)
    }

    fn load(&self, account_id: &str) -> Result<Option<Secret>, StoreError> {
        match Self::entry(account_id)?.get_secret() {
            Ok(bytes) => decode_token(bytes).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_error(err)),
        }
    }

    fn delete(&self, account_id: &str) -> Result<(), StoreError> {
        match Self::entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_error(err)),
        }
    }
}

/// Builds the keyring entry name of a Graph account.
///
/// # Errors
///
/// Returns [`StoreError::InvalidAccount`] for an unsafe identifier.
pub fn entry_name(account_id: &str) -> Result<String, StoreError> {
    if !is_valid_account_id(account_id) {
        return Err(StoreError::InvalidAccount);
    }
    Ok(format!("{GRAPH_PREFIX}{account_id}"))
}

/// Decodes a stored token, rejecting bytes that are not UTF-8 without
/// echoing them back. The bytes are moved into the [`Secret`], not copied;
/// rejected bytes are wiped before they are dropped.
fn decode_token(bytes: Vec<u8>) -> Result<Secret, StoreError> {
    String::from_utf8(bytes).map(Secret::new).map_err(|err| {
        wipe_bytes(&mut err.into_bytes());
        StoreError::Corrupt
    })
}

/// Maps a keyring error to [`StoreError`], dropping any payload: some
/// variants carry the raw stored bytes, which would be the token itself.
fn map_error(err: keyring::Error) -> StoreError {
    match err {
        keyring::Error::NoDefaultStore => StoreError::NoBackend,
        keyring::Error::NoStorageAccess(_) => StoreError::Locked,
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(_, _) => StoreError::Corrupt,
        keyring::Error::TooLong(_, _) => StoreError::TooLong,
        keyring::Error::PlatformFailure(_) => StoreError::Platform,
        _ => StoreError::Other,
    }
}

#[cfg(test)]
pub mod fake {
    //! In-memory store for tests.

    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::{StoreError, TokenStore, entry_name};
    use crate::secret::Secret;

    #[derive(Default)]
    pub struct MemoryStore {
        pub entries: RefCell<HashMap<String, String>>,
    }

    impl TokenStore for MemoryStore {
        fn save(&self, account_id: &str, refresh_token: &str) -> Result<(), StoreError> {
            let key = entry_name(account_id)?;
            self.entries
                .borrow_mut()
                .insert(key, refresh_token.to_owned());
            Ok(())
        }

        fn load(&self, account_id: &str) -> Result<Option<Secret>, StoreError> {
            let key = entry_name(account_id)?;
            Ok(self
                .entries
                .borrow()
                .get(&key)
                .map(|t| Secret::from(t.as_str())))
        }

        fn delete(&self, account_id: &str) -> Result<(), StoreError> {
            let key = entry_name(account_id)?;
            self.entries.borrow_mut().remove(&key);
            Ok(())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::fake::MemoryStore;
    use super::*;

    #[test]
    fn entry_name_uses_graph_prefix() {
        assert_eq!(entry_name("abc-123").as_deref(), Ok("graph:abc-123"));
    }

    #[test]
    fn entry_name_rejects_unsafe_ids() {
        for bad in ["", "a:b", "../x", "a b", &"a".repeat(129)] {
            assert_eq!(entry_name(bad), Err(StoreError::InvalidAccount), "{bad}");
        }
    }

    #[test]
    fn error_mapping_drops_payload() {
        let mapped = map_error(keyring::Error::BadEncoding(b"secret".to_vec()));
        assert_eq!(mapped, StoreError::Corrupt);
        assert!(!format!("{mapped} {mapped:?}").contains("secret"));
        assert_eq!(map_error(keyring::Error::NoEntry), StoreError::Other);
        assert_eq!(
            map_error(keyring::Error::NoDefaultStore),
            StoreError::NoBackend
        );
    }

    #[test]
    fn decode_token_accepts_utf8_and_rejects_garbage() {
        assert_eq!(
            decode_token(b"M.C5_rt".to_vec()),
            Ok(Secret::from("M.C5_rt"))
        );
        assert_eq!(
            decode_token(vec![0xff, 0xfe, 0x00]),
            Err(StoreError::Corrupt)
        );
    }

    #[test]
    fn memory_store_round_trip() {
        let store = MemoryStore::default();
        assert_eq!(store.load("acc"), Ok(None));
        assert_eq!(store.save("acc", "rt-1"), Ok(()));
        assert_eq!(store.save("acc", "rt-2"), Ok(()));
        assert_eq!(store.load("acc"), Ok(Some(Secret::from("rt-2"))));
        assert_eq!(store.delete("acc"), Ok(()));
        assert_eq!(store.delete("acc"), Ok(()));
        assert_eq!(store.load("acc"), Ok(None));
    }
}
