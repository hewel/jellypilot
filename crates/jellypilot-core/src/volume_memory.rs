//! Device-local per-season MPV volume memory, independent of login credentials and settings.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(feature = "native")]
use crate::config::CONFIG_DIRECTORY;
use crate::config::{save_json_to, ConfigError};
use crate::watchlist::ProfileScope;

const STORAGE_VERSION: u32 = 1;
const STORAGE_FILE: &str = "season-volumes.json";

/// A series and one of its seasons; season zero represents specials.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonVolumeKey {
    series_id: String,
    season_number: i32,
}

impl SeasonVolumeKey {
    pub fn new(series_id: &str, season_number: i32) -> Option<Self> {
        if series_id.trim().is_empty() || season_number < 0 {
            return None;
        }
        Some(Self {
            series_id: series_id.to_owned(),
            season_number,
        })
    }

    fn is_valid(&self) -> bool {
        !self.series_id.trim().is_empty() && self.season_number >= 0
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct VolumeRecord {
    scope: ProfileScope,
    key: SeasonVolumeKey,
    volume: f64,
}

#[derive(Debug, Deserialize, Serialize)]
struct StoredVolumes {
    version: u32,
    records: Vec<VolumeRecord>,
}

/// Synchronous, single-writer storage. Reads are snapshots; writes reload other scopes
/// before atomically replacing the file. Simultaneous cross-process writers are unsupported.
#[derive(Debug)]
pub struct SeasonVolumeStore {
    path: PathBuf,
    scope: ProfileScope,
    stored: StoredVolumes,
}

impl SeasonVolumeStore {
    /// Loads the store bound to the platform configuration directory.
    #[cfg(feature = "native")]
    pub fn load(scope: ProfileScope) -> Result<Self, ConfigError> {
        Self::load_in_dir(
            dirs::config_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(CONFIG_DIRECTORY),
            scope,
        )
    }

    /// Loads the store bound to an explicit storage directory holding
    /// `season-volumes.json`. Callers without platform directory discovery
    /// (Android) pass their private storage root.
    pub fn load_in_dir(storage_dir: PathBuf, scope: ProfileScope) -> Result<Self, ConfigError> {
        Self::load_from(storage_dir.join(STORAGE_FILE), scope)
    }

    /// Loads a specific local file. Only a missing file means empty memory; malformed,
    /// unsupported, or unreadable files return errors and are never silently replaced.
    pub fn load_from(path: PathBuf, scope: ProfileScope) -> Result<Self, ConfigError> {
        let stored = read_from(&path)?;
        Ok(Self {
            path,
            scope,
            stored,
        })
    }

    pub fn get(&self, key: &SeasonVolumeKey) -> Option<f64> {
        self.stored
            .records
            .iter()
            .find(|record| record.scope == self.scope && record.key == *key)
            .map(|record| record.volume)
    }

    /// Remembers finite nonnegative MPV volume, including zero and values above 100.
    /// Invalid inputs return an InvalidInput I/O error without writing or changing memory.
    /// A failed read or write also leaves the live snapshot unchanged.
    pub fn remember(&mut self, key: &SeasonVolumeKey, volume: f64) -> Result<(), ConfigError> {
        if !key.is_valid() || !volume.is_finite() || volume < 0.0 {
            return Err(invalid_input(
                "season volume requires a valid season and finite nonnegative volume",
            ));
        }
        let mut candidate = read_from(&self.path)?;
        if let Some(record) = candidate
            .records
            .iter_mut()
            .find(|record| record.scope == self.scope && record.key == *key)
        {
            if record.volume == volume {
                self.stored = candidate;
                return Ok(());
            }
            record.volume = volume;
        } else {
            candidate.records.push(VolumeRecord {
                scope: self.scope.clone(),
                key: key.clone(),
                volume,
            });
        }
        save_json_to(&self.path, &candidate)?;
        self.stored = candidate;
        Ok(())
    }
}

fn invalid_input(message: &str) -> ConfigError {
    io::Error::new(io::ErrorKind::InvalidInput, message).into()
}

fn read_from(path: &Path) -> Result<StoredVolumes, ConfigError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(StoredVolumes {
                version: STORAGE_VERSION,
                records: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let stored: StoredVolumes = serde_json::from_str(&contents)?;
    if stored.version != STORAGE_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported season volume storage version",
        )
        .into());
    }
    let mut identities = HashSet::with_capacity(stored.records.len());
    for record in &stored.records {
        if !record.key.is_valid()
            || !record.volume.is_finite()
            || record.volume < 0.0
            || !identities.insert((
                std::mem::discriminant(&record.scope.provider()),
                record.scope.server_url(),
                record.scope.user_id(),
                &record.key,
            ))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid or duplicate season volume record",
            )
            .into());
        }
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellypilot_media_server::MediaServerProvider;

    fn scope(user: &str) -> ProfileScope {
        ProfileScope::new(MediaServerProvider::Jellyfin, "https://media.example", user).unwrap()
    }

    #[test]
    fn fractional_volumes_specials_stale_handles_and_invalid_inputs() {
        let path = std::env::temp_dir().join(format!(
            "jellypilot-season-volume-{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let (alice, bob) = (scope("alice"), scope("bob"));
        let (specials, season1) = (
            SeasonVolumeKey::new("series", 0).unwrap(),
            SeasonVolumeKey::new("series", 1).unwrap(),
        );

        let mut s_alice = SeasonVolumeStore::load_from(path.clone(), alice.clone()).unwrap();
        let mut s_bob = SeasonVolumeStore::load_from(path.clone(), bob.clone()).unwrap();
        s_alice.remember(&specials, 0.0).unwrap();
        s_alice.remember(&season1, 135.125).unwrap();
        s_bob.remember(&specials, 42.5).unwrap();

        let re_alice = SeasonVolumeStore::load_from(path.clone(), alice).unwrap();
        assert_eq!(
            (re_alice.get(&specials), re_alice.get(&season1)),
            (Some(0.0), Some(135.125))
        );
        assert_eq!(
            SeasonVolumeStore::load_from(path.clone(), bob)
                .unwrap()
                .get(&specials),
            Some(42.5)
        );

        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(s_alice.remember(&season1, bad), Err(ConfigError::Io(e)) if e.kind() == io::ErrorKind::InvalidInput)
            );
        }
        assert_eq!(s_alice.get(&season1), Some(135.125));
        fs::remove_file(path).unwrap();
    }
}
