use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jellypilot_media_server::{normalize_server_url, MediaServerProvider, VideoLibraryItem};
use serde::{Deserialize, Serialize};

#[cfg(feature = "native")]
use crate::config::CONFIG_DIRECTORY;

const WATCHLIST_FILE: &str = "watchlist.json";
const STORAGE_VERSION: u32 = 1;

/// Stable identity for content owned by one user on one media server.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileScope {
    provider: MediaServerProvider,
    server_url: String,
    user_id: String,
}

impl ProfileScope {
    pub fn new(
        provider: MediaServerProvider,
        server_url: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Result<Self, ProfileScopeError> {
        let server_url = server_url.into();
        let server_url = normalize_server_url(server_url.trim()).to_owned();
        if server_url.is_empty() {
            return Err(ProfileScopeError::EmptyServerUrl);
        }

        let user_id = user_id.into();
        let user_id = user_id.trim().to_owned();
        if user_id.is_empty() {
            return Err(ProfileScopeError::EmptyUserId);
        }

        Ok(Self {
            provider,
            server_url,
            user_id,
        })
    }

    pub const fn provider(&self) -> MediaServerProvider {
        self.provider
    }

    pub fn server_url(&self) -> &str {
        &self.server_url
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }
}

impl<'de> Deserialize<'de> for ProfileScope {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SerializedProfileScope {
            provider: MediaServerProvider,
            server_url: String,
            user_id: String,
        }

        let serialized = SerializedProfileScope::deserialize(deserializer)?;
        Self::new(
            serialized.provider,
            serialized.server_url,
            serialized.user_id,
        )
        .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileScopeError {
    EmptyServerUrl,
    EmptyUserId,
}

impl fmt::Display for ProfileScopeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyServerUrl => formatter.write_str("profile scope server URL is empty"),
            Self::EmptyUserId => formatter.write_str("profile scope user id is empty"),
        }
    }
}

impl std::error::Error for ProfileScopeError {}

/// Device-local Watchlist membership and fallback presentation data.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistRecord {
    scope: ProfileScope,
    item_id: String,
    added_at_unix_millis: u64,
    name: String,
    item_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    series_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    season_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    episode_number: Option<i32>,
}

impl WatchlistRecord {
    /// Captures enough server data to keep an unavailable item identifiable.
    pub fn from_item(
        scope: ProfileScope,
        item: &VideoLibraryItem,
        added_at_unix_millis: u64,
    ) -> Result<Self, WatchlistError> {
        Self {
            scope,
            item_id: item.id.clone(),
            added_at_unix_millis,
            name: item.name.clone(),
            item_type: item.item_type.clone(),
            series_name: item.series_name.clone(),
            season_number: item.season_number,
            episode_number: item.episode_number,
        }
        .normalized()
    }

    pub const fn scope(&self) -> &ProfileScope {
        &self.scope
    }

    pub fn item_id(&self) -> &str {
        &self.item_id
    }

    pub const fn added_at_unix_millis(&self) -> u64 {
        self.added_at_unix_millis
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn item_type(&self) -> &str {
        &self.item_type
    }

    pub fn series_name(&self) -> Option<&str> {
        self.series_name.as_deref()
    }

    pub const fn season_number(&self) -> Option<i32> {
        self.season_number
    }

    pub const fn episode_number(&self) -> Option<i32> {
        self.episode_number
    }

    fn normalized(mut self) -> Result<Self, WatchlistError> {
        self.item_id = required_text(self.item_id, "watchlist item id")?;
        self.name = required_text(self.name, "watchlist item name")?;
        self.item_type = match self.item_type.trim().to_ascii_lowercase().as_str() {
            "movie" => "Movie".to_owned(),
            "series" => "Series".to_owned(),
            "episode" => "Episode".to_owned(),
            _ => {
                return Err(WatchlistError::InvalidRecord(
                    "watchlist item type must be Movie, Series, or Episode".to_owned(),
                ));
            }
        };
        if self.item_type == "Episode" {
            self.series_name = self
                .series_name
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty());
        } else {
            self.series_name = None;
            self.season_number = None;
            self.episode_number = None;
        }
        Ok(self)
    }

    fn has_identity(&self, scope: &ProfileScope, item_id: &str) -> bool {
        self.scope == *scope && self.item_id == item_id
    }
}

/// Synchronous, single-owner persistence boundary for the device Watchlist.
pub struct WatchlistStore {
    path: PathBuf,
    records: Vec<WatchlistRecord>,
}

impl WatchlistStore {
    /// Loads the store bound to the platform configuration directory.
    #[cfg(feature = "native")]
    pub fn load() -> Result<Self, WatchlistError> {
        Self::load_in_dir(
            dirs::config_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(CONFIG_DIRECTORY),
        )
    }

    /// Loads the store bound to an explicit storage directory holding
    /// `watchlist.json`. Callers without platform directory discovery
    /// (Android) pass their private storage root.
    pub fn load_in_dir(storage_dir: PathBuf) -> Result<Self, WatchlistError> {
        Self::load_at(storage_dir.join(WATCHLIST_FILE))
    }

    /// Creates an isolated store for cross-crate tests.
    #[cfg(feature = "test-utils")]
    #[doc(hidden)]
    pub fn for_test(path: PathBuf) -> Result<Self, WatchlistError> {
        Self::load_at(path)
    }

    /// Returns this scope's records in most-recently-added-first order.
    pub fn records_for(&self, scope: &ProfileScope) -> Vec<WatchlistRecord> {
        self.records
            .iter()
            .filter(|record| record.scope() == scope)
            .cloned()
            .collect()
    }

    pub fn contains(&self, scope: &ProfileScope, item_id: &str) -> bool {
        let item_id = item_id.trim();
        self.records
            .iter()
            .any(|record| record.has_identity(scope, item_id))
    }

    /// Adds one membership without changing the timestamp of an existing record.
    pub fn add(&mut self, record: WatchlistRecord) -> Result<bool, WatchlistError> {
        let record = record.normalized()?;
        if self.contains(record.scope(), record.item_id()) {
            return Ok(false);
        }

        let mut candidate = self.records.clone();
        candidate.push(record);
        sort_records(&mut candidate);
        save_to(&self.path, &candidate)?;
        self.records = candidate;
        Ok(true)
    }

    pub fn remove(&mut self, scope: &ProfileScope, item_id: &str) -> Result<bool, WatchlistError> {
        let item_id = item_id.trim();
        if item_id.is_empty() {
            return Err(WatchlistError::InvalidRecord(
                "watchlist item id is empty".to_owned(),
            ));
        }

        let mut candidate = self.records.clone();
        candidate.retain(|record| !record.has_identity(scope, item_id));
        if candidate.len() == self.records.len() {
            return Ok(false);
        }

        save_to(&self.path, &candidate)?;
        self.records = candidate;
        Ok(true)
    }

    /// Removes one selection atomically and returns the exact records for undo.
    pub fn remove_items(
        &mut self,
        scope: &ProfileScope,
        item_ids: &[String],
    ) -> Result<Vec<WatchlistRecord>, WatchlistError> {
        if item_ids.iter().any(|id| id.trim().is_empty()) {
            return Err(WatchlistError::InvalidRecord(
                "watchlist item id is empty".to_owned(),
            ));
        }
        let matches = |record: &WatchlistRecord| {
            record.scope() == scope && item_ids.iter().any(|id| id.trim() == record.item_id())
        };
        let removed: Vec<_> = self
            .records
            .iter()
            .filter(|record| matches(record))
            .cloned()
            .collect();
        if removed.is_empty() {
            return Ok(removed);
        }
        let candidate: Vec<_> = self
            .records
            .iter()
            .filter(|record| !matches(record))
            .cloned()
            .collect();
        save_to(&self.path, &candidate)?;
        self.records = candidate;
        Ok(removed)
    }

    /// Restores removed records atomically, preserving their timestamps and order.
    /// An item explicitly re-added since removal keeps its newer membership.
    pub fn restore_items(&mut self, records: &[WatchlistRecord]) -> Result<bool, WatchlistError> {
        let mut candidate = self.records.clone();
        for record in records {
            let record = record.clone().normalized()?;
            if !candidate
                .iter()
                .any(|existing| existing.has_identity(record.scope(), record.item_id()))
            {
                candidate.push(record);
            }
        }
        if candidate.len() == self.records.len() {
            return Ok(false);
        }
        sort_records(&mut candidate);
        save_to(&self.path, &candidate)?;
        self.records = candidate;
        Ok(true)
    }

    /// Removes only the selected account's local records.
    pub fn remove_scope(&mut self, scope: &ProfileScope) -> Result<usize, WatchlistError> {
        let mut candidate = self.records.clone();
        candidate.retain(|record| record.scope() != scope);
        let removed = self.records.len().saturating_sub(candidate.len());
        if removed == 0 {
            return Ok(0);
        }

        save_to(&self.path, &candidate)?;
        self.records = candidate;
        Ok(removed)
    }

    fn load_at(path: PathBuf) -> Result<Self, WatchlistError> {
        let records = load_from(&path)?;
        Ok(Self { path, records })
    }
}

#[derive(Debug)]
pub enum WatchlistError {
    Io(io::Error),
    Json(serde_json::Error),
    UnsupportedVersion(u32),
    InvalidRecord(String),
}

impl fmt::Display for WatchlistError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "watchlist I/O failed: {error}"),
            Self::Json(error) => write!(formatter, "watchlist data is invalid: {error}"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "watchlist version {version} is not supported")
            }
            Self::InvalidRecord(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for WatchlistError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::UnsupportedVersion(_) | Self::InvalidRecord(_) => None,
        }
    }
}

impl From<io::Error> for WatchlistError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for WatchlistError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredWatchlist {
    version: u32,
    records: Vec<WatchlistRecord>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredWatchlistRef<'a> {
    version: u32,
    records: &'a [WatchlistRecord],
}

fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension("json.tmp")
}

fn load_from(path: &Path) -> Result<Vec<WatchlistRecord>, WatchlistError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let stored: StoredWatchlist = serde_json::from_str(&contents)?;
    if stored.version != STORAGE_VERSION {
        return Err(WatchlistError::UnsupportedVersion(stored.version));
    }

    let mut records = stored
        .records
        .into_iter()
        .map(WatchlistRecord::normalized)
        .collect::<Result<Vec<_>, _>>()?;
    sort_records(&mut records);
    deduplicate_records(&mut records);
    Ok(records)
}

fn save_to(path: &Path, records: &[WatchlistRecord]) -> Result<(), WatchlistError> {
    let contents = serde_json::to_string_pretty(&StoredWatchlistRef {
        version: STORAGE_VERSION,
        records,
    })?;
    if fs::read_to_string(path).ok().as_deref() == Some(contents.as_str()) {
        return Ok(());
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }

    let temporary = temporary_path(path);
    if let Err(error) = fs::write(&temporary, contents) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

fn sort_records(records: &mut [WatchlistRecord]) {
    // The tie-break preserves removal/undo order when writes share a clock tick.
    records.sort_by(|left, right| {
        right
            .added_at_unix_millis()
            .cmp(&left.added_at_unix_millis())
            .then_with(|| left.item_id().cmp(right.item_id()))
    });
}

fn deduplicate_records(records: &mut Vec<WatchlistRecord>) {
    let mut deduplicated = Vec::with_capacity(records.len());
    for record in records.drain(..) {
        if !deduplicated.iter().any(|existing: &WatchlistRecord| {
            existing.has_identity(record.scope(), record.item_id())
        }) {
            deduplicated.push(record);
        }
    }
    *records = deduplicated;
}

fn required_text(value: String, name: &str) -> Result<String, WatchlistError> {
    let value = value.trim();
    if value.is_empty() {
        Err(WatchlistError::InvalidRecord(format!("{name} is empty")))
    } else {
        Ok(value.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "jellypilot-watchlist-{}-{name}.json",
            std::process::id()
        ))
    }

    fn scope(provider: MediaServerProvider, server_url: &str, user_id: &str) -> ProfileScope {
        ProfileScope::new(provider, server_url, user_id).unwrap()
    }

    fn record(scope: ProfileScope, id: &str, added_at: u64) -> WatchlistRecord {
        let item = crate::cards::test_video_item(id, id, "Movie");
        WatchlistRecord::from_item(scope, &item, added_at).unwrap()
    }

    fn clean(path: &Path) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(temporary_path(path));
        let _ = fs::remove_dir_all(temporary_path(path));
    }

    #[test]
    fn scope_normalization_ordering_idempotency_and_episode_metadata_survive_reload() {
        let normalized = scope(
            MediaServerProvider::Jellyfin,
            " https://example.test/base/// ",
            " user-1 ",
        );
        assert_eq!(
            (normalized.server_url(), normalized.user_id()),
            ("https://example.test/base", "user-1")
        );
        assert_ne!(
            normalized,
            scope(
                MediaServerProvider::Emby,
                "https://example.test/base",
                "user-1"
            )
        );
        assert_ne!(
            normalized,
            scope(
                MediaServerProvider::Jellyfin,
                "https://example.test/base",
                "user-2"
            )
        );

        let path = test_path("order-and-metadata");
        clean(&path);
        let mut store = WatchlistStore::load_at(path.clone()).unwrap();
        assert!(store.records_for(&normalized).is_empty() && !path.exists());
        assert!(store.add(record(normalized.clone(), "older", 10)).unwrap());
        assert!(store.add(record(normalized.clone(), "newer", 20)).unwrap());
        assert!(!store.add(record(normalized.clone(), "older", 30)).unwrap());

        let mut episode = crate::cards::test_video_item("episode", "Pilot", "Episode");
        episode.series_name = Some("Example Show".to_owned());
        episode.season_number = Some(1);
        episode.episode_number = Some(2);
        store
            .add(WatchlistRecord::from_item(normalized.clone(), &episode, 15).unwrap())
            .unwrap();

        let reloaded = WatchlistStore::load_at(path.clone()).unwrap();
        let records = reloaded.records_for(&normalized);
        let ids: Vec<_> = records.iter().map(WatchlistRecord::item_id).collect();
        assert_eq!(ids, vec!["newer", "episode", "older"]);
        assert_eq!(records[2].added_at_unix_millis(), 10);
        assert_eq!(
            (
                records[1].series_name(),
                records[1].season_number(),
                records[1].episode_number()
            ),
            (Some("Example Show"), Some(1), Some(2))
        );
        let mut series = crate::cards::test_video_item("series", "Orbit", "Series");
        series.season_number = Some(2);
        let series_record = WatchlistRecord::from_item(normalized.clone(), &series, 5).unwrap();
        assert_eq!(series_record.season_number(), None);
        assert_eq!(series_record.episode_number(), None);

        clean(&path);
    }

    #[test]
    fn scope_isolation_and_remove_scope_preserve_other_profiles() {
        let path = test_path("scope-isolation");
        clean(&path);
        let first = scope(MediaServerProvider::Jellyfin, "https://one.test", "user-1");
        let second = scope(MediaServerProvider::Jellyfin, "https://two.test", "user-1");
        let third = scope(MediaServerProvider::Emby, "https://one.test", "user-2");
        let mut store = WatchlistStore::load_at(path.clone()).unwrap();
        for (s, id, ts) in [
            (&first, "same-id", 10),
            (&first, "extra", 15),
            (&second, "same-id", 20),
            (&third, "three", 30),
        ] {
            store.add(record(s.clone(), id, ts)).unwrap();
        }
        store.remove(&first, "same-id").unwrap();
        assert!(!store.contains(&first, "same-id") && store.contains(&second, "same-id"));
        assert_eq!(store.remove_scope(&first).unwrap(), 1);
        assert!(store.records_for(&first).is_empty());
        assert_eq!(
            (
                store.records_for(&second).len(),
                store.records_for(&third).len()
            ),
            (1, 1)
        );
        clean(&path);
    }

    #[test]
    fn unsupported_version_and_failed_atomic_write_preserve_existing_state() {
        let path = test_path("errors");
        clean(&path);
        let profile = scope(MediaServerProvider::Jellyfin, "https://one.test", "user");
        let mut store = WatchlistStore::load_at(path.clone()).unwrap();
        store.add(record(profile.clone(), "original", 10)).unwrap();
        let original_file = fs::read_to_string(&path).unwrap();

        fs::create_dir(temporary_path(&path)).unwrap();
        assert!(store.add(record(profile.clone(), "candidate", 20)).is_err());
        assert!(!store.contains(&profile, "candidate"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original_file);
        fs::remove_dir(temporary_path(&path)).unwrap();

        let unsupported = r#"{"version":2,"records":[]}"#;
        fs::write(&path, unsupported).unwrap();
        assert!(matches!(
            WatchlistStore::load_at(path.clone()),
            Err(WatchlistError::UnsupportedVersion(2))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), unsupported);
        clean(&path);
    }
}
