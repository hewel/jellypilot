//! Device-local named browse queries, isolated by the complete profile identity.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jellypilot_media_server::{MediaServerProvider, VideoLibraryKind};
use serde::{Deserialize, Serialize};

use crate::browse_model::BrowsePreferences;
use crate::config::{save_json_to, ConfigError};
use crate::watchlist::ProfileScope;

const STORAGE_FILE: &str = "saved-browse.json";
const STORAGE_VERSION: u32 = 1;
const MAX_NAME_CHARACTERS: usize = 80;
const MAX_RECORDS_PER_SCOPE: usize = 50;

/// Stable identity that is never reassigned after a saved filter is deleted.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SavedBrowseId(pub u64);

/// A saved query, including its exact library and all applied conditions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedBrowseFilter {
    pub id: SavedBrowseId,
    pub name: String,
    #[serde(deserialize_with = "deserialize_scope")]
    pub scope: ProfileScope,
    pub library_id: String,
    pub collection_type: VideoLibraryKind,
    /// Presentation fallback only; this name never establishes library identity.
    pub library_name: String,
    pub preferences: BrowsePreferences,
}

/// A new query whose ownership is supplied separately by the active SDK scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedBrowseDraft {
    pub name: String,
    pub library_id: String,
    pub collection_type: VideoLibraryKind,
    pub library_name: String,
    pub preferences: BrowsePreferences,
}

#[derive(Debug)]
pub enum SavedBrowseStoreError {
    InvalidName,
    DuplicateName,
    LimitReached,
    Missing,
    InvalidLibrary,
    Storage(ConfigError),
    InvalidData(String),
    UnsupportedVersion(u32),
}

impl fmt::Display for SavedBrowseStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => formatter.write_str(
                "saved filter name must contain 1 to 80 characters without control characters",
            ),
            Self::DuplicateName => {
                formatter.write_str("a saved filter with this name already exists")
            }
            Self::LimitReached => formatter.write_str("this profile already has 50 saved filters"),
            Self::Missing => formatter.write_str("saved filter is unavailable in this profile"),
            Self::InvalidLibrary => {
                formatter.write_str("saved filter requires an exact nonempty library ID")
            }
            Self::Storage(error) => error.fmt(formatter),
            Self::InvalidData(message) => {
                write!(formatter, "saved filter data is invalid: {message}")
            }
            Self::UnsupportedVersion(version) => write!(
                formatter,
                "unsupported saved filter storage version: {version}"
            ),
        }
    }
}

impl std::error::Error for SavedBrowseStoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ConfigError> for SavedBrowseStoreError {
    fn from(error: ConfigError) -> Self {
        Self::Storage(error)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredFilters {
    version: u32,
    next_id: u64,
    records: Vec<SavedBrowseFilter>,
}

impl Default for StoredFilters {
    fn default() -> Self {
        Self {
            version: STORAGE_VERSION,
            next_id: 1,
            records: Vec::new(),
        }
    }
}

/// Synchronous snapshot store. Mutations reread the file before committing and
/// retain the live snapshot if validation or persistence fails. The caller must
/// serialize writers to the same storage directory.
#[derive(Debug)]
pub struct SavedBrowseStore {
    path: PathBuf,
    stored: StoredFilters,
}

impl SavedBrowseStore {
    /// Loads `saved-browse.json`. Only a missing file represents an empty store;
    /// corrupt or unsupported files return an error without being rewritten.
    pub fn load_in_dir(storage_dir: PathBuf) -> Result<Self, SavedBrowseStoreError> {
        let path = storage_dir.join(STORAGE_FILE);
        let stored = read_from(&path)?;
        Ok(Self { path, stored })
    }

    /// Returns this scope's records in creation order.
    pub fn records_for(&self, scope: &ProfileScope) -> Vec<SavedBrowseFilter> {
        self.stored
            .records
            .iter()
            .filter(|record| record.scope == *scope)
            .cloned()
            .collect()
    }

    /// A valid ID from another profile is still absent from this scope.
    pub fn get(&self, scope: &ProfileScope, id: SavedBrowseId) -> Option<&SavedBrowseFilter> {
        self.stored
            .records
            .iter()
            .find(|record| record.scope == *scope && record.id == id)
    }

    /// Adds a distinct name without changing or normalizing any query conditions.
    pub fn save(
        &mut self,
        scope: &ProfileScope,
        draft: SavedBrowseDraft,
    ) -> Result<SavedBrowseFilter, SavedBrowseStoreError> {
        let name = validated_name(&draft.name)?;
        validate_library(&draft.library_id)?;
        let mut candidate = read_from(&self.path)?;
        ensure_unique_name(&candidate.records, scope, &name, None)?;
        if candidate
            .records
            .iter()
            .filter(|record| record.scope == *scope)
            .count()
            >= MAX_RECORDS_PER_SCOPE
        {
            return Err(SavedBrowseStoreError::LimitReached);
        }
        let id = SavedBrowseId(candidate.next_id);
        candidate.next_id = candidate.next_id.checked_add(1).ok_or_else(|| {
            SavedBrowseStoreError::InvalidData("saved filter ID sequence exhausted".to_owned())
        })?;
        let record = SavedBrowseFilter {
            id,
            name,
            scope: scope.clone(),
            library_id: draft.library_id,
            collection_type: draft.collection_type,
            library_name: draft.library_name,
            preferences: draft.preferences,
        };
        candidate.records.push(record.clone());
        self.commit(candidate)?;
        Ok(record)
    }

    /// Changes only the name, preserving the stable identity and query.
    pub fn rename(
        &mut self,
        scope: &ProfileScope,
        id: SavedBrowseId,
        name: &str,
    ) -> Result<SavedBrowseFilter, SavedBrowseStoreError> {
        let name = validated_name(name)?;
        let mut candidate = read_from(&self.path)?;
        let index = candidate
            .records
            .iter()
            .position(|record| record.scope == *scope && record.id == id)
            .ok_or(SavedBrowseStoreError::Missing)?;
        ensure_unique_name(&candidate.records, scope, &name, Some(id))?;
        candidate.records[index].name = name;
        let record = candidate.records[index].clone();
        self.commit(candidate)?;
        Ok(record)
    }

    /// Removes only a local definition. Returns false if it is absent in this scope.
    pub fn remove(
        &mut self,
        scope: &ProfileScope,
        id: SavedBrowseId,
    ) -> Result<bool, SavedBrowseStoreError> {
        let mut candidate = read_from(&self.path)?;
        let Some(index) = candidate
            .records
            .iter()
            .position(|record| record.scope == *scope && record.id == id)
        else {
            return Ok(false);
        };
        candidate.records.remove(index);
        self.commit(candidate)?;
        Ok(true)
    }

    fn commit(&mut self, candidate: StoredFilters) -> Result<(), SavedBrowseStoreError> {
        save_json_to(&self.path, &candidate)?;
        self.stored = candidate;
        Ok(())
    }
}

fn validated_name(name: &str) -> Result<String, SavedBrowseStoreError> {
    if name.chars().any(char::is_control) {
        return Err(SavedBrowseStoreError::InvalidName);
    }
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARACTERS {
        return Err(SavedBrowseStoreError::InvalidName);
    }
    Ok(name.to_owned())
}

fn validate_library(library_id: &str) -> Result<(), SavedBrowseStoreError> {
    if library_id.is_empty()
        || library_id.trim() != library_id
        || library_id.chars().any(char::is_control)
    {
        return Err(SavedBrowseStoreError::InvalidLibrary);
    }
    Ok(())
}

fn ensure_unique_name(
    records: &[SavedBrowseFilter],
    scope: &ProfileScope,
    name: &str,
    except: Option<SavedBrowseId>,
) -> Result<(), SavedBrowseStoreError> {
    let key = name.to_lowercase();
    if records.iter().any(|record| {
        record.scope == *scope && Some(record.id) != except && record.name.to_lowercase() == key
    }) {
        return Err(SavedBrowseStoreError::DuplicateName);
    }
    Ok(())
}

fn deserialize_scope<'de, D>(deserializer: D) -> Result<ProfileScope, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct StoredScope {
        provider: MediaServerProvider,
        server_url: String,
        user_id: String,
    }
    let stored = StoredScope::deserialize(deserializer)?;
    let scope = ProfileScope::new(stored.provider, &stored.server_url, &stored.user_id)
        .map_err(serde::de::Error::custom)?;
    if scope.server_url() != stored.server_url || scope.user_id() != stored.user_id {
        return Err(serde::de::Error::custom(
            "saved filter scope must be canonical",
        ));
    }
    Ok(scope)
}

fn read_from(path: &Path) -> Result<StoredFilters, SavedBrowseStoreError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(StoredFilters::default())
        }
        Err(error) => return Err(ConfigError::from(error).into()),
    };
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let version: Version = serde_json::from_str(&contents).map_err(ConfigError::from)?;
    if version.version != STORAGE_VERSION {
        return Err(SavedBrowseStoreError::UnsupportedVersion(version.version));
    }
    let stored: StoredFilters = serde_json::from_str(&contents).map_err(ConfigError::from)?;
    if stored.next_id == 0 {
        return Err(SavedBrowseStoreError::InvalidData(
            "next ID must be nonzero".to_owned(),
        ));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut scope_counts = HashMap::new();
    for record in &stored.records {
        if record.id.0 == 0 || record.id.0 >= stored.next_id || !ids.insert(record.id) {
            return Err(SavedBrowseStoreError::InvalidData(
                "record IDs must be unique and precede the next ID".to_owned(),
            ));
        }
        if !matches!(validated_name(&record.name), Ok(name) if name == record.name) {
            return Err(SavedBrowseStoreError::InvalidData(
                "record name is invalid or untrimmed".to_owned(),
            ));
        }
        validate_library(&record.library_id).map_err(|_| {
            SavedBrowseStoreError::InvalidData("record library ID is invalid".to_owned())
        })?;
        let scope_key = (
            std::mem::discriminant(&record.scope.provider()),
            record.scope.server_url(),
            record.scope.user_id(),
        );
        if !names.insert((scope_key, record.name.to_lowercase())) {
            return Err(SavedBrowseStoreError::InvalidData(
                "duplicate record name in profile scope".to_owned(),
            ));
        }
        let count = scope_counts.entry(scope_key).or_insert(0);
        *count += 1;
        if *count > MAX_RECORDS_PER_SCOPE {
            return Err(SavedBrowseStoreError::InvalidData(
                "too many saved filters in profile scope".to_owned(),
            ));
        }
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    use jellypilot_media_server::{
        VideoLibraryFilters, VideoLibraryPlayedFilter, VideoLibraryQuality, VideoLibrarySort,
        VideoLibrarySortDirection,
    };
    use serde_json::json;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "jellypilot-saved-browse-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn store(&self) -> SavedBrowseStore {
            SavedBrowseStore::load_in_dir(self.0.clone()).unwrap()
        }

        fn file(&self) -> PathBuf {
            self.0.join(STORAGE_FILE)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scope_for(provider: MediaServerProvider, url: &str, user: &str) -> ProfileScope {
        ProfileScope::new(provider, url, user).unwrap()
    }

    fn scope() -> ProfileScope {
        scope_for(
            MediaServerProvider::Jellyfin,
            "https://media.example",
            "alice",
        )
    }

    fn draft(name: &str) -> SavedBrowseDraft {
        SavedBrowseDraft {
            name: name.to_owned(),
            library_id: "same-library".to_owned(),
            collection_type: VideoLibraryKind::Movies,
            library_name: "Library snapshot".to_owned(),
            preferences: BrowsePreferences::default(),
        }
    }

    #[test]
    fn names_facets_and_library_ids_enforce_unicode_dedup_and_bounds() {
        let directory = TestDirectory::new();
        let (mut store, scope) = (directory.store(), scope());
        for lib in ["", " library", "library\n"] {
            let mut bad = draft("Query");
            bad.library_id = lib.to_owned();
            assert!(matches!(
                store.save(&scope, bad),
                Err(SavedBrowseStoreError::InvalidLibrary)
            ));
        }
        assert!(!directory.file().exists());

        let mut rich = draft("  ÖLD Movies  ");
        rich.preferences = BrowsePreferences {
            sort: VideoLibrarySort::ReleaseDate,
            sort_direction: VideoLibrarySortDirection::Descending,
            played_filter: VideoLibraryPlayedFilter::Unplayed,
            favorites_only: true,
            filters: VideoLibraryFilters {
                quality: Some(VideoLibraryQuality::DolbyVision),
                country: Some(" Formerland ".to_owned()),
                genre: Some("Retired: 类型".to_owned()),
            },
        };
        let record = store.save(&scope, rich).unwrap();
        assert_eq!(record.name, "ÖLD Movies");
        assert!(matches!(
            store.save(&scope, draft("öld movies")),
            Err(SavedBrowseStoreError::DuplicateName)
        ));
        for bad in ["", "  ", &"漢".repeat(81), "name\n", "na\u{7f}me"] {
            assert!(matches!(
                store.save(&scope, draft(bad)),
                Err(SavedBrowseStoreError::InvalidName)
            ));
        }
        let long = store.save(&scope, draft(&"漢".repeat(80))).unwrap();
        assert!(matches!(
            store.rename(&scope, long.id, "öld movies"),
            Err(SavedBrowseStoreError::DuplicateName)
        ));
        let renamed = store.rename(&scope, record.id, "  öLd Movies  ").unwrap();
        assert_eq!(directory.store().get(&scope, record.id), Some(&renamed));
    }

    #[test]
    fn capacity_isolation_and_monotonic_ids_survive_stale_handles_and_restart() {
        let directory = TestDirectory::new();
        let (mut store_a, mut store_b) = (directory.store(), directory.store());
        let scope_a = scope();
        let scope_b = scope_for(MediaServerProvider::Emby, "https://media.example", "bob");

        let records: Vec<_> = (0..MAX_RECORDS_PER_SCOPE)
            .map(|i| {
                store_a
                    .save(&scope_a, draft(&format!("Filter {i}")))
                    .unwrap()
            })
            .collect();
        assert!(matches!(
            store_a.save(&scope_a, draft("Overflow")),
            Err(SavedBrowseStoreError::LimitReached)
        ));

        let b_rec = store_b.save(&scope_b, draft("Filter 0")).unwrap();
        assert!(matches!(
            store_b.rename(&scope_a, b_rec.id, "Wrong"),
            Err(SavedBrowseStoreError::Missing)
        ));
        assert!(!store_b.remove(&scope_a, b_rec.id).unwrap());

        for rec in &records {
            assert!(store_a.remove(&scope_a, rec.id).unwrap());
        }
        assert!(store_b.remove(&scope_b, b_rec.id).unwrap());
        let mut reopened = directory.store();
        let replacement = reopened.save(&scope_a, draft("Filter 0")).unwrap();
        assert!(replacement.id.0 > b_rec.id.0);
        assert_eq!(reopened.records_for(&scope_a), vec![replacement]);
    }

    #[test]
    fn corrupt_schema_duplicate_names_and_exhausted_ids_fail_closed() {
        let directory = TestDirectory::new();
        let (mut store, scope) = (directory.store(), scope());
        let record = store.save(&scope, draft("Original")).unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.file()).unwrap()).unwrap();

        let mut bad_files: Vec<_> = [
            ("/nextId", json!(record.id.0)),
            ("/records/0/name", json!(" untrimmed")),
            ("/records/0/collectionType", json!("unsupported")),
            ("/records/0/preferences/sort", json!("unknown-sort")),
        ]
        .into_iter()
        .map(|(ptr, val)| {
            let mut m = original.clone();
            *m.pointer_mut(ptr).unwrap() = val;
            m.to_string()
        })
        .collect();
        let mut dup = original.clone();
        dup["records"]
            .as_array_mut()
            .unwrap()
            .push(original["records"][0].clone());
        dup["nextId"] = json!(3);
        dup["records"][1]["id"] = json!(2);
        dup["records"][1]["name"] = json!("ORIGINAL");
        bad_files.push(dup.to_string());

        for invalid in bad_files {
            fs::write(directory.file(), &invalid).unwrap();
            assert!(SavedBrowseStore::load_in_dir(directory.0.clone()).is_err());
            assert!(store.save(&scope, draft("No overwrite")).is_err());
            assert_eq!(fs::read_to_string(directory.file()).unwrap(), invalid);
        }

        let exhausted = json!({"version":1,"nextId":u64::MAX,"records":[]}).to_string();
        fs::write(directory.file(), &exhausted).unwrap();
        assert!(matches!(
            directory.store().save(&scope, draft("Exhausted")),
            Err(SavedBrowseStoreError::InvalidData(_))
        ));
    }
}
