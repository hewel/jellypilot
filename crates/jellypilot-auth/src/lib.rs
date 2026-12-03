//! Authentication workflows and secure profile storage for JellyPilot frontends.

pub mod login;
mod storage;

use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use jellypilot_core::watchlist::ProfileScope;
use jellypilot_media_server::{Credentials, JellyfinClient, MediaServerProvider, SavedSession};
#[cfg(feature = "native")]
use keyring::{Entry, Error as KeyringError};
use storage::ProfileState;
use tokio::sync::oneshot;
use zeroize::{Zeroize, Zeroizing};

#[cfg(feature = "native")]
const KEYRING_SERVICE: &str = "io.github.hewel.JellyPilot";
#[cfg(feature = "native")]
const KEYRING_ACCOUNT: &str = "saved-media-server-profiles-v1";
const WORKER_THREAD_NAME: &str = "jellypilot-secret-service";

pub struct SensitiveSavedSession(Option<SavedSession>);

impl SensitiveSavedSession {
    /// Captures the client's current session behind its zeroizing owner.
    ///
    /// Callers outside `jellypilot-auth` never own a plain [`SavedSession`]:
    /// the access token crosses frontend boundaries only through this wrapper.
    pub fn from_client(client: &JellyfinClient) -> Option<Self> {
        client.login().get_saved_session().map(Self::new)
    }

    /// Wraps a session so its access token is zeroized when dropped.
    fn new(session: SavedSession) -> Self {
        Self(Some(session))
    }

    /// Wraps an already-owned session for storage or tests.
    #[doc(hidden)]
    pub fn from_saved_session(session: SavedSession) -> Self {
        Self::new(session)
    }

    /// Transfers the session into secure storage. This is deliberately
    /// crate-private so a plain access-token string cannot reach frontends.
    fn take_for_storage(&mut self) -> SavedSession {
        self.0
            .take()
            .expect("a sensitive saved session can only be stored once")
    }
}

impl Deref for SensitiveSavedSession {
    type Target = SavedSession;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("a consumed sensitive saved session cannot be borrowed")
    }
}

impl Zeroize for SensitiveSavedSession {
    fn zeroize(&mut self) {
        if let Some(session) = &mut self.0 {
            session.access_token.zeroize();
        }
    }
}

impl Drop for SensitiveSavedSession {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl fmt::Debug for SensitiveSavedSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SensitiveSavedSession([redacted])")
    }
}

pub struct AuthCredentials(Credentials);

impl Deref for AuthCredentials {
    type Target = Credentials;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for AuthCredentials {
    fn drop(&mut self) {
        self.0.password.zeroize();
    }
}

impl fmt::Debug for AuthCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AuthCredentials([redacted])")
    }
}

#[derive(Clone)]
pub struct AuthStore {
    credential: Arc<dyn SecureCredential>,
    operation: Arc<Mutex<()>>,
}

#[cfg(feature = "native")]
struct SecretServiceCredential {
    access: Mutex<()>,
}

/// Failure modes a protected credential adapter can report.
///
/// `Missing` means no credential blob exists yet; `Unavailable` covers a
/// locked or absent platform store; `WriteFailed` covers rejected writes and
/// deletes. Platform adapters (Android Keystore, desktop Secret Service)
/// implement [`SecureCredential`] against these outcomes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialError {
    Missing,
    Unavailable,
    WriteFailed,
}

/// Platform-provided protected storage for the serialized profile blob.
///
/// Implementations receive and return opaque secret bytes only; encryption,
/// key custody, and access serialization belong to the adapter. All methods
/// run on the store's dedicated worker thread, never on an async executor.
pub trait SecureCredential: Send + Sync {
    fn read(&self) -> Result<Vec<u8>, CredentialError>;
    fn write(&self, secret: &[u8]) -> Result<(), CredentialError>;
    fn delete(&self) -> Result<(), CredentialError>;
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub struct SavedProfileKey(String);
impl SavedProfileKey {
    /// Derives the stable secure-storage key for a profile identity.
    pub fn for_identity(provider: MediaServerProvider, server_url: &str, user_id: &str) -> Self {
        profile_key_for_identity(provider, server_url, user_id)
    }

    /// Derives the same stable profile key used by secure storage.
    pub fn for_session(session: &SavedSession) -> Self {
        profile_key(session)
    }

    /// Derives the stable secure-storage key for a display-free profile scope.
    pub fn for_scope(scope: &ProfileScope) -> Self {
        profile_key_for_identity(scope.provider(), scope.server_url(), scope.user_id())
    }

    /// Rebuilds a key previously returned by [`Self::as_str`].
    ///
    /// Keys are opaque outside this crate; this exists so FFI boundaries can
    /// round-trip them without re-deriving identity semantics.
    pub fn from_raw(raw: String) -> Self {
        Self(raw)
    }

    /// The opaque key string for transport across FFI boundaries.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SavedProfileKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SavedProfileKey([redacted])")
    }
}

#[derive(Clone)]
pub struct SavedProfileSummary {
    pub key: SavedProfileKey,
    provider: MediaServerProvider,
    pub server_url: String,
    pub server_name: Option<String>,
    pub user_name: String,
    scope: ProfileScope,
}

impl SavedProfileSummary {
    pub const fn key(&self) -> &SavedProfileKey {
        &self.key
    }

    pub const fn provider(&self) -> MediaServerProvider {
        self.provider
    }

    pub fn server_url(&self) -> &str {
        &self.server_url
    }

    pub fn user_name(&self) -> &str {
        &self.user_name
    }

    /// Stable server-user identity used to partition device-local data.
    pub const fn scope(&self) -> &ProfileScope {
        &self.scope
    }

    pub fn title(&self) -> String {
        format!("{}@{}", self.user_name, self.server_display_name())
    }

    pub const fn subtitle(&self) -> &'static str {
        match self.provider {
            MediaServerProvider::Jellyfin => "Jellyfin",
            MediaServerProvider::Emby => "Emby",
        }
    }

    pub fn restore_accessibility_label(&self) -> String {
        format!(
            "Restore saved sign-in for {} on {}",
            self.user_name,
            self.server_display_name()
        )
    }

    pub fn forget_accessibility_label(&self) -> String {
        format!(
            "Forget saved sign-in for {} on {}",
            self.user_name,
            self.server_display_name()
        )
    }

    pub fn forget_confirmation(&self) -> String {
        format!(
            "{} on {} will need a password to sign in again.",
            self.user_name,
            self.server_display_name()
        )
    }

    fn server_display_name(&self) -> &str {
        self.server_name.as_deref().unwrap_or(&self.server_url)
    }
}

/// Redacted saved-profile index plus the only profile eligible for startup restore.
#[derive(Clone, Debug)]
pub struct SavedProfilesSnapshot {
    profiles: Vec<SavedProfileSummary>,
    last_successfully_activated: Option<SavedProfileKey>,
}

impl SavedProfilesSnapshot {
    pub fn profiles(&self) -> &[SavedProfileSummary] {
        &self.profiles
    }

    pub fn into_profiles(self) -> Vec<SavedProfileSummary> {
        self.profiles
    }

    pub const fn last_successfully_activated(&self) -> Option<&SavedProfileKey> {
        self.last_successfully_activated.as_ref()
    }
}

impl fmt::Debug for SavedProfileSummary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedProfileSummary")
            .field("key", &self.key)
            .field("provider", &self.provider)
            .field("server_url", &"[redacted]")
            .field("server_name", &self.server_name)
            .field("user_name", &self.user_name)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthStorageError {
    Unavailable,
    Corrupt,
    ProfileNotFound,
    WriteFailed,
}

impl fmt::Display for AuthStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Unavailable => "protected credential storage is unavailable or locked",
            Self::Corrupt => "saved authentication data is invalid",
            Self::ProfileNotFound => "the saved profile no longer exists",
            Self::WriteFailed => "saved authentication could not be updated",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for AuthStorageError {}

#[cfg(feature = "native")]
impl Default for AuthStore {
    fn default() -> Self {
        Self::with_credential(Arc::new(SecretServiceCredential {
            access: Mutex::new(()),
        }))
    }
}

impl AuthStore {
    /// Creates a store persisting through an injected platform credential
    /// adapter. Desktop uses [`AuthStore::default`] (OS keyring); Android
    /// passes its Keystore-protected adapter here.
    pub fn with_credential(credential: Arc<dyn SecureCredential>) -> Self {
        Self {
            credential,
            operation: Arc::new(Mutex::new(())),
        }
    }

    pub const fn protect_credentials(credentials: Credentials) -> AuthCredentials {
        AuthCredentials(credentials)
    }

    pub async fn load_profiles(&self) -> Result<Vec<SavedProfileSummary>, AuthStorageError> {
        self.load_profiles_snapshot()
            .await
            .map(SavedProfilesSnapshot::into_profiles)
    }

    /// Loads saved profiles and the last profile successfully adopted by the app.
    pub async fn load_profiles_snapshot(&self) -> Result<SavedProfilesSnapshot, AuthStorageError> {
        self.run(|store| store.load_profiles_snapshot_blocking())
            .await
    }

    pub async fn load_session(
        &self,
        key: SavedProfileKey,
    ) -> Result<SensitiveSavedSession, AuthStorageError> {
        self.run(move |store| store.load_session_blocking(&key))
            .await
    }

    /// Saves a session while retaining its zeroizing owner across the async
    /// boundary and into the secure-storage worker.
    ///
    /// A plain [`SavedSession`] access token is exposed only inside that
    /// worker; frontend tasks always retain [`SensitiveSavedSession`].
    pub async fn save_session(
        &self,
        session: SensitiveSavedSession,
    ) -> Result<(SavedProfileKey, Vec<SavedProfileSummary>), AuthStorageError> {
        self.run(move |store| store.save_session_blocking(session))
            .await
    }

    pub async fn remove_profile(
        &self,
        key: SavedProfileKey,
    ) -> Result<Vec<SavedProfileSummary>, AuthStorageError> {
        self.run(move |store| store.remove_profile_blocking(&key))
            .await
    }

    /// Records a restorable profile after its validated candidate has been adopted.
    ///
    /// Failed validation must not call this method. A stale key returns
    /// [`AuthStorageError::ProfileNotFound`] without changing the prior selection.
    pub async fn record_successful_activation(
        &self,
        key: SavedProfileKey,
    ) -> Result<(), AuthStorageError> {
        self.run(move |store| store.record_successful_activation_blocking(&key))
            .await
    }

    async fn run<T, F>(&self, operation: F) -> Result<T, AuthStorageError>
    where
        T: Send + 'static,
        F: FnOnce(Self) -> Result<T, AuthStorageError> + Send + 'static,
    {
        let store = self.clone();
        let (sender, receiver) = oneshot::channel();
        std::thread::Builder::new()
            .name(WORKER_THREAD_NAME.to_owned())
            .spawn(move || {
                let _ = sender.send(operation(store));
            })
            .map_err(|_| AuthStorageError::Unavailable)?;
        receiver.await.map_err(|_| AuthStorageError::Unavailable)?
    }

    fn load_profiles_snapshot_blocking(&self) -> Result<SavedProfilesSnapshot, AuthStorageError> {
        let _operation = self.lock_operation()?;
        self.load_state()?.snapshot()
    }

    fn load_session_blocking(
        &self,
        key: &SavedProfileKey,
    ) -> Result<SensitiveSavedSession, AuthStorageError> {
        let _operation = self.lock_operation()?;
        self.load_state()?.session(key)
    }

    fn save_session_blocking(
        &self,
        session: SensitiveSavedSession,
    ) -> Result<(SavedProfileKey, Vec<SavedProfileSummary>), AuthStorageError> {
        let _operation = self.lock_operation()?;
        let mut state = self.load_state()?;
        let key = state.save(session)?;
        // Summaries are computed before the write: a failure here leaves the
        // stored blob untouched, so an error never misreports a committed
        // save as failed.
        let summaries = state.summaries()?;
        self.write_state(&state)?;
        Ok((key, summaries))
    }

    fn remove_profile_blocking(
        &self,
        key: &SavedProfileKey,
    ) -> Result<Vec<SavedProfileSummary>, AuthStorageError> {
        let _operation = self.lock_operation()?;
        let mut state = self.load_state()?;
        state.remove(key)?;
        // Compute summaries before changing protected storage so an error
        // never misreports a committed removal as failed.
        let summaries = state.summaries()?;
        if state.can_delete() {
            self.delete_all()?;
        } else {
            self.write_state(&state)?;
        }
        Ok(summaries)
    }

    fn record_successful_activation_blocking(
        &self,
        key: &SavedProfileKey,
    ) -> Result<(), AuthStorageError> {
        let _operation = self.lock_operation()?;
        let mut state = self.load_state()?;
        if !state.record_activation(key)? {
            return Ok(());
        }
        self.write_state(&state)
    }

    fn load_state(&self) -> Result<ProfileState, AuthStorageError> {
        let secret = match self.credential.read() {
            Ok(secret) => Zeroizing::new(secret),
            Err(CredentialError::Missing) => {
                return Ok(ProfileState::default());
            }
            Err(CredentialError::Unavailable | CredentialError::WriteFailed) => {
                return Err(AuthStorageError::Unavailable);
            }
        };
        ProfileState::decode(secret.as_slice())
    }

    fn write_state(&self, state: &ProfileState) -> Result<(), AuthStorageError> {
        let encoded = state.encode()?;
        self.credential
            .write(encoded.as_slice())
            .map_err(|_| AuthStorageError::WriteFailed)
    }

    fn delete_all(&self) -> Result<(), AuthStorageError> {
        match self.credential.delete() {
            Ok(()) | Err(CredentialError::Missing) => Ok(()),
            Err(CredentialError::Unavailable | CredentialError::WriteFailed) => {
                Err(AuthStorageError::WriteFailed)
            }
        }
    }

    fn lock_operation(&self) -> Result<std::sync::MutexGuard<'_, ()>, AuthStorageError> {
        self.operation
            .lock()
            .map_err(|_| AuthStorageError::Unavailable)
    }
}

#[cfg(feature = "native")]
impl SecureCredential for SecretServiceCredential {
    fn read(&self) -> Result<Vec<u8>, CredentialError> {
        let _guard = self
            .access
            .lock()
            .map_err(|_| CredentialError::Unavailable)?;
        match keyring_entry()?.get_secret() {
            Ok(secret) => Ok(secret),
            Err(KeyringError::NoEntry) => Err(CredentialError::Missing),
            Err(_) => Err(CredentialError::Unavailable),
        }
    }

    fn write(&self, secret: &[u8]) -> Result<(), CredentialError> {
        let _guard = self
            .access
            .lock()
            .map_err(|_| CredentialError::Unavailable)?;
        keyring_entry()?
            .set_secret(secret)
            .map_err(|_| CredentialError::WriteFailed)
    }

    fn delete(&self) -> Result<(), CredentialError> {
        let _guard = self
            .access
            .lock()
            .map_err(|_| CredentialError::Unavailable)?;
        match keyring_entry()?.delete_credential() {
            Ok(()) => Ok(()),
            Err(KeyringError::NoEntry) => Err(CredentialError::Missing),
            Err(_) => Err(CredentialError::WriteFailed),
        }
    }
}

#[cfg(feature = "native")]
fn keyring_entry() -> Result<Entry, CredentialError> {
    Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT).map_err(|_| CredentialError::Unavailable)
}

fn profile_key(session: &SavedSession) -> SavedProfileKey {
    profile_key_for_identity(session.provider, &session.server_url, &session.user_id)
}

fn profile_key_for_identity(
    provider: MediaServerProvider,
    server_url: &str,
    user_id: &str,
) -> SavedProfileKey {
    let provider = match provider {
        MediaServerProvider::Jellyfin => "jellyfin",
        MediaServerProvider::Emby => "emby",
    };
    SavedProfileKey(format!(
        "{provider}|{}|{user_id}",
        server_url.trim().trim_end_matches('/'),
        user_id = user_id.trim()
    ))
}

fn valid_session(session: &SavedSession) -> bool {
    ProfileScope::new(session.provider, &session.server_url, &session.user_id).is_ok()
        && !session.access_token.trim().is_empty()
        && !session.user_name.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[derive(Default)]
    struct MemoryCredential {
        secret: Mutex<Option<Vec<u8>>>,
        fail_delete: AtomicBool,
        fail_write: AtomicBool,
    }

    impl SecureCredential for MemoryCredential {
        fn read(&self) -> Result<Vec<u8>, CredentialError> {
            self.secret
                .lock()
                .map_err(|_| CredentialError::Unavailable)?
                .clone()
                .ok_or(CredentialError::Missing)
        }

        fn write(&self, secret: &[u8]) -> Result<(), CredentialError> {
            if self.fail_write.load(Ordering::Relaxed) {
                return Err(CredentialError::WriteFailed);
            }
            *self
                .secret
                .lock()
                .map_err(|_| CredentialError::Unavailable)? = Some(secret.to_vec());
            Ok(())
        }

        fn delete(&self) -> Result<(), CredentialError> {
            if self.fail_delete.load(Ordering::Relaxed) {
                return Err(CredentialError::WriteFailed);
            }
            self.secret
                .lock()
                .map_err(|_| CredentialError::Unavailable)?
                .take()
                .map(|_| ())
                .ok_or(CredentialError::Missing)
        }
    }

    fn store_with(credential: Arc<dyn SecureCredential>) -> AuthStore {
        AuthStore {
            credential,
            operation: Arc::new(Mutex::new(())),
        }
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn save(
        store: &AuthStore,
        s: SavedSession,
    ) -> Result<(SavedProfileKey, Vec<SavedProfileSummary>), AuthStorageError> {
        block_on(store.save_session(SensitiveSavedSession::new(s)))
    }

    fn snap(store: &AuthStore) -> SavedProfilesSnapshot {
        block_on(store.load_profiles_snapshot()).unwrap()
    }

    fn token(store: &AuthStore, key: &SavedProfileKey) -> String {
        block_on(store.load_session(key.clone()))
            .unwrap()
            .access_token
            .clone()
    }

    fn session(access_token: &str) -> SavedSession {
        SavedSession {
            provider: MediaServerProvider::Jellyfin,
            server_url: "https://media.example.com".to_owned(),
            access_token: access_token.to_owned(),
            user_id: "user-1".to_owned(),
            user_name: "Ada".to_owned(),
            server_name: Some("Media Room".to_owned()),
            device_id: Some("jellypilot-device".to_owned()),
        }
    }

    fn second_session(access_token: &str) -> SavedSession {
        SavedSession {
            user_id: "user-2".to_owned(),
            user_name: "Grace".to_owned(),
            ..session(access_token)
        }
    }

    fn v3_fixture() -> serde_json::Value {
        let mut jf = serde_json::to_value(session("jellyfin-token")).unwrap();
        jf["incarnation"] = 4.into();
        jf["proxyToken"] = "preserved-proxy-token".into();
        let (mut emby, mut moon) = (jf.clone(), jf.clone());
        (emby["provider"], emby["incarnation"]) = ("emby".into(), 7.into());
        (moon["provider"], moon["incarnation"]) = ("moonTvPlus".into(), 9.into());
        serde_json::json!({
            "version": 3,
            "profiles": [jf, emby, moon],
            "lastSuccessfullyActivated": profile_key(&session("unused")).as_str(),
            "nextIncarnation": 12,
        })
    }

    fn store_fixture(value: &serde_json::Value) -> (AuthStore, Arc<MemoryCredential>) {
        let cred = Arc::new(MemoryCredential::default());
        cred.write(&serde_json::to_vec(value).unwrap()).unwrap();
        (store_with(cred.clone()), cred)
    }

    fn read_fixture(cred: &MemoryCredential) -> serde_json::Value {
        serde_json::from_slice(&cred.read().unwrap()).unwrap()
    }

    #[test]
    fn saved_profile_and_session_debug_redacts_secrets_and_identity() {
        let saved = session("secret-token");
        assert!(!format!("{saved:?}").contains("secret-token"));
        let store = store_with(Arc::new(MemoryCredential::default()));
        let summary = save(&store, saved).unwrap().1.remove(0);
        let debug = format!("{summary:?}");
        assert!(!debug.contains("media.example.com") && !debug.contains("user-1"));
    }

    #[test]
    fn legacy_v1_store_loads_without_a_startup_selection() {
        let (store, _) = store_fixture(
            &serde_json::json!({ "version": 1, "profiles": [session("legacy-token")] }),
        );
        let snap = block_on(store.load_profiles_snapshot()).unwrap();
        assert_eq!(snap.profiles().len(), 1);
        assert!(snap.last_successfully_activated().is_none());
    }

    #[test]
    fn profile_lifecycle_manages_replacement_startup_selection_and_removal() {
        let store = store_with(Arc::new(MemoryCredential::default()));
        let (selected, _) = save(&store, session("old-token")).unwrap();
        save(&store, session("new-token")).unwrap();
        assert_eq!(token(&store, &selected), "new-token");

        let (inactive, _) = save(&store, second_session("other-token")).unwrap();
        block_on(store.record_successful_activation(selected.clone())).unwrap();
        assert_eq!(snap(&store).last_successfully_activated(), Some(&selected));

        let missing = SavedProfileKey::for_identity(
            MediaServerProvider::Jellyfin,
            "https://other.example.com",
            "missing",
        );
        assert_eq!(
            block_on(store.record_successful_activation(missing)),
            Err(AuthStorageError::ProfileNotFound)
        );

        block_on(store.remove_profile(inactive)).unwrap();
        assert_eq!(snap(&store).last_successfully_activated(), Some(&selected));

        block_on(store.remove_profile(selected.clone())).unwrap();
        let after = snap(&store);
        assert!(after.profiles().is_empty() && after.last_successfully_activated().is_none());
        assert_eq!(
            block_on(store.remove_profile(selected)).expect_err("missing"),
            AuthStorageError::ProfileNotFound
        );
    }

    #[test]
    fn failed_activation_write_or_secure_delete_leaves_stored_state_intact() {
        let cred = Arc::new(MemoryCredential::default());
        let store = store_with(cred.clone());
        let (selected, _) = save(&store, session("selected-token")).unwrap();
        block_on(store.record_successful_activation(selected.clone())).unwrap();
        let (other, _) = save(&store, second_session("other-token")).unwrap();

        cred.fail_write.store(true, Ordering::Relaxed);
        assert_eq!(
            block_on(store.record_successful_activation(other.clone())),
            Err(AuthStorageError::WriteFailed)
        );
        cred.fail_write.store(false, Ordering::Relaxed);
        assert_eq!(snap(&store).last_successfully_activated(), Some(&selected));

        block_on(store.remove_profile(other)).unwrap();
        cred.fail_delete.store(true, Ordering::Relaxed);
        assert_eq!(
            block_on(store.remove_profile(selected.clone())).expect_err("delete fails"),
            AuthStorageError::WriteFailed
        );
        cred.fail_delete.store(false, Ordering::Relaxed);
        assert_eq!(token(&store, &selected), "selected-token");
    }

    #[test]
    fn v3_relogin_preserves_other_accounts_and_advances_the_session_fence() {
        let original = v3_fixture();
        let (store, cred) = store_fixture(&original);
        let key = profile_key(&session("unused"));
        let loaded = snap(&store);
        assert_eq!(loaded.profiles().len(), 2);
        assert_eq!(loaded.last_successfully_activated(), Some(&key));
        assert_eq!(token(&store, &key), "jellyfin-token");

        save(&store, session("jellyfin-token")).unwrap();
        block_on(store.record_successful_activation(key)).unwrap();
        let saved = read_fixture(&cred);
        assert_eq!(saved["version"], 3);
        assert_eq!(saved["profiles"][0]["incarnation"], 12);
        assert_eq!(saved["nextIncarnation"], 13);
        assert_eq!(
            saved["profiles"][0]["proxyToken"],
            original["profiles"][0]["proxyToken"]
        );
        assert_eq!(saved["profiles"][1], original["profiles"][1]);
        assert_eq!(saved["profiles"][2], original["profiles"][2]);
    }

    #[test]
    fn failed_v3_relogin_leaves_the_original_credentials_unchanged() {
        let original = v3_fixture();
        let (store, cred) = store_fixture(&original);
        cred.fail_write.store(true, Ordering::Relaxed);
        assert_eq!(
            save(&store, session("new-token")).expect_err("write fail"),
            AuthStorageError::WriteFailed
        );
        assert_eq!(read_fixture(&cred), original);
    }

    #[test]
    fn unsupported_v3_account_is_retained_but_never_restored_or_removed() {
        let mut original = v3_fixture();
        let moon_key =
            SavedProfileKey::from_raw("moontvplus|https://media.example.com|user-1".into());
        original["lastSuccessfullyActivated"] = moon_key.as_str().into();
        let (store, cred) = store_fixture(&original);
        assert!(snap(&store).last_successfully_activated().is_none());
        assert!(matches!(
            block_on(store.load_session(moon_key.clone())),
            Err(AuthStorageError::ProfileNotFound)
        ));
        assert!(matches!(
            block_on(store.remove_profile(moon_key)),
            Err(AuthStorageError::ProfileNotFound)
        ));

        save(&store, session("fresh-token")).unwrap();
        let key = profile_key(&session("unused"));
        assert_eq!(token(&store, &key), "fresh-token");
        block_on(store.remove_profile(key)).unwrap();

        let saved = read_fixture(&cred);
        assert_eq!(saved["profiles"][1], original["profiles"][2]);
        assert_eq!(
            saved["lastSuccessfullyActivated"],
            original["lastSuccessfullyActivated"]
        );
    }

    #[test]
    fn v3_sign_out_and_readd_never_reuse_a_session_fence() {
        let mut original = v3_fixture();
        original["profiles"].as_array_mut().unwrap().truncate(1);
        let (store, cred) = store_fixture(&original);
        let key = profile_key(&session("unused"));

        cred.fail_write.store(true, Ordering::Relaxed);
        assert!(matches!(
            block_on(store.remove_profile(key.clone())),
            Err(AuthStorageError::WriteFailed)
        ));
        assert_eq!(read_fixture(&cred), original);
        cred.fail_write.store(false, Ordering::Relaxed);

        block_on(store.remove_profile(key)).unwrap();
        let empty = read_fixture(&cred);
        assert_eq!(empty["profiles"], serde_json::json!([]));
        assert_eq!(empty["nextIncarnation"], 12);
        assert!(snap(&store).last_successfully_activated().is_none());

        save(&store, session("jellyfin-token")).unwrap();
        let saved = read_fixture(&cred);
        assert_eq!(saved["profiles"][0]["incarnation"], 12);
        assert_eq!(saved["nextIncarnation"], 13);
    }

    #[test]
    fn v3_relogin_allocates_after_every_existing_incarnation() {
        let mut original = v3_fixture();
        original["nextIncarnation"] = 1.into();
        let (store, cred) = store_fixture(&original);
        save(&store, session("new-token")).unwrap();
        let saved = read_fixture(&cred);
        assert_eq!(saved["profiles"][0]["incarnation"], 10);
        assert_eq!(saved["nextIncarnation"], 11);
    }

    #[test]
    fn unsupported_or_invalid_storage_cannot_be_overwritten_by_relogin() {
        let (mut future, mut exhausted, mut invalid) = (v3_fixture(), v3_fixture(), v3_fixture());
        future["version"] = 4.into();
        exhausted["nextIncarnation"] = u64::MAX.into();
        invalid["profiles"][0]["accessToken"] = "".into();

        for original in [future, exhausted, invalid] {
            let (store, cred) = store_fixture(&original);
            assert!(matches!(
                save(&store, session("new-token")),
                Err(AuthStorageError::Corrupt)
            ));
            assert_eq!(read_fixture(&cred), original);
        }
    }
}
