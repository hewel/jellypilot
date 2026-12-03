//! Device-local per-series and per-item audio track memory, independent of login
//! credentials and settings.
//!
//! A memory records the audio track a user explicitly picked for a series (episode
//! playback) or an individual item (movies), so later plays of the same series or
//! item restore that choice ahead of any global rule.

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
const STORAGE_FILE: &str = "audio-tracks.json";

/// The series an episode belongs to, or the item itself for movies and other videos.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackKey {
    series_or_item_id: String,
}

impl AudioTrackKey {
    pub fn new(series_or_item_id: &str) -> Option<Self> {
        if series_or_item_id.trim().is_empty() {
            return None;
        }
        Some(Self {
            series_or_item_id: series_or_item_id.to_owned(),
        })
    }

    fn is_valid(&self) -> bool {
        !self.series_or_item_id.trim().is_empty()
    }
}

/// A remembered audio choice: the track language, plus the server display title to
/// disambiguate tracks that share a language (e.g. "Japanese" vs "Japanese Commentary").
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackPreference {
    pub language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl AudioTrackPreference {
    pub fn new(language: &str, title: Option<&str>) -> Option<Self> {
        if language.trim().is_empty() {
            return None;
        }
        Some(Self {
            language: language.to_owned(),
            title: title
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_owned),
        })
    }

    fn is_valid(&self) -> bool {
        !self.language.trim().is_empty()
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct AudioTrackRecord {
    scope: ProfileScope,
    key: AudioTrackKey,
    #[serde(default)]
    preference: Option<AudioTrackPreference>,
    #[serde(default)]
    subtitle: Option<SubtitleTrackPreference>,
}

#[derive(Debug, Deserialize, Serialize)]
struct StoredAudioTracks {
    version: u32,
    records: Vec<AudioTrackRecord>,
}

/// A remembered subtitle choice for the same series or item: which track, or that
/// subtitles were switched off deliberately.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackPreference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub enabled: bool,
}

impl SubtitleTrackPreference {
    /// An explicit track choice; the language is required so the track can be
    /// matched again on a different encode.
    pub fn enabled(language: &str, title: Option<&str>) -> Option<Self> {
        if language.trim().is_empty() {
            return None;
        }
        Some(Self {
            language: Some(language.to_owned()),
            title: title
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_owned),
            enabled: true,
        })
    }

    pub fn disabled() -> Self {
        Self {
            language: None,
            title: None,
            enabled: false,
        }
    }

    fn is_valid(&self) -> bool {
        !self.enabled
            || self
                .language
                .as_deref()
                .is_some_and(|language| !language.trim().is_empty())
    }
}
/// Synchronous, single-writer storage. Reads are snapshots; writes reload other scopes
/// before atomically replacing the file. Simultaneous cross-process writers are unsupported.
#[derive(Debug)]
pub struct AudioTrackStore {
    path: PathBuf,
    scope: ProfileScope,
    stored: StoredAudioTracks,
}

impl AudioTrackStore {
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
    /// `audio-tracks.json`. Callers without platform directory discovery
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

    pub fn get(&self, key: &AudioTrackKey) -> Option<AudioTrackPreference> {
        self.stored
            .records
            .iter()
            .find(|record| record.scope == self.scope && record.key == *key)
            .and_then(|record| record.preference.clone())
    }
    /// Remembers a valid audio preference. Invalid inputs return an InvalidInput I/O
    /// error without writing or changing memory. A failed read or write also leaves
    /// the live snapshot unchanged.
    pub fn remember(
        &mut self,
        key: &AudioTrackKey,
        preference: AudioTrackPreference,
    ) -> Result<(), ConfigError> {
        if !key.is_valid() || !preference.is_valid() {
            return Err(invalid_input(
                "audio track memory requires a valid key and nonempty language",
            ));
        }
        let mut candidate = read_from(&self.path)?;
        if let Some(record) = candidate
            .records
            .iter_mut()
            .find(|record| record.scope == self.scope && record.key == *key)
        {
            if record.preference.as_ref() == Some(&preference) {
                self.stored = candidate;
                return Ok(());
            }
            record.preference = Some(preference);
        } else {
            candidate.records.push(AudioTrackRecord {
                scope: self.scope.clone(),
                key: key.clone(),
                preference: Some(preference),
                subtitle: None,
            });
        }
        save_json_to(&self.path, &candidate)?;
        self.stored = candidate;
        Ok(())
    }

    pub fn get_subtitle(&self, key: &AudioTrackKey) -> Option<SubtitleTrackPreference> {
        self.stored
            .records
            .iter()
            .find(|record| record.scope == self.scope && record.key == *key)
            .and_then(|record| record.subtitle.clone())
    }

    /// Remembers a subtitle choice (or deliberate disable) without touching the
    /// remembered audio track for the same key.
    pub fn remember_subtitle(
        &mut self,
        key: &AudioTrackKey,
        preference: SubtitleTrackPreference,
    ) -> Result<(), ConfigError> {
        if !key.is_valid() || !preference.is_valid() {
            return Err(invalid_input(
                "subtitle memory requires a valid key and, when enabled, a language",
            ));
        }
        let mut candidate = read_from(&self.path)?;
        if let Some(record) = candidate
            .records
            .iter_mut()
            .find(|record| record.scope == self.scope && record.key == *key)
        {
            if record.subtitle.as_ref() == Some(&preference) {
                self.stored = candidate;
                return Ok(());
            }
            record.subtitle = Some(preference);
        } else {
            candidate.records.push(AudioTrackRecord {
                scope: self.scope.clone(),
                key: key.clone(),
                preference: None,
                subtitle: Some(preference),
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

fn read_from(path: &Path) -> Result<StoredAudioTracks, ConfigError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(StoredAudioTracks {
                version: STORAGE_VERSION,
                records: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let stored: StoredAudioTracks = serde_json::from_str(&contents)?;
    if stored.version != STORAGE_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported audio track storage version",
        )
        .into());
    }
    let mut identities = HashSet::with_capacity(stored.records.len());
    for record in &stored.records {
        if !record.key.is_valid()
            || record.preference.as_ref().is_some_and(|p| !p.is_valid())
            || record.subtitle.as_ref().is_some_and(|s| !s.is_valid())
            || (record.preference.is_none() && record.subtitle.is_none())
            || !identities.insert((
                std::mem::discriminant(&record.scope.provider()),
                record.scope.server_url(),
                record.scope.user_id(),
                &record.key,
            ))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid or duplicate audio track record",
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

    fn path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "jellypilot-audio-tracks-{}-{name}.json",
            std::process::id()
        ))
    }

    fn scope(user: &str) -> ProfileScope {
        ProfileScope::new(MediaServerProvider::Jellyfin, "https://media.example", user).unwrap()
    }

    #[test]
    fn audio_and_subtitle_preferences_coexist_normalize_and_preserve_sibling_handles() {
        assert_eq!(
            AudioTrackPreference::new("jpn", Some("  ")),
            Some(AudioTrackPreference {
                language: "jpn".to_owned(),
                title: None
            })
        );
        assert!(
            AudioTrackPreference::new(" ", None).is_none() && AudioTrackKey::new(" ").is_none()
        );

        let path = path("coexist");
        let _ = fs::remove_file(&path);
        let (alice, bob) = (scope("alice"), scope("bob"));
        let (series, movie) = (
            AudioTrackKey::new("series-1").unwrap(),
            AudioTrackKey::new("movie-1").unwrap(),
        );
        let mut s_alice = AudioTrackStore::load_from(path.clone(), alice.clone()).unwrap();
        let mut s_bob = AudioTrackStore::load_from(path.clone(), bob.clone()).unwrap();
        s_alice
            .remember_subtitle(
                &series,
                SubtitleTrackPreference::enabled("zho", Some("Chinese")).unwrap(),
            )
            .unwrap();
        s_alice
            .remember_subtitle(&movie, SubtitleTrackPreference::disabled())
            .unwrap();
        s_alice
            .remember(&series, AudioTrackPreference::new("jpn", None).unwrap())
            .unwrap();
        s_bob
            .remember(&series, AudioTrackPreference::new("eng", None).unwrap())
            .unwrap();

        let re_alice = AudioTrackStore::load_from(path.clone(), alice).unwrap();
        assert_eq!(
            re_alice.get_subtitle(&series).and_then(|s| s.language),
            Some("zho".to_owned())
        );
        assert_eq!(
            re_alice.get_subtitle(&movie),
            Some(SubtitleTrackPreference::disabled())
        );
        assert_eq!(
            re_alice.get(&series).map(|p| p.language),
            Some("jpn".to_owned())
        );
        assert_eq!(
            AudioTrackStore::load_from(path.clone(), bob)
                .unwrap()
                .get(&series)
                .map(|p| p.language),
            Some("eng".to_owned())
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_values_and_duplicate_records_fail_closed() {
        let path = path("invalid");
        let _ = fs::remove_file(&path);
        let s = scope("alice");
        let key = AudioTrackKey::new("series-1").unwrap();
        let mut store = AudioTrackStore::load_from(path.clone(), s.clone()).unwrap();
        let bad = AudioTrackPreference {
            language: " ".to_owned(),
            title: None,
        };
        assert!(
            matches!(store.remember(&key, bad), Err(ConfigError::Io(e)) if e.kind() == io::ErrorKind::InvalidInput)
        );

        let rec = serde_json::json!({ "scope": s, "key": { "seriesOrItemId": "series-1" }, "preference": { "language": "jpn" } });
        fs::write(
            &path,
            serde_json::json!({ "version": 1, "records": [rec.clone(), rec] }).to_string(),
        )
        .unwrap();
        assert!(
            matches!(AudioTrackStore::load_from(path.clone(), s), Err(ConfigError::Io(e)) if e.kind() == io::ErrorKind::InvalidData)
        );
        fs::remove_file(path).unwrap();
    }
}
