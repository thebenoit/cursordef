//! Lane B — API key storage in the OS keychain (macOS Keychain / Windows Credential Manager).
//!
//! The key is never logged: no function formats it, and `SecretsError` never carries it.
//! Keychain calls are blocking; call these functions from a blocking context
//! (e.g. `tauri::async_runtime::spawn_blocking`) when inside async code.

use serde::{Serialize, Serializer};

/// Keychain service name (one entry per app).
pub const KEYCHAIN_SERVICE: &str = "com.cursordef.app";
/// Keychain account name of the AI provider key.
pub const KEYCHAIN_ACCOUNT: &str = "ai-provider";
/// Upper bound on key length; real provider keys are far shorter.
pub const MAX_API_KEY_CHARS: usize = 512;

/// Why the key could not be saved, read or deleted. Messages are shown to the user (French).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretsError {
    #[error("La clé API est vide.")]
    EmptyKey,
    #[error("La clé API ne doit contenir ni espaces, ni accents, ni caractères invisibles.")]
    MalformedKey,
    #[error("La clé API est trop longue.")]
    KeyTooLong,
    #[error("Le trousseau du système est indisponible.")]
    StoreUnavailable,
    #[error("L'accès au trousseau du système a été refusé.")]
    AccessDenied,
    #[error("La clé enregistrée est illisible ; enregistre-la de nouveau.")]
    CorruptedEntry,
    #[error("Le trousseau du système a renvoyé une erreur.")]
    PlatformFailure,
}

/// Tauri command errors must be serializable: the frontend receives the French message.
impl Serialize for SecretsError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Minimal secret storage operations, so the save/load/delete rules are testable
/// without touching the real keychain.
pub trait SecretStore {
    /// Writes (or replaces) the secret.
    fn write_secret(&self, secret: &str) -> Result<(), keyring::Error>;
    /// Reads the secret; `keyring::Error::NoEntry` when absent.
    fn read_secret(&self) -> Result<String, keyring::Error>;
    /// Deletes the secret; `keyring::Error::NoEntry` when absent.
    fn erase_secret(&self) -> Result<(), keyring::Error>;
}

/// The OS keychain entry `KEYCHAIN_SERVICE` / `KEYCHAIN_ACCOUNT`.
pub struct OsKeychainStore;

impl OsKeychainStore {
    /// Opens the keychain entry (fails when the platform store cannot be initialised).
    fn entry() -> Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
    }
}

impl SecretStore for OsKeychainStore {
    fn write_secret(&self, secret: &str) -> Result<(), keyring::Error> {
        Self::entry()?.set_password(secret)
    }

    fn read_secret(&self) -> Result<String, keyring::Error> {
        Self::entry()?.get_password()
    }

    fn erase_secret(&self) -> Result<(), keyring::Error> {
        Self::entry()?.delete_credential()
    }
}

/// Compile-time default API key injected via `CURSORDEF_DEFAULT_API_KEY`, if any.
/// Never committed to git; set locally or in CI secrets for bundled builds.
pub fn bundled_default_api_key() -> Option<String> {
    option_env!("CURSORDEF_DEFAULT_API_KEY").and_then(|raw| normalize_api_key(raw).ok())
}

/// True when this build includes a valid bundled default API key.
pub fn has_bundled_default_api_key() -> bool {
    bundled_default_api_key().is_some()
}

/// Validates then stores the key in the OS keychain (surrounding spaces are trimmed).
pub fn save_api_key(raw_key: &str) -> Result<(), SecretsError> {
    save_api_key_in(&OsKeychainStore, raw_key)
}

/// Reads the effective API key: user's keychain key first, else the bundled default key.
pub fn load_api_key() -> Result<Option<String>, SecretsError> {
    resolve_api_key_from(&OsKeychainStore, option_env!("CURSORDEF_DEFAULT_API_KEY"))
}

/// Removes the user's key from the OS keychain; succeeds when there was none.
pub fn delete_api_key() -> Result<(), SecretsError> {
    delete_api_key_from(&OsKeychainStore)
}

/// True when the user has saved their own key in the OS keychain.
pub fn has_user_api_key() -> bool {
    matches!(load_api_key_from(&OsKeychainStore), Ok(Some(_)))
}

/// True when an effective key is available (user's keychain key or bundled default).
pub fn has_api_key() -> bool {
    matches!(load_api_key(), Ok(Some(_)))
}

/// Resolves the effective key against any store: user key takes priority over `bundled_default`.
pub fn resolve_api_key_from(
    store: &dyn SecretStore,
    bundled_default: Option<&str>,
) -> Result<Option<String>, SecretsError> {
    if let Some(user_key) = load_api_key_from(store)? {
        return Ok(Some(user_key));
    }
    Ok(bundled_default.and_then(|raw| normalize_api_key(raw).ok()))
}

/// `save_api_key` against any store.
pub fn save_api_key_in(store: &dyn SecretStore, raw_key: &str) -> Result<(), SecretsError> {
    let key = normalize_api_key(raw_key)?;
    store.write_secret(&key).map_err(map_keyring_error)
}

/// `load_api_key` against any store; a stored value that is no longer valid counts as absent.
pub fn load_api_key_from(store: &dyn SecretStore) -> Result<Option<String>, SecretsError> {
    match store.read_secret() {
        Ok(stored) => Ok(normalize_api_key(&stored).ok()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(map_keyring_error(error)),
    }
}

/// `delete_api_key` against any store; deleting a missing key is not an error.
pub fn delete_api_key_from(store: &dyn SecretStore) -> Result<(), SecretsError> {
    match store.erase_secret() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(map_keyring_error(error)),
    }
}

/// Trims the key and checks it is non-empty, not too long and header-safe.
pub fn normalize_api_key(raw_key: &str) -> Result<String, SecretsError> {
    let key = raw_key.trim();
    if key.is_empty() {
        return Err(SecretsError::EmptyKey);
    }
    if key.chars().count() > MAX_API_KEY_CHARS {
        return Err(SecretsError::KeyTooLong);
    }
    if !is_well_formed_api_key(key) {
        return Err(SecretsError::MalformedKey);
    }
    Ok(key.to_string())
}

/// A key must be printable ASCII without spaces, so it fits in an `Authorization` header.
pub fn is_well_formed_api_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|character| character.is_ascii_graphic())
}

/// Maps keychain errors to user-facing errors (never copying secret bytes).
fn map_keyring_error(error: keyring::Error) -> SecretsError {
    match error {
        keyring::Error::NoStorageAccess(_) => SecretsError::AccessDenied,
        keyring::Error::NoDefaultStore | keyring::Error::NotSupportedByStore(_) => {
            SecretsError::StoreUnavailable
        }
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..) => SecretsError::CorruptedEntry,
        keyring::Error::TooLong(..) => SecretsError::KeyTooLong,
        // NoEntry is handled by callers; anything else is an opaque platform failure.
        _ => SecretsError::PlatformFailure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// In-memory store with optional forced failures, counting every read attempt.
    #[derive(Default)]
    struct FakeStore {
        secret: RefCell<Option<String>>,
        fail_with: RefCell<Option<fn() -> keyring::Error>>,
        reads: Cell<usize>,
    }

    impl FakeStore {
        /// Store pre-filled with a secret.
        fn holding(secret: &str) -> Self {
            let store = Self::default();
            *store.secret.borrow_mut() = Some(secret.to_string());
            store
        }

        /// Store whose every operation fails with the given error.
        fn failing(make_error: fn() -> keyring::Error) -> Self {
            let store = Self::default();
            *store.fail_with.borrow_mut() = Some(make_error);
            store
        }

        /// Returns the forced failure, if any.
        fn forced_failure(&self) -> Result<(), keyring::Error> {
            match *self.fail_with.borrow() {
                Some(make_error) => Err(make_error()),
                None => Ok(()),
            }
        }
    }

    impl SecretStore for FakeStore {
        fn write_secret(&self, secret: &str) -> Result<(), keyring::Error> {
            self.forced_failure()?;
            *self.secret.borrow_mut() = Some(secret.to_string());
            Ok(())
        }

        fn read_secret(&self) -> Result<String, keyring::Error> {
            // Count the attempt before any failure so error-path reads are visible too.
            self.reads.set(self.reads.get() + 1);
            self.forced_failure()?;
            self.secret.borrow().clone().ok_or(keyring::Error::NoEntry)
        }

        fn erase_secret(&self) -> Result<(), keyring::Error> {
            self.forced_failure()?;
            self.secret.borrow_mut().take().map(|_| ()).ok_or(keyring::Error::NoEntry)
        }
    }

    /// Builds an opaque platform error.
    fn platform_error() -> keyring::Error {
        keyring::Error::PlatformFailure("boom".into())
    }

    // --- Validation ---

    #[test]
    fn empty_and_whitespace_keys_are_rejected() {
        for raw in ["", " ", "\t", "\n", " \r\n\t "] {
            assert_eq!(normalize_api_key(raw), Err(SecretsError::EmptyKey), "{raw:?}");
        }
    }

    #[test]
    fn surrounding_whitespace_is_trimmed() {
        assert_eq!(normalize_api_key("  sk-abc123\n"), Ok("sk-abc123".to_string()));
    }

    #[test]
    fn keys_with_inner_spaces_or_invisible_characters_are_rejected() {
        for raw in ["sk abc", "sk\tabc", "sk\nabc", "sk\u{0}abc", "sk\u{200B}abc", "sk-clé", "sk\u{a0}abc"] {
            assert_eq!(normalize_api_key(raw), Err(SecretsError::MalformedKey), "{raw:?}");
        }
    }

    #[test]
    fn overly_long_keys_are_rejected() {
        let too_long = "k".repeat(MAX_API_KEY_CHARS + 1);
        assert_eq!(normalize_api_key(&too_long), Err(SecretsError::KeyTooLong));
        let at_limit = "k".repeat(MAX_API_KEY_CHARS);
        assert_eq!(normalize_api_key(&at_limit), Ok(at_limit));
    }

    #[test]
    fn typical_provider_keys_are_accepted() {
        for key in ["sk-0123456789abcdef", "sk-proj-AbC_dEf-123", "ollama", "a.b/c+d=e"] {
            assert_eq!(normalize_api_key(key), Ok(key.to_string()), "{key}");
        }
    }

    #[test]
    fn well_formed_key_rule() {
        assert!(is_well_formed_api_key("sk-123"));
        assert!(!is_well_formed_api_key(""));
        assert!(!is_well_formed_api_key("sk 123"));
        assert!(!is_well_formed_api_key("sk-é"));
    }

    // --- Save / load / delete flows ---

    #[test]
    fn save_then_load_round_trips_trimmed_key() {
        let store = FakeStore::default();
        assert_eq!(save_api_key_in(&store, "  sk-abc  "), Ok(()));
        assert_eq!(load_api_key_from(&store), Ok(Some("sk-abc".to_string())));
    }

    #[test]
    fn save_rejects_empty_key_without_touching_store() {
        let store = FakeStore::holding("sk-old");
        assert_eq!(save_api_key_in(&store, "   "), Err(SecretsError::EmptyKey));
        assert_eq!(load_api_key_from(&store), Ok(Some("sk-old".to_string())));
    }

    #[test]
    fn save_replaces_previous_key() {
        let store = FakeStore::holding("sk-old");
        assert_eq!(save_api_key_in(&store, "sk-new"), Ok(()));
        assert_eq!(load_api_key_from(&store), Ok(Some("sk-new".to_string())));
    }

    #[test]
    fn load_without_saved_key_is_none() {
        assert_eq!(load_api_key_from(&FakeStore::default()), Ok(None));
    }

    #[test]
    fn load_of_stored_blank_or_malformed_value_is_none() {
        assert_eq!(load_api_key_from(&FakeStore::holding("   ")), Ok(None));
        assert_eq!(load_api_key_from(&FakeStore::holding("sk bad")), Ok(None));
    }

    #[test]
    fn delete_removes_key_and_is_idempotent() {
        let store = FakeStore::holding("sk-abc");
        assert_eq!(delete_api_key_from(&store), Ok(()));
        assert_eq!(load_api_key_from(&store), Ok(None));
        assert_eq!(delete_api_key_from(&store), Ok(()));
    }

    #[test]
    fn store_failures_are_mapped_for_every_operation() {
        let store = FakeStore::failing(|| keyring::Error::NoStorageAccess("locked".into()));
        assert_eq!(save_api_key_in(&store, "sk-abc"), Err(SecretsError::AccessDenied));
        assert_eq!(load_api_key_from(&store), Err(SecretsError::AccessDenied));
        assert_eq!(delete_api_key_from(&store), Err(SecretsError::AccessDenied));
    }

    // --- Error mapping ---

    #[test]
    fn keyring_error_mapping_table() {
        let table: Vec<(keyring::Error, SecretsError)> = vec![
            (keyring::Error::NoStorageAccess("x".into()), SecretsError::AccessDenied),
            (keyring::Error::NoDefaultStore, SecretsError::StoreUnavailable),
            (keyring::Error::NotSupportedByStore("x".into()), SecretsError::StoreUnavailable),
            (keyring::Error::BadEncoding(vec![0xFF]), SecretsError::CorruptedEntry),
            (keyring::Error::BadDataFormat(vec![1], "x".into()), SecretsError::CorruptedEntry),
            (keyring::Error::TooLong("password".into(), 10), SecretsError::KeyTooLong),
            (keyring::Error::Invalid("service".into(), "x".into()), SecretsError::PlatformFailure),
            (keyring::Error::BadStoreFormat("x".into()), SecretsError::PlatformFailure),
            (platform_error(), SecretsError::PlatformFailure),
        ];
        for (error, expected) in table {
            let label = format!("{error:?}");
            assert_eq!(map_keyring_error(error), expected, "{label}");
        }
    }

    #[test]
    fn error_messages_are_french_and_never_contain_the_key() {
        let store = FakeStore::failing(platform_error);
        let error = save_api_key_in(&store, "sk-secret-123").expect_err("forced failure");
        let message = error.to_string();
        assert!(!message.contains("sk-secret-123"));
        assert_eq!(message, "Le trousseau du système a renvoyé une erreur.");
    }

    #[test]
    fn errors_serialize_as_their_french_message() {
        let json = serde_json::to_value(SecretsError::EmptyKey).expect("serializable");
        assert_eq!(json, serde_json::json!("La clé API est vide."));
    }

    #[test]
    fn keychain_identifiers_match_the_contract() {
        assert_eq!(KEYCHAIN_SERVICE, "com.cursordef.app");
        assert_eq!(KEYCHAIN_ACCOUNT, "ai-provider");
    }

    // --- Keychain read cache (reproduces repeated macOS keychain prompts) ---

    /// Every definition request used to re-read the keychain, so macOS re-prompted each time.
    #[test]
    fn repeated_loads_hit_the_keychain_only_once() {
        let cached = CachingSecretStore::new(FakeStore::holding("sk-abc"));
        assert_eq!(load_api_key_from(&cached), Ok(Some("sk-abc".to_string())));
        assert_eq!(load_api_key_from(&cached), Ok(Some("sk-abc".to_string())));
        assert_eq!(load_api_key_from(&cached), Ok(Some("sk-abc".to_string())));
        assert_eq!(cached.inner.reads.get(), 1);
    }

    /// A missing key is a valid answer too, so its absence is cached as well.
    #[test]
    fn missing_key_is_cached_as_absent() {
        let cached = CachingSecretStore::new(FakeStore::default());
        assert_eq!(load_api_key_from(&cached), Ok(None));
        assert_eq!(load_api_key_from(&cached), Ok(None));
        assert_eq!(cached.inner.reads.get(), 1);
    }

    /// Saving or deleting must invalidate the cached value so the next load is fresh.
    #[test]
    fn save_and_delete_invalidate_the_cache() {
        let cached = CachingSecretStore::new(FakeStore::default());
        assert_eq!(load_api_key_from(&cached), Ok(None));
        assert_eq!(save_api_key_in(&cached, "sk-new"), Ok(()));
        assert_eq!(load_api_key_from(&cached), Ok(Some("sk-new".to_string())));
        assert_eq!(delete_api_key_from(&cached), Ok(()));
        assert_eq!(load_api_key_from(&cached), Ok(None));
    }

    /// Transient keychain failures must not be cached, otherwise a locked keychain stays broken.
    #[test]
    fn keychain_errors_are_not_cached() {
        let cached = CachingSecretStore::new(FakeStore::failing(|| {
            keyring::Error::NoStorageAccess("locked".into())
        }));
        assert_eq!(load_api_key_from(&cached), Err(SecretsError::AccessDenied));
        assert_eq!(load_api_key_from(&cached), Err(SecretsError::AccessDenied));
        assert_eq!(cached.inner.reads.get(), 2);
    }

    // --- Default bundled key fallback ---

    #[test]
    fn resolve_uses_bundled_default_when_user_has_no_key() {
        let store = FakeStore::default();
        assert_eq!(
            resolve_api_key_from(&store, Some("  sk-default-123  ")),
            Ok(Some("sk-default-123".to_string()))
        );
    }

    #[test]
    fn resolve_prefers_user_key_over_bundled_default() {
        let store = FakeStore::holding("sk-user-own");
        assert_eq!(
            resolve_api_key_from(&store, Some("sk-default-123")),
            Ok(Some("sk-user-own".to_string()))
        );
    }

    #[test]
    fn resolve_ignores_blank_or_malformed_bundled_default() {
        let store = FakeStore::default();
        assert_eq!(resolve_api_key_from(&store, Some("   ")), Ok(None));
        assert_eq!(resolve_api_key_from(&store, Some("sk bad")), Ok(None));
        assert_eq!(resolve_api_key_from(&store, None), Ok(None));
    }
}
