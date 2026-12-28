//! Jellyfin HTTP client for REST API calls.

use chrono::Datelike;
use parking_lot::RwLock;
use reqwest::{header, Client, Method};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;
use zeroize::Zeroize;

use super::error::JellyfinError;
use super::image_ref::{
  decode_image_id, image_id_for_url, normalize_server_url as normalize_image_server_url,
  sized_origin_url_for_width, validate_remote_url_for_server, ImageRefKind,
};
use super::intro_skipper::{parse_intro_skipper_ranges, IntroSkipRange};
use super::tmdb::{self, TmdbMediaKind, TMDB_API_BASE};
use super::types::*;

/// Device info for Jellyfin client identification.
const DEFAULT_DEVICE_NAME: &str = "JellyPilot";
const DEVICE_ID_PREFIX: &str = "jellypilot-";
const CLIENT_NAME: &str = "JellyPilot";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Formats the Library Image pipeline can decode (artwork decoder features).
const IMAGE_ACCEPT: &str = "image/jpeg,image/png,image/webp";
const SUPPORTED_REMOTE_COMMANDS: &[&str] = &[
  "Play",
  "Playstate",
  "SetVolume",
  "ToggleMute",
  "ToggleFullscreen",
  "SetAudioStreamIndex",
  "SetSubtitleStreamIndex",
];
const ICED_REMOTE_COMMANDS: &[&str] = &[
  "Play",
  "Playstate",
  "SetVolume",
  "ToggleMute",
  "SetAudioStreamIndex",
  "SetSubtitleStreamIndex",
];
const EMBEDDED_REMOTE_COMMANDS: &[&str] = &["Play", "Playstate", "SetVolume", "ToggleMute"];
const MAX_VIDEO_ITEM_BATCH_SIZE: usize = 100;
const MAX_SEASON_EPISODE_PAGE_SIZE: i32 = 100;
const MAX_COLLECTION_ITEMS_PAGE_SIZE: i32 = 100;
const MAX_COMPAT_SEASON_EPISODES: i32 = 10_000;

fn bounded_page_has_more(
  reported_total_record_count: Option<i32>,
  next_start_index: i32,
  returned_count: i32,
  limit: i32,
) -> bool {
  returned_count > 0
    && reported_total_record_count.map_or(returned_count == limit, |total| next_start_index < total)
}

/// Jellyfin HTTP API client.
///
/// Clones share the live authentication state and HTTP connection pools.
#[derive(Clone)]
pub struct JellyfinClient {
  authenticated_http: Client,
  image_http: Client,
  state: Arc<RwLock<ClientState>>,
  filter_catalog: Arc<library_filters::Cache>,
}

#[cfg(test)]
#[path = "client/fake_server.rs"]
mod fake_server;

#[path = "client/library_filters.rs"]
mod library_filters;

#[path = "client/remote_control.rs"]
mod remote_control;
pub use remote_control::{
  JellyfinRemoteControl, RemoteControlCapabilities, RemoteControlNowPlaying, RemoteControlRequest,
  RemoteControlTarget, RemoteControlTargetKey, RemoteSession,
};

#[path = "client/server_probe.rs"]
mod server_probe;
#[cfg(feature = "raster")]
#[path = "client/trickplay.rs"]
mod trickplay;
#[cfg(feature = "raster")]
pub use trickplay::{TrickplayAtlas, TrickplayGeometry, TrickplayManifest};

/// Login/session lifecycle interface for the Jellyfin HTTP adapter.
pub struct JellyfinLogin<'a> {
  client: &'a JellyfinClient,
}

/// Playback/media interface for the Jellyfin HTTP adapter.
pub struct JellyfinPlayback<'a> {
  client: &'a JellyfinClient,
}

/// Library Browser interface for Jellyfin video browsing data.
pub struct JellyfinLibrary<'a> {
  client: &'a JellyfinClient,
}

/// Opaque, session-validated request for a library image.
///
/// Instances can only be prepared from a signed image ID through
/// [`JellyfinLibrary::image_request`]. Fetching revalidates the active session
/// before any authorization header is attached.
#[derive(Clone)]
pub struct LibraryImageRequest {
  provider: MediaServerProvider,
  server_url: String,
  origin_url: String,
}

impl LibraryImageRequest {
  /// Provider used for cache partitioning.
  pub const fn provider(&self) -> MediaServerProvider {
    self.provider
  }

  /// Normalized active server URL used for cache partitioning.
  pub fn server_url(&self) -> &str {
    &self.server_url
  }

  /// Validated, provider-sized origin URL used as the cache key.
  pub fn origin_url(&self) -> &str {
    &self.origin_url
  }
}

/// Headers a platform image fetcher must send for a [`LibraryImageRequest`].
///
/// `authorization` carries the session token; consumers must keep it out of
/// UI state, logs, and persisted records.
#[derive(Clone)]
pub struct LibraryImageHeaders {
  authorization: String,
  user_agent: String,
  accept: String,
}

impl LibraryImageHeaders {
  /// `Authorization` header value (secret-bearing).
  pub fn authorization(&self) -> &str {
    &self.authorization
  }

  /// `User-Agent` header value matching the provider's expectations.
  pub fn user_agent(&self) -> &str {
    &self.user_agent
  }

  /// `Accept` header value advertising the decodable image formats.
  pub fn accept(&self) -> &str {
    &self.accept
  }
}

/// Internal connection state.
struct ClientState {
  provider: MediaServerProvider,
  remote_control_available: bool,
  remote_control_warning: Option<String>,
  server_url: Option<String>,
  access_token: Option<String>,
  authentication_epoch: u64,
  user_id: Option<String>,
  user_name: Option<String>,
  server_name: Option<String>,
  device_id: String,
  tmdb_api_key: Option<String>,
  tmdb_base_url: String,
  tmdb_language_memory: std::collections::HashMap<(TmdbMediaKind, String), Option<String>>,
  tmdb_language_store: tmdb::TmdbLanguageCache,
  device_name: String,
  playback_capabilities: PlaybackCapabilities,
}

impl ClientState {
  fn replace_access_token(&mut self, token: Option<String>) {
    self.authentication_epoch = self.authentication_epoch.wrapping_add(1);
    if let Some(mut previous) = self.access_token.take() {
      previous.zeroize();
    }
    self.access_token = token;
  }
}

impl Drop for ClientState {
  fn drop(&mut self) {
    if let Some(token) = self.access_token.as_mut() {
      token.zeroize();
    }
  }
}

struct ValidatedSavedUser {
  id: String,
  name: Option<String>,
}

/// Build a Jellyfin/Emby `DeviceProfile` that direct-plays all streams within
/// the device's hardware decoder limits and requests H.264/AAC HLS transcoding
/// when a video exceeds those resolution or bitrate limits.
fn build_transcode_device_profile(
  capabilities: &PlaybackCapabilities,
  max_bitrate: i64,
) -> serde_json::Value {
  let mut conditions = Vec::new();
  if let Some(max_width) = capabilities.max_video_width {
    conditions.push(serde_json::json!({
      "Condition": "LessThanEqual",
      "Property": "Width",
      "Value": max_width.to_string(),
      "IsRequired": false
    }));
  }
  if let Some(max_height) = capabilities.max_video_height {
    conditions.push(serde_json::json!({
      "Condition": "LessThanEqual",
      "Property": "Height",
      "Value": max_height.to_string(),
      "IsRequired": false
    }));
  }
  let codec_profiles = if conditions.is_empty() {
    serde_json::json!([])
  } else {
    serde_json::json!([
      {
        "Type": "Video",
        "Conditions": conditions
      }
    ])
  };
  serde_json::json!({
    "Name": "JellyPilot",
    "MaxStreamingBitrate": max_bitrate,
    "MaxStaticBitrate": max_bitrate,
    "MusicStreamingTranscodingBitrate": 384_000,
    "DirectPlayProfiles": [
      { "Type": "Video" },
      { "Type": "Audio" }
    ],
    "TranscodingProfiles": [
      {
        "Type": "Video",
        "Context": "Streaming",
        "Protocol": "hls",
        "Container": "ts",
        "VideoCodec": "h264",
        "AudioCodec": "aac,mp3,ac3,eac3",
        "MaxAudioChannels": "6",
        "BreakOnNonKeyFrames": true,
        "CopyTimestamps": true
      }
    ],
    "ContainerProfiles": [],
    "CodecProfiles": codec_profiles,
    "SubtitleProfiles": [
      { "Format": "srt", "Method": "External" },
      { "Format": "subrip", "Method": "External" },
      { "Format": "ass", "Method": "External" },
      { "Format": "ssa", "Method": "External" },
      { "Format": "vtt", "Method": "External" },
      { "Format": "pgssub", "Method": "External" },
      { "Format": "dvdsub", "Method": "External" }
    ]
  })
}

impl JellyfinClient {
  /// Create a new Jellyfin client bound to the platform configuration
  /// directory for its persistent caches.
  #[cfg(feature = "native")]
  pub fn new() -> Self {
    Self::with_storage_dir(
      dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(tmdb::CONFIG_DIRECTORY),
    )
  }

  /// Create a new Jellyfin client whose persistent caches live under
  /// `storage_dir`. Callers without platform directory discovery (Android)
  /// pass their private storage root.
  pub fn with_storage_dir(storage_dir: PathBuf) -> Self {
    let device_id = format!("{}{}", DEVICE_ID_PREFIX, Uuid::new_v4());

    Self {
      filter_catalog: Arc::default(),
      authenticated_http: Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(Self::reject_redirect_policy())
        .build()
        .expect("Failed to create authenticated HTTP client"),
      image_http: Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("Failed to create image HTTP client"),
      state: Arc::new(RwLock::new(ClientState {
        provider: MediaServerProvider::Jellyfin,
        remote_control_available: false,
        remote_control_warning: None,
        server_url: None,
        access_token: None,
        authentication_epoch: 0,
        user_id: None,
        user_name: None,
        server_name: None,
        device_id,
        device_name: DEFAULT_DEVICE_NAME.to_string(),
        tmdb_api_key: None,
        tmdb_base_url: TMDB_API_BASE.to_string(),
        tmdb_language_memory: std::collections::HashMap::new(),
        tmdb_language_store: tmdb::TmdbLanguageCache::in_dir(storage_dir),
        playback_capabilities: PlaybackCapabilities::default(),
      })),
    }
  }

  /// Configure hardware decoder / bitrate limits for server transcode negotiation.
  pub fn set_playback_capabilities(&self, capabilities: PlaybackCapabilities) {
    self.state.write().playback_capabilities = capabilities;
  }

  /// Current hardware decoder / bitrate limits used for playback negotiation.
  #[must_use]
  pub fn playback_capabilities(&self) -> PlaybackCapabilities {
    self.state.read().playback_capabilities.clone()
  }

  /// Create a client pre-seeded with a saved profile's identity for
  /// validation or re-authentication that must not touch the live client.
  #[cfg(feature = "native")]
  pub fn for_saved_profile(session: &SavedSession) -> Self {
    Self::for_saved_profile_in(
      session,
      dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(tmdb::CONFIG_DIRECTORY),
    )
  }

  /// [`Self::for_saved_profile`] bound to an explicit storage directory.
  /// Callers without platform directory discovery (Android) pass their
  /// private storage root.
  pub fn for_saved_profile_in(session: &SavedSession, storage_dir: PathBuf) -> Self {
    let client = Self::with_storage_dir(storage_dir);
    {
      let mut state = client.state.write();
      state.provider = session.provider;
      if let Some(saved_device_id) = &session.device_id {
        state.device_id = saved_device_id.clone();
      }
    }
    client
  }

  /// Set the TMDb API key used to look up original languages when the server does
  /// not expose them. Blank keys disable the lookups. Changing the key drops cached
  /// results so a previously rejected key does not mask later successes.
  pub fn set_tmdb_api_key(&self, api_key: Option<String>) {
    let api_key = api_key
      .map(|key| key.trim().to_owned())
      .filter(|key| !key.is_empty());
    let mut state = self.state.write();
    if state.tmdb_api_key != api_key {
      // Session memory is key-scoped behavior (rejected keys); the persisted
      // answers are key-independent TMDb facts and stay.
      state.tmdb_language_memory.clear();
    }
    state.tmdb_api_key = api_key;
  }

  /// Redirect the persistent TMDb cache at an isolated file (tests only).
  #[cfg(test)]
  pub(crate) fn set_tmdb_store_path(&self, path: std::path::PathBuf) {
    self.state.write().tmdb_language_store = tmdb::TmdbLanguageCache::with_path(path);
  }

  /// Redirect TMDb lookups at another origin (tests point this at a local server).
  #[cfg(test)]
  pub(crate) fn set_tmdb_base_url(&self, base_url: String) {
    self.state.write().tmdb_base_url = base_url;
  }

  /// Original language from TMDb. Confirmed answers persist in the global on-disk
  /// cache shared across servers and profiles; failures stay in session memory so
  /// a rejected key is not retried on every play.
  async fn tmdb_original_language(&self, kind: TmdbMediaKind, tmdb_id: &str) -> Option<String> {
    let tmdb_id = tmdb_id.trim();
    if tmdb_id.is_empty() {
      return None;
    }
    let cache_key = (kind, tmdb_id.to_owned());
    let (api_key, base_url) = {
      let mut state = self.state.write();
      if let Some(cached) = state.tmdb_language_memory.get(&cache_key) {
        return cached.clone();
      }
      if let Some(persisted) = state.tmdb_language_store.get(kind, tmdb_id) {
        state
          .tmdb_language_memory
          .insert(cache_key.clone(), Some(persisted.clone()));
        return Some(persisted);
      }
      (state.tmdb_api_key.clone(), state.tmdb_base_url.clone())
    };
    let api_key = api_key?;
    let language =
      match tmdb::original_language(&self.authenticated_http, &base_url, &api_key, kind, tmdb_id)
        .await
      {
        Ok(language) => language,
        Err(error) => {
          log::warn!("{error}");
          None
        }
      };
    let mut state = self.state.write();
    if let Some(language) = &language {
      // Confirmed answers are key-independent TMDb facts; persist them even when
      // the key changed mid-flight.
      state.tmdb_language_store.insert(kind, tmdb_id, language);
    }
    // A lookup started under an old key must not repopulate session memory after
    // a key change cleared it.
    if state.tmdb_api_key.as_deref() == Some(api_key.as_str()) {
      state
        .tmdb_language_memory
        .insert(cache_key, language.clone());
    }
    language
  }

  /// Login/session lifecycle operations.
  pub fn login(&self) -> JellyfinLogin<'_> {
    JellyfinLogin { client: self }
  }

  /// Playback/media operations used by the playback target session.
  pub fn playback(&self) -> JellyfinPlayback<'_> {
    JellyfinPlayback { client: self }
  }

  /// Discovery and outbound commands for other media-server sessions.
  pub fn remote_control(&self) -> JellyfinRemoteControl<'_> {
    JellyfinRemoteControl::new(self)
  }

  /// Library Browser operations used by the authenticated shell.
  pub fn library(&self) -> JellyfinLibrary<'_> {
    JellyfinLibrary { client: self }
  }

  /// Set the device name (shown in Jellyfin cast menu).
  pub fn set_device_name(&self, name: String) {
    self.state.write().device_name = name;
  }

  /// Get the device ID.
  fn device_id(&self) -> String {
    self.state.read().device_id.clone()
  }

  async fn fetch_origin_image(
    &self,
    url: &str,
    authorization: &str,
    user_agent: &str,
  ) -> Result<reqwest::Response, JellyfinError> {
    let response = self
      .image_http
      .get(url)
      .header(header::AUTHORIZATION, authorization)
      .header(header::USER_AGENT, user_agent)
      // reqwest defaults to `Accept: */*`, which image-processing gateways
      // take as "serve the original file", answering with full-size images
      // the decode budget rejects. Advertise the decodable formats instead.
      .header(header::ACCEPT, IMAGE_ACCEPT)
      .send()
      .await
      .map_err(|_| JellyfinError::HttpError("Origin image request failed".to_string()))?;
    Ok(response)
  }

  /// Build authorization header value.
  fn auth_header(&self, token: Option<&str>) -> String {
    let state = self.state.read();
    Self::auth_header_from_parts(&state.device_name, &state.device_id, token)
  }

  fn auth_header_for_device(&self, token: Option<&str>, device_id: &str) -> String {
    let state = self.state.read();
    Self::auth_header_from_parts(&state.device_name, device_id, token)
  }

  fn auth_header_from_parts(device_name: &str, device_id: &str, token: Option<&str>) -> String {
    let mut header = format!(
      r#"MediaBrowser Client="{}", Device="{}", DeviceId="{}", Version="{}""#,
      CLIENT_NAME, device_name, device_id, CLIENT_VERSION
    );
    if let Some(token) = token {
      header.push_str(&format!(r#", Token="{}""#, token));
    }
    header
  }

  fn app_user_agent() -> String {
    format!("{CLIENT_NAME}/{CLIENT_VERSION}")
  }

  fn emby_chrome_user_agent() -> String {
    format!(
      "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 {CLIENT_NAME}/{CLIENT_VERSION}"
    )
  }

  fn request_user_agent(&self) -> String {
    Self::request_user_agent_for(self.provider())
  }

  fn request_user_agent_for(provider: MediaServerProvider) -> String {
    if provider == MediaServerProvider::Emby {
      Self::emby_chrome_user_agent()
    } else {
      Self::app_user_agent()
    }
  }

  fn prepare_library_image_request(
    &self,
    image_id: &str,
  ) -> Result<LibraryImageRequest, JellyfinError> {
    self.prepare_library_image_request_with_width(image_id, u32::MAX)
  }

  /// Prepare the origin request with the server-side resize clamped to the
  /// calling decode class's source width, so a wide-reference (e.g.
  /// Backdrop-kind) cannot fetch a source that exceeds the class decode cap.
  fn prepare_library_image_request_with_width(
    &self,
    image_id: &str,
    source_max_width: u32,
  ) -> Result<LibraryImageRequest, JellyfinError> {
    let payload = decode_image_id(image_id)?;
    let (provider, server_url) = {
      let state = self.state.read();
      if state.access_token.is_none() {
        return Err(JellyfinError::NotConnected);
      }
      let server_url = state
        .server_url
        .as_deref()
        .ok_or(JellyfinError::NotConnected)?;
      if state.provider != payload.provider {
        return Err(JellyfinError::ImageReferenceProviderMismatch);
      }
      if normalize_image_server_url(server_url) != normalize_image_server_url(&payload.server_url) {
        return Err(JellyfinError::ImageReferenceServerMismatch);
      }
      (
        state.provider,
        normalize_image_server_url(server_url).to_string(),
      )
    };

    let target_width = if source_max_width == u32::MAX {
      u32::from(payload.kind.max_width())
    } else {
      source_max_width
    };
    let origin_url = sized_origin_url_for_width(
      &payload.remote_url,
      payload.provider,
      target_width,
      payload.kind.quality().into(),
    )?;
    validate_remote_url_for_server(&server_url, &origin_url)?;

    Ok(LibraryImageRequest {
      provider,
      server_url,
      origin_url,
    })
  }

  fn library_image_authorization(
    &self,
    request: &LibraryImageRequest,
  ) -> Result<(String, String), JellyfinError> {
    let state = self.state.read();
    let token = state
      .access_token
      .as_deref()
      .ok_or(JellyfinError::NotConnected)?;
    let server_url = state
      .server_url
      .as_deref()
      .ok_or(JellyfinError::NotConnected)?;
    if state.provider != request.provider {
      return Err(JellyfinError::ImageReferenceProviderMismatch);
    }
    if normalize_image_server_url(server_url) != request.server_url {
      return Err(JellyfinError::ImageReferenceServerMismatch);
    }
    validate_remote_url_for_server(server_url, &request.origin_url)?;

    let mut authorization = format!(
      r#"MediaBrowser Client="{}", Device="{}", DeviceId="{}", Version="{}""#,
      CLIENT_NAME, state.device_name, state.device_id, CLIENT_VERSION
    );
    authorization.push_str(&format!(r#", Token="{}""#, token));
    let user_agent = Self::request_user_agent_for(state.provider);
    Ok((authorization, user_agent))
  }

  fn openapi_configuration(
    &self,
    server_url: &str,
    token: Option<&str>,
  ) -> Result<jellyfin_api::apis::configuration::Configuration, JellyfinError> {
    self.build_openapi_configuration(server_url, token, None, Self::reject_redirect_policy())
  }

  fn public_openapi_configuration(
    &self,
    server_url: &str,
  ) -> Result<jellyfin_api::apis::configuration::Configuration, JellyfinError> {
    self.build_openapi_configuration(
      server_url,
      None,
      None,
      Self::public_discovery_redirect_policy(),
    )
  }

  fn build_openapi_configuration(
    &self,
    server_url: &str,
    token: Option<&str>,
    device_id: Option<&str>,
    redirect_policy: reqwest::redirect::Policy,
  ) -> Result<jellyfin_api::apis::configuration::Configuration, JellyfinError> {
    let authorization = device_id.map_or_else(
      || self.auth_header(token),
      |device_id| self.auth_header_for_device(token, device_id),
    );
    Self::openapi_configuration_with_authorization(
      server_url,
      &authorization,
      redirect_policy,
      std::time::Duration::from_secs(30),
    )
  }

  fn openapi_configuration_with_authorization(
    server_url: &str,
    authorization: &str,
    redirect_policy: reqwest::redirect::Policy,
    timeout: std::time::Duration,
  ) -> Result<jellyfin_api::apis::configuration::Configuration, JellyfinError> {
    let mut headers = header::HeaderMap::new();
    let auth_header = header::HeaderValue::from_str(authorization).map_err(|err| {
      JellyfinError::HttpError(format!("Invalid Jellyfin authorization header: {err}"))
    })?;
    headers.insert(header::AUTHORIZATION, auth_header);

    let mut configuration = jellyfin_api::apis::configuration::Configuration::new();
    configuration.base_path = server_url.to_string();
    configuration.user_agent = Some(Self::app_user_agent());
    configuration.client = Client::builder()
      .timeout(timeout)
      .redirect(redirect_policy)
      .default_headers(headers)
      .build()?;

    Ok(configuration)
  }

  fn emby_openapi_configuration(
    &self,
    server_url: &str,
    token: Option<&str>,
  ) -> Result<emby_api::apis::configuration::Configuration, JellyfinError> {
    self.build_emby_openapi_configuration(server_url, token, None, Self::reject_redirect_policy())
  }

  fn public_emby_openapi_configuration(
    &self,
    server_url: &str,
  ) -> Result<emby_api::apis::configuration::Configuration, JellyfinError> {
    self.build_emby_openapi_configuration(
      server_url,
      None,
      None,
      Self::public_discovery_redirect_policy(),
    )
  }

  fn build_emby_openapi_configuration(
    &self,
    server_url: &str,
    token: Option<&str>,
    device_id: Option<&str>,
    redirect_policy: reqwest::redirect::Policy,
  ) -> Result<emby_api::apis::configuration::Configuration, JellyfinError> {
    let authorization = device_id.map_or_else(
      || self.auth_header(token),
      |device_id| self.auth_header_for_device(token, device_id),
    );
    Self::emby_openapi_configuration_with_authorization(
      server_url,
      &authorization,
      redirect_policy,
      std::time::Duration::from_secs(30),
    )
  }

  fn emby_openapi_configuration_with_authorization(
    server_url: &str,
    authorization: &str,
    redirect_policy: reqwest::redirect::Policy,
    timeout: std::time::Duration,
  ) -> Result<emby_api::apis::configuration::Configuration, JellyfinError> {
    let mut headers = header::HeaderMap::new();
    let auth_header = header::HeaderValue::from_str(authorization).map_err(|err| {
      JellyfinError::HttpError(format!("Invalid Emby authorization header: {err}"))
    })?;
    headers.insert("X-Emby-Authorization", auth_header);

    let mut configuration = emby_api::apis::configuration::Configuration::new();
    configuration.base_path = server_url.to_string();
    configuration.user_agent = Some(Self::emby_chrome_user_agent());
    configuration.client = Client::builder()
      .timeout(timeout)
      .redirect(redirect_policy)
      .default_headers(headers)
      .build()?;

    Ok(configuration)
  }

  fn public_discovery_redirect_policy() -> reqwest::redirect::Policy {
    let limited = reqwest::redirect::Policy::limited(10);
    reqwest::redirect::Policy::custom(move |attempt| {
      let same_origin = attempt
        .previous()
        .first()
        .is_some_and(|initial| Self::is_safe_discovery_redirect(initial, attempt.url()));
      if same_origin {
        limited.redirect(attempt)
      } else {
        attempt.error("cross-origin public discovery redirect rejected")
      }
    })
  }

  fn reject_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
      attempt.error("authenticated HTTP redirect rejected")
    })
  }

  fn is_safe_discovery_redirect(initial: &reqwest::Url, next: &reqwest::Url) -> bool {
    initial.username().is_empty()
      && initial.password().is_none()
      && next.username().is_empty()
      && next.password().is_none()
      && initial.scheme() == next.scheme()
      && initial.host() == next.host()
      && initial.port_or_known_default() == next.port_or_known_default()
  }

  fn redirect_error(context: &str) -> JellyfinError {
    JellyfinError::HttpError(format!("{context} rejected an HTTP redirect"))
  }

  fn request_transport_error(context: &str, error: reqwest::Error) -> JellyfinError {
    if error.is_redirect() {
      Self::redirect_error(context)
    } else {
      JellyfinError::Http(error)
    }
  }

  fn reject_authenticated_redirect(status: reqwest::StatusCode) -> Result<(), JellyfinError> {
    if status.is_redirection() {
      Err(Self::redirect_error("Authenticated API request"))
    } else {
      Ok(())
    }
  }

  fn openapi_error<T: std::fmt::Debug>(
    context: &str,
    err: jellyfin_api::apis::Error<T>,
  ) -> JellyfinError {
    match err {
      jellyfin_api::apis::Error::Reqwest(err) => Self::request_transport_error(context, err),
      jellyfin_api::apis::Error::Serde(err) => JellyfinError::Json(err),
      jellyfin_api::apis::Error::Io(err) => {
        JellyfinError::HttpError(format!("{context} failed: {err}"))
      }
      jellyfin_api::apis::Error::ResponseError(response) if response.status.is_redirection() => {
        Self::redirect_error(context)
      }
      jellyfin_api::apis::Error::ResponseError(response) => JellyfinError::HttpError(format!(
        "{context} failed: HTTP {} - {}",
        response.status, response.content
      )),
    }
  }

  fn openapi_auth_error<T: std::fmt::Debug>(
    context: &str,
    err: jellyfin_api::apis::Error<T>,
  ) -> JellyfinError {
    match err {
      jellyfin_api::apis::Error::ResponseError(response)
        if matches!(
          response.status,
          reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
        ) =>
      {
        JellyfinError::AuthFailed(format!(
          "{context} failed: HTTP {} - {}",
          response.status, response.content
        ))
      }
      err => Self::openapi_error(context, err),
    }
  }

  fn quick_connect_openapi_error<T>(
    context: &str,
    err: jellyfin_api::apis::Error<T>,
    authentication_failure: bool,
  ) -> JellyfinError {
    match err {
      jellyfin_api::apis::Error::Reqwest(err) => Self::redacted_request_error(context, err),
      jellyfin_api::apis::Error::Serde(_) => {
        JellyfinError::HttpError(format!("{context} returned malformed JSON"))
      }
      jellyfin_api::apis::Error::Io(_) => {
        JellyfinError::HttpError(format!("{context} request failed"))
      }
      jellyfin_api::apis::Error::ResponseError(response) => {
        Self::redacted_response_error(context, response.status, authentication_failure)
      }
    }
  }

  fn emby_openapi_error<T: std::fmt::Debug>(
    context: &str,
    err: emby_api::apis::Error<T>,
  ) -> JellyfinError {
    match err {
      emby_api::apis::Error::Reqwest(err) => Self::request_transport_error(context, err),
      emby_api::apis::Error::Serde(err) => {
        JellyfinError::HttpError(format!("{context} returned malformed JSON: {err}"))
      }
      emby_api::apis::Error::Io(err) => {
        JellyfinError::HttpError(format!("{context} failed: {err}"))
      }
      emby_api::apis::Error::ResponseError(response) if response.status.is_redirection() => {
        Self::redirect_error(context)
      }
      emby_api::apis::Error::ResponseError(response) => JellyfinError::HttpError(format!(
        "{context} failed: HTTP {} - {}",
        response.status, response.content
      )),
    }
  }

  fn emby_openapi_auth_error<T: std::fmt::Debug>(
    context: &str,
    err: emby_api::apis::Error<T>,
  ) -> JellyfinError {
    match err {
      emby_api::apis::Error::ResponseError(response)
        if matches!(
          response.status,
          reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
        ) =>
      {
        JellyfinError::AuthFailed(format!(
          "{context} failed: HTTP {} - {}",
          response.status, response.content
        ))
      }
      err => Self::emby_openapi_error(context, err),
    }
  }

  fn redacted_request_error(context: &str, error: reqwest::Error) -> JellyfinError {
    if error.is_redirect() {
      Self::redirect_error(context)
    } else {
      JellyfinError::HttpError(format!("{context} request failed"))
    }
  }

  fn redacted_response_error(
    context: &str,
    status: reqwest::StatusCode,
    authentication_failure: bool,
  ) -> JellyfinError {
    if status.is_redirection() {
      Self::redirect_error(context)
    } else if authentication_failure
      && matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
      )
    {
      JellyfinError::AuthFailed(format!("{context} failed: HTTP {status}"))
    } else {
      JellyfinError::HttpError(format!("{context} failed: HTTP {status}"))
    }
  }

  fn saved_session_openapi_error<T>(
    context: &str,
    err: jellyfin_api::apis::Error<T>,
    authentication_failure: bool,
  ) -> JellyfinError {
    match err {
      jellyfin_api::apis::Error::Reqwest(err) => Self::redacted_request_error(context, err),
      jellyfin_api::apis::Error::Serde(_) => {
        JellyfinError::HttpError(format!("{context} returned malformed JSON"))
      }
      jellyfin_api::apis::Error::Io(_) => {
        JellyfinError::HttpError(format!("{context} request failed"))
      }
      jellyfin_api::apis::Error::ResponseError(response) => {
        Self::redacted_response_error(context, response.status, authentication_failure)
      }
    }
  }

  fn saved_session_emby_openapi_error<T>(
    context: &str,
    err: emby_api::apis::Error<T>,
    authentication_failure: bool,
  ) -> JellyfinError {
    match err {
      emby_api::apis::Error::Reqwest(err) => Self::redacted_request_error(context, err),
      emby_api::apis::Error::Serde(_) => {
        JellyfinError::HttpError(format!("{context} returned malformed JSON"))
      }
      emby_api::apis::Error::Io(_) => JellyfinError::HttpError(format!("{context} request failed")),
      emby_api::apis::Error::ResponseError(response) => {
        Self::redacted_response_error(context, response.status, authentication_failure)
      }
    }
  }

  fn missing_openapi_field(context: &str, field: &str) -> JellyfinError {
    JellyfinError::HttpError(format!("{context} response missing {field}"))
  }

  fn auth_response_from_openapi(
    auth: jellyfin_api::models::AuthenticationResult,
  ) -> Result<AuthResponse, JellyfinError> {
    let user = auth
      .user
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User"))?;
    let id = user
      .id
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User.Id"))?;
    let name = user
      .name
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User.Name"))?;
    let access_token = auth
      .access_token
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "AccessToken"))?;
    let server_id = auth
      .server_id
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "ServerId"))?;

    Ok(AuthResponse {
      user: User {
        id: jellyfin_id(id),
        name,
      },
      access_token,
      server_id,
    })
  }

  fn emby_auth_response_from_openapi(
    auth: emby_api::models::AuthenticationAuthenticationResult,
  ) -> Result<AuthResponse, JellyfinError> {
    let user = auth
      .user
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User"))?;
    let id = user
      .id
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User.Id"))?;
    let name = user
      .name
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "User.Name"))?;
    let access_token = auth
      .access_token
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "AccessToken"))?;
    let server_id = auth
      .server_id
      .ok_or_else(|| Self::missing_openapi_field("Authentication", "ServerId"))?;

    Ok(AuthResponse {
      user: User { id, name },
      access_token,
      server_id,
    })
  }

  fn server_info_from_openapi(
    info: jellyfin_api::models::PublicSystemInfo,
  ) -> Result<ServerInfo, JellyfinError> {
    let server_name = info
      .server_name
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("System public info", "ServerName"))?;
    let version = info
      .version
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("System public info", "Version"))?;
    let id = info
      .id
      .flatten()
      .ok_or_else(|| Self::missing_openapi_field("System public info", "Id"))?;

    Ok(ServerInfo {
      server_name,
      version,
      id,
    })
  }

  fn emby_server_info_from_openapi(
    info: emby_api::models::PublicSystemInfo,
  ) -> Result<ServerInfo, JellyfinError> {
    let server_name = info
      .server_name
      .ok_or_else(|| Self::missing_openapi_field("System public info", "ServerName"))?;
    let version = info
      .version
      .ok_or_else(|| Self::missing_openapi_field("System public info", "Version"))?;
    let id = info
      .id
      .ok_or_else(|| Self::missing_openapi_field("System public info", "Id"))?;

    Ok(ServerInfo {
      server_name,
      version,
      id,
    })
  }

  fn emby_server_info_from_authenticated_openapi(
    info: emby_api::models::SystemInfo,
  ) -> Result<ServerInfo, JellyfinError> {
    let server_name = info
      .server_name
      .ok_or_else(|| Self::missing_openapi_field("System info", "ServerName"))?;
    let version = info
      .version
      .ok_or_else(|| Self::missing_openapi_field("System info", "Version"))?;
    let id = info
      .id
      .ok_or_else(|| Self::missing_openapi_field("System info", "Id"))?;

    Ok(ServerInfo {
      server_name,
      version,
      id,
    })
  }

  /// Authenticate with Jellyfin server.
  async fn authenticate(&self, creds: &Credentials) -> Result<AuthResponse, JellyfinError> {
    match creds.provider {
      MediaServerProvider::Jellyfin => self.authenticate_jellyfin(creds).await,
      MediaServerProvider::Emby => self.authenticate_emby(creds).await,
    }
  }

  async fn authenticate_jellyfin(
    &self,
    creds: &Credentials,
  ) -> Result<AuthResponse, JellyfinError> {
    let server_url = Self::normalize_server_url(&creds.server_url)?;
    let configuration = self.openapi_configuration(&server_url, None)?;

    let auth = jellyfin_api::apis::authentication_api::authenticate_user_by_name(
      &configuration,
      jellyfin_api::apis::authentication_api::AuthenticateUserByNameParams {
        authenticate_user_by_name: jellyfin_api::models::AuthenticateUserByName {
          username: Some(Some(creds.username.clone())),
          pw: Some(Some(creds.password.clone())),
        },
      },
    )
    .await
    .map_err(|err| Self::openapi_auth_error("Password authentication", err))
    .and_then(Self::auth_response_from_openapi)?;

    // Store connection state
    {
      let mut state = self.state.write();
      state.provider = MediaServerProvider::Jellyfin;
      state.remote_control_available = false;
      state.remote_control_warning = None;
      state.server_url = Some(server_url);
      state.replace_access_token(Some(auth.access_token.clone()));
      state.user_id = Some(auth.user.id.clone());
      state.user_name = Some(auth.user.name.clone());
    }

    // Fetch server info
    self.fetch_server_info().await.ok();

    Ok(auth)
  }

  async fn authenticate_emby(&self, creds: &Credentials) -> Result<AuthResponse, JellyfinError> {
    let (server_url, auth, info) = self.authenticate_emby_with_discovery(creds).await?;

    {
      let mut state = self.state.write();
      state.provider = MediaServerProvider::Emby;
      state.remote_control_available = false;
      state.remote_control_warning = None;
      state.server_url = Some(server_url);
      state.replace_access_token(Some(auth.access_token.clone()));
      state.user_id = Some(auth.user.id.clone());
      state.user_name = Some(auth.user.name.clone());
      state.server_name = info.map(|info| info.server_name);
    }

    Ok(auth)
  }

  async fn authenticate_emby_with_discovery(
    &self,
    creds: &Credentials,
  ) -> Result<(String, AuthResponse, Option<ServerInfo>), JellyfinError> {
    let candidates = Self::emby_api_base_candidates(&creds.server_url)?;
    let mut public_info_failures = Vec::new();

    for candidate in &candidates {
      let configuration = self.public_emby_openapi_configuration(candidate)?;
      match emby_api::apis::system_service_api::get_system_info_public(&configuration)
        .await
        .map_err(|err| Self::emby_openapi_error("System public info", err))
        .and_then(Self::emby_server_info_from_openapi)
      {
        Ok(info) => {
          let auth = self.authenticate_emby_at_base(candidate, creds).await?;
          return Ok((candidate.clone(), auth, Some(info)));
        }
        Err(err) => public_info_failures.push(format!("{candidate}: {err}")),
      }
    }

    let mut auth_failures = Vec::new();
    let mut credentials_rejected = false;

    for candidate in candidates {
      match self.authenticate_emby_at_base(&candidate, creds).await {
        Ok(auth) => {
          let info = self
            .fetch_authenticated_emby_server_info(&candidate, &auth.access_token)
            .await
            .ok();
          return Ok((candidate, auth, info));
        }
        Err(JellyfinError::AuthFailed(message)) => {
          credentials_rejected = true;
          auth_failures.push(format!("{candidate}: {message}"));
        }
        Err(err) => auth_failures.push(format!("{candidate}: {err}")),
      }
    }

    if credentials_rejected {
      return Err(JellyfinError::AuthFailed(format!(
        "Password authentication failed. {}",
        auth_failures.join("; ")
      )));
    }

    Err(JellyfinError::HttpError(format!(
      "Unable to discover Emby API base URL. {}; authenticated fallback failed. {}",
      public_info_failures.join("; "),
      auth_failures.join("; ")
    )))
  }

  async fn authenticate_emby_at_base(
    &self,
    server_url: &str,
    creds: &Credentials,
  ) -> Result<AuthResponse, JellyfinError> {
    let configuration = self.emby_openapi_configuration(server_url, None)?;

    emby_api::apis::user_service_api::post_users_authenticatebyname(
      &configuration,
      emby_api::apis::user_service_api::PostUsersAuthenticatebynameParams {
        x_emby_authorization: self.auth_header(None),
        authenticate_user_by_name: emby_api::models::AuthenticateUserByName {
          username: Some(creds.username.clone()),
          pw: Some(creds.password.clone()),
        },
      },
    )
    .await
    .map_err(|err| Self::emby_openapi_auth_error("Password authentication", err))
    .and_then(Self::emby_auth_response_from_openapi)
  }

  async fn fetch_authenticated_emby_server_info(
    &self,
    server_url: &str,
    token: &str,
  ) -> Result<ServerInfo, JellyfinError> {
    let configuration = self.emby_openapi_configuration(server_url, Some(token))?;

    emby_api::apis::system_service_api::get_system_info(&configuration)
      .await
      .map_err(|err| Self::emby_openapi_error("System info", err))
      .and_then(Self::emby_server_info_from_authenticated_openapi)
  }

  /// Start a Quick Connect request on a Jellyfin server.
  async fn quick_connect_start(
    &self,
    server_url: &str,
  ) -> Result<QuickConnectRequest, JellyfinError> {
    let server_url = Self::normalize_server_url(server_url)?;
    let configuration = self.openapi_configuration(&server_url, None)?;

    let request = jellyfin_api::apis::authentication_api::initiate_quick_connect(&configuration)
      .await
      .map_err(|err| match err {
        jellyfin_api::apis::Error::ResponseError(response)
          if response.status == reqwest::StatusCode::UNAUTHORIZED =>
        {
          JellyfinError::QuickConnectUnavailable
        }
        err => Self::quick_connect_openapi_error("Quick Connect initiation", err, false),
      })?;

    Ok(QuickConnectRequest {
      code: request
        .code
        .ok_or_else(|| Self::missing_openapi_field("Quick Connect initiation", "Code"))?,
      secret: request
        .secret
        .ok_or_else(|| Self::missing_openapi_field("Quick Connect initiation", "Secret"))?,
    })
  }

  /// Check whether a Quick Connect request has been approved.
  async fn quick_connect_check(
    &self,
    server_url: &str,
    secret: &str,
  ) -> Result<QuickConnectStatus, JellyfinError> {
    let server_url = Self::normalize_server_url(server_url)?;
    let configuration = self.openapi_configuration(&server_url, None)?;

    let state = jellyfin_api::apis::authentication_api::get_quick_connect_state(
      &configuration,
      jellyfin_api::apis::authentication_api::GetQuickConnectStateParams {
        secret: secret.to_string(),
      },
    )
    .await
    .map_err(|err| Self::quick_connect_openapi_error("Quick Connect status", err, false))?;

    if state.authenticated.unwrap_or(false) {
      Ok(QuickConnectStatus::Approved)
    } else {
      Ok(QuickConnectStatus::Waiting)
    }
  }

  /// Complete Quick Connect authentication after the request is approved.
  async fn quick_connect_authenticate(
    &self,
    server_url: &str,
    secret: &str,
  ) -> Result<AuthResponse, JellyfinError> {
    let server_url = Self::normalize_server_url(server_url)?;
    let configuration = self.openapi_configuration(&server_url, None)?;

    let auth = jellyfin_api::apis::authentication_api::authenticate_with_quick_connect(
      &configuration,
      jellyfin_api::apis::authentication_api::AuthenticateWithQuickConnectParams {
        quick_connect_dto: jellyfin_api::models::QuickConnectDto {
          secret: secret.to_string(),
        },
      },
    )
    .await
    .map_err(|err| Self::quick_connect_openapi_error("Quick Connect authentication", err, true))
    .and_then(Self::auth_response_from_openapi)?;

    {
      let mut state = self.state.write();
      state.server_url = Some(server_url);
      state.replace_access_token(Some(auth.access_token.clone()));
      state.user_id = Some(auth.user.id.clone());
      state.user_name = Some(auth.user.name.clone());
    }

    self.fetch_server_info().await.ok();

    Ok(auth)
  }

  /// Fetch server public info.
  async fn fetch_server_info(&self) -> Result<ServerInfo, JellyfinError> {
    let server_url = self.server_url()?;
    let provider = self.state.read().provider;

    let info = match provider {
      MediaServerProvider::Jellyfin => {
        let configuration = self.public_openapi_configuration(&server_url)?;

        jellyfin_api::apis::system_api::get_public_system_info(&configuration)
          .await
          .map_err(|err| Self::openapi_error("System public info", err))
          .and_then(Self::server_info_from_openapi)?
      }
      MediaServerProvider::Emby => {
        let configuration = self.public_emby_openapi_configuration(&server_url)?;

        emby_api::apis::system_service_api::get_system_info_public(&configuration)
          .await
          .map_err(|err| Self::emby_openapi_error("System public info", err))
          .and_then(Self::emby_server_info_from_openapi)?
      }
    };

    {
      let mut state = self.state.write();
      state.server_name = Some(info.server_name.clone());
    }

    Ok(info)
  }

  async fn validate_saved_token(
    &self,
    session: &SavedSession,
    server_url: &str,
    device_id: &str,
  ) -> Result<ValidatedSavedUser, JellyfinError> {
    match session.provider {
      MediaServerProvider::Jellyfin => {
        let configuration = self.build_openapi_configuration(
          server_url,
          Some(&session.access_token),
          Some(device_id),
          Self::reject_redirect_policy(),
        )?;

        let user = jellyfin_api::apis::user_api::get_current_user(&configuration)
          .await
          .map_err(|err| {
            Self::saved_session_openapi_error("Saved session validation", err, true)
          })?;
        let id = user
          .id
          .ok_or_else(|| Self::missing_openapi_field("Saved session validation", "User.Id"))?;
        Ok(ValidatedSavedUser {
          id: jellyfin_id(id),
          name: user.name.flatten(),
        })
      }
      MediaServerProvider::Emby => {
        let configuration = self.build_emby_openapi_configuration(
          server_url,
          Some(&session.access_token),
          Some(device_id),
          Self::reject_redirect_policy(),
        )?;

        let user = emby_api::apis::user_service_api::get_users_by_id(
          &configuration,
          emby_api::apis::user_service_api::GetUsersByIdParams {
            id: session.user_id.clone(),
          },
        )
        .await
        .map_err(|err| {
          Self::saved_session_emby_openapi_error("Saved session validation", err, true)
        })?;
        let id = user
          .id
          .ok_or_else(|| Self::missing_openapi_field("Saved session validation", "User.Id"))?;
        Ok(ValidatedSavedUser {
          id,
          name: user.name,
        })
      }
    }
  }

  async fn fetch_saved_jellyfin_server_info(
    &self,
    server_url: &str,
    device_id: &str,
  ) -> Result<ServerInfo, JellyfinError> {
    let configuration = self.build_openapi_configuration(
      server_url,
      None,
      Some(device_id),
      Self::reject_redirect_policy(),
    )?;

    jellyfin_api::apis::system_api::get_public_system_info(&configuration)
      .await
      .map_err(|err| Self::saved_session_openapi_error("Saved session server info", err, false))
      .and_then(Self::server_info_from_openapi)
  }

  fn saved_auth_value_is_safe(value: &str) -> bool {
    !value.is_empty()
      && value.len() <= 4096
      && value
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'"' && byte != b'\\')
  }

  fn validate_saved_session_fields(session: &SavedSession) -> Result<(), JellyfinError> {
    if !Self::saved_auth_value_is_safe(&session.access_token) {
      return Err(JellyfinError::AuthFailed(
        "Saved session access token is invalid".to_string(),
      ));
    }
    if !Self::saved_auth_value_is_safe(&session.user_id) {
      return Err(JellyfinError::AuthFailed(
        "Saved session user identity is invalid".to_string(),
      ));
    }
    if session
      .device_id
      .as_deref()
      .is_some_and(|device_id| !Self::saved_auth_value_is_safe(device_id))
    {
      return Err(JellyfinError::AuthFailed(
        "Saved session device identity is invalid".to_string(),
      ));
    }

    Ok(())
  }

  fn expected_saved_user_id(session: &SavedSession) -> Result<String, JellyfinError> {
    match session.provider {
      MediaServerProvider::Jellyfin => {
        Uuid::parse_str(&session.user_id)
          .map(jellyfin_id)
          .map_err(|_| {
            JellyfinError::AuthFailed("Saved session user identity is invalid".to_string())
          })
      }
      MediaServerProvider::Emby => Ok(session.user_id.clone()),
    }
  }

  fn restored_user_name(
    session: &SavedSession,
    validated: &ValidatedSavedUser,
  ) -> Result<String, JellyfinError> {
    validated
      .name
      .as_ref()
      .filter(|name| !name.trim().is_empty())
      .cloned()
      .or_else(|| (!session.user_name.trim().is_empty()).then(|| session.user_name.clone()))
      .ok_or_else(|| Self::missing_openapi_field("Saved session validation", "User.Name"))
  }

  /// Disconnect from server.
  fn disconnect(&self) {
    let mut state = self.state.write();
    state.provider = MediaServerProvider::Jellyfin;
    state.remote_control_available = false;
    state.remote_control_warning = None;
    state.server_url = None;
    state.replace_access_token(None);
    state.user_id = None;
    state.user_name = None;
    state.server_name = None;
  }

  /// Restore a session from saved data.
  ///
  /// Validates the saved URL, token, and authenticated user identity before
  /// adopting any connection state.
  async fn restore_session(&self, session: &SavedSession) -> Result<(), JellyfinError> {
    let server_url = Self::normalize_server_url(&session.server_url)?;
    Self::validate_saved_session_fields(session)?;
    let expected_user_id = Self::expected_saved_user_id(session)?;
    let device_id = session
      .device_id
      .clone()
      .unwrap_or_else(|| self.device_id());
    let validated = self
      .validate_saved_token(session, &server_url, &device_id)
      .await?;
    if validated.id != expected_user_id {
      return Err(JellyfinError::AuthFailed(
        "Saved session user identity does not match authenticated user".to_string(),
      ));
    }
    let user_name = Self::restored_user_name(session, &validated)?;
    let server_name = match session.provider {
      MediaServerProvider::Jellyfin => Some(
        self
          .fetch_saved_jellyfin_server_info(&server_url, &device_id)
          .await?
          .server_name,
      ),
      MediaServerProvider::Emby => session.server_name.clone(),
    };

    let mut state = self.state.write();
    state.provider = session.provider;
    state.remote_control_available = false;
    state.remote_control_warning = None;
    state.server_url = Some(server_url);
    state.replace_access_token(Some(session.access_token.clone()));
    state.user_id = Some(validated.id);
    state.user_name = Some(user_name);
    state.server_name = server_name;
    state.device_id = device_id;
    Ok(())
  }

  /// Get current session data for persistence.
  fn get_saved_session(&self) -> Option<SavedSession> {
    let state = self.state.read();
    if let (Some(server_url), Some(access_token), Some(user_id), Some(user_name)) = (
      state.server_url.clone(),
      state.access_token.clone(),
      state.user_id.clone(),
      state.user_name.clone(),
    ) {
      Some(SavedSession {
        provider: state.provider,
        server_url,
        access_token,
        user_id,
        user_name,
        server_name: state.server_name.clone(),
        device_id: Some(state.device_id.clone()),
      })
    } else {
      None
    }
  }

  /// Check if connected.
  fn is_connected(&self) -> bool {
    let state = self.state.read();
    state.access_token.is_some()
  }

  /// Get current connection state.
  fn connection_state(&self) -> ConnectionState {
    let state = self.state.read();
    ConnectionState {
      provider: state.provider,
      capabilities: Self::provider_capabilities(&state),
      connected: state.access_token.is_some(),
      server_url: state.server_url.clone(),
      server_name: state.server_name.clone(),
      user_id: state.user_id.clone(),
      user_name: state.user_name.clone(),
    }
  }

  /// Get server URL or error if not connected.
  fn server_url(&self) -> Result<String, JellyfinError> {
    self
      .state
      .read()
      .server_url
      .clone()
      .ok_or(JellyfinError::NotConnected)
  }

  fn normalize_server_url(server_url: &str) -> Result<String, JellyfinError> {
    let server_url = server_url.trim().trim_end_matches('/').to_string();
    if !raw_url_path_is_safe(&server_url) {
      return Err(JellyfinError::InvalidUrl(
        "URL path contains an unsafe encoded segment".to_string(),
      ));
    }
    let parsed = reqwest::Url::parse(&server_url)
      .map_err(|err| JellyfinError::InvalidUrl(format!("URL could not be parsed: {err}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
      return Err(JellyfinError::InvalidUrl(
        "URL must start with http:// or https://".to_string(),
      ));
    }
    if parsed.host_str().is_none() {
      return Err(JellyfinError::InvalidUrl(
        "URL must include a hostname".to_string(),
      ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
      return Err(JellyfinError::InvalidUrl(
        "URL must not include embedded credentials".to_string(),
      ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
      return Err(JellyfinError::InvalidUrl(
        "URL must not include a query string or fragment".to_string(),
      ));
    }
    if !url_path_is_safe(&parsed) {
      return Err(JellyfinError::InvalidUrl(
        "URL path contains an unsafe encoded segment".to_string(),
      ));
    }

    Ok(server_url)
  }

  fn emby_api_base_candidates(server_url: &str) -> Result<Vec<String>, JellyfinError> {
    let server_url = Self::normalize_server_url(server_url)?;
    let mut candidates = vec![server_url.clone()];

    if !server_url.ends_with("/emby") {
      candidates.push(format!("{server_url}/emby"));
    }

    Ok(candidates)
  }

  fn provider_capabilities(state: &ClientState) -> ProviderCapabilities {
    match state.provider {
      MediaServerProvider::Jellyfin => ProviderCapabilities {
        quick_connect: true,
        intro_skipper: true,
        remote_control: true,
        remote_control_available: state.remote_control_available,
        remote_control_warning: state.remote_control_warning.clone(),
      },
      MediaServerProvider::Emby => ProviderCapabilities {
        quick_connect: false,
        intro_skipper: false,
        remote_control: state.remote_control_warning.is_none(),
        remote_control_available: state.remote_control_available,
        remote_control_warning: state.remote_control_warning.clone(),
      },
    }
  }

  pub fn supports_remote_control(&self) -> bool {
    let state = self.state.read();
    Self::provider_capabilities(&state).remote_control
  }

  /// Whether this provider supports the native media-segment skip feature.
  pub fn supports_intro_skipper(&self) -> bool {
    let state = self.state.read();
    Self::provider_capabilities(&state).intro_skipper
  }

  /// Active media server provider for the connected session.
  pub fn provider(&self) -> MediaServerProvider {
    self.state.read().provider
  }

  /// Get access token or error if not connected.
  fn access_token(&self) -> Result<String, JellyfinError> {
    self
      .state
      .read()
      .access_token
      .clone()
      .ok_or(JellyfinError::NotConnected)
  }

  /// Get user ID or error if not connected.
  fn user_id(&self) -> Result<String, JellyfinError> {
    self
      .state
      .read()
      .user_id
      .clone()
      .ok_or(JellyfinError::NotConnected)
  }

  fn authorization_header_name(&self) -> &'static str {
    match self.provider() {
      MediaServerProvider::Jellyfin => "Authorization",
      MediaServerProvider::Emby => "X-Emby-Authorization",
    }
  }

  /// Make an authenticated GET request.
  async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}{}", server_url, path);

    let response = self
      .authenticated_http
      .get(&url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    let status = response.status();
    Self::reject_authenticated_redirect(status)?;
    if !status.is_success() {
      let body = response.text().await.unwrap_or_default();
      return Err(JellyfinError::HttpError(format!(
        "GET {} failed: HTTP {} - {}",
        path, status, body
      )));
    }

    Ok(response.json().await?)
  }

  async fn get_with_query<T: serde::de::DeserializeOwned>(
    &self,
    path: &str,
    query: &[(&str, String)],
  ) -> Result<T, JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}{}", server_url, path);

    let response = self
      .authenticated_http
      .get(&url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .query(query)
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    let status = response.status();
    Self::reject_authenticated_redirect(status)?;
    if !status.is_success() {
      let body = response.text().await.unwrap_or_default();
      return Err(JellyfinError::HttpError(format!(
        "GET {} failed: HTTP {} - {}",
        path, status, body
      )));
    }

    Ok(response.json().await?)
  }

  async fn request_without_body<T: serde::de::DeserializeOwned>(
    &self,
    method: Method,
    path: &str,
  ) -> Result<T, JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}{}", server_url, path);

    let response = self
      .authenticated_http
      .request(method.clone(), &url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    let status = response.status();
    Self::reject_authenticated_redirect(status)?;
    if !status.is_success() {
      let body = response.text().await.unwrap_or_default();
      return Err(JellyfinError::HttpError(format!(
        "{} {} failed: HTTP {} - {}",
        method, path, status, body
      )));
    }

    Ok(response.json().await?)
  }

  /// Make an authenticated POST request.
  async fn post<T: serde::de::DeserializeOwned, B: serde::Serialize>(
    &self,
    path: &str,
    body: &B,
  ) -> Result<T, JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}{}", server_url, path);

    let response = self
      .authenticated_http
      .post(&url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(header::CONTENT_TYPE, "application/json")
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .json(body)
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    let status = response.status();
    Self::reject_authenticated_redirect(status)?;
    if !status.is_success() {
      let body = response.text().await.unwrap_or_default();
      return Err(JellyfinError::HttpError(format!(
        "POST {} failed: HTTP {} - {}",
        path, status, body
      )));
    }

    Ok(response.json().await?)
  }

  /// Make an authenticated POST request without expecting a response body.
  async fn post_empty<B: serde::Serialize + std::fmt::Debug>(
    &self,
    path: &str,
    body: &B,
  ) -> Result<(), JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}{}", server_url, path);

    log::debug!("POST {} with body: {:?}", path, body);

    let response = self
      .authenticated_http
      .post(&url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(header::CONTENT_TYPE, "application/json")
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .json(body)
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    let status = response.status();
    Self::reject_authenticated_redirect(status)?;
    if !status.is_success() {
      let body = response.text().await.unwrap_or_default();
      log::error!("POST {} failed with status {}: {}", path, status, body);
      return Err(JellyfinError::HttpError(format!(
        "HTTP {} - {}",
        status, body
      )));
    }

    Ok(())
  }

  /// Get media item by ID.
  async fn get_item(&self, item_id: &str) -> Result<MediaItem, JellyfinError> {
    let user_id = self.user_id()?;
    self
      .get(&format!("/Users/{}/Items/{}", user_id, item_id))
      .await
  }

  /// Get playback info for a media item.
  async fn get_playback_info(
    &self,
    item_id: &str,
    start_time_ticks: Option<i64>,
    audio_stream_index: Option<i32>,
    subtitle_stream_index: Option<i32>,
  ) -> Result<PlaybackInfoResponse, JellyfinError> {
    self
      .request_playback_info(
        item_id,
        start_time_ticks,
        audio_stream_index,
        subtitle_stream_index,
      )
      .await
  }

  /// Get a static media source for JellyPilot's local embedded transcoder.
  ///
  /// Direct-stream discovery is enabled so the provider can issue a valid
  /// source route. The actual source request forces `Static=true`, while
  /// provider-side transcoding and live-stream opening remain disabled.
  async fn get_embedded_playback_info(
    &self,
    item_id: &str,
    start_time_ticks: Option<i64>,
    audio_stream_index: Option<i32>,
  ) -> Result<PlaybackInfoResponse, JellyfinError> {
    self
      .request_playback_info(item_id, start_time_ticks, audio_stream_index, Some(-1))
      .await
  }

  async fn request_playback_info(
    &self,
    item_id: &str,
    start_time_ticks: Option<i64>,
    audio_stream_index: Option<i32>,
    subtitle_stream_index: Option<i32>,
  ) -> Result<PlaybackInfoResponse, JellyfinError> {
    let user_id = self.user_id()?;
    let path = format!("/Items/{}/PlaybackInfo", item_id);
    let capabilities = self.playback_capabilities();
    let transcode_enabled = capabilities.is_limited();
    let max_bitrate = capabilities.max_streaming_bitrate.unwrap_or(140_000_000);
    let device_profile =
      transcode_enabled.then(|| build_transcode_device_profile(&capabilities, max_bitrate));

    let request = PlaybackInfoRequest {
      user_id,
      device_id: self.device_id(),
      max_streaming_bitrate: Some(max_bitrate),
      start_time_ticks,
      audio_stream_index,
      subtitle_stream_index,
      enable_direct_play: true,
      enable_direct_stream: true,
      enable_transcoding: transcode_enabled,
      auto_open_live_stream: false,
      device_profile,
    };

    self.post(&path, &request).await
  }

  /// Build the authenticated static-source URL consumed only by the Rust proxy.
  fn build_static_stream_url(&self, item_id: &str, media_source: &MediaSource) -> Option<String> {
    let state = self.state.read();
    let server_url = state.server_url.as_ref()?;
    let token = state.access_token.as_ref()?;
    let container = media_source
      .container
      .as_deref()
      .filter(|value| {
        !value.is_empty()
          && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
      })
      .unwrap_or("mkv");
    let mut url = session_base_url(server_url)?;
    {
      let mut segments = url.path_segments_mut().ok()?;
      segments
        .pop_if_empty()
        .push("Videos")
        .push(item_id)
        .push(&format!("stream.{container}"));
    }
    // Direct-link reverse proxies, which 302 media requests to signed storage
    // URLs, key their signing on a user or device identifier; stock
    // Jellyfin/Emby ignores both parameters.
    let mut pairs = url.query_pairs_mut();
    pairs
      .append_pair("Static", "true")
      .append_pair("MediaSourceId", &media_source.id)
      .append_pair("deviceId", &state.device_id);
    if let Some(user_id) = state.user_id.as_deref() {
      pairs.append_pair("UserId", user_id);
    }
    pairs.append_pair(api_key_parameter(state.provider), token);
    drop(pairs);
    Some(url.into())
  }

  /// Fetch native intro/outro segments without collapsing repeated segment types.
  /// Endpoint failures propagate; the playback caller treats them as unavailable ranges.
  async fn get_intro_skipper_ranges(
    &self,
    item_id: &str,
  ) -> Result<Vec<IntroSkipRange>, JellyfinError> {
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let configuration = self.openapi_configuration(&server_url, Some(&token))?;
    let response = jellyfin_api::apis::media_segment_api::get_item_segments(
      &configuration,
      jellyfin_api::apis::media_segment_api::GetItemSegmentsParams {
        item_id: item_id.to_string(),
        include_segment_types: Some(vec![
          jellyfin_api::models::MediaSegmentType::Intro,
          jellyfin_api::models::MediaSegmentType::Outro,
        ]),
      },
    )
    .await
    .map_err(|err| Self::openapi_error("Media segments", err))?;

    Ok(parse_intro_skipper_ranges(response))
  }

  /// Build the stream URL for a media source (DirectPlay, DirectStream, or
  /// HLS Transcode when device playback limits are configured).
  /// Always uses HTTP streaming URL - even for "File" protocol sources,
  /// since the file path is on the server, not accessible locally.
  fn build_stream_url(&self, item_id: &str, media_source: &MediaSource) -> Option<String> {
    let (server_url, token, provider, transcode_allowed) = {
      let state = self.state.read();
      (
        state.server_url.as_ref()?.clone(),
        state.access_token.as_ref()?.clone(),
        state.provider,
        state.playback_capabilities.is_limited(),
      )
    };

    if transcode_allowed && media_source.supports_transcoding {
      if let Some(path_or_url) = media_source.transcoding_url.as_deref() {
        let mut url = session_scoped_url(&server_url, path_or_url)?;
        append_api_key_if_missing(&mut url, &token, provider);
        return Some(url.into());
      }
    }

    if !media_source.supports_direct_play && media_source.supports_direct_stream {
      if let Some(path_or_url) = media_source.direct_stream_url.as_deref() {
        let mut url = session_scoped_url(&server_url, path_or_url)?;
        // Older Emby responses omit this flag while still returning an authenticated
        // session-relative URL. Honor an explicit false, otherwise preserve the
        // established same-origin authenticated direct-stream behavior.
        if media_source.add_api_key_to_direct_stream_url != Some(false) {
          append_api_key_if_missing(&mut url, &token, provider);
        }
        return Some(url.into());
      }
    }

    self.build_static_stream_url(item_id, media_source)
  }

  /// Build external subtitle URL with correct format extension.
  ///
  /// Uses the subtitle's codec to determine the file extension (ass, ssa, srt, vtt).
  /// This prevents Jellyfin from attempting to transcode the subtitle, which can fail
  /// for formats like ASS/SSA when requesting as SRT.
  ///
  /// MPV natively supports all these formats, so we should always request the original.
  fn build_subtitle_url(
    &self,
    item_id: &str,
    media_source_id: &str,
    stream: &MediaStream,
  ) -> Option<String> {
    let state = self.state.read();
    let server_url = state.server_url.as_ref()?;
    let token = state.access_token.as_ref()?;

    // Normalize codec to lowercase for case-insensitive matching.
    // Jellyfin can report codecs in various cases (e.g., "PGSSUB", "ass", "subrip").
    let codec = stream.codec.as_deref().unwrap_or("").to_ascii_lowercase();

    // Map codec to file extension (prevents transcoding)
    let ext = match codec.as_str() {
      "ass" => "ass",
      "ssa" => "ssa",
      "subrip" | "srt" => "srt",
      "webvtt" | "vtt" => "vtt",
      // Bitmap subtitle formats
      "pgs" | "pgssub" | "hdmv_pgs_subtitle" => "sup",
      "dvdsub" | "dvd_subtitle" | "vobsub" => "sub",
      "dvbsub" | "dvb_subtitle" => "sub",
      // Other text formats
      "mov_text" => "srt", // MP4 timed text - request as SRT
      "ttml" => "ttml",
      _ => "srt", // fallback for unknown codecs
    };

    let mut url = session_base_url(server_url)?;
    {
      let mut segments = url.path_segments_mut().ok()?;
      segments
        .pop_if_empty()
        .push("Videos")
        .push(item_id)
        .push(media_source_id)
        .push("Subtitles")
        .push(&stream.index.to_string())
        .push(&format!("Stream.{ext}"));
    }
    url
      .query_pairs_mut()
      .append_pair(api_key_parameter(state.provider), token);
    Some(url.into())
  }

  /// Get WebSocket URL for session.
  fn websocket_url(&self) -> Result<String, JellyfinError> {
    let state = self.state.read();
    let server_url = state
      .server_url
      .as_ref()
      .ok_or(JellyfinError::NotConnected)?;
    let token = state
      .access_token
      .as_ref()
      .ok_or(JellyfinError::NotConnected)?;

    // Convert http(s) to ws(s)
    let ws_url = if server_url.starts_with("https://") {
      server_url.replace("https://", "wss://")
    } else {
      server_url.replace("http://", "ws://")
    };

    Ok(format!(
      "{}/socket?{}={}&deviceId={}",
      ws_url,
      api_key_parameter(state.provider),
      token,
      state.device_id
    ))
  }

  /// Report playback started.
  async fn report_playback_start(&self, info: &PlaybackStartInfo) -> Result<(), JellyfinError> {
    self.post_empty("/Sessions/Playing", info).await
  }

  /// Report playback progress.
  async fn report_playback_progress(
    &self,
    info: &PlaybackProgressInfo,
  ) -> Result<(), JellyfinError> {
    self.post_empty("/Sessions/Playing/Progress", info).await
  }

  /// Report playback stopped.
  async fn report_playback_stop(&self, info: &PlaybackStopInfo) -> Result<(), JellyfinError> {
    self.post_empty("/Sessions/Playing/Stopped", info).await?;
    self.library().invalidate_filter_catalog();
    Ok(())
  }

  /// Report session capabilities to Jellyfin via HTTP.
  ///
  /// This makes the client appear as a controllable cast target.
  async fn report_capabilities(&self) -> Result<(), JellyfinError> {
    self
      .report_capabilities_for(PlaybackEngineKind::ExternalMpv)
      .await
  }

  /// Report only the media and control surface supported by the selected engine.
  ///
  /// Lenient variant: a non-success response is logged but not treated as an
  /// error, preserving the historical session-start behavior.
  async fn report_capabilities_for(&self, engine: PlaybackEngineKind) -> Result<(), JellyfinError> {
    let response = self.post_capabilities(engine).await?;
    let status = response.status();
    log::info!("Capabilities POST response status: {status}");
    if !status.is_success() {
      let text = response.text().await.unwrap_or_default();
      log::error!("Capabilities POST failed: HTTP {} - {}", status, text);
    }

    Ok(())
  }

  /// Strict variant of `report_capabilities_for`: any non-success response
  /// is an error so callers can honestly treat capability registration as
  /// failed instead of appearing as a controllable target.
  async fn report_capabilities_for_checked(
    &self,
    engine: PlaybackEngineKind,
  ) -> Result<(), JellyfinError> {
    let status = self.post_capabilities(engine).await?.status();
    if status.is_success() {
      Ok(())
    } else {
      Err(JellyfinError::HttpError(format!(
        "Capabilities registration failed: HTTP {status}"
      )))
    }
  }

  async fn report_iced_capabilities_checked(&self) -> Result<(), JellyfinError> {
    let status = self
      .post_capabilities_payload(&["Video"], ICED_REMOTE_COMMANDS)
      .await?
      .status();
    if status.is_success() {
      Ok(())
    } else {
      Err(JellyfinError::HttpError(format!(
        "Capabilities registration failed: HTTP {status}"
      )))
    }
  }

  async fn post_capabilities(
    &self,
    engine: PlaybackEngineKind,
  ) -> Result<reqwest::Response, JellyfinError> {
    let (playable_media_types, supported_commands) = match engine {
      PlaybackEngineKind::EmbeddedWeb => (&["Video"][..], EMBEDDED_REMOTE_COMMANDS),
      PlaybackEngineKind::ExternalMpv => (&["Video", "Audio"][..], SUPPORTED_REMOTE_COMMANDS),
    };
    self
      .post_capabilities_payload(playable_media_types, supported_commands)
      .await
  }

  async fn post_capabilities_payload(
    &self,
    playable_media_types: &[&str],
    supported_commands: &[&str],
  ) -> Result<reqwest::Response, JellyfinError> {
    let capabilities = serde_json::json!({
      "PlayableMediaTypes": playable_media_types,
      "SupportedCommands": supported_commands,
      "SupportsMediaControl": true,
      "SupportsPersistentIdentifier": true,
    });

    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let url = format!("{}/Sessions/Capabilities/Full", server_url);

    let response = self
      .authenticated_http
      .post(&url)
      .header(header::USER_AGENT, self.request_user_agent())
      .header(reqwest::header::CONTENT_TYPE, "application/json")
      .header(
        self.authorization_header_name(),
        self.auth_header(Some(&token)),
      )
      .json(&capabilities)
      .send()
      .await
      .map_err(|error| Self::request_transport_error("Authenticated API request", error))?;

    Self::reject_authenticated_redirect(response.status())?;
    Ok(response)
  }

  /// Get the next episode in a series after the given episode.
  ///
  /// Uses the /Shows/{seriesId}/Episodes endpoint with StartItemId to get adjacent episodes.
  /// Returns None if there's no next episode or if the item is not an episode.
  async fn get_next_episode(
    &self,
    current_item: &MediaItem,
  ) -> Result<Option<MediaItem>, JellyfinError> {
    // Only works for episodes
    if current_item.item_type != "Episode" {
      log::debug!("get_next_episode: not an episode, skipping");
      return Ok(None);
    }

    let series_id = match &current_item.series_id {
      Some(id) => id,
      None => {
        log::debug!("get_next_episode: no series_id, skipping");
        return Ok(None);
      }
    };

    let user_id = self.user_id()?;

    // Get episodes starting from current, limit 2 (current + next)
    let path = format!(
      "/Shows/{}/Episodes?UserId={}&StartItemId={}&Limit=2&Fields=MediaSources,MediaStreams",
      series_id, user_id, current_item.id
    );

    let response: EpisodesResponse = self.get(&path).await?;

    // The response includes the current episode and the next one (if exists)
    // We want the second item (index 1) which is the next episode
    if response.items.len() >= 2 {
      let next_ep = response.items.into_iter().nth(1);
      if let Some(ref ep) = next_ep {
        log::info!(
          "Found next episode: {} - S{:02}E{:02} - {}",
          ep.series_name.as_deref().unwrap_or("Unknown"),
          ep.parent_index_number.unwrap_or(0),
          ep.index_number.unwrap_or(0),
          ep.name
        );
      }
      Ok(next_ep)
    } else {
      log::info!("No next episode available (end of series or season)");
      Ok(None)
    }
  }

  /// Get the previous episode in a series before the given episode.
  ///
  /// Uses the /Shows/{seriesId}/Episodes endpoint to find adjacent episodes.
  /// Returns None if there's no previous episode or if the item is not an episode.
  async fn get_previous_episode(
    &self,
    current_item: &MediaItem,
  ) -> Result<Option<MediaItem>, JellyfinError> {
    // Only works for episodes
    if current_item.item_type != "Episode" {
      log::debug!("get_previous_episode: not an episode, skipping");
      return Ok(None);
    }

    let series_id = match &current_item.series_id {
      Some(id) => id,
      None => {
        log::debug!("get_previous_episode: no series_id, skipping");
        return Ok(None);
      }
    };

    let user_id = self.user_id()?;

    // Get all episodes for the series to find the previous one
    // We need to fetch episodes and find the one before current
    let path = format!(
      "/Shows/{}/Episodes?UserId={}&Fields=MediaSources,MediaStreams",
      series_id, user_id
    );

    let response: EpisodesResponse = self.get(&path).await?;

    // Find the current episode index and return the previous one
    let mut prev_ep: Option<MediaItem> = None;
    for ep in response.items {
      if ep.id == current_item.id {
        // Found current, return the previous one (if any)
        if let Some(ref prev) = prev_ep {
          log::info!(
            "Found previous episode: {} - S{:02}E{:02} - {}",
            prev.series_name.as_deref().unwrap_or("Unknown"),
            prev.parent_index_number.unwrap_or(0),
            prev.index_number.unwrap_or(0),
            prev.name
          );
        }
        return Ok(prev_ep);
      }
      prev_ep = Some(ep);
    }

    log::info!("No previous episode available (start of series)");
    Ok(None)
  }

  /// Validate that our session appears in the Jellyfin session list.
  /// This checks if we're visible as a cast target.
  async fn validate_session(&self) -> Result<(), JellyfinError> {
    match self.provider() {
      MediaServerProvider::Jellyfin => self.validate_jellyfin_session().await,
      MediaServerProvider::Emby => self.validate_emby_session().await,
    }
  }

  async fn validate_jellyfin_session(&self) -> Result<(), JellyfinError> {
    let device_id = self.device_id();
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let configuration = self.openapi_configuration(&server_url, Some(&token))?;

    let sessions = jellyfin_api::apis::session_api::get_sessions(
      &configuration,
      jellyfin_api::apis::session_api::GetSessionsParams {
        controllable_by_user_id: None,
        device_id: None,
        active_within_seconds: None,
      },
    )
    .await
    .map_err(|err| Self::openapi_error("Session validation", err))?;

    // Look for our device in the session list
    for session in &sessions {
      if let Some(session_device_id) = session.device_id.as_ref().and_then(|id| id.as_ref()) {
        if session_device_id == &device_id {
          // Found our session! Check if it supports media control
          let supports_media_control = session.supports_media_control.unwrap_or(false);
          let supports_remote_control = session.supports_remote_control.unwrap_or(false);

          log::info!(
            "Found our session: DeviceId={}, SupportsMediaControl={}, SupportsRemoteControl={}",
            device_id,
            supports_media_control,
            supports_remote_control
          );

          log::debug!("Session details: {:?}", session);

          if supports_media_control {
            let mut state = self.state.write();
            state.remote_control_available = true;
            state.remote_control_warning = None;
            return Ok(());
          } else {
            let mut state = self.state.write();
            state.remote_control_available = false;
            state.remote_control_warning = Some(
              "Remote control is unavailable because the server did not grant media control."
                .to_string(),
            );
            return Err(JellyfinError::SessionNotFound);
          }
        }
      }
    }

    // Log all sessions for debugging
    log::warn!(
      "Our session not found in session list. Our DeviceId={}, Total sessions={}",
      device_id,
      sessions.len()
    );
    for (i, session) in sessions.iter().enumerate() {
      let sess_device_id = session
        .device_id
        .as_ref()
        .and_then(|id| id.as_deref())
        .unwrap_or("?");
      let sess_device_name = session
        .device_name
        .as_ref()
        .and_then(|name| name.as_deref())
        .unwrap_or("?");
      let sess_client = session
        .client
        .as_ref()
        .and_then(|client| client.as_deref())
        .unwrap_or("?");
      let supports_media = session.supports_media_control.unwrap_or(false);
      log::info!(
        "Session[{}]: DeviceId={}, DeviceName={}, Client={}, SupportsMediaControl={}",
        i,
        sess_device_id,
        sess_device_name,
        sess_client,
        supports_media
      );
    }
    {
      let mut state = self.state.write();
      state.remote_control_available = false;
      state.remote_control_warning = Some(
        "Remote control is unavailable because the session is not visible to the server."
          .to_string(),
      );
    }
    Err(JellyfinError::SessionNotFound)
  }

  async fn validate_emby_session(&self) -> Result<(), JellyfinError> {
    let device_id = self.device_id();
    let server_url = self.server_url()?;
    let token = self.access_token()?;
    let configuration = self.emby_openapi_configuration(&server_url, Some(&token))?;

    let sessions = emby_api::apis::sessions_service_api::get_sessions(
      &configuration,
      emby_api::apis::sessions_service_api::GetSessionsParams {
        controllable_by_user_id: None,
        device_id: None,
        id: None,
      },
    )
    .await
    .map_err(|err| Self::emby_openapi_error("Emby session validation", err))?;

    for session in &sessions {
      if let Some(session_device_id) = session.device_id.as_ref() {
        if session_device_id == &device_id {
          let supports_remote_control = session.supports_remote_control.unwrap_or(false);

          log::info!(
            "Found our Emby session: DeviceId={}, SupportsRemoteControl={}",
            device_id,
            supports_remote_control
          );

          log::debug!("Emby session details: {:?}", session);

          if supports_remote_control {
            let mut state = self.state.write();
            state.remote_control_available = true;
            state.remote_control_warning = None;
            return Ok(());
          } else {
            let mut state = self.state.write();
            state.remote_control_available = false;
            state.remote_control_warning = Some(
              "Remote control is unavailable because the server did not grant remote control."
                .to_string(),
            );
            return Err(JellyfinError::SessionNotFound);
          }
        }
      }
    }

    log::warn!(
      "Our Emby session not found in session list. Our DeviceId={}, Total sessions={}",
      device_id,
      sessions.len()
    );
    for (i, session) in sessions.iter().enumerate() {
      let sess_device_id = session.device_id.as_deref().unwrap_or("?");
      let sess_device_name = session.device_name.as_deref().unwrap_or("?");
      let sess_client = session.client.as_deref().unwrap_or("?");
      let supports_remote = session.supports_remote_control.unwrap_or(false);
      log::info!(
        "Emby Session[{}]: DeviceId={}, DeviceName={}, Client={}, SupportsRemoteControl={}",
        i,
        sess_device_id,
        sess_device_name,
        sess_client,
        supports_remote
      );
    }
    {
      let mut state = self.state.write();
      state.remote_control_available = false;
      state.remote_control_warning = Some(
        "Remote control is unavailable because the session is not visible to the server."
          .to_string(),
      );
    }
    Err(JellyfinError::SessionNotFound)
  }
}

impl<'a> JellyfinLogin<'a> {
  pub async fn authenticate(&self, creds: &Credentials) -> Result<AuthResponse, JellyfinError> {
    self.client.authenticate(creds).await
  }

  pub async fn quick_connect_start(
    &self,
    server_url: &str,
  ) -> Result<QuickConnectRequest, JellyfinError> {
    self.client.quick_connect_start(server_url).await
  }

  pub async fn quick_connect_check(
    &self,
    server_url: &str,
    secret: &str,
  ) -> Result<QuickConnectStatus, JellyfinError> {
    self.client.quick_connect_check(server_url, secret).await
  }

  pub async fn quick_connect_authenticate(
    &self,
    server_url: &str,
    secret: &str,
  ) -> Result<AuthResponse, JellyfinError> {
    self
      .client
      .quick_connect_authenticate(server_url, secret)
      .await
  }

  pub async fn restore_session(&self, session: &SavedSession) -> Result<(), JellyfinError> {
    self.client.restore_session(session).await
  }

  /// Adopt a session that a separate client already validated or
  /// authenticated. This is a non-networking state copy; callers must prove
  /// the session on a separate client before adopting it here.
  pub fn adopt_validated_session(&self, session: &SavedSession) {
    let mut state = self.client.state.write();
    state.provider = session.provider;
    state.remote_control_available = false;
    state.remote_control_warning = None;
    state.server_url = Some(session.server_url.clone());
    state.replace_access_token(Some(session.access_token.clone()));
    state.user_id = Some(session.user_id.clone());
    state.user_name = Some(session.user_name.clone());
    state.server_name = session.server_name.clone();
    if let Some(saved_device_id) = &session.device_id {
      state.device_id = saved_device_id.clone();
    }
  }

  pub fn disconnect(&self) {
    self.client.disconnect();
  }

  pub fn get_saved_session(&self) -> Option<SavedSession> {
    self.client.get_saved_session()
  }

  pub fn is_connected(&self) -> bool {
    self.client.is_connected()
  }

  pub fn connection_state(&self) -> ConnectionState {
    self.client.connection_state()
  }
}

impl<'a> JellyfinPlayback<'a> {
  pub fn device_id(&self) -> String {
    self.client.device_id()
  }

  pub async fn get_item(&self, item_id: &str) -> Result<MediaItem, JellyfinError> {
    self.client.get_item(item_id).await
  }

  pub async fn get_playback_info(
    &self,
    item_id: &str,
    start_time_ticks: Option<i64>,
    audio_stream_index: Option<i32>,
    subtitle_stream_index: Option<i32>,
  ) -> Result<PlaybackInfoResponse, JellyfinError> {
    self
      .client
      .get_playback_info(
        item_id,
        start_time_ticks,
        audio_stream_index,
        subtitle_stream_index,
      )
      .await
  }

  pub async fn get_embedded_playback_info(
    &self,
    item_id: &str,
    start_time_ticks: Option<i64>,
    audio_stream_index: Option<i32>,
  ) -> Result<PlaybackInfoResponse, JellyfinError> {
    self
      .client
      .get_embedded_playback_info(item_id, start_time_ticks, audio_stream_index)
      .await
  }

  pub async fn get_intro_skipper_ranges(
    &self,
    item_id: &str,
  ) -> Result<Vec<IntroSkipRange>, JellyfinError> {
    self.client.get_intro_skipper_ranges(item_id).await
  }

  pub fn build_stream_url(&self, item_id: &str, media_source: &MediaSource) -> Option<String> {
    self.client.build_stream_url(item_id, media_source)
  }

  pub fn build_static_stream_url(
    &self,
    item_id: &str,
    media_source: &MediaSource,
  ) -> Option<String> {
    self.client.build_static_stream_url(item_id, media_source)
  }

  pub fn build_subtitle_url(
    &self,
    item_id: &str,
    media_source_id: &str,
    stream: &MediaStream,
  ) -> Option<String> {
    self
      .client
      .build_subtitle_url(item_id, media_source_id, stream)
  }

  pub fn websocket_url(&self) -> Result<String, JellyfinError> {
    self.client.websocket_url()
  }

  pub fn websocket_user_agent(&self) -> String {
    self.client.request_user_agent()
  }

  pub async fn report_playback_start(&self, info: &PlaybackStartInfo) -> Result<(), JellyfinError> {
    self.client.report_playback_start(info).await
  }

  pub async fn report_playback_progress(
    &self,
    info: &PlaybackProgressInfo,
  ) -> Result<(), JellyfinError> {
    self.client.report_playback_progress(info).await
  }

  pub async fn report_playback_stop(&self, info: &PlaybackStopInfo) -> Result<(), JellyfinError> {
    self.client.report_playback_stop(info).await
  }

  pub async fn report_capabilities(&self) -> Result<(), JellyfinError> {
    self.client.report_capabilities().await
  }

  pub async fn report_capabilities_for(
    &self,
    engine: PlaybackEngineKind,
  ) -> Result<(), JellyfinError> {
    match engine {
      PlaybackEngineKind::EmbeddedWeb => self.client.report_capabilities_for(engine).await,
      PlaybackEngineKind::ExternalMpv => self.report_capabilities().await,
    }
  }
  /// Strict capability registration: non-success responses are errors so the
  /// caller can mark remote control unavailable instead of claiming it.
  pub async fn report_capabilities_for_checked(
    &self,
    engine: PlaybackEngineKind,
  ) -> Result<(), JellyfinError> {
    self.client.report_capabilities_for_checked(engine).await
  }

  /// Register the iced shell's video-only, window-independent command surface.
  ///
  /// # Errors
  ///
  /// Returns an error when the request fails or the server rejects registration.
  pub async fn report_iced_capabilities_checked(&self) -> Result<(), JellyfinError> {
    self.client.report_iced_capabilities_checked().await
  }

  pub async fn get_next_episode(
    &self,
    current_item: &MediaItem,
  ) -> Result<Option<MediaItem>, JellyfinError> {
    self.client.get_next_episode(current_item).await
  }

  pub async fn get_previous_episode(
    &self,
    current_item: &MediaItem,
  ) -> Result<Option<MediaItem>, JellyfinError> {
    self.client.get_previous_episode(current_item).await
  }

  pub async fn validate_session(&self) -> Result<(), JellyfinError> {
    self.client.validate_session().await
  }
}

impl<'a> JellyfinLibrary<'a> {
  pub async fn video_home(&self) -> Result<VideoHome, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_video_home().await;
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    let (continue_watching, next_up) = tokio::try_join!(
      continue_watching_items(&configuration, &server_url, &user_id),
      next_up_items(&configuration, &server_url, &user_id),
    )?;

    Ok(VideoHome {
      continue_watching,
      next_up,
    })
  }

  pub async fn library_shortcuts(&self) -> Result<Vec<VideoLibraryShortcut>, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_library_shortcuts().await;
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    video_library_shortcuts(&configuration, &server_url, &user_id).await
  }

  pub async fn library_latest(
    &self,
    library_id: String,
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_library_latest(library_id).await;
    }

    let library_id = library_id.trim().to_string();
    if library_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Library id is required for latest media".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    latest_video_items(&configuration, &server_url, &user_id, library_id).await
  }

  pub async fn item_shortcut(
    &self,
    item_id: String,
  ) -> Result<Option<VideoLibraryShortcut>, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_item_shortcut(item_id).await;
    }

    let item_id = item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for library lookup".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    let ancestors = jellyfin_api::apis::library_api::get_ancestors(
      &configuration,
      jellyfin_api::apis::library_api::GetAncestorsParams {
        item_id,
        user_id: Some(user_id),
      },
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Library item shortcut", err))?;

    Ok(
      ancestors
        .into_iter()
        .filter_map(|item| map_video_library_shortcut(&server_url, item))
        .next(),
    )
  }

  pub async fn browse_video(
    &self,
    request: VideoLibraryPageRequest,
  ) -> Result<VideoLibraryPage, JellyfinError> {
    if !request.filters.is_empty() {
      return library_filters::browse(self.client, request).await;
    }
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_browse_video(request).await;
    }

    if request.library_id.trim().is_empty() {
      return Err(JellyfinError::HttpError(
        "Library id is required for video browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let (include_item_types, media_types) = match request.collection_type {
      VideoLibraryKind::Movies => (
        vec![jellyfin_api::models::BaseItemKind::Movie],
        Some(vec![jellyfin_api::models::MediaType::Video]),
      ),
      VideoLibraryKind::TvShows => (vec![jellyfin_api::models::BaseItemKind::Series], None),
      VideoLibraryKind::Mixed => (
        vec![
          jellyfin_api::models::BaseItemKind::Movie,
          jellyfin_api::models::BaseItemKind::Series,
        ],
        None,
      ),
      VideoLibraryKind::BoxSets => (vec![jellyfin_api::models::BaseItemKind::BoxSet], None),
    };

    let response = jellyfin_api::apis::library_api::get_items(
      &configuration,
      video_browse_items_params(VideoBrowseItemsQuery {
        user_id,
        parent_id: Some(request.library_id.clone()),
        start_index,
        limit,
        include_item_types,
        media_types,
        sort: request.sort,
        sort_direction: request.sort_direction,
        played_filter: request.played_filter,
        favorites_only: request.favorites_only,
      }),
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Video library browse", err))?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let returned_count = i32::try_from(items.len()).unwrap_or(i32::MAX);

    Ok(VideoLibraryPage {
      library_id: request.library_id,
      collection_type: request.collection_type,
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  /// Loads a root-level page of Movie, Series, and Episode Favorites.
  pub async fn favorites(
    &self,
    request: FavoritesPageRequest,
  ) -> Result<FavoritesPage, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_favorites(request).await;
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let response = jellyfin_api::apis::library_api::get_items(
      &configuration,
      video_favorites_items_params(user_id, start_index, limit),
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Video favorites", err))?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let returned_count = response
      .items
      .as_ref()
      .map_or(0, |items| i32::try_from(items.len()).unwrap_or(i32::MAX));
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect();

    Ok(FavoritesPage {
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  /// Loads completed/marked-played and unplayed resumable Movie/Episode records.
  ///
  /// Each disjoint server stream is fetched through the requested page end and
  /// merged by DatePlayed. Missing dates sort last; equal dates prefer played
  /// items while retaining each server stream's order. This is not an event log.
  pub async fn history(
    &self,
    request: WatchHistoryPageRequest,
  ) -> Result<WatchHistoryPage, JellyfinError> {
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let end = start_index
      .checked_add(limit)
      .ok_or_else(|| JellyfinError::HttpError("Watch history page offset overflow".to_owned()))?;
    let (played_items, played_total) = self.history_prefix(end, true).await?;
    let (resumable_items, resumable_total) = self.history_prefix(end, false).await?;
    let total_record_count = played_total.checked_add(resumable_total).ok_or_else(|| {
      JellyfinError::HttpError("Watch history total record count overflow".to_owned())
    })?;
    let dated = |item: VideoLibraryItem| {
      let date = item
        .last_played_date
        .as_deref()
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok());
      (date, item)
    };
    let mut played = played_items.into_iter().map(dated).peekable();
    let mut resumable = resumable_items.into_iter().map(dated).peekable();
    let merged = std::iter::from_fn(|| {
      let take_played = match (played.peek(), resumable.peek()) {
        (Some(left), Some(right)) => left.0 >= right.0,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => return None,
      };
      if take_played {
        played.next()
      } else {
        resumable.next()
      }
      .map(|(_, item)| item)
    });
    let items = merged
      .skip(start_index as usize)
      .take(limit as usize)
      .collect();
    Ok(WatchHistoryPage {
      start_index,
      limit,
      total_record_count,
      has_more: end < total_record_count,
      items,
    })
  }

  async fn history_prefix(
    &self,
    end: i32,
    played: bool,
  ) -> Result<(Vec<VideoLibraryItem>, i32), JellyfinError> {
    let mut items = Vec::new();
    let mut start_index = 0;
    let mut total = None;
    loop {
      let page = self
        .history_stream_page(
          WatchHistoryPageRequest {
            start_index,
            limit: (end - start_index).min(100),
          },
          played,
        )
        .await?;
      if total.is_some_and(|total| total != page.total_record_count) {
        return Err(JellyfinError::HttpError(
          "Watch history changed while paging".to_owned(),
        ));
      }
      total = Some(page.total_record_count);
      let returned = i32::try_from(page.items.len())
        .map_err(|_| JellyfinError::HttpError("Watch history page size overflow".to_owned()))?;
      start_index = start_index
        .checked_add(returned)
        .ok_or_else(|| JellyfinError::HttpError("Watch history page offset overflow".to_owned()))?;
      items.extend(page.items);
      if start_index >= end || start_index >= page.total_record_count {
        return Ok((items, page.total_record_count));
      }
      if returned == 0 {
        return Err(JellyfinError::HttpError(
          "Watch history returned an incomplete prefix".to_owned(),
        ));
      }
    }
  }

  async fn history_stream_page(
    &self,
    request: WatchHistoryPageRequest,
    played: bool,
  ) -> Result<WatchHistoryPage, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_history_stream_page(request, played).await;
    }
    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let mut params = video_root_items_params(user_id, start_index, limit, false);
    params.include_item_types = Some(vec![
      jellyfin_api::models::BaseItemKind::Movie,
      jellyfin_api::models::BaseItemKind::Episode,
    ]);
    params.is_played = Some(played);
    params.filters = (!played).then(|| vec![jellyfin_api::models::ItemFilter::IsResumable]);
    params.sort_by = Some(vec![jellyfin_api::models::ItemSortBy::DatePlayed]);
    params.sort_order = Some(vec![jellyfin_api::models::SortOrder::Descending]);
    let response = jellyfin_api::apis::library_api::get_items(&configuration, params)
      .await
      .map_err(|err| JellyfinClient::openapi_error("Watch history", err))?;
    let total_record_count = response
      .total_record_count
      .filter(|&total| total >= 0)
      .ok_or_else(|| {
        JellyfinError::HttpError(
          "Watch history response omitted a valid total record count".to_owned(),
        )
      })?;
    let returned_count = response
      .items
      .as_ref()
      .map_or(0, |items| i32::try_from(items.len()).unwrap_or(i32::MAX));
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .map(|item| {
        map_video_library_item(&server_url, item).ok_or_else(|| {
          JellyfinError::HttpError(
            "Watch history response contained an item without an id or type".to_owned(),
          )
        })
      })
      .collect::<Result<Vec<_>, _>>()?;
    Ok(WatchHistoryPage {
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  /// Resolves the existing video items for a batch of IDs.
  ///
  /// A successful response may omit missing or inaccessible IDs. Transport and
  /// HTTP failures fail the entire batch so callers do not mistake them for
  /// confirmed unavailable items.
  pub async fn video_items_by_ids(
    &self,
    item_ids: Vec<String>,
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    let item_ids = normalized_item_ids(item_ids);
    if item_ids.is_empty() {
      return Ok(Vec::new());
    }
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_video_items_by_ids(&item_ids).await;
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let mut items = Vec::new();

    for chunk in item_ids.chunks(MAX_VIDEO_ITEM_BATCH_SIZE) {
      let ids = chunk
        .iter()
        .map(|item_id| {
          Uuid::parse_str(item_id)
            .map_err(|_| JellyfinError::HttpError(format!("Invalid Jellyfin item id: {item_id}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
      let response = jellyfin_api::apis::library_api::get_items(
        &configuration,
        video_items_by_ids_params(user_id.clone(), ids),
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Video items by id", err))?;
      items.extend(
        response
          .items
          .unwrap_or_default()
          .into_iter()
          .filter_map(|item| map_video_library_item(&server_url, item)),
      );
    }

    Ok(items)
  }

  pub async fn search_video(
    &self,
    request: VideoSearchRequest,
  ) -> Result<VideoSearchPage, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_search_video(request).await;
    }

    let query = request.query.trim().to_string();
    if query.is_empty() {
      return Err(JellyfinError::HttpError(
        "Search text is required for video search".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);

    let response = jellyfin_api::apis::library_api::get_items(
      &configuration,
      video_search_items_params(VideoSearchItemsQuery {
        user_id,
        query: query.clone(),
        start_index,
        limit,
      }),
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Video library search", err))?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let returned_count = i32::try_from(items.len()).unwrap_or(i32::MAX);

    Ok(VideoSearchPage {
      query,
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  pub async fn item_detail(&self, item_id: String) -> Result<VideoItemDetail, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_item_detail(item_id).await;
    }

    if item_id.trim().is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for video details".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let item: jellyfin_api::models::BaseItemDto = self
      .client
      .get(&format!(
        "/Items/{item_id}?userId={user_id}&fields=Overview,Genres,PrimaryImageAspectRatio,People,MediaSources,MediaStreams&enableImages=true&imageTypeLimit=1&enableImageTypes=Primary,Logo,Backdrop"
      ))
      .await?;
    let item_tmdb_id = tmdb_id_of(&item);
    let original_language = self
      .resolve_original_language(
        item.original_language.clone().flatten(),
        item.r#type,
        item_tmdb_id,
        item.series_id.flatten().map(jellyfin_id),
      )
      .await;

    let received_type = item
      .r#type
      .map(|kind| kind.to_string())
      .unwrap_or_else(|| "missing".to_string());
    let mut detail = map_video_item_detail(&server_url, item).ok_or_else(|| {
      JellyfinError::HttpError(format!(
        "Only Movie and Episode details are supported by the Library Browser (received Type: {received_type})"
      ))
    })?;
    detail.original_language = original_language;
    Ok(detail)
  }

  /// Fetch a series DTO for fields episodes do not carry (original language,
  /// provider ids).
  async fn series_item(
    &self,
    series_id: &str,
  ) -> Result<jellyfin_api::models::BaseItemDto, JellyfinError> {
    let user_id = self.client.user_id()?;
    self
      .client
      .get(&format!("/Items/{series_id}?userId={user_id}"))
      .await
  }

  /// Resolve an item's original language: server DTO value first, then the parent
  /// series for episodes, then a TMDb lookup via provider ids (released Jellyfin
  /// servers leave the DTO field empty).
  async fn resolve_original_language(
    &self,
    server_language: Option<String>,
    item_kind: Option<jellyfin_api::models::BaseItemKind>,
    item_tmdb_id: Option<String>,
    series_id: Option<String>,
  ) -> Option<String> {
    if server_language.is_some() {
      return server_language;
    }
    let kind = tmdb_kind_for(item_kind);
    // An episode's own TMDb id addresses the episode, not the series whose
    // original language applies; only the parent series id is usable.
    let mut tmdb_id = if matches!(item_kind, Some(jellyfin_api::models::BaseItemKind::Episode)) {
      None
    } else {
      item_tmdb_id
    };
    if let Some(series_id) = series_id {
      match self.series_item(&series_id).await {
        Ok(series) => {
          if let Some(language) = series.original_language.clone().flatten() {
            return Some(language);
          }
          if matches!(item_kind, Some(jellyfin_api::models::BaseItemKind::Episode)) {
            tmdb_id = tmdb_id_of(&series);
          }
        }
        Err(error) => log::warn!("series original language lookup failed: {error}"),
      }
    }
    match (kind, tmdb_id) {
      (Some(kind), Some(tmdb_id)) => self.client.tmdb_original_language(kind, &tmdb_id).await,
      _ => None,
    }
  }

  pub async fn item_streams(&self, item_id: String) -> Result<VideoItemStreams, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_item_streams(item_id).await;
    }

    let item_id = item_id.trim();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for video stream details".to_string(),
      ));
    }

    let user_id = self.client.user_id()?;
    let item: jellyfin_api::models::BaseItemDto = self
      .client
      .get(&format!(
        "/Items/{item_id}?userId={user_id}&fields=MediaStreams"
      ))
      .await?;
    let (audio_streams, subtitle_streams) =
      map_video_playback_streams(item.media_streams.flatten().unwrap_or_default());

    Ok(VideoItemStreams {
      audio_streams,
      subtitle_streams,
    })
  }

  pub async fn playback_audio_context(
    &self,
    item_id: &str,
  ) -> Result<PlaybackAudioContext, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_playback_audio_context(item_id).await;
    }
    if item_id.trim().is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for playback audio context".to_string(),
      ));
    }
    let user_id = self.client.user_id()?;
    let item: jellyfin_api::models::BaseItemDto = self
      .client
      .get(&format!(
        "/Items/{item_id}?userId={user_id}&fields=MediaStreams"
      ))
      .await?;
    let item_tmdb_id = tmdb_id_of(&item);
    let original_language = self
      .resolve_original_language(
        item.original_language.flatten(),
        item.r#type,
        item_tmdb_id,
        item.series_id.flatten().map(jellyfin_id),
      )
      .await;
    let (audio_streams, _) =
      map_video_playback_streams(item.media_streams.flatten().unwrap_or_default());
    Ok(PlaybackAudioContext {
      original_language,
      audio_streams,
    })
  }

  /// Emby playback audio context: Emby exposes no original-language field, so the
  /// value comes from TMDb via provider ids; streams come from the item itself.
  async fn emby_playback_audio_context(
    &self,
    item_id: &str,
  ) -> Result<PlaybackAudioContext, JellyfinError> {
    if item_id.trim().is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for playback audio context".to_string(),
      ));
    }
    let user_id = self.client.user_id()?;
    let item = self
      .client
      .get_with_query::<emby_api::models::BaseItemDto>(
        &format!("/Users/{user_id}/Items/{item_id}"),
        &emby_streams_query(),
      )
      .await?;
    let original_language = self.emby_resolve_original_language(&item).await;
    let (audio_streams, _) =
      map_emby_video_playback_streams(item.media_streams.unwrap_or_default());
    Ok(PlaybackAudioContext {
      original_language,
      audio_streams,
    })
  }

  /// Resolve an Emby item's original language via TMDb provider ids; episodes use
  /// the parent series id because original language is series-level.
  async fn emby_resolve_original_language(
    &self,
    item: &emby_api::models::BaseItemDto,
  ) -> Option<String> {
    let item_type = item.r#type.as_deref()?;
    let kind = match item_type {
      "Movie" => TmdbMediaKind::Movie,
      "Episode" | "Series" => TmdbMediaKind::Series,
      _ => return None,
    };
    let mut tmdb_id = if item_type == "Episode" {
      None
    } else {
      item.provider_ids.as_ref()?.get("Tmdb").cloned()
    };
    if item_type == "Episode" {
      if let Some(series_id) = item.series_id.as_deref() {
        let user_id = self.client.user_id().ok()?;
        match self
          .client
          .get_with_query::<emby_api::models::BaseItemDto>(
            &format!("/Users/{user_id}/Items/{series_id}"),
            &emby_streams_query(),
          )
          .await
        {
          Ok(series) => {
            tmdb_id = series.provider_ids.as_ref()?.get("Tmdb").cloned();
          }
          Err(error) => log::warn!("Emby series original language lookup failed: {error}"),
        }
      }
    }
    let tmdb_id = tmdb_id?;
    self.client.tmdb_original_language(kind, &tmdb_id).await
  }

  pub async fn show_detail(&self, series_id: String) -> Result<VideoShowDetail, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_show_detail(series_id).await;
    }

    let series_id = series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for show details".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    let show_item_path = format!(
      "/Items/{series_id}?userId={user_id}&fields=Overview,Genres,PrimaryImageAspectRatio,People&enableImages=true&imageTypeLimit=1&enableImageTypes=Primary,Logo,Backdrop"
    );
    let show_item_fut = self
      .client
      .get::<jellyfin_api::models::BaseItemDto>(&show_item_path);
    let seasons_fut = jellyfin_api::apis::show_api::get_seasons(
      &configuration,
      jellyfin_api::apis::show_api::GetSeasonsParams {
        series_id: series_id.clone(),
        user_id: Some(user_id.clone()),
        fields: Some(video_home_fields()),
        is_special_season: None,
        is_missing: Some(false),
        adjacent_to: None,
        enable_images: Some(true),
        image_type_limit: Some(1),
        enable_image_types: Some(vec![jellyfin_api::models::ImageType::Primary]),
        enable_user_data: Some(true),
      },
    );
    let next_up_fut = jellyfin_api::apis::show_api::get_next_up(
      &configuration,
      jellyfin_api::apis::show_api::GetNextUpParams {
        user_id: Some(user_id),
        start_index: Some(0),
        limit: Some(1),
        fields: Some(video_home_fields()),
        series_id: Some(series_id),
        parent_id: None,
        enable_images: Some(true),
        image_type_limit: Some(1),
        enable_image_types: Some(vec![
          jellyfin_api::models::ImageType::Primary,
          jellyfin_api::models::ImageType::Logo,
        ]),
        enable_user_data: Some(true),
        next_up_date_cutoff: None,
        enable_total_record_count: Some(false),
        enable_resumable: Some(true),
        enable_rewatching: Some(false),
      },
    );

    let (show_item_result, seasons_result, next_up_result) =
      tokio::join!(show_item_fut, seasons_fut, next_up_fut);

    let show_item = show_item_result?;
    let show_tmdb_id = tmdb_id_of(&show_item);
    let show_kind = show_item.r#type;
    let show_language = show_item.original_language.clone().flatten();
    let received_type = show_kind
      .map(|kind| kind.to_string())
      .unwrap_or_else(|| "missing".to_string());
    let mut detail = map_video_show_detail(&server_url, show_item).ok_or_else(|| {
      JellyfinError::HttpError(format!(
        "Only Series details are supported by the Show Library Browser (received Type: {received_type})"
      ))
    })?;
    detail.original_language = self
      .resolve_original_language(show_language, show_kind, show_tmdb_id, None)
      .await;

    detail.seasons = seasons_result
      .map_err(|err| JellyfinClient::openapi_error("Video show seasons", err))?
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_season(&server_url, item))
      .collect();

    detail.next_episode = next_up_result
      .map_err(|err| JellyfinClient::openapi_error("Video show next episode", err))?
      .items
      .unwrap_or_default()
      .into_iter()
      .find_map(|item| map_video_library_item(&server_url, item));

    detail.can_play = detail.next_episode.is_some();

    Ok(detail)
  }

  pub async fn season_episodes(
    &self,
    request: VideoSeasonEpisodesRequest,
  ) -> Result<VideoSeasonEpisodes, JellyfinError> {
    let mut start_index = 0;
    let mut episodes = Vec::new();

    loop {
      let remaining = MAX_COMPAT_SEASON_EPISODES.saturating_sub(start_index);
      if remaining == 0 {
        return Err(JellyfinError::HttpError(
          "Season episode listing exceeds the compatibility limit; use paged episode browsing"
            .to_string(),
        ));
      }
      let page = self
        .season_episodes_page(VideoSeasonEpisodesPageRequest {
          series_id: request.series_id.clone(),
          season_id: request.season_id.clone(),
          season_number: request.season_number,
          start_index,
          limit: remaining.min(MAX_SEASON_EPISODE_PAGE_SIZE),
        })
        .await?;
      let next_start_index = page.next_start_index;
      episodes.extend(page.episodes);
      if !page.has_more || next_start_index <= start_index {
        return Ok(VideoSeasonEpisodes {
          series_id: page.series_id,
          season_id: page.season_id,
          season_number: page.season_number,
          episodes,
        });
      }
      if next_start_index >= MAX_COMPAT_SEASON_EPISODES {
        return Err(JellyfinError::HttpError(
          "Season episode listing exceeds the compatibility limit; use paged episode browsing"
            .to_string(),
        ));
      }
      start_index = next_start_index;
    }
  }

  pub async fn season_episodes_page(
    &self,
    request: VideoSeasonEpisodesPageRequest,
  ) -> Result<VideoSeasonEpisodesPage, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_season_episodes_page(request).await;
    }

    let series_id = request.series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for episode browsing".to_string(),
      ));
    }
    let season_id = request.season_id.and_then(|id| {
      let trimmed = id.trim().to_string();
      (!trimmed.is_empty()).then_some(trimmed)
    });
    if season_id.is_none() && request.season_number.is_none() {
      return Err(JellyfinError::HttpError(
        "Season id or number is required for episode browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, MAX_SEASON_EPISODE_PAGE_SIZE);

    let response = jellyfin_api::apis::show_api::get_episodes(
      &configuration,
      jellyfin_api::apis::show_api::GetEpisodesParams {
        series_id: series_id.clone(),
        user_id: Some(user_id),
        fields: Some(video_home_fields()),
        season: request.season_number,
        season_id: season_id.clone(),
        is_missing: Some(false),
        adjacent_to: None,
        start_item_id: None,
        start_index: Some(start_index),
        limit: Some(limit),
        enable_images: Some(true),
        image_type_limit: Some(1),
        enable_image_types: Some(vec![
          jellyfin_api::models::ImageType::Primary,
          jellyfin_api::models::ImageType::Logo,
        ]),
        enable_user_data: Some(true),
        sort_by: Some("ParentIndexNumber,IndexNumber".to_string()),
      },
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Video season episodes", err))?;
    let reported_total_record_count = response.total_record_count.map(|total| total.max(0));
    let mut response_items = response.items.unwrap_or_default();
    response_items.truncate(limit as usize);
    let returned_count = i32::try_from(response_items.len()).unwrap_or(i32::MAX);
    let episodes = response_items
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let next_start_index = start_index.saturating_add(returned_count);
    let total_record_count =
      reported_total_record_count.map_or(next_start_index, |total| total.max(next_start_index));
    let has_more = bounded_page_has_more(
      reported_total_record_count,
      next_start_index,
      returned_count,
      limit,
    );

    Ok(VideoSeasonEpisodesPage {
      series_id,
      season_id,
      season_number: request.season_number,
      start_index,
      limit,
      total_record_count,
      next_start_index,
      has_more,
      episodes,
    })
  }

  /// Loads a bounded page of direct member items belonging to a Collection (`BoxSet`),
  /// preserving the collection's server-configured display order.
  pub async fn collection_items_page(
    &self,
    request: VideoCollectionItemsPageRequest,
  ) -> Result<VideoCollectionItemsPage, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_collection_items_page(request).await;
    }

    let collection_id = request.collection_id.trim().to_string();
    if collection_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Collection id is required for collection browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, MAX_COLLECTION_ITEMS_PAGE_SIZE);

    let response = jellyfin_api::apis::library_api::get_items(
      &configuration,
      video_collection_items_params(user_id, collection_id.clone(), start_index, limit),
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Video collection items", err))?;

    let reported_total_record_count = response.total_record_count.map(|total| total.max(0));
    let mut response_items = response.items.unwrap_or_default();
    response_items.truncate(limit as usize);
    let returned_count = i32::try_from(response_items.len()).unwrap_or(i32::MAX);
    let items = response_items
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let next_start_index = start_index.saturating_add(returned_count);
    let total_record_count =
      reported_total_record_count.map_or(next_start_index, |total| total.max(next_start_index));
    let has_more = bounded_page_has_more(
      reported_total_record_count,
      next_start_index,
      returned_count,
      limit,
    );

    Ok(VideoCollectionItemsPage {
      collection_id,
      start_index,
      next_start_index,
      limit,
      total_record_count,
      has_more,
      items,
    })
  }

  pub async fn similar_video(
    &self,
    item_id: String,
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    let item_id = item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for similar video".to_string(),
      ));
    }

    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_similar_video(item_id).await;
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    let response = jellyfin_api::apis::library_api::get_similar_items(
      &configuration,
      jellyfin_api::apis::library_api::GetSimilarItemsParams {
        item_id: item_id.clone(),
        exclude_artist_ids: None,
        user_id: Some(user_id),
        limit: Some(12),
        fields: Some(video_home_fields()),
      },
    )
    .await
    .map_err(|err| JellyfinClient::openapi_error("Similar video items", err))?;

    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_library_item(&server_url, item))
      .collect::<Vec<_>>();

    Ok(filter_similar_video_items(items, &item_id))
  }

  /// The provider's actual Next Up item, including episode identity and resume data.
  /// An empty response remains empty; no client-side episode fallback is applied.
  pub async fn next_episode_item(
    &self,
    series_id: String,
  ) -> Result<Option<VideoLibraryItem>, JellyfinError> {
    let series_id = series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for show playback".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    if self.client.provider() == MediaServerProvider::Emby {
      let user_id = self.client.user_id()?;
      return Ok(
        emby_next_up_items(self.client, &server_url, &user_id, Some(&series_id), 1)
          .await?
          .into_iter()
          .next(),
      );
    }
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    Ok(
      jellyfin_api::apis::show_api::get_next_up(
        &configuration,
        jellyfin_api::apis::show_api::GetNextUpParams {
          user_id: Some(user_id),
          start_index: Some(0),
          limit: Some(1),
          fields: Some(video_home_fields()),
          series_id: Some(series_id),
          parent_id: None,
          enable_images: Some(true),
          image_type_limit: Some(1),
          enable_image_types: Some(vec![jellyfin_api::models::ImageType::Primary]),
          enable_user_data: Some(true),
          next_up_date_cutoff: None,
          enable_total_record_count: Some(false),
          enable_resumable: Some(true),
          enable_rewatching: Some(false),
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Video show playback target", err))?
      .items
      .unwrap_or_default()
      .into_iter()
      .find_map(|item| map_video_library_item(&server_url, item)),
    )
  }

  pub async fn next_playable_episode(
    &self,
    series_id: String,
  ) -> Result<Option<VideoPlaybackTarget>, JellyfinError> {
    let series_id = series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for show playback".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    Ok(
      jellyfin_api::apis::show_api::get_next_up(
        &configuration,
        jellyfin_api::apis::show_api::GetNextUpParams {
          user_id: Some(user_id),
          start_index: Some(0),
          limit: Some(1),
          fields: Some(video_home_fields()),
          series_id: Some(series_id),
          parent_id: None,
          enable_images: Some(true),
          image_type_limit: Some(1),
          enable_image_types: Some(vec![jellyfin_api::models::ImageType::Primary]),
          enable_user_data: Some(true),
          next_up_date_cutoff: None,
          enable_total_record_count: Some(false),
          enable_resumable: Some(true),
          enable_rewatching: Some(false),
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Video show playback target", err))?
      .items
      .unwrap_or_default()
      .into_iter()
      .find_map(map_video_playback_target),
    )
  }

  pub async fn update_user_data(
    &self,
    request: VideoUserDataUpdateRequest,
  ) -> Result<VideoUserDataUpdate, JellyfinError> {
    if self.client.provider() == MediaServerProvider::Emby {
      return self.emby_update_user_data(request).await;
    }

    let item_id = request.item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for user data updates".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .openapi_configuration(&server_url, Some(&token))?;

    let user_data = match request.action {
      VideoUserDataAction::Favorite => jellyfin_api::apis::user_data_api::mark_favorite_item(
        &configuration,
        jellyfin_api::apis::user_data_api::MarkFavoriteItemParams {
          item_id: item_id.clone(),
          user_id: Some(user_id),
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Mark favorite", err))?,
      VideoUserDataAction::Unfavorite => jellyfin_api::apis::user_data_api::unmark_favorite_item(
        &configuration,
        jellyfin_api::apis::user_data_api::UnmarkFavoriteItemParams {
          item_id: item_id.clone(),
          user_id: Some(user_id),
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Unmark favorite", err))?,
      VideoUserDataAction::MarkPlayed => jellyfin_api::apis::user_data_api::mark_played_item(
        &configuration,
        jellyfin_api::apis::user_data_api::MarkPlayedItemParams {
          item_id: item_id.clone(),
          user_id: Some(user_id),
          date_played: None,
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Mark played", err))?,
      VideoUserDataAction::MarkUnplayed => jellyfin_api::apis::user_data_api::mark_unplayed_item(
        &configuration,
        jellyfin_api::apis::user_data_api::MarkUnplayedItemParams {
          item_id: item_id.clone(),
          user_id: Some(user_id),
        },
      )
      .await
      .map_err(|err| JellyfinClient::openapi_error("Mark unplayed", err))?,
    };

    self.invalidate_filter_catalog();
    Ok(map_video_user_data_update(item_id, user_data))
  }
}

impl<'a> JellyfinLibrary<'a> {
  /// Validate a signed image ID against the active media-server session and
  /// prepare its provider-sized origin request.
  pub fn image_request(&self, image_id: &str) -> Result<LibraryImageRequest, JellyfinError> {
    self.client.prepare_library_image_request(image_id)
  }
  /// Variant of [`Self::image_request`] that clamps the server-side resize
  /// to the caller's decode-class source width.
  pub fn image_request_with_max_width(
    &self,
    image_id: &str,
    source_max_width: u32,
  ) -> Result<LibraryImageRequest, JellyfinError> {
    self
      .client
      .prepare_library_image_request_with_width(image_id, source_max_width)
  }

  /// Fetch a prepared library image as a streaming HTTP response.
  ///
  /// The active provider, server, base path, and authorization are checked
  /// again immediately before sending so prepared requests cannot outlive the
  /// session that authorized them.
  pub async fn fetch_image(
    &self,
    request: &LibraryImageRequest,
  ) -> Result<reqwest::Response, JellyfinError> {
    let (authorization, user_agent) = self.client.library_image_authorization(request)?;
    self
      .client
      .fetch_origin_image(request.origin_url(), &authorization, &user_agent)
      .await
  }

  /// Resolve the headers a platform image fetcher must send for `request`.
  ///
  /// The active provider, server, base path, and authorization are checked
  /// again at resolution time, so headers cannot outlive the session that
  /// authorized them. The authorization value is secret-bearing: it is meant
  /// only for the platform image module issuing the request, never for UI
  /// state, logs, or persisted records.
  pub fn image_request_headers(
    &self,
    request: &LibraryImageRequest,
  ) -> Result<LibraryImageHeaders, JellyfinError> {
    let (authorization, user_agent) = self.client.library_image_authorization(request)?;
    Ok(LibraryImageHeaders {
      authorization,
      user_agent,
      accept: IMAGE_ACCEPT.to_string(),
    })
  }

  async fn emby_video_home(&self) -> Result<VideoHome, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;

    let (continue_watching, next_up) = tokio::try_join!(
      emby_continue_watching_items(self.client, &server_url, &user_id),
      emby_next_up_items(self.client, &server_url, &user_id, None, 12),
    )?;

    Ok(VideoHome {
      continue_watching,
      next_up,
    })
  }

  async fn emby_library_latest(
    &self,
    library_id: String,
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    let library_id = library_id.trim().to_string();
    if library_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Library id is required for latest media".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    emby_latest_video_items(self.client, &server_url, &user_id, &library_id).await
  }

  async fn emby_library_shortcuts(&self) -> Result<Vec<VideoLibraryShortcut>, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let query = vec![("IncludeExternalContent", "false".to_string())];
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Views"),
        &query,
      )
      .await?;

    Ok(
      response
        .items
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| map_emby_video_library_shortcut(&server_url, item))
        .collect(),
    )
  }

  async fn emby_item_shortcut(
    &self,
    item_id: String,
  ) -> Result<Option<VideoLibraryShortcut>, JellyfinError> {
    let item_id = item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for library lookup".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let token = self.client.access_token()?;
    let user_id = self.client.user_id()?;
    let configuration = self
      .client
      .emby_openapi_configuration(&server_url, Some(&token))?;

    let ancestors = emby_api::apis::library_service_api::get_items_by_id_ancestors(
      &configuration,
      emby_api::apis::library_service_api::GetItemsByIdAncestorsParams {
        id: item_id,
        user_id: Some(user_id),
      },
    )
    .await
    .map_err(|err| JellyfinClient::emby_openapi_error("Library item shortcut", err))?;

    Ok(
      ancestors
        .into_iter()
        .filter_map(|item| map_emby_video_library_shortcut(&server_url, item))
        .next(),
    )
  }

  async fn emby_browse_video(
    &self,
    request: VideoLibraryPageRequest,
  ) -> Result<VideoLibraryPage, JellyfinError> {
    if request.library_id.trim().is_empty() {
      return Err(JellyfinError::HttpError(
        "Library id is required for video browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Items"),
        &emby_browse_items_query(EmbyBrowseItemsQuery {
          library_id: Some(request.library_id.clone()),
          collection_type: request.collection_type,
          search_term: None,
          start_index,
          limit,
          sort: request.sort,
          sort_direction: request.sort_direction,
          played_filter: request.played_filter,
          favorites_only: request.favorites_only,
        }),
      )
      .await?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let returned_count = i32::try_from(items.len()).unwrap_or(i32::MAX);

    Ok(VideoLibraryPage {
      library_id: request.library_id,
      collection_type: request.collection_type,
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  async fn emby_favorites(
    &self,
    request: FavoritesPageRequest,
  ) -> Result<FavoritesPage, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Items"),
        &emby_favorites_items_query(start_index, limit),
      )
      .await?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let returned_count = response
      .items
      .as_ref()
      .map_or(0, |items| i32::try_from(items.len()).unwrap_or(i32::MAX));
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect();

    Ok(FavoritesPage {
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  async fn emby_history_stream_page(
    &self,
    request: WatchHistoryPageRequest,
    played: bool,
  ) -> Result<WatchHistoryPage, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let mut query = emby_root_video_items_query(start_index, limit);
    for (key, value) in &mut query {
      if *key == "IncludeItemTypes" {
        *value = "Movie,Episode".to_owned();
      }
    }
    query.extend([
      ("IsPlayed", played.to_string()),
      ("SortBy", "DatePlayed".to_owned()),
      ("SortOrder", "Descending".to_owned()),
      ("GroupItemsIntoCollections", "false".to_owned()),
    ]);
    if !played {
      query.push(("Filters", "IsResumable".to_owned()));
    }
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Items"),
        &query,
      )
      .await?;
    let total_record_count = response
      .total_record_count
      .filter(|&total| total >= 0)
      .ok_or_else(|| {
        JellyfinError::HttpError(
          "Watch history response omitted a valid total record count".to_owned(),
        )
      })?;
    let returned_count = response
      .items
      .as_ref()
      .map_or(0, |items| i32::try_from(items.len()).unwrap_or(i32::MAX));
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .map(|item| {
        map_emby_video_library_item(&server_url, item).ok_or_else(|| {
          JellyfinError::HttpError(
            "Watch history response contained an item without an id or type".to_owned(),
          )
        })
      })
      .collect::<Result<Vec<_>, _>>()?;
    Ok(WatchHistoryPage {
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  async fn emby_video_items_by_ids(
    &self,
    item_ids: &[String],
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let mut items = Vec::new();

    for chunk in item_ids.chunks(MAX_VIDEO_ITEM_BATCH_SIZE) {
      let response = self
        .client
        .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
          &format!("/Users/{user_id}/Items"),
          &emby_video_items_by_ids_query(chunk),
        )
        .await?;
      items.extend(
        response
          .items
          .unwrap_or_default()
          .into_iter()
          .filter_map(|item| map_emby_video_library_item(&server_url, item)),
      );
    }

    Ok(items)
  }

  async fn emby_search_video(
    &self,
    request: VideoSearchRequest,
  ) -> Result<VideoSearchPage, JellyfinError> {
    let query = request.query.trim().to_string();
    if query.is_empty() {
      return Err(JellyfinError::HttpError(
        "Search text is required for video search".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, 100);
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Items"),
        &emby_search_items_query(EmbySearchItemsQuery {
          query: query.clone(),
          start_index,
          limit,
        }),
      )
      .await?;

    let total_record_count = response.total_record_count.unwrap_or(0).max(0);
    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let returned_count = i32::try_from(items.len()).unwrap_or(i32::MAX);

    Ok(VideoSearchPage {
      query,
      start_index,
      limit,
      total_record_count,
      has_more: start_index.saturating_add(returned_count) < total_record_count,
      items,
    })
  }

  async fn emby_item_detail(&self, item_id: String) -> Result<VideoItemDetail, JellyfinError> {
    let item_id = item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for video details".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let item = self
      .client
      .get_with_query::<emby_api::models::BaseItemDto>(
        &format!("/Users/{user_id}/Items/{item_id}"),
        &emby_detail_query(),
      )
      .await?;

    let original_language = self.emby_resolve_original_language(&item).await;
    let received_type = item.r#type.clone().unwrap_or_else(|| "missing".to_string());
    let mut detail = map_emby_video_item_detail(&server_url, item).ok_or_else(|| {
      JellyfinError::HttpError(format!(
        "Only Movie and Episode details are supported by the Library Browser (received Type: {received_type})"
      ))
    })?;
    detail.original_language = original_language;
    Ok(detail)
  }

  async fn emby_item_streams(&self, item_id: String) -> Result<VideoItemStreams, JellyfinError> {
    let item_id = item_id.trim();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for video stream details".to_string(),
      ));
    }

    let user_id = self.client.user_id()?;
    let item = self
      .client
      .get_with_query::<emby_api::models::BaseItemDto>(
        &format!("/Users/{user_id}/Items/{item_id}"),
        &emby_streams_query(),
      )
      .await?;
    let (audio_streams, subtitle_streams) =
      map_emby_video_playback_streams(item.media_streams.unwrap_or_default());

    Ok(VideoItemStreams {
      audio_streams,
      subtitle_streams,
    })
  }

  async fn emby_show_detail(&self, series_id: String) -> Result<VideoShowDetail, JellyfinError> {
    let series_id = series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for show details".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let item_path = format!("/Users/{user_id}/Items/{series_id}");
    let seasons_path = format!("/Shows/{series_id}/Seasons");
    let detail_query = emby_detail_query();
    let season_query = emby_season_query(&user_id);

    let show_item_fut = self
      .client
      .get_with_query::<emby_api::models::BaseItemDto>(&item_path, &detail_query);
    let seasons_fut = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(&seasons_path, &season_query);
    let next_up_fut = emby_next_up_items(self.client, &server_url, &user_id, Some(&series_id), 1);

    let (show_item_result, seasons_result, next_up_result) =
      tokio::join!(show_item_fut, seasons_fut, next_up_fut);

    let show_item = show_item_result?;
    let original_language = self.emby_resolve_original_language(&show_item).await;
    let received_type = show_item
      .r#type
      .clone()
      .unwrap_or_else(|| "missing".to_string());
    let mut detail = map_emby_video_show_detail(&server_url, show_item).ok_or_else(|| {
      JellyfinError::HttpError(format!(
        "Only Series details are supported by the Show Library Browser (received Type: {received_type})"
      ))
    })?;

    detail.original_language = original_language;
    detail.seasons = seasons_result?
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_season(&server_url, item))
      .collect();

    detail.next_episode = next_up_result?.into_iter().next();

    detail.can_play = detail.next_episode.is_some();

    Ok(detail)
  }

  async fn emby_season_episodes_page(
    &self,
    request: VideoSeasonEpisodesPageRequest,
  ) -> Result<VideoSeasonEpisodesPage, JellyfinError> {
    let series_id = request.series_id.trim().to_string();
    if series_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Series id is required for episode browsing".to_string(),
      ));
    }
    let season_id = request.season_id.and_then(|id| {
      let trimmed = id.trim().to_string();
      (!trimmed.is_empty()).then_some(trimmed)
    });
    if season_id.is_none() && request.season_number.is_none() {
      return Err(JellyfinError::HttpError(
        "Season id or number is required for episode browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, MAX_SEASON_EPISODE_PAGE_SIZE);
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Shows/{series_id}/Episodes"),
        &emby_episodes_query(
          &user_id,
          season_id.as_deref(),
          request.season_number,
          start_index,
          limit,
        ),
      )
      .await?;
    let reported_total_record_count = response.total_record_count.map(|total| total.max(0));
    let mut response_items = response.items.unwrap_or_default();
    response_items.truncate(limit as usize);
    let returned_count = i32::try_from(response_items.len()).unwrap_or(i32::MAX);
    let episodes = response_items
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let next_start_index = start_index.saturating_add(returned_count);
    let total_record_count =
      reported_total_record_count.map_or(next_start_index, |total| total.max(next_start_index));
    let has_more = bounded_page_has_more(
      reported_total_record_count,
      next_start_index,
      returned_count,
      limit,
    );

    Ok(VideoSeasonEpisodesPage {
      series_id,
      season_id,
      season_number: request.season_number,
      start_index,
      limit,
      total_record_count,
      next_start_index,
      has_more,
      episodes,
    })
  }

  async fn emby_collection_items_page(
    &self,
    request: VideoCollectionItemsPageRequest,
  ) -> Result<VideoCollectionItemsPage, JellyfinError> {
    let collection_id = request.collection_id.trim().to_string();
    if collection_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Collection id is required for collection browsing".to_string(),
      ));
    }

    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let start_index = request.start_index.max(0);
    let limit = request.limit.clamp(1, MAX_COLLECTION_ITEMS_PAGE_SIZE);
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Users/{user_id}/Items"),
        &emby_collection_items_query(&collection_id, start_index, limit),
      )
      .await?;

    let reported_total_record_count = response.total_record_count.map(|total| total.max(0));
    let mut response_items = response.items.unwrap_or_default();
    response_items.truncate(limit as usize);
    let returned_count = i32::try_from(response_items.len()).unwrap_or(i32::MAX);
    let items = response_items
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect::<Vec<_>>();
    let next_start_index = start_index.saturating_add(returned_count);
    let total_record_count =
      reported_total_record_count.map_or(next_start_index, |total| total.max(next_start_index));
    let has_more = bounded_page_has_more(
      reported_total_record_count,
      next_start_index,
      returned_count,
      limit,
    );

    Ok(VideoCollectionItemsPage {
      collection_id,
      start_index,
      next_start_index,
      limit,
      total_record_count,
      has_more,
      items,
    })
  }

  async fn emby_similar_video(
    &self,
    item_id: String,
  ) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
    let server_url = self.client.server_url()?;
    let user_id = self.client.user_id()?;
    let response = self
      .client
      .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
        &format!("/Items/{item_id}/Similar"),
        &emby_similar_video_query(&user_id),
      )
      .await?;

    let items = response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_library_item(&server_url, item))
      .collect::<Vec<_>>();

    Ok(filter_similar_video_items(items, &item_id))
  }

  async fn emby_update_user_data(
    &self,
    request: VideoUserDataUpdateRequest,
  ) -> Result<VideoUserDataUpdate, JellyfinError> {
    let item_id = request.item_id.trim().to_string();
    if item_id.is_empty() {
      return Err(JellyfinError::HttpError(
        "Item id is required for user data updates".to_string(),
      ));
    }

    let user_id = self.client.user_id()?;
    let (method, path) = match request.action {
      VideoUserDataAction::Favorite => (
        Method::POST,
        format!("/Users/{user_id}/FavoriteItems/{item_id}"),
      ),
      VideoUserDataAction::Unfavorite => (
        Method::DELETE,
        format!("/Users/{user_id}/FavoriteItems/{item_id}"),
      ),
      VideoUserDataAction::MarkPlayed => (
        Method::POST,
        format!("/Users/{user_id}/PlayedItems/{item_id}"),
      ),
      VideoUserDataAction::MarkUnplayed => (
        Method::DELETE,
        format!("/Users/{user_id}/PlayedItems/{item_id}"),
      ),
    };
    let user_data = self
      .client
      .request_without_body::<emby_api::models::UserItemDataDto>(method, &path)
      .await?;

    self.invalidate_filter_catalog();
    Ok(map_emby_video_user_data_update(item_id, user_data))
  }
}

async fn continue_watching_items(
  configuration: &jellyfin_api::apis::configuration::Configuration,
  server_url: &str,
  user_id: &str,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let response = jellyfin_api::apis::library_api::get_resume_items(
    configuration,
    jellyfin_api::apis::library_api::GetResumeItemsParams {
      user_id: Some(user_id.to_string()),
      start_index: Some(0),
      limit: Some(12),
      search_term: None,
      parent_id: None,
      fields: Some(video_home_fields()),
      media_types: Some(vec![jellyfin_api::models::MediaType::Video]),
      enable_user_data: Some(true),
      image_type_limit: Some(1),
      enable_image_types: Some(vec![
        jellyfin_api::models::ImageType::Thumb,
        jellyfin_api::models::ImageType::Primary,
        jellyfin_api::models::ImageType::Backdrop,
        jellyfin_api::models::ImageType::Logo,
      ]),
      exclude_item_types: None,
      include_item_types: Some(vec![
        jellyfin_api::models::BaseItemKind::Movie,
        jellyfin_api::models::BaseItemKind::Episode,
      ]),
      enable_total_record_count: Some(false),
      enable_images: Some(true),
      exclude_active_sessions: Some(false),
    },
  )
  .await
  .map_err(|err| JellyfinClient::openapi_error("Video Home continue watching", err))?;

  Ok(
    response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_continue_watching_item(server_url, item))
      .collect(),
  )
}

async fn next_up_items(
  configuration: &jellyfin_api::apis::configuration::Configuration,
  server_url: &str,
  user_id: &str,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let response = jellyfin_api::apis::show_api::get_next_up(
    configuration,
    jellyfin_api::apis::show_api::GetNextUpParams {
      user_id: Some(user_id.to_string()),
      start_index: Some(0),
      limit: Some(12),
      fields: Some(video_home_fields()),
      series_id: None,
      parent_id: None,
      enable_images: Some(true),
      image_type_limit: Some(1),
      enable_image_types: Some(vec![
        jellyfin_api::models::ImageType::Primary,
        jellyfin_api::models::ImageType::Backdrop,
        jellyfin_api::models::ImageType::Thumb,
        jellyfin_api::models::ImageType::Logo,
      ]),
      enable_user_data: Some(true),
      next_up_date_cutoff: None,
      enable_total_record_count: Some(false),
      enable_resumable: Some(true),
      enable_rewatching: Some(false),
    },
  )
  .await
  .map_err(|err| JellyfinClient::openapi_error("Video Home next up", err))?;

  Ok(
    response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| {
        map_video_home_item(server_url, item, jellyfin_api::models::ImageType::Primary)
      })
      .collect(),
  )
}

async fn latest_video_items(
  configuration: &jellyfin_api::apis::configuration::Configuration,
  server_url: &str,
  user_id: &str,
  library_id: String,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let items = jellyfin_api::apis::library_api::get_latest_media(
    configuration,
    jellyfin_api::apis::library_api::GetLatestMediaParams {
      user_id: Some(user_id.to_string()),
      parent_id: Some(library_id),
      fields: Some(vec![
        jellyfin_api::models::ItemFields::PrimaryImageAspectRatio,
        jellyfin_api::models::ItemFields::Path,
        jellyfin_api::models::ItemFields::RecursiveItemCount,
      ]),
      include_item_types: None,
      is_played: None,
      enable_images: Some(true),
      image_type_limit: Some(1),
      enable_image_types: Some(vec![
        jellyfin_api::models::ImageType::Primary,
        jellyfin_api::models::ImageType::Backdrop,
        jellyfin_api::models::ImageType::Thumb,
        jellyfin_api::models::ImageType::Logo,
      ]),
      enable_user_data: Some(true),
      limit: Some(16),
      group_items: Some(true),
    },
  )
  .await
  .map_err(|err| JellyfinClient::openapi_error("Library latest media", err))?;

  Ok(map_latest_video_items(server_url, items))
}

fn map_latest_video_items(
  server_url: &str,
  items: Vec<jellyfin_api::models::BaseItemDto>,
) -> Vec<VideoLibraryItem> {
  normalize_latest_video_items(items.into_iter().filter_map(|item| {
    map_video_home_item(server_url, item, jellyfin_api::models::ImageType::Primary)
  }))
}

/// Normalizes grouped `/Items/Latest` entries to Library Browser item types.
///
/// With `GroupItems=true`, Jellyfin and Emby can group newly added episodes
/// under a `Season` container (or include unsupported containers like `BoxSet`
/// or `Folder`). Resolving `Season` to its parent `Series` preserves season
/// artwork and season number while keeping detail routing, collections, and
/// per-row IDs valid across Desktop, TV, and Android clients.
fn normalize_latest_video_items(
  items: impl IntoIterator<Item = VideoLibraryItem>,
) -> Vec<VideoLibraryItem> {
  let mut seen_ids = HashSet::new();
  items
    .into_iter()
    .filter_map(normalize_latest_video_item)
    .filter(|item| seen_ids.insert(item.id.clone()))
    .collect()
}

fn normalize_latest_video_item(mut item: VideoLibraryItem) -> Option<VideoLibraryItem> {
  if matches!(item.item_type.as_str(), "Movie" | "Series" | "Episode") {
    return Some(item);
  }
  if !item.item_type.eq_ignore_ascii_case("Season") {
    return None;
  }
  let series_id = item
    .series_id
    .take()
    .map(|id| id.trim().to_owned())
    .filter(|id| !id.is_empty())?;
  let series_name = item
    .series_name
    .take()
    .map(|name| name.trim().to_owned())
    .filter(|name| !name.is_empty());
  let season_poster = item.artwork_image_id.take();
  item.id = series_id;
  if let Some(name) = series_name {
    item.name = name;
  }
  item.item_type = "Series".to_owned();
  // Season DTOs report their season index in `IndexNumber` (`episode_number`),
  // not `ParentIndexNumber`.
  item.season_number = item.episode_number.take().or(item.season_number);
  item.index_number_end = None;
  item.artwork_image_id = season_poster
    .clone()
    .or_else(|| item.series_poster_image_id.clone());
  item.season_poster_image_id = season_poster;
  item.end_year = None;
  item.series_continuing = false;
  item.episode_count = None;
  item.resume_position_seconds = None;
  // A season's `IsFavorite` flag does not represent parent series favorite state.
  item.favorite = false;
  Some(item)
}

async fn video_library_shortcuts(
  configuration: &jellyfin_api::apis::configuration::Configuration,
  server_url: &str,
  user_id: &str,
) -> Result<Vec<VideoLibraryShortcut>, JellyfinError> {
  let response = jellyfin_api::apis::user_view_api::get_user_views(
    configuration,
    jellyfin_api::apis::user_view_api::GetUserViewsParams {
      user_id: Some(user_id.to_string()),
      include_external_content: Some(false),
      // Keep Movies and Tvshows presets so Jellyfin preserves existing shadow
      // UserView IDs for Saved Filters; unmatched Mixed CollectionFolders are
      // still returned in the same UserViews response.
      preset_views: Some(vec![
        jellyfin_api::models::CollectionType::Movies,
        jellyfin_api::models::CollectionType::Tvshows,
      ]),
      include_hidden: Some(false),
    },
  )
  .await
  .map_err(|err| JellyfinClient::openapi_error("Video Home library shortcuts", err))?;

  Ok(
    response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_video_library_shortcut(server_url, item))
      .collect(),
  )
}

struct VideoBrowseItemsQuery {
  user_id: String,
  parent_id: Option<String>,
  start_index: i32,
  limit: i32,
  include_item_types: Vec<jellyfin_api::models::BaseItemKind>,
  media_types: Option<Vec<jellyfin_api::models::MediaType>>,
  sort: VideoLibrarySort,
  sort_direction: VideoLibrarySortDirection,
  played_filter: VideoLibraryPlayedFilter,
  favorites_only: bool,
}

fn video_browse_items_params(
  query: VideoBrowseItemsQuery,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  let sort_by = match query.sort {
    VideoLibrarySort::Title => jellyfin_api::models::ItemSortBy::SortName,
    VideoLibrarySort::RecentlyAdded => jellyfin_api::models::ItemSortBy::DateCreated,
    VideoLibrarySort::ReleaseDate => jellyfin_api::models::ItemSortBy::PremiereDate,
  };
  let sort_order = match query.sort_direction {
    VideoLibrarySortDirection::Ascending => jellyfin_api::models::SortOrder::Ascending,
    VideoLibrarySortDirection::Descending => jellyfin_api::models::SortOrder::Descending,
  };
  let is_played = match query.played_filter {
    VideoLibraryPlayedFilter::All => None,
    VideoLibraryPlayedFilter::Played => Some(true),
    VideoLibraryPlayedFilter::Unplayed => Some(false),
  };

  jellyfin_api::apis::library_api::GetItemsParams {
    user_id: Some(query.user_id),
    max_official_rating: None,
    has_theme_song: None,
    has_theme_video: None,
    has_subtitles: None,
    audio_languages: None,
    subtitle_languages: None,
    has_special_feature: None,
    has_trailer: None,
    adjacent_to: None,
    index_number: None,
    parent_index_number: None,
    has_parental_rating: None,
    is_hd: None,
    is4_k: None,
    location_types: None,
    exclude_location_types: None,
    is_missing: None,
    is_unaired: None,
    min_community_rating: None,
    min_critic_rating: None,
    min_premiere_date: None,
    min_date_last_saved: None,
    min_date_last_saved_for_user: None,
    max_premiere_date: None,
    has_overview: None,
    has_imdb_id: None,
    has_tmdb_id: None,
    has_tvdb_id: None,
    is_movie: None,
    is_series: None,
    is_news: None,
    is_kids: None,
    is_sports: None,
    exclude_item_ids: None,
    start_index: Some(query.start_index),
    limit: Some(query.limit),
    recursive: Some(true),
    search_term: None,
    sort_order: Some(vec![sort_order]),
    parent_id: query.parent_id,
    fields: Some(video_home_fields()),
    exclude_item_types: None,
    include_item_types: Some(query.include_item_types),
    filters: None,
    is_favorite: query.favorites_only.then_some(true),
    media_types: query.media_types,
    image_types: None,
    sort_by: Some(vec![sort_by]),
    is_played,
    genres: None,
    official_ratings: None,
    tags: None,
    years: None,
    enable_user_data: Some(true),
    image_type_limit: Some(1),
    enable_image_types: Some(vec![
      jellyfin_api::models::ImageType::Primary,
      jellyfin_api::models::ImageType::Logo,
      jellyfin_api::models::ImageType::Backdrop,
      jellyfin_api::models::ImageType::Thumb,
    ]),
    person: None,
    person_ids: None,
    person_types: None,
    studios: None,
    artists: None,
    exclude_artist_ids: None,
    artist_ids: None,
    album_artist_ids: None,
    contributing_artist_ids: None,
    albums: None,
    album_ids: None,
    ids: None,
    video_types: None,
    min_official_rating: None,
    is_locked: None,
    is_place_holder: None,
    has_official_rating: None,
    collapse_box_set_items: Some(false),
    min_width: None,
    min_height: None,
    max_width: None,
    max_height: None,
    is3_d: None,
    series_status: None,
    name_starts_with_or_greater: None,
    name_starts_with: None,
    name_less_than: None,
    studio_ids: None,
    genre_ids: None,
    enable_total_record_count: Some(true),
    enable_images: Some(true),
  }
}

fn video_collection_items_params(
  user_id: String,
  collection_id: String,
  start_index: i32,
  limit: i32,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  let mut params = video_browse_items_params(VideoBrowseItemsQuery {
    user_id,
    parent_id: Some(collection_id),
    start_index,
    limit,
    include_item_types: vec![
      jellyfin_api::models::BaseItemKind::Movie,
      jellyfin_api::models::BaseItemKind::Series,
      jellyfin_api::models::BaseItemKind::Episode,
      jellyfin_api::models::BaseItemKind::BoxSet,
    ],
    media_types: None,
    sort: VideoLibrarySort::Title,
    sort_direction: VideoLibrarySortDirection::Ascending,
    played_filter: VideoLibraryPlayedFilter::All,
    favorites_only: false,
  });
  // Direct members only; omit SortBy/SortOrder so Jellyfin honors DisplayOrder.
  params.recursive = Some(false);
  params.sort_by = None;
  params.sort_order = None;
  params
}

fn video_root_items_params(
  user_id: String,
  start_index: i32,
  limit: i32,
  favorites_only: bool,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  video_browse_items_params(VideoBrowseItemsQuery {
    user_id,
    parent_id: None,
    start_index,
    limit,
    include_item_types: vec![
      jellyfin_api::models::BaseItemKind::Movie,
      jellyfin_api::models::BaseItemKind::Series,
      jellyfin_api::models::BaseItemKind::Episode,
    ],
    media_types: None,
    sort: VideoLibrarySort::Title,
    sort_direction: VideoLibrarySortDirection::Ascending,
    played_filter: VideoLibraryPlayedFilter::All,
    favorites_only,
  })
}

fn video_favorites_items_params(
  user_id: String,
  start_index: i32,
  limit: i32,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  video_root_items_params(user_id, start_index, limit, true)
}

fn video_items_by_ids_params(
  user_id: String,
  ids: Vec<Uuid>,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  let limit = i32::try_from(ids.len()).unwrap_or(MAX_VIDEO_ITEM_BATCH_SIZE as i32);
  let mut params = video_root_items_params(user_id, 0, limit, false);
  params.ids = Some(ids);
  params.sort_by = None;
  params.sort_order = None;
  params.enable_total_record_count = Some(false);
  params
}

struct VideoSearchItemsQuery {
  user_id: String,
  query: String,
  start_index: i32,
  limit: i32,
}

fn video_search_items_params(
  query: VideoSearchItemsQuery,
) -> jellyfin_api::apis::library_api::GetItemsParams {
  let mut params = video_root_items_params(query.user_id, query.start_index, query.limit, false);
  params.search_term = Some(query.query);
  params
}

fn normalized_item_ids(item_ids: Vec<String>) -> Vec<String> {
  let mut seen = HashSet::new();
  item_ids
    .into_iter()
    .map(|item_id| item_id.trim().to_owned())
    .filter(|item_id| !item_id.is_empty())
    .filter(|item_id| seen.insert(item_id.clone()))
    .collect()
}

fn video_home_fields() -> Vec<jellyfin_api::models::ItemFields> {
  vec![
    jellyfin_api::models::ItemFields::PrimaryImageAspectRatio,
    jellyfin_api::models::ItemFields::Overview,
    jellyfin_api::models::ItemFields::DateCreated,
    jellyfin_api::models::ItemFields::RecursiveItemCount,
  ]
}

fn map_continue_watching_item(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoLibraryItem> {
  map_video_home_item(server_url, item, jellyfin_api::models::ImageType::Primary)
}
/// Jellyfin's native item ids are 32 lowercase hex characters without dashes,
/// but the generated OpenAPI client types them as [`Uuid`], whose `to_string`
/// inserts dashes. Playback-path types (`MediaItem`) deserialize the raw
/// server form instead, so ids for the same episode used to compare unequal
/// across the two families and `rich_playable` enrichment never matched.
/// Normalize every generated-client id to the native undashed form.
fn jellyfin_id(id: Uuid) -> String {
  id.simple().to_string()
}

/// TMDb id from a Jellyfin DTO's provider map, when the item was matched there.
fn tmdb_id_of(item: &jellyfin_api::models::BaseItemDto) -> Option<String> {
  item.provider_ids.as_ref()?.as_ref()?.get("Tmdb").cloned()
}

/// TMDb endpoint family for a Jellyfin item kind; other kinds cannot be looked up.
fn tmdb_kind_for(item_kind: Option<jellyfin_api::models::BaseItemKind>) -> Option<TmdbMediaKind> {
  match item_kind {
    Some(jellyfin_api::models::BaseItemKind::Movie) => Some(TmdbMediaKind::Movie),
    Some(
      jellyfin_api::models::BaseItemKind::Series | jellyfin_api::models::BaseItemKind::Episode,
    ) => Some(TmdbMediaKind::Series),
    _ => None,
  }
}

fn map_video_home_item(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
  image_type: jellyfin_api::models::ImageType,
) -> Option<VideoLibraryItem> {
  let id = jellyfin_id(item.id?);
  let item_kind = item.r#type?;
  let item_type = item_kind.to_string();
  let is_episode = matches!(item_kind, jellyfin_api::models::BaseItemKind::Episode);
  let is_season = matches!(item_kind, jellyfin_api::models::BaseItemKind::Season);
  let user_data = item.user_data.flatten();
  let image_tags = item.image_tags.flatten();
  let episode_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        &id,
        "Thumb",
        image_tags
          .as_ref()
          .and_then(|tags| tags.get("Thumb"))
          .map(String::as_str),
      )
    })
    .flatten();
  let parent_logo_image_id = || {
    let parent_id = item.parent_logo_item_id.flatten().map(jellyfin_id);
    let parent_tag = item.parent_logo_image_tag.flatten();
    parent_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        parent_id,
        "Logo",
        parent_tag.as_deref(),
      )
    })
  };
  let own_logo_image_id = || {
    image_id_for_tagged_artwork(
      MediaServerProvider::Jellyfin,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let logo_image_id = if is_episode {
    parent_logo_image_id()
  } else if is_season {
    own_logo_image_id().or_else(parent_logo_image_id)
  } else {
    own_logo_image_id()
  };
  let artwork_image_type = if is_episode {
    jellyfin_api::models::ImageType::Primary
  } else {
    image_type
  };
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    artwork_url(server_url, &id, image_tags, artwork_image_type),
    ImageRefKind::Artwork,
  );
  let parent_backdrop_item_id = item.parent_backdrop_item_id.flatten().map(jellyfin_id);
  let parent_backdrop_image_tags = item.parent_backdrop_image_tags.flatten();
  let series_backdrop_image_id = is_episode
    .then(|| {
      image_id_for_remote_url(
        MediaServerProvider::Jellyfin,
        server_url,
        parent_backdrop_url(
          server_url,
          parent_backdrop_item_id.as_deref(),
          parent_backdrop_image_tags.as_deref(),
        ),
        ImageRefKind::Backdrop,
      )
    })
    .flatten();
  let season_poster_image_id = is_episode
    .then(|| {
      let parent_id = item
        .parent_primary_image_item_id
        .flatten()
        .map(jellyfin_id)?;
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        &parent_id,
        "Primary",
        item.parent_primary_image_tag.flatten().as_deref(),
      )
    })
    .flatten();
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags.flatten(),
      parent_backdrop_item_id,
      parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );
  let series_id = item.series_id.flatten().map(jellyfin_id);
  let series_primary_image_tag = item.series_primary_image_tag.flatten();
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Jellyfin,
    server_url,
    series_id.as_deref(),
    series_primary_image_tag.as_deref(),
  );
  let series_thumb_image_tag = item.series_thumb_image_tag.flatten();
  let series_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        series_id.as_deref()?,
        "Thumb",
        series_thumb_image_tag.as_deref(),
      )
    })
    .flatten();

  Some(VideoLibraryItem {
    community_rating: item.community_rating.flatten(),
    episode_count: (item_type == "Series")
      .then(|| {
        item
          .recursive_item_count
          .flatten()
          .and_then(nonnegative_u32)
      })
      .flatten(),
    last_played_date: user_data
      .as_ref()
      .and_then(|data| data.last_played_date.flatten())
      .map(|date| date.to_rfc3339()),
    id,
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    item_type,
    series_id,
    series_name: item.series_name.flatten(),
    season_number: item.parent_index_number.flatten(),
    episode_number: item.index_number.flatten(),
    index_number_end: item.index_number_end.flatten().and_then(nonnegative_u32),
    production_year: item.production_year.flatten(),
    premiere_date: item.premiere_date.flatten().map(|date| date.to_rfc3339()),
    end_year: item.end_date.flatten().map(|date| date.year()),
    series_continuing: item.status.flatten().as_deref() == Some("Continuing"),
    unplayed_item_count: user_data
      .as_ref()
      .and_then(|data| data.unplayed_item_count.flatten())
      .and_then(nonnegative_u32),
    season_poster_image_id,
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    resume_position_seconds: user_data
      .as_ref()
      .and_then(|data| data.playback_position_ticks)
      .map(ticks_to_seconds),
    played_percentage: user_data
      .as_ref()
      .and_then(|data| data.played_percentage.flatten()),
    played: user_data
      .as_ref()
      .and_then(|data| data.played)
      .unwrap_or(false),
    favorite: user_data
      .as_ref()
      .and_then(|data| data.is_favorite)
      .unwrap_or(false),
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    series_poster_image_id,
    episode_thumb_image_id,
    series_thumb_image_id,
    series_backdrop_image_id,
    overview: None,
  })
}

fn map_video_library_item(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoLibraryItem> {
  let id = jellyfin_id(item.id?);
  let item_kind = item.r#type?;
  let item_type = item_kind.to_string();
  let is_episode = matches!(item_kind, jellyfin_api::models::BaseItemKind::Episode);
  let is_season = matches!(item_kind, jellyfin_api::models::BaseItemKind::Season);
  let user_data = item.user_data.flatten();
  let image_tags = item.image_tags.flatten();
  let episode_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        &id,
        "Thumb",
        image_tags
          .as_ref()
          .and_then(|tags| tags.get("Thumb"))
          .map(String::as_str),
      )
    })
    .flatten();
  let parent_logo_image_id = || {
    let parent_id = item.parent_logo_item_id.flatten().map(jellyfin_id);
    let parent_tag = item.parent_logo_image_tag.flatten();
    parent_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        parent_id,
        "Logo",
        parent_tag.as_deref(),
      )
    })
  };
  let own_logo_image_id = || {
    image_id_for_tagged_artwork(
      MediaServerProvider::Jellyfin,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let logo_image_id = if is_episode {
    parent_logo_image_id()
  } else if is_season {
    own_logo_image_id().or_else(parent_logo_image_id)
  } else {
    own_logo_image_id()
  };
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    artwork_url(
      server_url,
      &id,
      image_tags,
      jellyfin_api::models::ImageType::Primary,
    ),
    ImageRefKind::Artwork,
  );
  let series_id = item.series_id.flatten().map(jellyfin_id);
  let series_primary_image_tag = item.series_primary_image_tag.flatten();
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Jellyfin,
    server_url,
    series_id.as_deref(),
    series_primary_image_tag.as_deref(),
  );
  let series_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        series_id.as_deref()?,
        "Thumb",
        item.series_thumb_image_tag.flatten().as_deref(),
      )
    })
    .flatten();
  let parent_backdrop_item_id = item.parent_backdrop_item_id.flatten().map(jellyfin_id);
  let parent_backdrop_image_tags = item.parent_backdrop_image_tags.flatten();
  let series_backdrop_image_id = is_episode
    .then(|| {
      image_id_for_remote_url(
        MediaServerProvider::Jellyfin,
        server_url,
        parent_backdrop_url(
          server_url,
          parent_backdrop_item_id.as_deref(),
          parent_backdrop_image_tags.as_deref(),
        ),
        ImageRefKind::Backdrop,
      )
    })
    .flatten();
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags.flatten(),
      parent_backdrop_item_id,
      parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );

  let user_data_ref = user_data.as_ref();
  let played = user_data_ref.and_then(|data| data.played).unwrap_or(false);
  let resume_ticks = user_data_ref
    .and_then(|data| data.playback_position_ticks)
    .filter(|&ticks| ticks > 0);
  let resume_position_seconds = if played {
    None
  } else {
    resume_ticks.map(ticks_to_seconds)
  };

  let overview = item.overview.flatten();

  Some(VideoLibraryItem {
    community_rating: item.community_rating.flatten(),
    episode_count: (item_type == "Series")
      .then(|| {
        item
          .recursive_item_count
          .flatten()
          .and_then(nonnegative_u32)
      })
      .flatten(),
    last_played_date: user_data_ref
      .and_then(|data| data.last_played_date.flatten())
      .map(|date| date.to_rfc3339()),
    id,
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    item_type,
    production_year: item.production_year.flatten(),
    premiere_date: item.premiere_date.flatten().map(|date| date.to_rfc3339()),
    end_year: item.end_date.flatten().map(|date| date.year()),
    series_continuing: item.status.flatten().as_deref() == Some("Continuing"),
    unplayed_item_count: user_data_ref
      .and_then(|data| data.unplayed_item_count.flatten())
      .and_then(nonnegative_u32),
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    played,
    favorite: user_data_ref
      .and_then(|data| data.is_favorite)
      .unwrap_or(false),
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    series_poster_image_id,
    episode_thumb_image_id,
    series_thumb_image_id,
    series_backdrop_image_id,
    season_poster_image_id: None,
    season_number: item.parent_index_number.flatten(),
    episode_number: item.index_number.flatten(),
    index_number_end: item.index_number_end.flatten().and_then(nonnegative_u32),
    series_id,
    series_name: item.series_name.flatten(),
    resume_position_seconds,
    played_percentage: user_data_ref.and_then(|data| data.played_percentage.flatten()),
    overview,
  })
}

fn filter_similar_video_items(
  items: Vec<VideoLibraryItem>,
  current_item_id: &str,
) -> Vec<VideoLibraryItem> {
  items
    .into_iter()
    .filter(|item| matches!(item.item_type.as_str(), "Movie" | "Series" | "Episode"))
    .filter(|item| item.id != current_item_id)
    .take(12)
    .collect()
}

fn map_video_show_detail(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoShowDetail> {
  if !matches!(item.r#type?, jellyfin_api::models::BaseItemKind::Series) {
    return None;
  }

  let metadata = jellyfin_detail_metadata(server_url, &item);

  let id = jellyfin_id(item.id?);
  let user_data = item.user_data.flatten();
  let image_tags = item.image_tags.flatten();
  let logo_image_id = image_id_for_tagged_artwork(
    MediaServerProvider::Jellyfin,
    server_url,
    &id,
    "Logo",
    image_tags
      .as_ref()
      .and_then(|tags| tags.get("Logo"))
      .map(String::as_str),
  );
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    artwork_url(
      server_url,
      &id,
      image_tags,
      jellyfin_api::models::ImageType::Primary,
    ),
    ImageRefKind::Artwork,
  );
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags.flatten(),
      item.parent_backdrop_item_id.flatten().map(jellyfin_id),
      item.parent_backdrop_image_tags.flatten(),
    ),
    ImageRefKind::Backdrop,
  );

  Some(VideoShowDetail {
    id: id.clone(),
    original_language: item.original_language.flatten(),
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    overview: item.overview.flatten(),
    production_year: item.production_year.flatten(),
    genres: item.genres.flatten().unwrap_or_default(),
    played: user_data
      .as_ref()
      .and_then(|data| data.played)
      .unwrap_or(false),
    favorite: user_data
      .as_ref()
      .and_then(|data| data.is_favorite)
      .unwrap_or(false),
    can_play: false,
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    next_episode: None,
    seasons: Vec::new(),
    metadata,
  })
}

fn map_video_season(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoSeason> {
  let id = jellyfin_id(item.id?);
  let user_data = item.user_data.flatten();

  Some(VideoSeason {
    id: id.clone(),
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    season_number: item.index_number.flatten(),
    played: user_data
      .as_ref()
      .and_then(|data| data.played)
      .unwrap_or(false),
    favorite: user_data
      .as_ref()
      .and_then(|data| data.is_favorite)
      .unwrap_or(false),
    artwork_image_id: image_id_for_remote_url(
      MediaServerProvider::Jellyfin,
      server_url,
      artwork_url(
        server_url,
        &id,
        item.image_tags.flatten(),
        jellyfin_api::models::ImageType::Primary,
      ),
      ImageRefKind::Artwork,
    ),
  })
}

fn map_video_playback_target(
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoPlaybackTarget> {
  let item_id = jellyfin_id(item.id?);
  let user_data = item.user_data.flatten();
  let played = user_data
    .as_ref()
    .and_then(|data| data.played)
    .unwrap_or(false);
  let start_position_ticks = if played {
    None
  } else {
    user_data.and_then(|data| data.playback_position_ticks)
  };

  Some(VideoPlaybackTarget {
    item_id,
    start_position_ticks,
  })
}

fn map_video_user_data_update(
  item_id: String,
  user_data: jellyfin_api::models::UserItemDataDto,
) -> VideoUserDataUpdate {
  VideoUserDataUpdate {
    item_id,
    played: user_data.played.unwrap_or(false),
    favorite: user_data.is_favorite.unwrap_or(false),
  }
}

fn map_jellyfin_video_media_info(item: &jellyfin_api::models::BaseItemDto) -> VideoMediaInfo {
  let media_sources = item
    .media_sources
    .as_ref()
    .and_then(|sources| sources.as_ref());
  let media_source = media_sources.and_then(|sources| sources.first());
  // A present source owns its stream list: when its MediaStreams field is
  // absent the tracks are unknown, never merged from the item-level list.
  let source_streams = media_source.map(|source| {
    source
      .media_streams
      .as_ref()
      .and_then(|streams| streams.as_ref())
  });
  let (streams, streams_known) = match source_streams {
    Some(streams) => (
      streams.map(Vec::as_slice).unwrap_or_default(),
      streams.is_some(),
    ),
    None => {
      let item_streams = item
        .media_streams
        .as_ref()
        .and_then(|streams| streams.as_ref());
      (
        item_streams.map(Vec::as_slice).unwrap_or_default(),
        item_streams.is_some(),
      )
    }
  };
  let video_stream = streams.iter().find(|stream| {
    matches!(
      stream.r#type,
      Some(jellyfin_api::models::MediaStreamType::Video)
    )
  });

  VideoMediaInfo {
    container: media_source.and_then(|source| source.container.clone().flatten()),
    size_bytes: media_source
      .and_then(|source| source.size.flatten())
      .and_then(|size| u64::try_from(size).ok()),
    bitrate_bps: media_source
      .and_then(|source| source.bitrate.flatten())
      .and_then(|bitrate| u64::try_from(bitrate).ok()),
    video_codec: video_stream.and_then(|stream| stream.codec.clone().flatten()),
    video_width: video_stream
      .and_then(|stream| stream.width.flatten())
      .and_then(nonnegative_u32),
    video_height: video_stream
      .and_then(|stream| stream.height.flatten())
      .and_then(nonnegative_u32),
    video_frame_rate: video_stream.and_then(|stream| {
      positive_frame_rate(stream.average_frame_rate.flatten())
        .or_else(|| positive_frame_rate(stream.real_frame_rate.flatten()))
    }),
    video_range: video_stream.and_then(|stream| {
      stream
        .video_range_type
        .map(|range| range.to_string().replace("DOVI", "DoVi"))
        .or_else(|| stream.video_range.map(|range| range.to_string()))
    }),
    media_source_count: media_sources.map_or(0, |sources| sources.len() as u32),
    streams_known,
    audio_streams: streams
      .iter()
      .filter(|stream| {
        matches!(
          stream.r#type,
          Some(jellyfin_api::models::MediaStreamType::Audio)
        )
      })
      .map(map_jellyfin_video_stream_info)
      .collect(),
    subtitle_streams: streams
      .iter()
      .filter(|stream| {
        matches!(
          stream.r#type,
          Some(jellyfin_api::models::MediaStreamType::Subtitle)
        )
      })
      .map(map_jellyfin_video_stream_info)
      .collect(),
  }
}

fn map_jellyfin_video_stream_info(stream: &jellyfin_api::models::MediaStream) -> VideoStreamInfo {
  VideoStreamInfo {
    index: stream.index,
    codec: stream.codec.clone().flatten(),
    language: stream.language.clone().flatten(),
    channels: stream.channels.flatten().and_then(nonnegative_u32),
    channel_layout: stream.channel_layout.clone().flatten(),
    is_default: stream.is_default.unwrap_or(false),
    display_title: stream.display_title.clone().flatten(),
  }
}

fn map_video_item_detail(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoItemDetail> {
  let item_kind = item.r#type?;
  if !matches!(
    item_kind,
    jellyfin_api::models::BaseItemKind::Movie
      | jellyfin_api::models::BaseItemKind::Episode
      | jellyfin_api::models::BaseItemKind::BoxSet
  ) {
    return None;
  }
  let is_boxset = matches!(item_kind, jellyfin_api::models::BaseItemKind::BoxSet);

  let metadata = jellyfin_detail_metadata(server_url, &item);
  let media_info = map_jellyfin_video_media_info(&item);

  let id = jellyfin_id(item.id?);
  let user_data = item.user_data.flatten();
  let resume_position_seconds = user_data
    .as_ref()
    .and_then(|data| data.playback_position_ticks)
    .map(ticks_to_seconds);
  let played = user_data
    .as_ref()
    .and_then(|data| data.played)
    .unwrap_or(false);
  let image_tags = item.image_tags.flatten();
  let logo_image_id = if matches!(item_kind, jellyfin_api::models::BaseItemKind::Episode) {
    let parent_id = item.parent_logo_item_id.flatten().map(jellyfin_id);
    let parent_tag = item.parent_logo_image_tag.flatten();
    parent_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Jellyfin,
        server_url,
        parent_id,
        "Logo",
        parent_tag.as_deref(),
      )
    })
  } else {
    image_id_for_tagged_artwork(
      MediaServerProvider::Jellyfin,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    artwork_url(
      server_url,
      &id,
      image_tags,
      jellyfin_api::models::ImageType::Primary,
    ),
    ImageRefKind::Artwork,
  );
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags.flatten(),
      item.parent_backdrop_item_id.flatten().map(jellyfin_id),
      item.parent_backdrop_image_tags.flatten(),
    ),
    ImageRefKind::Backdrop,
  );
  let series_id = item.series_id.flatten().map(jellyfin_id);
  let series_primary_image_tag = item.series_primary_image_tag.flatten();
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Jellyfin,
    server_url,
    series_id.as_deref(),
    series_primary_image_tag.as_deref(),
  );

  Some(VideoItemDetail {
    id: id.clone(),
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    item_type: item_kind.to_string(),
    overview: item.overview.flatten(),
    original_language: item.original_language.flatten(),
    production_year: item.production_year.flatten(),
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    series_id,
    series_name: item.series_name.flatten(),
    season_number: item.parent_index_number.flatten(),
    episode_number: item.index_number.flatten(),
    genres: item.genres.flatten().unwrap_or_default(),
    played,
    favorite: user_data
      .as_ref()
      .and_then(|data| data.is_favorite)
      .unwrap_or(false),
    played_percentage: user_data
      .as_ref()
      .and_then(|data| data.played_percentage.flatten()),
    resume_position_seconds,
    can_resume: !is_boxset && resume_position_seconds.unwrap_or(0.0) > 0.0 && !played,
    can_play: !is_boxset,
    artwork_image_id,
    backdrop_image_id,
    series_poster_image_id,
    logo_image_id,
    media_info: (!is_boxset).then_some(media_info),
    metadata,
  })
}

fn map_video_playback_streams(
  streams: Vec<jellyfin_api::models::MediaStream>,
) -> (
  Vec<VideoPlaybackStreamOption>,
  Vec<VideoPlaybackStreamOption>,
) {
  let mut audio_streams = Vec::new();
  let mut subtitle_streams = Vec::new();

  for stream in streams {
    match stream.r#type {
      Some(jellyfin_api::models::MediaStreamType::Audio) => {
        if let Some(option) = map_video_playback_stream_option(stream) {
          audio_streams.push(option);
        }
      }
      Some(jellyfin_api::models::MediaStreamType::Subtitle) => {
        if let Some(option) = map_video_playback_stream_option(stream) {
          subtitle_streams.push(option);
        }
      }
      _ => {}
    }
  }

  (audio_streams, subtitle_streams)
}

fn map_video_playback_stream_option(
  stream: jellyfin_api::models::MediaStream,
) -> Option<VideoPlaybackStreamOption> {
  let index = stream.index?;
  let language = stream.language.flatten();
  let codec = stream.codec.flatten();
  let display_title = stream.display_title.flatten();
  let fallback_label = match (language.as_deref(), codec.as_deref()) {
    (Some(language), Some(codec)) => format!("{language} · {codec}"),
    (Some(language), None) => language.to_string(),
    (None, Some(codec)) => codec.to_string(),
    (None, None) => format!("Stream {index}"),
  };

  Some(VideoPlaybackStreamOption {
    index,
    label: display_title.unwrap_or(fallback_label),
    language,
    codec,
    is_default: stream.is_default.unwrap_or(false),
    is_external: stream.is_external.unwrap_or(false),
  })
}

fn map_video_library_shortcut(
  server_url: &str,
  item: jellyfin_api::models::BaseItemDto,
) -> Option<VideoLibraryShortcut> {
  let collection_type = match item.collection_type.flatten() {
    Some(jellyfin_api::models::CollectionType::Movies) => "movies",
    Some(jellyfin_api::models::CollectionType::Tvshows) => "tvshows",
    Some(jellyfin_api::models::CollectionType::Boxsets) => "boxsets",
    None | Some(jellyfin_api::models::CollectionType::Unknown)
      if matches!(
        item.r#type,
        Some(
          jellyfin_api::models::BaseItemKind::CollectionFolder
            | jellyfin_api::models::BaseItemKind::UserView
        )
      ) =>
    {
      "mixed"
    }
    _ => return None,
  };

  let id = jellyfin_id(item.id?);
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Jellyfin,
    server_url,
    artwork_url(
      server_url,
      &id,
      item.image_tags.flatten(),
      jellyfin_api::models::ImageType::Primary,
    ),
    ImageRefKind::Artwork,
  );

  Some(VideoLibraryShortcut {
    id,
    name: item
      .name
      .flatten()
      .unwrap_or_else(|| "Untitled".to_string()),
    collection_type: collection_type.to_string(),
    item_count: item.recursive_item_count.flatten(),
    artwork_image_id,
  })
}

fn artwork_url(
  server_url: &str,
  item_id: &str,
  image_tags: Option<std::collections::HashMap<String, String>>,
  image_type: jellyfin_api::models::ImageType,
) -> Option<String> {
  let image_type = image_type.to_string();
  let tag = image_tags?.get(&image_type)?.clone();
  Some(format!(
    "{}/Items/{}/Images/{}?tag={}",
    server_url, item_id, image_type, tag
  ))
}

fn image_id_for_tagged_artwork(
  provider: MediaServerProvider,
  server_url: &str,
  item_id: &str,
  image_type: &str,
  image_tag: Option<&str>,
) -> Option<String> {
  let tag = image_tag?;
  image_id_for_remote_url(
    provider,
    server_url,
    Some(format!(
      "{}/Items/{}/Images/{}?tag={}",
      server_url, item_id, image_type, tag
    )),
    ImageRefKind::Artwork,
  )
}

fn image_id_for_series_primary(
  provider: MediaServerProvider,
  server_url: &str,
  series_id: Option<&str>,
  series_primary_image_tag: Option<&str>,
) -> Option<String> {
  image_id_for_tagged_artwork(
    provider,
    server_url,
    series_id?,
    "Primary",
    series_primary_image_tag,
  )
}

fn parent_backdrop_url(
  server_url: &str,
  parent_backdrop_item_id: Option<&str>,
  parent_backdrop_tags: Option<&[String]>,
) -> Option<String> {
  let item_id = parent_backdrop_item_id?;
  let tag = parent_backdrop_tags?.first()?;
  Some(format!(
    "{}/Items/{}/Images/Backdrop/0?tag={}",
    server_url, item_id, tag
  ))
}

fn backdrop_url(
  server_url: &str,
  item_id: &str,
  backdrop_tags: Option<Vec<String>>,
  parent_backdrop_item_id: Option<String>,
  parent_backdrop_tags: Option<Vec<String>>,
) -> Option<String> {
  let (image_item_id, tag) = backdrop_tags
    .and_then(|tags| tags.into_iter().next())
    .map(|tag| (item_id.to_string(), tag))
    .or_else(|| {
      Some((
        parent_backdrop_item_id?,
        parent_backdrop_tags?.into_iter().next()?,
      ))
    })?;

  Some(format!(
    "{}/Items/{}/Images/Backdrop/0?tag={}",
    server_url, image_item_id, tag
  ))
}

fn nonnegative_u32(value: i32) -> Option<u32> {
  u32::try_from(value).ok()
}

/// Keep only a usable frame rate: positive and finite. Zero, negative and
/// non-finite probe values are treated as unknown rather than displayed.
fn positive_frame_rate(rate: Option<f32>) -> Option<f32> {
  rate.filter(|rate| rate.is_finite() && *rate > 0.0)
}

fn image_id_for_remote_url(
  provider: MediaServerProvider,
  server_url: &str,
  remote_url: Option<String>,
  kind: ImageRefKind,
) -> Option<String> {
  remote_url.and_then(
    |url| match image_id_for_url(provider, server_url, url, kind) {
      Ok(image_id) => Some(image_id),
      Err(err) => {
        log::warn!("Failed to create image reference: {}", err);
        None
      }
    },
  )
}

fn ticks_to_seconds(ticks: i64) -> f64 {
  ticks as f64 / 10_000_000.0
}

fn session_base_url(server_url: &str) -> Option<url::Url> {
  let url = url::Url::parse(server_url).ok()?;
  (matches!(url.scheme(), "http" | "https")
    && url.host_str().is_some()
    && url.username().is_empty()
    && url.password().is_none()
    && url.query().is_none()
    && url.fragment().is_none()
    && url_path_is_safe(&url))
  .then_some(url)
}

fn session_scoped_url(server_url: &str, path_or_url: &str) -> Option<url::Url> {
  if !raw_url_path_is_safe(path_or_url) {
    return None;
  }
  let base = session_base_url(server_url)?;
  let candidate = if path_or_url.starts_with("//") {
    base.join(path_or_url).ok()?
  } else if let Ok(absolute) = url::Url::parse(path_or_url) {
    absolute
  } else {
    let mut directory_base = base.clone();
    if !directory_base.path().ends_with('/') {
      let mut path = directory_base.path().to_string();
      path.push('/');
      directory_base.set_path(&path);
    }
    directory_base
      .join(path_or_url.trim_start_matches('/'))
      .ok()?
  };

  session_url_contains(&base, &candidate).then_some(candidate)
}

fn session_url_contains(base: &url::Url, candidate: &url::Url) -> bool {
  if !matches!(candidate.scheme(), "http" | "https")
    || !candidate.username().is_empty()
    || candidate.password().is_some()
    || candidate.fragment().is_some()
    || base.scheme() != candidate.scheme()
    || base.host() != candidate.host()
    || base.port_or_known_default() != candidate.port_or_known_default()
  {
    return false;
  }

  if !url_path_is_safe(candidate) {
    return false;
  }

  let base_path = base.path().trim_end_matches('/');
  base_path.is_empty()
    || candidate.path() == base_path
    || candidate
      .path()
      .strip_prefix(base_path)
      .is_some_and(|suffix| suffix.starts_with('/'))
}

fn url_path_is_safe(url: &url::Url) -> bool {
  path_segments_are_safe(url.path())
}

fn raw_url_path_is_safe(path_or_url: &str) -> bool {
  let without_fragment = path_or_url.split('#').next().unwrap_or_default();
  let without_query = without_fragment.split('?').next().unwrap_or_default();
  let path = without_query
    .split_once("://")
    .and_then(|(_, authority_and_path)| {
      authority_and_path
        .find('/')
        .map(|at| &authority_and_path[at..])
    })
    .unwrap_or(without_query);
  path_segments_are_safe(path)
}

fn path_segments_are_safe(path: &str) -> bool {
  !path.split('/').any(|segment| {
    let segment = segment.to_ascii_lowercase();
    segment.contains("%2f")
      || segment.contains("%5c")
      || matches!(segment.replace("%2e", ".").as_str(), "." | "..")
  })
}

// Jellyfin 12 disables legacy authorization, including the underscored query key.
fn api_key_parameter(provider: MediaServerProvider) -> &'static str {
  match provider {
    MediaServerProvider::Jellyfin => "ApiKey",
    MediaServerProvider::Emby => "api_key",
  }
}

fn append_api_key_if_missing(url: &mut url::Url, token: &str, provider: MediaServerProvider) {
  let parameter = api_key_parameter(provider);
  if url
    .query_pairs()
    .any(|(key, _)| key.eq_ignore_ascii_case(parameter))
  {
    return;
  }

  if provider == MediaServerProvider::Jellyfin
    && url
      .query_pairs()
      .any(|(key, _)| key.eq_ignore_ascii_case("api_key"))
  {
    // Older servers may return token-bearing URLs using the legacy spelling.
    let pairs: Vec<_> = url
      .query_pairs()
      .map(|(key, value)| (key.into_owned(), value.into_owned()))
      .collect();
    url
      .query_pairs_mut()
      .clear()
      .extend_pairs(pairs.iter().map(|(key, value)| {
        (
          if key.eq_ignore_ascii_case("api_key") {
            parameter
          } else {
            key.as_str()
          },
          value.as_str(),
        )
      }));
    return;
  }

  url.query_pairs_mut().append_pair(parameter, token);
}

struct EmbyBrowseItemsQuery {
  library_id: Option<String>,
  collection_type: VideoLibraryKind,
  search_term: Option<String>,
  start_index: i32,
  limit: i32,
  sort: VideoLibrarySort,
  sort_direction: VideoLibrarySortDirection,
  played_filter: VideoLibraryPlayedFilter,
  favorites_only: bool,
}

struct EmbySearchItemsQuery {
  query: String,
  start_index: i32,
  limit: i32,
}

async fn emby_continue_watching_items(
  client: &JellyfinClient,
  server_url: &str,
  user_id: &str,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let query = vec![
    ("StartIndex", "0".to_string()),
    ("Limit", "12".to_string()),
    ("MediaTypes", "Video".to_string()),
    ("IncludeItemTypes", "Movie,Episode".to_string()),
    ("Fields", emby_home_fields()),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    (
      "EnableImageTypes",
      "Thumb,Primary,Backdrop,Logo".to_string(),
    ),
  ];
  let response = client
    .get_with_query::<emby_api::models::QueryResultBaseItemDto>(
      &format!("/Users/{user_id}/Items/Resume"),
      &query,
    )
    .await?;

  Ok(
    response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_continue_watching_item(server_url, item))
      .collect(),
  )
}

async fn emby_next_up_items(
  client: &JellyfinClient,
  server_url: &str,
  user_id: &str,
  series_id: Option<&str>,
  limit: i32,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let mut query = vec![
    ("UserId", user_id.to_string()),
    ("StartIndex", "0".to_string()),
    ("Limit", limit.to_string()),
    ("Fields", emby_home_fields()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    (
      "EnableImageTypes",
      "Primary,Thumb,Backdrop,Logo".to_string(),
    ),
    ("EnableUserData", "true".to_string()),
    ("EnableResumable", "true".to_string()),
    ("EnableRewatching", "false".to_string()),
  ];
  if let Some(series_id) = series_id {
    query.push(("SeriesId", series_id.to_string()));
  }

  let response = client
    .get_with_query::<emby_api::models::QueryResultBaseItemDto>("/Shows/NextUp", &query)
    .await?;

  Ok(
    response
      .items
      .unwrap_or_default()
      .into_iter()
      .filter_map(|item| map_emby_video_home_item(server_url, item, "Primary"))
      .collect(),
  )
}

async fn emby_latest_video_items(
  client: &JellyfinClient,
  server_url: &str,
  user_id: &str,
  library_id: &str,
) -> Result<Vec<VideoLibraryItem>, JellyfinError> {
  let query = vec![
    ("ParentId", library_id.to_string()),
    ("Limit", "16".to_string()),
    ("Fields", "PrimaryImageAspectRatio,Path".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    (
      "EnableImageTypes",
      "Primary,Backdrop,Thumb,Logo".to_string(),
    ),
    ("EnableUserData", "true".to_string()),
    ("GroupItems", "true".to_string()),
  ];
  let items = client
    .get_with_query::<Vec<emby_api::models::BaseItemDto>>(
      &format!("/Users/{user_id}/Items/Latest"),
      &query,
    )
    .await?;

  Ok(normalize_latest_video_items(items.into_iter().filter_map(
    |item| map_emby_video_home_item(server_url, item, "Primary"),
  )))
}

fn emby_browse_items_query(query: EmbyBrowseItemsQuery) -> Vec<(&'static str, String)> {
  let sort_by = match query.sort {
    VideoLibrarySort::Title => "SortName",
    VideoLibrarySort::RecentlyAdded => "DateCreated",
    VideoLibrarySort::ReleaseDate => "PremiereDate",
  };
  let sort_order = match query.sort_direction {
    VideoLibrarySortDirection::Ascending => "Ascending",
    VideoLibrarySortDirection::Descending => "Descending",
  };
  let include_item_types = match query.collection_type {
    VideoLibraryKind::Movies => "Movie",
    VideoLibraryKind::TvShows => "Series",
    VideoLibraryKind::Mixed => "Movie,Series",
    VideoLibraryKind::BoxSets => "BoxSet",
  };
  let mut params = vec![
    ("StartIndex", query.start_index.to_string()),
    ("Limit", query.limit.to_string()),
    ("Recursive", "true".to_string()),
    ("IncludeItemTypes", include_item_types.to_string()),
    ("SortBy", sort_by.to_string()),
    ("SortOrder", sort_order.to_string()),
    ("Fields", emby_home_fields()),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    ("EnableImageTypes", "Primary,Logo".to_string()),
    ("EnableTotalRecordCount", "true".to_string()),
    ("GroupItemsIntoCollections", "false".to_string()),
  ];
  if let Some(library_id) = query.library_id {
    params.push(("ParentId", library_id));
  }
  if matches!(query.collection_type, VideoLibraryKind::Movies) {
    params.push(("MediaTypes", "Video".to_string()));
  }
  if let Some(search_term) = query.search_term {
    params.push(("SearchTerm", search_term));
  }
  match query.played_filter {
    VideoLibraryPlayedFilter::All => {}
    VideoLibraryPlayedFilter::Played => params.push(("IsPlayed", "true".to_string())),
    VideoLibraryPlayedFilter::Unplayed => params.push(("IsPlayed", "false".to_string())),
  }
  if query.favorites_only {
    params.push(("IsFavorite", "true".to_string()));
  }
  params
}

fn emby_collection_items_query(
  collection_id: &str,
  start_index: i32,
  limit: i32,
) -> Vec<(&'static str, String)> {
  // Direct members only; omit SortBy/SortOrder so Emby honors DisplayOrder.
  vec![
    ("ParentId", collection_id.to_string()),
    ("StartIndex", start_index.to_string()),
    ("Limit", limit.to_string()),
    ("Recursive", "false".to_string()),
    (
      "IncludeItemTypes",
      "Movie,Series,Episode,BoxSet".to_string(),
    ),
    ("Fields", emby_home_fields()),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    (
      "EnableImageTypes",
      "Primary,Logo,Backdrop,Thumb".to_string(),
    ),
    ("EnableTotalRecordCount", "true".to_string()),
    ("GroupItemsIntoCollections", "false".to_string()),
  ]
}

fn emby_root_video_items_query(start_index: i32, limit: i32) -> Vec<(&'static str, String)> {
  vec![
    ("StartIndex", start_index.to_string()),
    ("Limit", limit.to_string()),
    ("Recursive", "true".to_string()),
    ("IncludeItemTypes", "Movie,Series,Episode".to_string()),
    ("Fields", emby_home_fields()),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    (
      "EnableImageTypes",
      "Primary,Logo,Backdrop,Thumb".to_string(),
    ),
    ("EnableTotalRecordCount", "true".to_string()),
    ("GroupItemsIntoCollections", "false".to_string()),
  ]
}

fn emby_favorites_items_query(start_index: i32, limit: i32) -> Vec<(&'static str, String)> {
  let mut query = emby_root_video_items_query(start_index, limit);
  query.extend([
    ("IsFavorite", "true".to_string()),
    ("SortBy", "SortName".to_string()),
    ("SortOrder", "Ascending".to_string()),
  ]);
  query
}

fn emby_video_items_by_ids_query(item_ids: &[String]) -> Vec<(&'static str, String)> {
  let limit = i32::try_from(item_ids.len()).unwrap_or(MAX_VIDEO_ITEM_BATCH_SIZE as i32);
  let mut query = emby_root_video_items_query(0, limit);
  query.push(("Ids", item_ids.join(",")));
  query
}

fn emby_search_items_query(query: EmbySearchItemsQuery) -> Vec<(&'static str, String)> {
  let mut params = emby_root_video_items_query(query.start_index, query.limit);
  params.extend([
    ("SearchTerm", query.query),
    ("SortBy", "SortName".to_string()),
    ("SortOrder", "Ascending".to_string()),
  ]);
  params
}

fn emby_detail_query() -> Vec<(&'static str, String)> {
  vec![
    (
      "Fields",
      "Overview,Genres,PrimaryImageAspectRatio,People,MediaSources,MediaStreams".to_string(),
    ),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    ("EnableImageTypes", "Primary,Logo,Backdrop".to_string()),
  ]
}

fn emby_streams_query() -> Vec<(&'static str, String)> {
  vec![("Fields", "MediaStreams".to_string())]
}

fn emby_season_query(user_id: &str) -> Vec<(&'static str, String)> {
  vec![
    ("UserId", user_id.to_string()),
    ("Fields", emby_home_fields()),
    ("IsMissing", "false".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    ("EnableImageTypes", "Primary".to_string()),
    ("EnableUserData", "true".to_string()),
    ("IncludeItemTypes", "Season".to_string()),
  ]
}

fn emby_episodes_query(
  user_id: &str,
  season_id: Option<&str>,
  season_number: Option<i32>,
  start_index: i32,
  limit: i32,
) -> Vec<(&'static str, String)> {
  let mut params = vec![
    ("UserId", user_id.to_string()),
    ("StartIndex", start_index.to_string()),
    ("Limit", limit.to_string()),
    ("Fields", emby_home_fields()),
    ("IsMissing", "false".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    ("EnableImageTypes", "Primary,Logo".to_string()),
    ("EnableUserData", "true".to_string()),
    ("IncludeItemTypes", "Episode".to_string()),
    ("SortBy", "ParentIndexNumber,IndexNumber".to_string()),
    ("SortOrder", "Ascending".to_string()),
    ("EnableTotalRecordCount", "true".to_string()),
  ];
  if let Some(season_id) = season_id {
    params.push(("SeasonId", season_id.to_string()));
    params.push(("ParentId", season_id.to_string()));
  }
  if let Some(season_number) = season_number {
    params.push(("Season", season_number.to_string()));
  }
  params
}

fn emby_similar_video_query(user_id: &str) -> Vec<(&'static str, String)> {
  vec![
    ("Limit", "12".to_string()),
    ("Fields", emby_home_fields()),
    ("UserId", user_id.to_string()),
    ("EnableUserData", "true".to_string()),
    ("EnableImages", "true".to_string()),
    ("ImageTypeLimit", "1".to_string()),
    ("EnableImageTypes", "Primary".to_string()),
  ]
}

fn emby_home_fields() -> String {
  "PrimaryImageAspectRatio,Overview,DateCreated".to_string()
}

fn jellyfin_detail_metadata(
  server_url: &str,
  item: &jellyfin_api::models::BaseItemDto,
) -> VideoDetailMetadata {
  let people = item
    .people
    .as_ref()
    .and_then(|people| people.as_ref())
    .map(|people| people.as_slice())
    .unwrap_or_default();

  VideoDetailMetadata {
    community_rating: item.community_rating.flatten(),
    official_rating: item
      .official_rating
      .as_ref()
      .and_then(|rating| rating.as_ref())
      .map(|rating| rating.trim().to_string())
      .filter(|rating| !rating.is_empty()),
    creators: dedupe_preserving_order(
      people
        .iter()
        .filter(|person| {
          matches!(
            person.r#type,
            Some(
              jellyfin_api::models::PersonKind::Director
                | jellyfin_api::models::PersonKind::Creator
            )
          )
        })
        .filter_map(|person| person.name.as_ref().and_then(|name| name.as_ref())),
    ),
    cast: cast_preserving_order(
      MediaServerProvider::Jellyfin,
      server_url,
      people
        .iter()
        .filter(|person| matches!(person.r#type, Some(jellyfin_api::models::PersonKind::Actor)))
        .filter_map(|person| {
          Some((
            person.name.as_ref()?.as_deref()?,
            person.role.as_ref().and_then(|role| role.as_deref()),
            person.id.map(jellyfin_id),
            person
              .primary_image_tag
              .as_ref()
              .and_then(|tag| tag.as_deref()),
          ))
        }),
    ),
  }
}

fn emby_detail_metadata(
  server_url: &str,
  item: &emby_api::models::BaseItemDto,
) -> VideoDetailMetadata {
  let people = item.people.as_deref().unwrap_or_default();

  VideoDetailMetadata {
    community_rating: item.community_rating.flatten(),
    official_rating: item
      .official_rating
      .as_ref()
      .map(|rating| rating.trim().to_string())
      .filter(|rating| !rating.is_empty()),
    creators: dedupe_preserving_order(
      people
        .iter()
        .filter(|person| matches!(person.r#type, Some(emby_api::models::PersonType::Director)))
        .filter_map(|person| person.name.as_ref()),
    ),
    cast: cast_preserving_order(
      MediaServerProvider::Emby,
      server_url,
      people
        .iter()
        .filter(|person| matches!(person.r#type, Some(emby_api::models::PersonType::Actor)))
        .filter_map(|person| {
          Some((
            person.name.as_deref()?,
            person.role.as_deref(),
            person.id.as_deref(),
            person.primary_image_tag.as_deref(),
          ))
        }),
    ),
  }
}

fn cast_preserving_order<'a>(
  provider: MediaServerProvider,
  server_url: &str,
  people: impl Iterator<
    Item = (
      &'a str,
      Option<&'a str>,
      Option<impl AsRef<str>>,
      Option<&'a str>,
    ),
  >,
) -> Vec<VideoCastMember> {
  let mut seen = HashSet::new();
  people
    .filter_map(|(name, role, id, image_tag)| {
      let name = name.trim();
      let role = role.map(str::trim).filter(|role| !role.is_empty());
      if name.is_empty() || !seen.insert((name, role)) {
        return None;
      }
      let image_id = id
        .as_ref()
        .map(AsRef::as_ref)
        .filter(|id| !id.trim().is_empty())
        .and_then(|id| {
          image_id_for_tagged_artwork(
            provider,
            server_url,
            id,
            "Primary",
            image_tag.filter(|tag| !tag.trim().is_empty()),
          )
        });
      Some(VideoCastMember {
        name: name.to_owned(),
        role: role.map(ToOwned::to_owned),
        image_id,
      })
    })
    .collect()
}

fn dedupe_preserving_order<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
  let mut seen = std::collections::HashSet::new();
  names
    .map(|name| name.trim())
    .filter(|name| !name.is_empty())
    .filter(|name| seen.insert(*name))
    .map(ToOwned::to_owned)
    .collect()
}

fn map_emby_continue_watching_item(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoLibraryItem> {
  map_emby_video_home_item(server_url, item, "Primary")
}

fn map_emby_video_home_item(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
  image_type: &str,
) -> Option<VideoLibraryItem> {
  let id = item.id?;
  let item_type = item.r#type?;
  let is_episode = item_type == "Episode";
  let is_season = item_type.eq_ignore_ascii_case("Season");
  let user_data = item.user_data.as_deref();
  let image_tags = item.image_tags;
  let episode_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        &id,
        "Thumb",
        image_tags
          .as_ref()
          .and_then(|tags| tags.get("Thumb"))
          .map(String::as_str),
      )
    })
    .flatten();
  let parent_logo_image_id = || {
    item.parent_logo_item_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        parent_id,
        "Logo",
        item.parent_logo_image_tag.as_deref(),
      )
    })
  };
  let own_logo_image_id = || {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let logo_image_id = if is_episode {
    parent_logo_image_id()
  } else if is_season {
    own_logo_image_id().or_else(parent_logo_image_id)
  } else {
    own_logo_image_id()
  };
  let season_poster_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        item.primary_image_item_id.as_deref()?,
        "Primary",
        item.primary_image_tag.as_deref(),
      )
    })
    .flatten();
  let artwork_image_id = if is_episode {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      &id,
      "Primary",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Primary"))
        .map(String::as_str),
    )
  } else {
    image_id_for_remote_url(
      MediaServerProvider::Emby,
      server_url,
      emby_artwork_url(
        server_url,
        &id,
        image_tags,
        item.primary_image_item_id,
        item.primary_image_tag,
        image_type,
      ),
      ImageRefKind::Artwork,
    )
  };
  let parent_backdrop_item_id = item.parent_backdrop_item_id;
  let parent_backdrop_image_tags = item.parent_backdrop_image_tags;
  let series_backdrop_image_id = is_episode
    .then(|| {
      image_id_for_remote_url(
        MediaServerProvider::Emby,
        server_url,
        parent_backdrop_url(
          server_url,
          parent_backdrop_item_id.as_deref(),
          parent_backdrop_image_tags.as_deref(),
        ),
        ImageRefKind::Backdrop,
      )
    })
    .flatten();
  let has_own_backdrop_tags = item
    .backdrop_image_tags
    .as_ref()
    .is_some_and(|tags| !tags.is_empty());
  let has_parent_backdrop_id = parent_backdrop_item_id.is_some();
  let parent_backdrop_tag_count = parent_backdrop_image_tags.as_ref().map_or(0, Vec::len);
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags,
      parent_backdrop_item_id,
      parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );
  if backdrop_image_id.is_none() {
    log::debug!(
      "Emby {item_type} home item mapped without a backdrop image reference: \
      own_tags={has_own_backdrop_tags}, parent_id={has_parent_backdrop_id}, \
      parent_tags={parent_backdrop_tag_count}"
    );
  }
  let series_id = item.series_id;
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Emby,
    server_url,
    series_id.as_deref(),
    item.series_primary_image_tag.as_deref(),
  );
  let series_thumb_image_id = (is_episode
    && item.parent_thumb_item_id.as_deref() == series_id.as_deref())
  .then(|| {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      series_id.as_deref()?,
      "Thumb",
      item.parent_thumb_image_tag.as_deref(),
    )
  })
  .flatten();

  Some(VideoLibraryItem {
    community_rating: item.community_rating.flatten(),
    // Emby only documents recursive descendants, not an episode-only count.
    episode_count: None,
    last_played_date: user_data
      .and_then(|data| data.last_played_date.flatten())
      .map(|date| date.to_rfc3339()),
    id,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    item_type,
    series_id,
    series_name: item.series_name,
    season_number: item.parent_index_number.flatten(),
    episode_number: item.index_number.flatten(),
    index_number_end: item.index_number_end.flatten().and_then(nonnegative_u32),
    production_year: item.production_year.flatten(),
    premiere_date: item.premiere_date.flatten().map(|date| date.to_rfc3339()),
    end_year: item.end_date.flatten().map(|date| date.year()),
    series_continuing: item.status.as_deref() == Some("Continuing"),
    unplayed_item_count: user_data
      .and_then(|data| data.unplayed_item_count.flatten())
      .and_then(nonnegative_u32),
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    resume_position_seconds: user_data
      .and_then(|data| data.playback_position_ticks)
      .map(ticks_to_seconds),
    played_percentage: user_data.and_then(|data| data.played_percentage.flatten()),
    played: user_data.and_then(|data| data.played).unwrap_or(false),
    favorite: user_data.and_then(|data| data.is_favorite).unwrap_or(false),
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    series_poster_image_id,
    episode_thumb_image_id,
    series_thumb_image_id,
    series_backdrop_image_id,
    season_poster_image_id,
    overview: None,
  })
}

fn map_emby_video_library_item(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoLibraryItem> {
  let id = item.id?;
  let item_type = item.r#type?;
  let is_episode = item_type == "Episode";
  let is_season = item_type.eq_ignore_ascii_case("Season");
  let user_data = item.user_data.as_deref();
  let image_tags = item.image_tags;
  let episode_thumb_image_id = is_episode
    .then(|| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        &id,
        "Thumb",
        image_tags
          .as_ref()
          .and_then(|tags| tags.get("Thumb"))
          .map(String::as_str),
      )
    })
    .flatten();
  let parent_logo_image_id = || {
    item.parent_logo_item_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        parent_id,
        "Logo",
        item.parent_logo_image_tag.as_deref(),
      )
    })
  };
  let own_logo_image_id = || {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let logo_image_id = if is_episode {
    parent_logo_image_id()
  } else if is_season {
    own_logo_image_id().or_else(parent_logo_image_id)
  } else {
    own_logo_image_id()
  };
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    emby_artwork_url(
      server_url,
      &id,
      image_tags,
      item.primary_image_item_id,
      item.primary_image_tag,
      "Primary",
    ),
    ImageRefKind::Artwork,
  );
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Emby,
    server_url,
    item.series_id.as_deref(),
    item.series_primary_image_tag.as_deref(),
  );
  let series_thumb_image_id = (is_episode
    && item.parent_thumb_item_id.as_deref() == item.series_id.as_deref())
  .then(|| {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      item.series_id.as_deref()?,
      "Thumb",
      item.parent_thumb_image_tag.as_deref(),
    )
  })
  .flatten();
  let parent_backdrop_item_id = item.parent_backdrop_item_id;
  let parent_backdrop_image_tags = item.parent_backdrop_image_tags;
  let series_backdrop_image_id = is_episode
    .then(|| {
      image_id_for_remote_url(
        MediaServerProvider::Emby,
        server_url,
        parent_backdrop_url(
          server_url,
          parent_backdrop_item_id.as_deref(),
          parent_backdrop_image_tags.as_deref(),
        ),
        ImageRefKind::Backdrop,
      )
    })
    .flatten();
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags,
      parent_backdrop_item_id,
      parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );

  let played = user_data.and_then(|data| data.played).unwrap_or(false);
  let resume_ticks = user_data
    .and_then(|data| data.playback_position_ticks)
    .filter(|&ticks| ticks > 0);
  let resume_position_seconds = if played {
    None
  } else {
    resume_ticks.map(ticks_to_seconds)
  };

  let overview = item.overview;

  Some(VideoLibraryItem {
    community_rating: item.community_rating.flatten(),
    // Emby only documents recursive descendants, not an episode-only count.
    episode_count: None,
    last_played_date: user_data
      .and_then(|data| data.last_played_date.flatten())
      .map(|date| date.to_rfc3339()),
    id,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    item_type,
    end_year: item.end_date.flatten().map(|date| date.year()),
    series_continuing: item.status.as_deref() == Some("Continuing"),
    unplayed_item_count: user_data
      .and_then(|data| data.unplayed_item_count.flatten())
      .and_then(nonnegative_u32),
    production_year: item.production_year.flatten(),
    premiere_date: item.premiere_date.flatten().map(|date| date.to_rfc3339()),
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    played,
    favorite: user_data.and_then(|data| data.is_favorite).unwrap_or(false),
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    series_poster_image_id,
    episode_thumb_image_id,
    series_thumb_image_id,
    series_backdrop_image_id,
    season_number: item.parent_index_number.flatten(),
    season_poster_image_id: None,
    episode_number: item.index_number.flatten(),
    series_id: item.series_id,
    index_number_end: item.index_number_end.flatten().and_then(nonnegative_u32),
    series_name: item.series_name,
    resume_position_seconds,
    played_percentage: user_data.and_then(|data| data.played_percentage.flatten()),
    overview,
  })
}

fn map_emby_video_show_detail(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoShowDetail> {
  if item.r#type.as_deref()? != "Series" {
    return None;
  }

  let metadata = emby_detail_metadata(server_url, &item);

  let id = item.id?;
  let user_data = item.user_data.as_deref();
  let image_tags = item.image_tags;
  let logo_image_id = image_id_for_tagged_artwork(
    MediaServerProvider::Emby,
    server_url,
    &id,
    "Logo",
    image_tags
      .as_ref()
      .and_then(|tags| tags.get("Logo"))
      .map(String::as_str),
  );
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    emby_artwork_url(
      server_url,
      &id,
      image_tags,
      item.primary_image_item_id,
      item.primary_image_tag,
      "Primary",
    ),
    ImageRefKind::Artwork,
  );
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags,
      item.parent_backdrop_item_id,
      item.parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );

  Some(VideoShowDetail {
    id,
    original_language: None,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    overview: item.overview,
    production_year: item.production_year.flatten(),
    genres: item.genres.unwrap_or_default(),
    played: user_data.and_then(|data| data.played).unwrap_or(false),
    favorite: user_data.and_then(|data| data.is_favorite).unwrap_or(false),
    can_play: false,
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    next_episode: None,
    seasons: Vec::new(),
    metadata,
  })
}

fn map_emby_video_season(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoSeason> {
  let id = item.id?;
  let user_data = item.user_data.as_deref();
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    emby_artwork_url(
      server_url,
      &id,
      item.image_tags,
      item.primary_image_item_id,
      item.primary_image_tag,
      "Primary",
    ),
    ImageRefKind::Artwork,
  );

  Some(VideoSeason {
    id,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    season_number: item.index_number.flatten(),
    played: user_data.and_then(|data| data.played).unwrap_or(false),
    favorite: user_data.and_then(|data| data.is_favorite).unwrap_or(false),
    artwork_image_id,
  })
}

fn map_emby_video_media_info(item: &emby_api::models::BaseItemDto) -> VideoMediaInfo {
  let media_sources = item.media_sources.as_ref();
  let media_source = media_sources.and_then(|sources| sources.first());
  // A present source owns its stream list: when its MediaStreams field is
  // absent the tracks are unknown, never merged from the item-level list.
  let source_streams = media_source.map(|source| source.media_streams.as_deref());
  let (streams, streams_known) = match source_streams {
    Some(streams) => (streams.unwrap_or_default(), streams.is_some()),
    None => {
      let item_streams = item.media_streams.as_deref();
      (item_streams.unwrap_or_default(), item_streams.is_some())
    }
  };
  let video_stream = streams.iter().find(|stream| {
    matches!(
      stream.r#type,
      Some(emby_api::models::MediaStreamType::Video)
    )
  });

  VideoMediaInfo {
    container: media_source.and_then(|source| source.container.clone()),
    size_bytes: media_source
      .and_then(|source| source.size.flatten())
      .and_then(|size| u64::try_from(size).ok()),
    bitrate_bps: media_source
      .and_then(|source| source.bitrate.flatten())
      .and_then(|bitrate| u64::try_from(bitrate).ok()),
    video_codec: video_stream.and_then(|stream| stream.codec.clone()),
    video_width: video_stream
      .and_then(|stream| stream.width.flatten())
      .and_then(nonnegative_u32),
    video_height: video_stream
      .and_then(|stream| stream.height.flatten())
      .and_then(nonnegative_u32),
    video_frame_rate: video_stream.and_then(|stream| {
      positive_frame_rate(stream.average_frame_rate.flatten())
        .or_else(|| positive_frame_rate(stream.real_frame_rate.flatten()))
    }),
    video_range: video_stream
      .and_then(|stream| stream.video_range.as_ref())
      .map(|range| range.replace("DOVI", "DoVi")),
    media_source_count: media_sources.map_or(0, |sources| sources.len() as u32),
    streams_known,
    audio_streams: streams
      .iter()
      .filter(|stream| {
        matches!(
          stream.r#type,
          Some(emby_api::models::MediaStreamType::Audio)
        )
      })
      .map(map_emby_video_stream_info)
      .collect(),
    subtitle_streams: streams
      .iter()
      .filter(|stream| {
        matches!(
          stream.r#type,
          Some(emby_api::models::MediaStreamType::Subtitle)
        )
      })
      .map(map_emby_video_stream_info)
      .collect(),
  }
}

fn map_emby_video_stream_info(stream: &emby_api::models::MediaStream) -> VideoStreamInfo {
  VideoStreamInfo {
    index: stream.index,
    codec: stream.codec.clone(),
    language: stream.language.clone(),
    channels: stream.channels.flatten().and_then(nonnegative_u32),
    channel_layout: stream.channel_layout.clone(),
    is_default: stream.is_default.unwrap_or(false),
    display_title: stream.display_title.clone(),
  }
}

fn map_emby_video_item_detail(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoItemDetail> {
  if !matches!(item.r#type.as_deref()?, "Movie" | "Episode" | "BoxSet") {
    return None;
  }
  let is_boxset = item.r#type.as_deref() == Some("BoxSet");

  let metadata = emby_detail_metadata(server_url, &item);
  let media_info = map_emby_video_media_info(&item);
  let item_type = item.r#type?;

  let id = item.id?;
  let user_data = item.user_data.as_deref();
  let resume_position_seconds = user_data
    .and_then(|data| data.playback_position_ticks)
    .map(ticks_to_seconds);
  let played = user_data.and_then(|data| data.played).unwrap_or(false);
  let image_tags = item.image_tags;
  let logo_image_id = if item_type == "Episode" {
    item.parent_logo_item_id.as_deref().and_then(|parent_id| {
      image_id_for_tagged_artwork(
        MediaServerProvider::Emby,
        server_url,
        parent_id,
        "Logo",
        item.parent_logo_image_tag.as_deref(),
      )
    })
  } else {
    image_id_for_tagged_artwork(
      MediaServerProvider::Emby,
      server_url,
      &id,
      "Logo",
      image_tags
        .as_ref()
        .and_then(|tags| tags.get("Logo"))
        .map(String::as_str),
    )
  };
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    emby_artwork_url(
      server_url,
      &id,
      image_tags,
      item.primary_image_item_id,
      item.primary_image_tag,
      "Primary",
    ),
    ImageRefKind::Artwork,
  );
  let has_own_backdrop_tags = item
    .backdrop_image_tags
    .as_ref()
    .is_some_and(|tags| !tags.is_empty());
  let has_parent_backdrop_id = item.parent_backdrop_item_id.is_some();
  let parent_backdrop_tag_count = item.parent_backdrop_image_tags.as_ref().map_or(0, Vec::len);
  let backdrop_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    backdrop_url(
      server_url,
      &id,
      item.backdrop_image_tags,
      item.parent_backdrop_item_id,
      item.parent_backdrop_image_tags,
    ),
    ImageRefKind::Backdrop,
  );
  if backdrop_image_id.is_none() {
    log::debug!(
      "Emby {item_type} detail mapped without a backdrop image reference: \
      own_tags={has_own_backdrop_tags}, parent_id={has_parent_backdrop_id}, \
      parent_tags={parent_backdrop_tag_count}"
    );
  }
  let series_poster_image_id = image_id_for_series_primary(
    MediaServerProvider::Emby,
    server_url,
    item.series_id.as_deref(),
    item.series_primary_image_tag.as_deref(),
  );

  Some(VideoItemDetail {
    id,
    original_language: None,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    item_type,
    overview: item.overview,
    production_year: item.production_year.flatten(),
    runtime_seconds: item.run_time_ticks.flatten().map(ticks_to_seconds),
    series_id: item.series_id,
    series_name: item.series_name,
    season_number: item.parent_index_number.flatten(),
    episode_number: item.index_number.flatten(),
    genres: item.genres.unwrap_or_default(),
    played,
    favorite: user_data.and_then(|data| data.is_favorite).unwrap_or(false),
    played_percentage: user_data.and_then(|data| data.played_percentage.flatten()),
    resume_position_seconds,
    can_resume: !is_boxset && resume_position_seconds.unwrap_or(0.0) > 0.0 && !played,
    can_play: !is_boxset,
    artwork_image_id,
    backdrop_image_id,
    logo_image_id,
    series_poster_image_id,
    media_info: (!is_boxset).then_some(media_info),
    metadata,
  })
}

fn map_emby_video_playback_streams(
  streams: Vec<emby_api::models::MediaStream>,
) -> (
  Vec<VideoPlaybackStreamOption>,
  Vec<VideoPlaybackStreamOption>,
) {
  let mut audio_streams = Vec::new();
  let mut subtitle_streams = Vec::new();

  for stream in streams {
    match stream.r#type {
      Some(emby_api::models::MediaStreamType::Audio) => {
        if let Some(option) = map_emby_video_playback_stream_option(stream) {
          audio_streams.push(option);
        }
      }
      Some(emby_api::models::MediaStreamType::Subtitle) => {
        if let Some(option) = map_emby_video_playback_stream_option(stream) {
          subtitle_streams.push(option);
        }
      }
      _ => {}
    }
  }

  (audio_streams, subtitle_streams)
}

fn map_emby_video_playback_stream_option(
  stream: emby_api::models::MediaStream,
) -> Option<VideoPlaybackStreamOption> {
  let index = stream.index?;
  let language = stream.language;
  let codec = stream.codec;
  let display_title = stream.display_title.or(stream.title);
  let fallback_label = match (language.as_deref(), codec.as_deref()) {
    (Some(language), Some(codec)) => format!("{language} · {codec}"),
    (Some(language), None) => language.to_string(),
    (None, Some(codec)) => codec.to_string(),
    (None, None) => format!("Stream {index}"),
  };

  Some(VideoPlaybackStreamOption {
    index,
    label: display_title.unwrap_or(fallback_label),
    language,
    codec,
    is_default: stream.is_default.unwrap_or(false),
    is_external: stream.is_external.unwrap_or(false),
  })
}

fn map_emby_video_library_shortcut(
  server_url: &str,
  item: emby_api::models::BaseItemDto,
) -> Option<VideoLibraryShortcut> {
  let collection_type = match item.collection_type.as_deref() {
    Some("movies") => "movies".to_string(),
    Some("tvshows") => "tvshows".to_string(),
    Some("boxsets") => "boxsets".to_string(),
    None | Some("") | Some("mixed")
      if matches!(
        item.r#type.as_deref(),
        Some("CollectionFolder" | "UserView")
      ) =>
    {
      "mixed".to_string()
    }
    _ => return None,
  };

  let id = item.id?;
  let artwork_image_id = image_id_for_remote_url(
    MediaServerProvider::Emby,
    server_url,
    emby_artwork_url(
      server_url,
      &id,
      item.image_tags,
      item.primary_image_item_id,
      item.primary_image_tag,
      "Primary",
    ),
    ImageRefKind::Artwork,
  );

  Some(VideoLibraryShortcut {
    id,
    name: item.name.unwrap_or_else(|| "Untitled".to_string()),
    collection_type,
    item_count: item.recursive_item_count.flatten(),
    artwork_image_id,
  })
}

fn map_emby_video_user_data_update(
  item_id: String,
  user_data: emby_api::models::UserItemDataDto,
) -> VideoUserDataUpdate {
  VideoUserDataUpdate {
    item_id,
    played: user_data.played.unwrap_or(false),
    favorite: user_data.is_favorite.unwrap_or(false),
  }
}

fn emby_artwork_url(
  server_url: &str,
  item_id: &str,
  image_tags: Option<std::collections::HashMap<String, String>>,
  primary_image_item_id: Option<String>,
  primary_image_tag: Option<String>,
  image_type: &str,
) -> Option<String> {
  let (image_item_id, tag) = image_tags
    .and_then(|tags| tags.get(image_type).cloned())
    .map(|tag| (item_id.to_string(), tag))
    .or_else(|| {
      (image_type == "Primary").then(|| {
        primary_image_tag.map(|tag| {
          (
            primary_image_item_id.unwrap_or_else(|| item_id.to_string()),
            tag,
          )
        })
      })?
    })?;

  Some(format!(
    "{}/Items/{}/Images/{}?tag={}",
    server_url, image_item_id, image_type, tag
  ))
}

#[cfg(feature = "native")]
impl Default for JellyfinClient {
  fn default() -> Self {
    Self::new()
  }
}

#[cfg(test)]
mod tests {
  use super::fake_server::{
    CapturedRequest, FakeMediaServer, FakeResponse, OffOriginTarget, EPISODE_3_ID, EPISODE_ID,
    MOVIES_LIB_ID, MOVIE_ID, SEASON_ID, SERIES_ID, SHOWS_LIB_ID, TMDB_EPISODE_ID, TMDB_MOVIE_ID,
    USER_ID,
  };
  use super::*;
  use crate::image_ref::ImageRefError;
  use serde_json::Value as Json;
  use std::sync::atomic::{AtomicUsize, Ordering};
  use std::sync::Arc;
  use std::time::Duration;
  use MediaServerProvider::{Emby, Jellyfin};

  const BOTH: [MediaServerProvider; 2] = [Jellyfin, Emby];

  fn strs<'a, T>(items: &'a [T], f: impl Fn(&'a T) -> &'a str) -> Vec<&'a str> {
    items.iter().map(f).collect()
  }

  fn assert_redacted(msg: &str, secrets: &[&str]) {
    for s in secrets {
      assert!(!msg.contains(s), "error leaked {s:?}: {msg}");
    }
  }

  fn http_err<T>(res: Result<T, JellyfinError>) -> String {
    match res {
      Err(e @ JellyfinError::HttpError(_)) => e.to_string(),
      other => panic!("expected HttpError, got ok={}", other.is_ok()),
    }
  }

  fn auth_err<T>(res: Result<T, JellyfinError>) -> String {
    match res {
      Err(e @ JellyfinError::AuthFailed(_)) => e.to_string(),
      other => panic!("expected AuthFailed, got ok={}", other.is_ok()),
    }
  }

  fn creds(p: MediaServerProvider, server_url: String, password: &str) -> Credentials {
    Credentials {
      provider: p,
      server_url,
      username: "Ada".into(),
      password: password.into(),
    }
  }

  fn session(p: MediaServerProvider, url: &str, tok: &str, dev: Option<&str>) -> SavedSession {
    SavedSession {
      provider: p,
      server_url: url.into(),
      access_token: tok.into(),
      user_id: USER_ID.into(),
      user_name: "Ada".into(),
      server_name: None,
      device_id: dev.map(str::to_owned),
    }
  }

  fn adopt(c: &JellyfinClient, p: MediaServerProvider, url: &str, tok: &str, dev: Option<&str>) {
    c.login()
      .adopt_validated_session(&session(p, url, tok, dev));
  }

  fn browse_req(
    id: &str,
    kind: VideoLibraryKind,
    start: i32,
    limit: i32,
  ) -> VideoLibraryPageRequest {
    VideoLibraryPageRequest {
      library_id: id.into(),
      collection_type: kind,
      start_index: start,
      limit,
      sort: VideoLibrarySort::Title,
      sort_direction: VideoLibrarySortDirection::Ascending,
      played_filter: VideoLibraryPlayedFilter::All,
      favorites_only: false,
      filters: VideoLibraryFilters::default(),
    }
  }

  fn season_page(start_index: i32, limit: i32) -> VideoSeasonEpisodesPageRequest {
    VideoSeasonEpisodesPageRequest {
      series_id: SERIES_ID.into(),
      season_id: Some(SEASON_ID.into()),
      season_number: Some(1),
      start_index,
      limit,
    }
  }

  fn media_src(ds_url: Option<&str>, add_key: Option<bool>) -> MediaSource {
    let raw =
      r#"{"Id":"source-1","Protocol":"Http","Container":"mp4","SupportsDirectStream":true}"#;
    let mut s: MediaSource = serde_json::from_str(raw).unwrap();
    s.direct_stream_url = ds_url.map(str::to_owned);
    s.add_api_key_to_direct_stream_url = add_key;
    s
  }

  fn tmdb_store(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("jp-tmdb-{}-{name}.json", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
  }

  async fn tmdb_lang(c: &JellyfinClient, id: &str) -> Option<String> {
    c.library()
      .playback_audio_context(id)
      .await
      .unwrap()
      .original_language
  }

  #[tokio::test]
  async fn auth_password_and_emby_discovery_establish_validated_sessions() {
    let pw = "correct horse battery staple";
    let jf = FakeMediaServer::start(Jellyfin).await;
    let c = JellyfinClient::new();
    let req = creds(Jellyfin, jf.url(), pw);
    c.authenticate(&req).await.unwrap();
    assert!(c.get_saved_session().unwrap().server_name.as_deref() == Some("Jellyfin Home"));
    let reqs = jf.take_requests();
    assert!(reqs[0].method == "POST" && reqs[0].path == "/Users/AuthenticateByName");
    assert!(reqs[0].has_auth(Jellyfin, None) && reqs[0].body.contains(pw));
    assert_eq!(reqs[1].path, "/System/Info/Public");

    // Emby discovers /proxy/emby API base under reverse-proxy prefix.
    let emby = FakeMediaServer::start(Emby).await;
    emby.set_base_path("/proxy/emby");
    let ec = JellyfinClient::new();
    let req = creds(Emby, format!("{}/proxy", emby.origin_url()), pw);
    ec.authenticate(&req).await.unwrap();
    let s = ec.get_saved_session().unwrap();
    assert!(s.provider == Emby && s.access_token == "emby-token");
    assert!(s.server_url == format!("{}/proxy/emby", emby.origin_url()));
    assert_eq!(s.server_name.as_deref(), Some("Emby Home"));
    let cap = ec.connection_state().capabilities;
    assert!(!cap.quick_connect && !cap.intro_skipper && cap.remote_control);
    assert!(!cap.remote_control_available);
    let reqs = emby.take_requests();
    assert!(reqs.iter().all(CapturedRequest::has_chrome_ua));
    assert!(reqs
      .iter()
      .any(|r| r.raw_path == "/proxy/System/Info/Public"));
    assert!(reqs
      .iter()
      .any(|r| r.raw_path == "/proxy/emby/Users/AuthenticateByName"));

    // Emby falls back to password auth + /emby/System/Info when /System/Info/Public returns 403.
    let e403 = FakeMediaServer::start(Emby).await;
    e403.set_base_path("/emby");
    e403.set_override(|r| {
      let blk =
        r.raw_path.ends_with("/System/Info/Public") || r.raw_path == "/Users/AuthenticateByName";
      blk.then(|| FakeResponse::Raw("403 Forbidden", "text/html", b"<h1>403</h1>".to_vec()))
    });
    let fb = JellyfinClient::new();
    let req = creds(Emby, e403.origin_url(), pw);
    fb.authenticate(&req).await.unwrap();
    let s = fb.get_saved_session().unwrap();
    assert!(s.server_url.ends_with("/emby") && s.server_name.as_deref() == Some("Emby Home"));
    let reqs = e403.take_requests();
    let info_ok = |r: &CapturedRequest| {
      r.raw_path == "/emby/System/Info" && r.has_auth(Emby, Some("emby-token"))
    };
    assert!(reqs.iter().any(info_ok));

    // Failure modes: missing base (404), bad password (401), missing AccessToken.
    let fail = FakeMediaServer::start(Emby).await;
    fail.set_base_path("/other");
    http_err(c.authenticate(&creds(Emby, fail.origin_url(), "x")).await);
    fail.set_base_path("");
    auth_err(c.authenticate(&creds(Emby, fail.url(), "x")).await);
    fail.set_override(|r| {
      let b = format!(r#"{{"User":{{"Id":"{USER_ID}","Name":"Ada"}},"ServerId":"s"}}"#);
      (r.path == "/Users/AuthenticateByName").then(|| FakeResponse::ok(b))
    });
    http_err(c.authenticate(&creds(Emby, fail.url(), pw)).await);
  }

  #[tokio::test]
  async fn restore_session_validates_user_handles_errors_redacts_secrets_and_isolates_live_client()
  {
    for provider in BOTH {
      let srv = FakeMediaServer::start(provider).await;
      if provider == Emby {
        srv.set_base_path("/emby");
      }
      srv.state.lock().user_name = "Grace".into();
      let tok = srv.state.lock().access_token.clone();
      let url = srv.url();
      let raw = if provider == Jellyfin {
        format!("  {url}///  ")
      } else {
        url.clone()
      };

      let c = JellyfinClient::new();
      let mut s = session(provider, &raw, &tok, Some("saved-dev"));
      s.user_name = "Stale".into();
      c.restore_session(&s).await.unwrap();
      let r = c.get_saved_session().unwrap();
      assert!(r.provider == provider && r.server_url == url && r.user_name == "Grace");
      assert_eq!(r.device_id.as_deref(), Some("saved-dev"));
      if provider == Jellyfin {
        assert_eq!(r.server_name.as_deref(), Some("Jellyfin Home"));
      }
      let reqs = srv.take_requests();
      assert!(reqs[0].has_auth(provider, Some(&tok)));
      assert_eq!(reqs[0].device_id().as_deref(), Some("saved-dev"));

      srv.state.lock().user_id = "00000000000000000000000000000002".into();
      let bad = session(provider, &url, "private-mismatch-token", None);
      let msg = auth_err(c.restore_session(&bad).await);
      assert_redacted(&msg, &["private-mismatch-token", &url]);
      assert_eq!(c.get_saved_session().unwrap().access_token, tok);
    }

    let cred_url = "https://u:saved-pass@media.example.test/p";
    let bad = session(Jellyfin, cred_url, "jf-priv", None);
    let err = JellyfinClient::new()
      .restore_session(&bad)
      .await
      .unwrap_err();
    assert!(matches!(err, JellyfinError::InvalidUrl(_)));
    let secrets = ["jf-priv", "saved-pass", "media.example.test"];
    assert_redacted(&err.to_string(), &secrets);

    let srv = FakeMediaServer::start(Jellyfin).await;
    let url = srv.url();
    for (code, is_auth) in [
      ("401 Unauthorized", true),
      ("403 Forbidden", true),
      ("500 Internal Server Error", false),
    ] {
      srv.fail_all(code, r#"{"Message":"token-1 https://priv.test"}"#);
      let c = JellyfinClient::new();
      let s = session(Jellyfin, &url, "token-1", Some("d"));
      let err = c.restore_session(&s).await.unwrap_err();
      assert!(!c.is_connected() && matches!(err, JellyfinError::AuthFailed(_)) == is_auth);
      assert_redacted(&err.to_string(), &["token-1", "priv.test"]);
    }

    let net = session(Jellyfin, "http://127.0.0.1:1/p", "net-tok", None);
    let msg = http_err(JellyfinClient::new().restore_session(&net).await);
    assert_redacted(&msg, &["net-tok", "127.0.0.1"]);

    let live = srv.connect_client();
    srv.fail_all("401 Unauthorized", r#"{"Message":"revoked"}"#);
    let cs = session(Jellyfin, &url, "expired", Some("cand-dev"));
    let cand = JellyfinClient::for_saved_profile(&cs);
    assert_eq!(cand.device_id(), "cand-dev");
    auth_err(cand.login().restore_session(&cs).await);
    assert!(live.login().is_connected());
    assert!(live.login().get_saved_session().unwrap().access_token == "token-1");
  }

  #[tokio::test]
  async fn capabilities_session_validation_and_websocket_urls_match_provider_contracts() {
    let kind = PlaybackEngineKind::ExternalMpv;
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let dev = c.device_id();
      let tok = srv.state.lock().access_token.clone();

      c.report_capabilities_for_checked(kind).await.unwrap();
      let req = &srv.take_requests()[0];
      assert_eq!(req.path, "/Sessions/Capabilities/Full");
      if provider == Emby {
        let want = r#""SupportedCommands":["Play","Playstate","SetVolume","ToggleMute","ToggleFullscreen","SetAudioStreamIndex","SetSubtitleStreamIndex"]"#;
        assert!(req.body.contains(want) && !req.body.contains("MoveUp"));
        assert!(!req.body.contains("PlayNext") && !req.body.contains("PlayMediaSource"));
      }

      srv.fail_all("403 Forbidden", "{}");
      http_err(c.report_capabilities_for_checked(kind).await);
      srv.fail_all("500 Internal Server Error", "{}");
      c.report_capabilities().await.unwrap();
      srv.clear_override();
      let _ = srv.take_requests();

      c.validate_session().await.unwrap();
      let cap = c.connection_state().capabilities;
      assert!(cap.remote_control && cap.remote_control_available);
      assert!(cap.remote_control_warning.is_none());
      let req = &srv.take_requests()[0];
      assert!(req.path == "/Sessions" && req.has_auth(provider, Some(&tok)));
      assert_eq!(req.device_id().as_deref(), Some(dev.as_str()));

      let (mc, rc) = (provider != Jellyfin, provider == Jellyfin);
      srv.set_override(move |r| {
        let d = r.device_id().unwrap_or_default();
        let b = format!(r#"[{{"DeviceId":"{d}","DeviceName":"JellyPilot","Client":"JellyPilot","SupportsMediaControl":{mc},"SupportsRemoteControl":{rc}}}]"#);
        (r.path == "/Sessions").then(|| FakeResponse::ok(b))
      });
      let res = c.validate_session().await;
      assert!(matches!(res, Err(JellyfinError::SessionNotFound)));
      let conn = c.connection_state();
      assert!(c.is_connected() && conn.connected && !conn.capabilities.remote_control_available);
      assert!(conn.capabilities.remote_control_warning.is_some());
      assert_eq!(conn.capabilities.remote_control, provider == Jellyfin);
    }

    let emby = JellyfinClient::new();
    let dev = emby.device_id();
    let url = "https://media.example.test/emby";
    adopt(&emby, Emby, url, "emby-token", Some(&dev));
    let expected =
      format!("wss://media.example.test/emby/socket?api_key=emby-token&deviceId={dev}");
    assert_eq!(emby.websocket_url().unwrap(), expected);
  }

  #[tokio::test]
  async fn jellyfin_legacy_authorization_disabled_works_for_api_and_resource_urls() {
    let (srv, c) = FakeMediaServer::connected(Jellyfin).await;
    srv.state.lock().strict_modern_jellyfin_auth = true;
    let cfg = c
      .openapi_configuration(&srv.url(), Some("token-1"))
      .unwrap();
    let user = jellyfin_api::apis::user_api::get_current_user(&cfg)
      .await
      .unwrap();
    assert_eq!(user.name.flatten().as_deref(), Some("Ada"));

    let empty = serde_json::json!({});
    let q = [("Limit", "1".into())];
    assert_eq!(c.get::<Json>("/Items").await.unwrap()["Name"], "Ada");
    let gq = c.get_with_query::<Json>("/Items", &q).await.unwrap();
    let del = c
      .request_without_body::<Json>(Method::DELETE, "/Items/i")
      .await
      .unwrap();
    let post = c
      .post::<Json, _>("/Items/i/PlaybackInfo", &empty)
      .await
      .unwrap();
    assert!(gq["Name"] == "Ada" && del["Name"] == "Ada" && post["Name"] == "Ada");
    c.post_empty("/Sessions/Playing", &empty).await.unwrap();
    let kind = PlaybackEngineKind::ExternalMpv;
    c.report_capabilities_for_checked(kind).await.unwrap();

    let mut src = media_src(None, None);
    src.id = "source".into();
    src.protocol = "File".into();
    src.supports_direct_play = true;
    src.supports_direct_stream = false;
    let sub: MediaStream =
      serde_json::from_str(r#"{"Index":2,"Type":"Subtitle","Codec":"srt","IsExternal":true}"#)
        .unwrap();
    let ws = c.websocket_url().unwrap().replacen("ws://", "http://", 1);
    let mut urls = vec![
      c.build_stream_url("item", &src).unwrap(),
      c.build_subtitle_url("item", "source", &sub).unwrap(),
      ws,
    ];
    src.supports_direct_play = false;
    src.supports_direct_stream = true;
    src.direct_stream_url = Some("/Videos/item/stream?api_key=token-1&MediaSourceId=source".into());
    urls.push(c.build_stream_url("item", &src).unwrap());
    src.supports_direct_stream = false;
    src.supports_transcoding = true;
    src.transcoding_url = Some("/Videos/item/master.m3u8?ApiKey=token-1".into());
    urls.push(c.build_stream_url("item", &src).unwrap());

    for url in urls {
      let resp = reqwest::get(url).await.unwrap().error_for_status().unwrap();
      assert_eq!(resp.json::<Json>().await.unwrap()["Name"], "Ada");
    }
  }

  #[tokio::test]
  async fn quick_connect_lifecycle_and_secret_redaction_on_errors() {
    let srv = FakeMediaServer::start(Jellyfin).await;
    let c = JellyfinClient::new();
    let url = srv.url();

    let qc = c.quick_connect_start(&url).await.unwrap();
    assert!(qc.code == "ABCD12" && qc.secret == "secret-123");
    let st = c.quick_connect_check(&url, &qc.secret).await;
    assert!(matches!(st, Ok(QuickConnectStatus::Approved)));
    c.quick_connect_authenticate(&url, &qc.secret)
      .await
      .unwrap();
    assert_eq!(c.get_saved_session().unwrap().access_token, "token-1");
    let reqs = srv.take_requests();
    assert!(reqs[0].method == "POST" && reqs[0].path == "/QuickConnect/Initiate");
    assert_eq!(reqs[1].path, "/QuickConnect/Connect");
    reqs[1].assert_params("secret=secret-123");
    assert!(reqs[2].path == "/Users/AuthenticateWithQuickConnect");
    assert!(reqs[2].body.contains("secret-123") && reqs[3].path == "/System/Info/Public");

    let disabled = r#"{"Message":"disabled; secret=disabled-secret; token=disabled-token; server=https://private.example.test"}"#;
    srv.fail_all("401 Unauthorized", disabled);
    let err = c.quick_connect_start(&url).await.unwrap_err();
    assert!(matches!(err, JellyfinError::QuickConnectUnavailable));
    let leaked = [
      "disabled-secret",
      "disabled-token",
      "private.example.test",
      &url,
    ];
    assert_redacted(&err.to_string(), &leaked);

    let body = r#"{"Message":"s-sec s-tok https://priv.test"}"#;
    srv.fail_all("500 Internal Server Error", body);
    let msg = http_err(c.quick_connect_start(&url).await);
    assert_redacted(&msg, &["s-sec", "s-tok", "priv.test", &url]);

    let body = r#"{"Message":"a-sec a-tok https://priv.test"}"#;
    srv.fail_all("401 Unauthorized", body);
    let msg = auth_err(c.quick_connect_authenticate(&url, "a-sec").await);
    assert_redacted(&msg, &["a-sec", "a-tok", "priv.test", &url]);

    srv.set_override(|_| Some(FakeResponse::Disconnect));
    let msg = http_err(c.quick_connect_check(&url, "check-secret").await);
    assert_redacted(&msg, &["check-secret", &url]);
    let msg = http_err(c.quick_connect_authenticate(&url, "auth-secret").await);
    assert_redacted(&msg, &["auth-secret", &url]);
  }

  #[tokio::test]
  async fn video_home_shortcuts_latest_and_artwork_mapping_work_for_both_providers() {
    for provider in BOTH {
      let srv = FakeMediaServer::start(provider).await;
      if provider == Emby {
        srv.set_base_path("/emby");
      }
      let c = srv.connect_client();
      let lib = c.library();

      let home = lib.video_home().await.unwrap();
      let (cw, ep) = (&home.continue_watching, &home.continue_watching[1]);
      assert!(cw[0].id == MOVIE_ID && cw[0].resume_position_seconds == Some(120.0));
      assert!(srv.img_tail(&cw[0].artwork_image_id, MOVIE_ID) == "Primary?tag=poster-movie");
      assert!(srv.img_tail(&cw[0].logo_image_id, MOVIE_ID) == "Logo?tag=movie-logo");
      assert!(srv.img_tail(&ep.artwork_image_id, EPISODE_ID) == "Primary?tag=episode-primary");
      assert!(srv.img_tail(&ep.episode_thumb_image_id, EPISODE_ID) == "Thumb?tag=episode-thumb");
      assert!(srv.img_tail(&ep.series_thumb_image_id, SERIES_ID) == "Thumb?tag=series-thumb");
      assert!(
        srv.img_tail(&ep.series_backdrop_image_id, SERIES_ID) == "Backdrop/0?tag=series-backdrop"
      );
      assert!(srv.img_tail(&ep.logo_image_id, SERIES_ID) == "Logo?tag=series-logo");
      assert!(cw[2].logo_image_id.is_none());
      if provider == Emby {
        let e3 = &cw[3];
        assert!(e3.id == EPISODE_3_ID && e3.artwork_image_id.is_none());
        assert!(e3.series_thumb_image_id.is_none());
        assert!(
          srv.img_tail(&e3.season_poster_image_id, SEASON_ID) == "Primary?tag=season-primary"
        );
      }
      let nu0 = &home.next_up[0];
      assert!(nu0.id == EPISODE_ID && nu0.series_id.as_deref() == Some(SERIES_ID));

      let reqs = srv.take_requests();
      assert!(!reqs.iter().any(|r| r.path.contains("Views")));
      let resume = reqs.iter().find(|r| r.path.ends_with("/Resume")).unwrap();
      let r_imgs = resume.q_values("enableImageTypes");
      assert!(["Thumb", "Primary", "Logo"]
        .iter()
        .all(|k| r_imgs.iter().any(|t| t == k)));
      let next_up = reqs.iter().find(|r| r.path == "/Shows/NextUp").unwrap();
      assert!(next_up
        .q_values("enableImageTypes")
        .iter()
        .any(|t| t == "Logo"));

      let shortcuts = lib.library_shortcuts().await.unwrap();
      assert!(strs(&shortcuts, |s| &s.id) == [MOVIES_LIB_ID, SHOWS_LIB_ID]);
      assert!(strs(&shortcuts, |s| &s.collection_type) == ["movies", "tvshows"]);
      let _ = srv.take_requests();

      let latest = lib.library_latest(MOVIES_LIB_ID.into()).await.unwrap();
      assert!(strs(&latest, |i| &i.item_type) == ["Series", "Episode", "Movie"]);
      assert!(latest[0].production_year == Some(2018) && latest[0].end_year == Some(2024));
      assert!(latest[0].series_continuing && latest[0].unplayed_item_count == Some(7));
      assert_eq!(latest[1].index_number_end, Some(2));
      assert!(
        srv.img_tail(&latest[1].season_poster_image_id, SEASON_ID) == "Primary?tag=season-primary"
      );
      assert!(
        srv.img_tail(&latest[1].series_poster_image_id, SERIES_ID) == "Primary?tag=series-primary"
      );
      let req = &srv.take_requests()[0];
      assert!(req.path.ends_with("/Items/Latest"));
      let spec = format!("parentId={MOVIES_LIB_ID}&limit=16&groupItems=true&!includeItemTypes");
      req.assert_params(&spec);
    }
  }

  #[tokio::test]
  async fn library_latest_normalizes_seasons_deduplicates_and_filters_unsupported_types_for_both_providers(
  ) {
    let second_season_id = "00000000000000000000000000000062";
    let second_series_id = "00000000000000000000000000000052";
    let third_season_id = "00000000000000000000000000000063";
    let orphan_season_id = "00000000000000000000000000000064";
    let boxset_id = "00000000000000000000000000000065";
    let folder_id = "00000000000000000000000000000066";
    let video_id = "00000000000000000000000000000067";

    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();
      srv.set_override(move |req| {
        if req.path.ends_with("/Items/Latest") {
          let body = format!(
            r#"[
              {{
                "Id":"{SEASON_ID}",
                "Name":"第 1 季",
                "Type":"Season",
                "IndexNumber":1,
                "ProductionYear":2013,
                "SeriesId":"{SERIES_ID}",
                "SeriesName":"穹顶之下",
                "ImageTags":{{"Primary":"season-primary"}},
                "SeriesPrimaryImageTag":"series-primary",
                "ParentBackdropItemId":"{SERIES_ID}",
                "ParentBackdropImageTags":["series-backdrop"],
                "ParentLogoItemId":"{SERIES_ID}",
                "ParentLogoImageTag":"series-logo",
                "UserData":{{"Key":"k","UnplayedItemCount":13,"IsFavorite":true,"Played":false}}
              }},
              {{
                "Id":"{second_season_id}",
                "Name":"第 2 季",
                "Type":"Season",
                "IndexNumber":2,
                "SeriesId":"{SERIES_ID}",
                "SeriesName":"穹顶之下",
                "ImageTags":{{"Primary":"season-2-primary"}}
              }},
              {{
                "Id":"{third_season_id}",
                "Name":"Season 1",
                "Type":"Season",
                "IndexNumber":1,
                "SeriesId":"{second_series_id}",
                "SeriesName":"Fallback Poster Show",
                "SeriesPrimaryImageTag":"s2-series-primary"
              }},
              {{
                "Id":"{orphan_season_id}",
                "Name":"Orphan Season",
                "Type":"Season",
                "IndexNumber":1
              }},
              {{"Id":"{boxset_id}","Name":"Some Collection","Type":"BoxSet"}},
              {{"Id":"{folder_id}","Name":"Some Folder","Type":"Folder"}},
              {{"Id":"{video_id}","Name":"Loose Video","Type":"Video"}},
              {{"Id":"{MOVIE_ID}","Name":"Latest Movie","Type":"Movie","ProductionYear":2025}}
            ]"#
          );
          return Some(FakeResponse::ok(body));
        }
        None
      });

      let latest = lib.library_latest(SHOWS_LIB_ID.into()).await.unwrap();
      assert_eq!(
        strs(&latest, |i| &i.id),
        [SERIES_ID, second_series_id, MOVIE_ID]
      );
      assert_eq!(
        strs(&latest, |i| &i.item_type),
        ["Series", "Series", "Movie"]
      );

      let dome = &latest[0];
      assert_eq!(dome.name, "穹顶之下");
      assert_eq!(dome.season_number, Some(1));
      assert_eq!(dome.episode_number, None);
      assert_eq!(dome.series_id, None);
      assert_eq!(dome.series_name, None);
      assert_eq!(dome.production_year, Some(2013));
      assert_eq!(dome.unplayed_item_count, Some(13));
      assert!(!dome.favorite);
      assert_eq!(
        srv.img_tail(&dome.artwork_image_id, SEASON_ID),
        "Primary?tag=season-primary"
      );
      assert_eq!(
        srv.img_tail(&dome.season_poster_image_id, SEASON_ID),
        "Primary?tag=season-primary"
      );
      assert_eq!(
        srv.img_tail(&dome.series_poster_image_id, SERIES_ID),
        "Primary?tag=series-primary"
      );
      assert_eq!(
        srv.img_tail(&dome.backdrop_image_id, SERIES_ID),
        "Backdrop/0?tag=series-backdrop"
      );
      assert_eq!(
        srv.img_tail(&dome.logo_image_id, SERIES_ID),
        "Logo?tag=series-logo"
      );

      let fallback = &latest[1];
      assert_eq!(fallback.name, "Fallback Poster Show");
      assert_eq!(fallback.season_number, Some(1));
      assert_eq!(
        srv.img_tail(&fallback.artwork_image_id, second_series_id),
        "Primary?tag=s2-series-primary"
      );

      // Opening the normalized Series item reaches show_detail rather than item_detail.
      let show = lib.show_detail(dome.id.clone()).await.unwrap();
      assert_eq!(show.id, SERIES_ID);
    }
  }

  #[tokio::test]
  async fn browse_search_favorites_item_batches_and_similar_work_for_both_providers() {
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();

      let mut mreq = browse_req(MOVIES_LIB_ID, VideoLibraryKind::Movies, 20, 2);
      mreq.sort = VideoLibrarySort::ReleaseDate;
      mreq.sort_direction = VideoLibrarySortDirection::Descending;
      mreq.played_filter = VideoLibraryPlayedFilter::Played;
      mreq.favorites_only = true;
      let movies = lib.browse_video(mreq).await.unwrap();
      assert!(movies.start_index == 20 && movies.limit == 2 && movies.total_record_count == 24);
      assert!(movies.has_more && movies.items[0].runtime_seconds == Some(5400.0));

      let mut sreq = browse_req(SHOWS_LIB_ID, VideoLibraryKind::TvShows, -4, 500);
      sreq.sort = VideoLibrarySort::RecentlyAdded;
      let shows = lib.browse_video(sreq).await.unwrap();
      assert!(shows.start_index == 0 && shows.limit == 100 && !shows.has_more);
      assert_eq!(shows.items[0].item_type, "Series");
      let blank = browse_req("  ", VideoLibraryKind::Movies, 0, 24);
      assert!(lib.browse_video(blank).await.is_err());
      let reqs = srv.take_requests();
      reqs[0].assert_params("sortBy=PremiereDate&isPlayed=true&isFavorite=true&mediaTypes=Video");
      reqs[1].assert_params("startIndex=0&limit=100&!mediaTypes");

      let sq = |q: &str, limit| VideoSearchRequest {
        query: q.into(),
        start_index: 0,
        limit,
      };
      let search = lib.search_video(sq(" search text ", 3)).await.unwrap();
      assert!(search.query == "search text" && search.total_record_count == 5 && search.has_more);
      assert!(strs(&search.items, |i| &i.item_type) == ["Movie", "Series", "Episode"]);
      let sr = &srv.take_requests()[0];
      sr.assert_params("searchTerm=search text&!parentId");
      if provider == Emby {
        sr.assert_params("groupItemsIntoCollections=false");
      }
      assert!(sr.q_values("includeItemTypes") == ["Movie", "Series", "Episode"]);
      assert!(lib.search_video(sq("  ", 10)).await.is_err());

      let freq = FavoritesPageRequest {
        start_index: 1,
        limit: 2,
      };
      let favs = lib.favorites(freq).await.unwrap();
      assert!(favs.has_more && favs.items[1].community_rating == Some(7.5));
      assert_eq!(
        favs.items[1].episode_count,
        (provider == Jellyfin).then_some(24)
      );
      assert_eq!(favs.items[2].episode_count, None);
      srv.take_requests()[0].assert_params("isFavorite=true&!parentId");

      let missing = "00000000000000000000000000000041".into();
      let batch = lib
        .video_items_by_ids(vec![format!(" {MOVIE_ID} "), missing, MOVIE_ID.into()])
        .await
        .unwrap();
      assert!(batch.len() == 1 && batch[0].id == MOVIE_ID);
      srv.take_requests()[0].assert_params("limit=2");

      srv.fail_all("503 Service Unavailable", "{}");
      http_err(lib.video_items_by_ids(vec![MOVIE_ID.into()]).await);
      srv.clear_override();
      let _ = srv.take_requests();

      let sim = lib
        .similar_video("00000000000000000000000000000090".into())
        .await
        .unwrap();
      let want = [
        "00000000000000000000000000000091",
        "00000000000000000000000000000092",
        "00000000000000000000000000000093",
      ];
      assert!(strs(&sim, |i| &i.id) == want && sim[0].favorite && !sim[0].played && sim[1].played);
      srv.take_requests()[0].assert_params(&format!("limit=12&userId={USER_ID}"));

      let capped = lib
        .similar_video("000000000000000000000000000000ff".into())
        .await
        .unwrap();
      assert_eq!(capped.len(), 12);
      assert!(lib.similar_video("   ".into()).await.is_err());
      srv.fail_all("500 Internal Server Error", "{}");
      http_err(lib.similar_video(MOVIE_ID.into()).await);
    }
  }

  #[tokio::test]
  async fn item_detail_streams_cast_media_info_and_id_normalization_work_for_both_providers() {
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();
      let is_jf = provider == Jellyfin;

      let movie = lib.item_detail(MOVIE_ID.into()).await.unwrap();
      assert_eq!(movie.original_language.as_deref(), is_jf.then_some("en"));
      assert!(movie.name == "Detail Movie" && movie.resume_position_seconds == Some(120.0));
      assert!(movie.can_resume && movie.can_play && movie.favorite);
      assert!(movie.genres == ["Drama", "Mystery"] && movie.metadata.creators == ["Director A"]);
      let cast = &movie.metadata.cast;
      assert!(strs(cast, |m| &m.name) == ["First", "No ID", "No image", "First", "Empty tag"]);
      let roles: Vec<_> = cast.iter().map(|m| m.role.as_deref()).collect();
      assert!(roles == [Some("Lead"), None, None, Some("Other character"), None]);
      let pid = if is_jf {
        "abcdef00000000000000000000000001"
      } else {
        "ABCDEF00-0000-0000-0000-000000000001"
      };
      assert!(srv.img_tail(&cast[0].image_id, pid) == "Primary?tag=portrait");
      assert!(cast[1..].iter().all(|m| m.image_id.is_none()));
      assert!(srv.img_tail(&movie.logo_image_id, MOVIE_ID) == "Logo?tag=movie-logo");

      let info = movie.media_info.unwrap();
      assert!(info.container.as_deref() == Some("mkv") && info.size_bytes == Some(123_456));
      assert!(
        info.bitrate_bps == Some(987_654) && info.media_source_count == 2 && info.streams_known
      );
      assert_eq!(
        info.video_range.as_deref(),
        Some(if is_jf { "DoVi" } else { "HDR10" })
      );
      assert!(info.audio_streams.len() == 1 && info.subtitle_streams.len() == 1);
      assert_eq!(
        info.audio_streams[0].channel_layout.as_deref(),
        Some("stereo")
      );

      let ep = lib.item_detail(EPISODE_ID.into()).await.unwrap();
      assert_eq!(ep.original_language.as_deref(), is_jf.then_some("ja"));
      assert!(ep.played && !ep.can_resume);
      let ep_info = ep.media_info.unwrap();
      assert!(ep_info.media_source_count == 0 && ep_info.streams_known);
      assert!(ep_info.audio_streams[0].codec.as_deref() == Some("opus"));
      assert!(ep_info.subtitle_streams[0].language.as_deref() == Some("jpn"));

      let streams = lib.item_streams(MOVIE_ID.into()).await.unwrap();
      assert!(streams.audio_streams.len() == 2 && streams.audio_streams[1].label == "jpn · flac");
      assert!(streams.subtitle_streams[0].is_external);
      let series_err = lib.item_detail(SERIES_ID.into()).await.unwrap_err();
      assert!(series_err.to_string().contains("Series"));

      let step = Arc::new(AtomicUsize::new(0));
      srv.set_override(move |_| {
        let sources = match step.fetch_add(1, Ordering::SeqCst) {
          0 => r#"[{"Container":"mkv"}]"#,
          1 => r#"[{"Container":"mkv","MediaStreams":[]}]"#,
          _ => r#"[{"MediaStreams":[{"Type":"Video","Codec":"h264","AverageFrameRate":0.0,"RealFrameRate":29.97}]}]"#,
        };
        let b = format!(r#"{{"Id":"{MOVIE_ID}","Name":"M","Type":"Movie","MediaSources":{sources},"MediaStreams":[{{"Type":"Subtitle","Language":"must-not-leak"}}]}}"#);
        Some(FakeResponse::ok(b))
      });
      for (known, fps) in [(false, None), (true, None), (true, Some(29.97))] {
        let info = lib
          .item_detail(MOVIE_ID.into())
          .await
          .unwrap()
          .media_info
          .unwrap();
        assert!(info.streams_known == known && info.video_frame_rate == fps);
        assert!(info.subtitle_streams.is_empty());
      }
    }

    // Jellyfin dashed/uppercase UUIDs normalize to lowercase undashed form across endpoints.
    let (jf, c) = FakeMediaServer::connected(Jellyfin).await;
    let dashed = "330acc95-ef38-9699-9a5d-d43a379de98f";
    let expected = "330acc95ef3896999a5dd43a379de98f";
    let sid = "11111111222233334444555555555555";
    jf.set_override(move |r| {
      let body = if r.path.starts_with("/Items/") {
        format!(r#"{{"Id":"{dashed}","Name":"Ep","Type":"Episode","SeriesId":"11111111-2222-3333-4444-555555555555"}}"#)
      } else {
        r#"{"Items":[{"Id":"330ACC95-EF38-9699-9A5D-D43A379DE98F","Name":"Ep","Type":"Episode"}],"TotalRecordCount":1}"#.into()
      };
      Some(FakeResponse::ok(body))
    });
    let lib = c.library();
    let detail = lib.item_detail(dashed.into()).await.unwrap();
    let next = lib.next_episode_item(sid.into()).await.unwrap().unwrap();
    let freq = FavoritesPageRequest {
      start_index: 0,
      limit: 10,
    };
    let favs = lib.favorites(freq).await.unwrap();
    assert!(detail.id == expected && detail.series_id.as_deref() == Some(sid));
    assert!(next.id == expected && favs.items[0].id == expected);
  }

  #[tokio::test]
  async fn show_detail_concurrency_next_episode_and_season_paging_work_for_both_providers() {
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();

      let item_route = if provider == Jellyfin {
        format!("/Items/{SERIES_ID}")
      } else {
        format!("/Users/{USER_ID}/Items/{SERIES_ID}")
      };
      let paths = vec![
        item_route,
        format!("/Shows/{SERIES_ID}/Seasons"),
        "/Shows/NextUp".into(),
      ];
      srv.set_barrier(paths);
      let fut = lib.show_detail(SERIES_ID.into());
      let show = tokio::time::timeout(Duration::from_secs(2), fut)
        .await
        .expect("concurrent")
        .unwrap();
      srv.state.lock().barrier = None;

      assert!(show.id == SERIES_ID && show.favorite && show.can_play && show.seasons.len() == 1);
      assert!(show.metadata.creators == ["Show Creator", "Pilot Director"]);
      assert!(show.next_episode.as_ref().map(|e| e.id.as_str()) == Some(EPISODE_ID));
      assert!(srv.img_tail(&show.logo_image_id, SERIES_ID) == "Logo?tag=logo-show");
      let reqs = srv.take_requests();
      assert_eq!(reqs.len(), 3);
      let nu = reqs.iter().find(|r| r.path == "/Shows/NextUp").unwrap();
      nu.assert_params(&format!("seriesId={SERIES_ID}&enableResumable=true"));

      let next = lib
        .next_episode_item(SERIES_ID.into())
        .await
        .unwrap()
        .unwrap();
      assert!(
        next.id == EPISODE_ID && next.season_number == Some(2) && next.episode_number == Some(7)
      );
      assert!(next.resume_position_seconds == Some(30.0) && next.runtime_seconds == Some(1800.0));
      assert_eq!(srv.take_requests().len(), 1);

      let empty = r#"{"Items":[],"TotalRecordCount":0}"#;
      srv.set_override(move |r| (r.path == "/Shows/NextUp").then(|| FakeResponse::ok(empty)));
      let none = lib.next_episode_item(SERIES_ID.into()).await.unwrap();
      assert!(none.is_none() && srv.take_requests().len() == 1);
      srv.clear_override();

      let req = VideoSeasonEpisodesRequest {
        series_id: SERIES_ID.into(),
        season_id: Some(SEASON_ID.into()),
        season_number: Some(1),
      };
      let exact = lib.season_episodes(req).await.unwrap();
      let ep0 = &exact.episodes[0];
      assert!(ep0.id == EPISODE_ID && ep0.overview.as_deref() == Some("Episode synopsis."));

      let req = season_page(20, 500);
      let p1 = lib.season_episodes_page(req).await.unwrap();
      assert!(p1.start_index == 20 && p1.limit == MAX_SEASON_EPISODE_PAGE_SIZE);
      assert!(p1.next_start_index == 21 && p1.has_more);
      let p2 = lib.season_episodes_page(season_page(10, 2)).await.unwrap();
      assert!(p2.next_start_index == 12 && !p2.has_more);
      let p3 = lib.season_episodes_page(season_page(30, 30)).await.unwrap();
      assert!(!p3.has_more);
    }
  }

  #[tokio::test]
  async fn user_data_mutations_and_watch_history_merge_work_for_both_providers() {
    use VideoUserDataAction::{Favorite, MarkPlayed, MarkUnplayed, Unfavorite};
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();
      let upd = |id: &str, action| VideoUserDataUpdateRequest {
        item_id: id.into(),
        action,
      };

      let ops = [
        (Favorite, true, false),
        (Unfavorite, false, false),
        (MarkPlayed, false, true),
        (MarkUnplayed, false, false),
      ];
      for (action, want_fav, want_played) in ops {
        let out = lib.update_user_data(upd(MOVIE_ID, action)).await.unwrap();
        assert!(out.favorite == want_fav && out.played == want_played);
      }
      let reqs = srv.take_requests();
      assert!(strs(&reqs, |r| &r.method) == ["POST", "DELETE", "POST", "DELETE"]);
      let is_jf = provider == Jellyfin;
      assert!(reqs[0].path.contains(if is_jf {
        "/UserFavoriteItems/"
      } else {
        "/FavoriteItems/"
      }));
      assert!(reqs[2].path.contains(if is_jf {
        "/UserPlayedItems/"
      } else {
        "/PlayedItems/"
      }));

      assert!(lib.update_user_data(upd("  ", Favorite)).await.is_err());
      srv.fail_all("200 OK", "not-json");
      assert!(lib.update_user_data(upd(MOVIE_ID, Favorite)).await.is_err());
      srv.fail_all("500 Internal Server Error", "{}");
      let res = lib.update_user_data(upd(MOVIE_ID, MarkPlayed)).await;
      assert!(res.is_err());
      srv.clear_override();
      let _ = srv.take_requests();

      let hreq = |start_index, limit| WatchHistoryPageRequest { start_index, limit };
      let p = lib.history(hreq(1, 3)).await.unwrap();
      assert!(p.start_index == 1 && p.limit == 3 && p.total_record_count == 7 && p.has_more);
      assert!(strs(&p.items, |i| &i.name) == ["Partial newest", "Completed tie", "Partial tie"]);
      assert!(p.items[0].resume_position_seconds == Some(450.0));
      assert!(p.items[0].community_rating.is_none() && p.items[1].community_rating == Some(8.5));

      let last = lib.history(hreq(4, 3)).await.unwrap();
      assert!(!last.has_more);
      let want = [
        "Completed older",
        "Completed unknown date",
        "Partial unknown date",
      ];
      assert!(strs(&last.items, |i| &i.name) == want);
      assert!(last.items[1].last_played_date.is_none() && last.items[2].last_played_date.is_none());
      let (older, oid) = (&last.items[0], "00000000000000000000000000000032");
      assert!(srv.img_tail(&older.episode_thumb_image_id, oid) == "Thumb?tag=ep-thumb");
      let bd = srv.img_tail(&older.series_backdrop_image_id, SERIES_ID);
      assert_eq!(bd, "Backdrop/0?tag=series-backdrop");
      let reqs = srv.take_requests();
      assert_eq!(reqs.len(), 4);
      for r in &reqs {
        assert!(r.q_values("includeItemTypes") == ["Movie", "Episode"]);
        let img = r.q_values("enableImageTypes");
        assert!(img.iter().any(|t| t == "Backdrop") && img.iter().any(|t| t == "Thumb"));
        r.assert_params("!parentId");
      }

      assert!(lib.history(hreq(i32::MAX, 1)).await.is_err());
      srv.set_override(|r| {
        let max = i32::MAX;
        let body = if r.q("isPlayed") == Some("true") {
          format!(r#"{{"Items":[{{"Id":"{MOVIE_ID}","Type":"Movie"}}],"TotalRecordCount":{max}}}"#)
        } else {
          format!(r#"{{"Items":[{{"Id":"{EPISODE_ID}","Type":"Episode"}}],"TotalRecordCount":1}}"#)
        };
        Some(FakeResponse::ok(body))
      });
      assert!(lib.history(hreq(0, 1)).await.is_err());
      srv.fail_all("200 OK", r#"{"Items":[]}"#);
      assert!(lib.history(hreq(0, 20)).await.is_err());
      srv.fail_all("503 Service Unavailable", "{}");
      assert!(lib.history(hreq(0, 20)).await.is_err());
    }
  }

  #[tokio::test]
  async fn playback_info_and_stream_urls_enforce_provider_routes_and_origin_boundaries() {
    let base = "https://media.example.test/emby";
    let emby = JellyfinClient::new();
    adopt(&emby, Emby, base, "emby-token", None);
    let dev = emby.device_id();
    let stream_url = |src: &MediaSource| emby.build_stream_url("movie-1", src);

    let ds = Some("/videos/direct.mp4?MediaSourceId=source-1");
    let mut dp = media_src(ds, Some(true));
    dp.container = Some("mkv".into());
    dp.supports_direct_play = true;
    dp.supports_transcoding = true;
    dp.transcoding_url = Some("/videos/transcoded.m3u8".into());
    let orig = format!("{base}/Videos/movie-1/stream.mkv?Static=true&MediaSourceId=source-1&deviceId={dev}&UserId={USER_ID}&api_key=emby-token");
    assert_eq!(stream_url(&dp).as_deref(), Some(orig.as_str()));

    let mut trans = dp.clone();
    trans.supports_direct_play = false;
    trans.supports_direct_stream = false;
    trans.direct_stream_url = None;
    assert_eq!(stream_url(&trans).as_deref(), Some(orig.as_str()));

    for (add_key, has_key) in [(Some(true), true), (Some(false), false), (None, true)] {
      let suffix = if has_key { "&api_key=emby-token" } else { "" };
      let expected = format!("{base}/videos/direct.mp4?MediaSourceId=source-1{suffix}");
      assert!(stream_url(&media_src(ds, add_key)).as_deref() == Some(expected.as_str()));
    }

    let cross = media_src(Some("https://cdn.example.test/video.mp4"), Some(true));
    let sib_url = "https://media.example.test/private/video.mp4";
    let sibling = media_src(Some(sib_url), Some(true));
    for provider in BOTH {
      let c = JellyfinClient::new();
      adopt(&c, provider, base, "tok", None);
      assert!(c.build_stream_url("movie-1", &cross).is_none());
      assert!(c.build_stream_url("movie-1", &sibling).is_none());
    }
    assert!(session_scoped_url(
      base,
      "https://media.example.test/emby/%2e%2e/private/video.mp4"
    )
    .is_none());
    let bad_urls = [
      "https://u:pw@media.example.test/emby",
      "https://media.example.test/emby/%2e%2e/p",
    ];
    for bad in bad_urls {
      assert!(matches!(
        JellyfinClient::normalize_server_url(bad),
        Err(JellyfinError::InvalidUrl(_))
      ));
    }

    let mut special = media_src(None, None);
    special.id = "source & alternate".into();
    special.container = Some("mkv?unsafe=true".into());
    let expected = format!("{base}/Videos/movie%2Fone/stream.mkv?Static=true&MediaSourceId=source+%26+alternate&deviceId={dev}&UserId={USER_ID}&api_key=emby-token");
    let built = emby.build_static_stream_url("movie/one", &special);
    assert_eq!(built.as_deref(), Some(expected.as_str()));

    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      c.get_embedded_playback_info("movie-1", Some(42), Some(3))
        .await
        .unwrap();
      let req = &srv.take_requests()[0];
      assert!(req.method == "POST" && req.path == "/Items/movie-1/PlaybackInfo");
      let b: Json = serde_json::from_str(&req.body).unwrap();
      assert!(b["EnableDirectPlay"] == true && b["EnableDirectStream"] == true);
      assert!(b["EnableTranscoding"] == false && b["AutoOpenLiveStream"] == false);
      assert_eq!(b["SubtitleStreamIndex"], -1);
    }
  }

  #[tokio::test]
  async fn tmdb_original_language_resolution_caching_persistence_and_key_reset() {
    let tmdb_hits = |s: &FakeMediaServer| -> Vec<CapturedRequest> {
      s.take_requests()
        .into_iter()
        .filter(|r| r.raw_path.starts_with("/3/"))
        .collect()
    };
    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let store = tmdb_store(&format!("e2e-{provider:?}"));
      c.set_tmdb_base_url(srv.origin_url());
      c.set_tmdb_store_path(store.clone());

      assert!(tmdb_lang(&c, TMDB_MOVIE_ID).await.is_none() && tmdb_hits(&srv).is_empty());

      c.set_tmdb_api_key(Some("tmdb-key-1".into()));
      if provider == Jellyfin {
        let lang = tmdb_lang(&c, MOVIE_ID).await;
        assert!(lang.as_deref() == Some("en") && tmdb_hits(&srv).is_empty());
      }

      assert_eq!(tmdb_lang(&c, TMDB_MOVIE_ID).await.as_deref(), Some("en"));
      let hits = tmdb_hits(&srv);
      assert!(hits
        .iter()
        .any(|r| r.raw_path == "/3/movie/1339713" && r.q("api_key") == Some("tmdb-key-1")));

      assert_eq!(tmdb_lang(&c, TMDB_EPISODE_ID).await.as_deref(), Some("ko"));
      let hits = tmdb_hits(&srv);
      assert!(hits.iter().any(|r| r.raw_path == "/3/tv/279323"));
      assert!(!hits.iter().any(|r| r.raw_path.contains("999")));

      let fresh = srv.connect_client();
      fresh.set_tmdb_base_url(srv.origin_url());
      fresh.set_tmdb_store_path(store.clone());
      let lang = tmdb_lang(&fresh, TMDB_MOVIE_ID).await;
      assert!(lang.as_deref() == Some("en") && tmdb_hits(&srv).is_empty());
      let _ = std::fs::remove_file(store);
    }

    let (srv, c) = FakeMediaServer::connected(Jellyfin).await;
    let store = tmdb_store("key-reset");
    c.set_tmdb_base_url(srv.origin_url());
    c.set_tmdb_store_path(store.clone());
    c.set_tmdb_api_key(Some("bad-key".into()));
    assert!(tmdb_lang(&c, TMDB_MOVIE_ID).await.is_none());
    assert!(tmdb_lang(&c, TMDB_MOVIE_ID).await.is_none() && tmdb_hits(&srv).len() == 1);
    c.set_tmdb_api_key(Some("tmdb-key-1".into()));
    assert_eq!(tmdb_lang(&c, TMDB_MOVIE_ID).await.as_deref(), Some("en"));
    let _ = std::fs::remove_file(store);
  }

  #[tokio::test]
  async fn intro_skipper_loads_native_media_segments_filters_invalid_and_propagates_errors() {
    use crate::IntroSkipKind::{Credits, Introduction};
    let srv = FakeMediaServer::start(Jellyfin).await;
    srv.set_base_path("/jellyfin");
    let c = srv.connect_client();
    let pb = c.playback();
    let r = |kind, start_seconds, end_seconds| IntroSkipRange {
      kind,
      start_seconds,
      end_seconds,
    };

    let ranges = pb.get_intro_skipper_ranges("item-1").await.unwrap();
    assert!(
      ranges
        == [
          r(Introduction, 8.5, 68.25),
          r(Introduction, 100.0, 120.0),
          r(Credits, 1200.0, 1260.0)
        ]
    );
    let req = &srv.take_requests()[0];
    assert!(
      req.raw_path == "/jellyfin/MediaSegments/item-1" && req.has_auth(Jellyfin, Some("token-1"))
    );
    assert!(req.q_values("includeSegmentTypes") == ["Intro", "Outro"]);

    let noisy = r#"{"Items":[{"Type":"Recap","StartTicks":0,"EndTicks":10000000},{"Type":"Preview","StartTicks":0,"EndTicks":10000000},{"Type":"Commercial","StartTicks":0,"EndTicks":10000000},{"Type":"Unknown","StartTicks":0,"EndTicks":10000000},{"Type":"Intro","StartTicks":-1,"EndTicks":10000000},{"Type":"Intro","StartTicks":20000000,"EndTicks":10000000},{"Type":"Outro","StartTicks":10000000,"EndTicks":10000000},{"Type":"Intro","EndTicks":10000000},{"Type":"Intro","StartTicks":0},{"StartTicks":0,"EndTicks":10000000},{"Type":"Intro","StartTicks":0,"EndTicks":10000000}]}"#;
    srv.fail_all("200 OK", noisy);
    assert!(pb.get_intro_skipper_ranges("item-1").await.unwrap() == [r(Introduction, 0.0, 1.0)]);
    let _ = srv.take_requests();

    srv.fail_all("404 Not Found", r#"{"status":404}"#);
    http_err(pb.get_intro_skipper_ranges("item-1").await);
    assert_eq!(srv.take_requests().len(), 1);
  }

  #[tokio::test]
  async fn authenticated_transports_block_off_origin_redirects_and_enforce_image_boundaries() {
    use ImageRefKind::{Artwork, Backdrop};
    for case in ["raw", "jellyfin-sdk", "emby-sdk", "library-image"] {
      let provider = if case == "emby-sdk" { Emby } else { Jellyfin };
      let target = OffOriginTarget::start().await;
      let loc = target.url.clone();
      let srv = FakeMediaServer::start(provider).await;
      let tok = format!("{case}-secret-token");
      srv.state.lock().access_token = tok.clone();
      srv.set_override(move |_| Some(FakeResponse::Redirect(loc.clone())));
      let url = srv.url();
      let c = JellyfinClient::new();
      match case {
        "raw" => {
          srv.attach_client(&c);
          let msg = http_err(c.get::<Json>("/redirect").await);
          assert_redacted(&msg, &[&tok, &target.url]);
        }
        "jellyfin-sdk" | "emby-sdk" => {
          let s = session(provider, &url, &tok, None);
          let msg = http_err(c.login().restore_session(&s).await);
          assert_redacted(&msg, &[&tok, &target.url]);
        }
        "library-image" => {
          srv.attach_client(&c);
          let id = srv.image_id("/Items/1/Images/Primary", Artwork);
          let img = c.library().image_request(&id).unwrap();
          let status = c.library().fetch_image(&img).await.unwrap().status();
          assert_eq!(status, reqwest::StatusCode::FOUND);
        }
        _ => unreachable!(),
      }
      assert!(srv.take_requests()[0].has_auth(provider, Some(&tok)));
      target.assert_never_contacted().await;
    }

    // Second-hop redirect during restore_session is blocked; public discovery allows same-origin only.
    let srv = FakeMediaServer::start(Jellyfin).await;
    let url = srv.url();
    let canon = format!("{url}/canonical-system-info");
    srv.set_override(move |r| {
      (r.path == "/System/Info/Public").then(|| FakeResponse::Redirect(canon.clone()))
    });
    let c = JellyfinClient::new();
    let s = session(Jellyfin, &url, "hop2-secret", None);
    let msg = http_err(c.restore_session(&s).await);
    assert!(!c.is_connected() && srv.take_requests().len() == 2);
    assert_redacted(&msg, &["hop2-secret", &url]);

    let disc = FakeMediaServer::start(Jellyfin).await;
    let canon = format!("{}/canonical-system-info", disc.url());
    let pub_ok = r#"{"ServerName":"Jellyfin Home","Version":"10.11.0","Id":"s1"}"#;
    disc.set_override(move |r| match r.path.as_str() {
      "/System/Info/Public" => Some(FakeResponse::Redirect(canon.clone())),
      "/canonical-system-info" => Some(FakeResponse::ok(pub_ok)),
      _ => None,
    });
    let jc = JellyfinClient::new();
    let cfg = jc.public_openapi_configuration(&disc.url()).unwrap();
    let info = jellyfin_api::apis::system_api::get_public_system_info(&cfg)
      .await
      .unwrap();
    assert_eq!(info.server_name.flatten().as_deref(), Some("Jellyfin Home"));
    let reqs = disc.take_requests();
    assert!(strs(&reqs, |r| &r.path) == ["/System/Info/Public", "/canonical-system-info"]);

    let parse = |u| reqwest::Url::parse(u).unwrap();
    let safe = JellyfinClient::is_safe_discovery_redirect;
    let init = parse("https://media.example.com/base");
    assert!(safe(
      &init,
      &parse("https://media.example.com:443/canonical")
    ));
    let bads = "http://media.example.com/c https://media.example.com:444/c https://other.example.com/c https://user@media.example.com/c";
    assert!(bads.split_whitespace().all(|b| !safe(&init, &parse(b))));

    // Library image requests enforce sizing, origin validation, and active-session binding.
    let (img_srv, c) = FakeMediaServer::connected(Jellyfin).await;
    let lib = c.library();
    let id = img_srv.image_id("/Items/1/Images/Primary?tag=abc%2Fdef", Artwork);
    let img = lib.image_request(&id).unwrap();
    let body = lib.fetch_image(&img).await.unwrap().text().await.unwrap();
    assert_eq!(body, "image-bytes");
    let req = &img_srv.take_requests()[0];
    assert!(req.target == "/Items/1/Images/Primary?tag=abc%2Fdef&maxWidth=600&quality=90");
    assert!(req.header("accept") == Some(IMAGE_ACCEPT) && req.has_auth(Jellyfin, Some("token-1")));

    let bd = img_srv.image_id("/Items/1/Images/Backdrop/0?tag=abc", Backdrop);
    let clamped = lib.image_request_with_max_width(&bd, 600).unwrap();
    let full = lib.image_request(&bd).unwrap();
    assert!(clamped.origin_url().contains("maxWidth=600"));
    assert!(full.origin_url().contains("maxWidth=1920"));

    let off = img_srv.image_id("https://other.example.com/Items/1/Images/Primary", Artwork);
    let inv = matches!(
      lib.image_request(&off),
      Err(JellyfinError::ImageReference(
        ImageRefError::InvalidRemoteUrl
      ))
    );
    assert!(inv);

    adopt(&c, Jellyfin, "https://second.example.com", "tok-2", None);
    let mismatch = matches!(
      c.library().fetch_image(&img).await,
      Err(JellyfinError::ImageReferenceServerMismatch)
    );
    assert!(mismatch);
  }

  #[test]
  fn mixed_library_shortcuts_accept_collection_folders_and_reject_plain_folders() {
    let mut mixed_jf = jellyfin_api::models::BaseItemDto::new();
    mixed_jf.id = Some(uuid::Uuid::nil());
    mixed_jf.name = Some(Some("Mixed Library".to_string()));
    mixed_jf.r#type = Some(jellyfin_api::models::BaseItemKind::CollectionFolder);
    mixed_jf.collection_type = None;
    let shortcut = map_video_library_shortcut("https://example.com", mixed_jf)
      .expect("mixed collection folder should be accepted");
    assert_eq!(shortcut.collection_type, "mixed");

    let mut plain_folder = jellyfin_api::models::BaseItemDto::new();
    plain_folder.id = Some(uuid::Uuid::nil());
    plain_folder.name = Some(Some("Root".to_string()));
    plain_folder.r#type = Some(jellyfin_api::models::BaseItemKind::Folder);
    plain_folder.collection_type = None;
    assert!(map_video_library_shortcut("https://example.com", plain_folder).is_none());

    let mut music_jf = jellyfin_api::models::BaseItemDto::new();
    music_jf.id = Some(uuid::Uuid::nil());
    music_jf.name = Some(Some("Music".to_string()));
    music_jf.r#type = Some(jellyfin_api::models::BaseItemKind::CollectionFolder);
    music_jf.collection_type = Some(Some(jellyfin_api::models::CollectionType::Music));
    assert!(map_video_library_shortcut("https://example.com", music_jf).is_none());

    let mut mixed_emby = emby_api::models::BaseItemDto::new();
    mixed_emby.id = Some("mix-1".to_string());
    mixed_emby.name = Some("Mixed Emby".to_string());
    mixed_emby.r#type = Some("CollectionFolder".to_string());
    mixed_emby.collection_type = None;
    let emby_shortcut = map_emby_video_library_shortcut("https://example.com", mixed_emby)
      .expect("mixed Emby collection folder should be accepted");
    assert_eq!(emby_shortcut.collection_type, "mixed");

    let params = emby_browse_items_query(EmbyBrowseItemsQuery {
      library_id: Some("mix-1".to_string()),
      collection_type: VideoLibraryKind::Mixed,
      search_term: None,
      start_index: 0,
      limit: 24,
      sort: VideoLibrarySort::Title,
      sort_direction: VideoLibrarySortDirection::Ascending,
      played_filter: VideoLibraryPlayedFilter::All,
      favorites_only: false,
    });
    assert!(params
      .iter()
      .any(|(k, v)| *k == "IncludeItemTypes" && v == "Movie,Series"));
    assert!(!params.iter().any(|(k, _)| *k == "MediaTypes"));
  }

  #[tokio::test]
  async fn collections_shortcuts_detail_paging_and_home_latest_skip_work_for_both_providers() {
    let boxsets_lib_id = "00000000000000000000000000000023";
    let collection_id = "00000000000000000000000000000070";
    let nested_boxset_id = "00000000000000000000000000000071";

    for provider in BOTH {
      let (srv, c) = FakeMediaServer::connected(provider).await;
      let lib = c.library();

      srv.set_override(move |req| {
        if req.path == "/UserViews" || req.path.ends_with("/Views") {
          let body = format!(
            r#"{{"Items":[
              {{"Id":"{MOVIES_LIB_ID}","Name":"Movies","Type":"CollectionFolder","CollectionType":"movies","RecursiveItemCount":8}},
              {{"Id":"{boxsets_lib_id}","Name":"Collections","Type":"CollectionFolder","CollectionType":"boxsets","RecursiveItemCount":3}}
            ],"TotalRecordCount":2}}"#
          );
          return Some(FakeResponse::ok(body));
        }
        if req.path == format!("/Items/{collection_id}")
          || req.path == format!("/Users/{USER_ID}/Items/{collection_id}")
        {
          let body = format!(
            r#"{{
              "Id":"{collection_id}",
              "Name":"Sci-Fi Anthology",
              "Type":"BoxSet",
              "Overview":"Curated sci-fi collection.",
              "ProductionYear":2024,
              "Genres":["Sci-Fi"],
              "ImageTags":{{"Primary":"boxset-primary","Logo":"boxset-logo"}},
              "BackdropImageTags":["boxset-backdrop"],
              "UserData":{{"Key":"k","PlaybackPositionTicks":600000000,"Played":false,"IsFavorite":true}},
              "MediaSources":[{{"Container":"mkv","MediaStreams":[{{"Type":"Video","Width":1920,"Height":1080}}]}}]
            }}"#
          );
          return Some(FakeResponse::ok(body));
        }
        if req.q("parentId") == Some(collection_id) {
          return match req.q("startIndex") {
            Some("0") => {
              // 3 raw records for limit=2: 1 malformed (missing Id) + 1 valid + 1 excess beyond limit.
              let body = format!(
                r#"{{"Items":[
                  {{"Name":"Malformed Without Id","Type":"Movie"}},
                  {{"Id":"{MOVIE_ID}","Name":"Member Movie","Type":"Movie","ImageTags":{{"Primary":"m-poster"}}}},
                  {{"Id":"{SERIES_ID}","Name":"Excess Beyond Limit","Type":"Series"}}
                ],"TotalRecordCount":5,"StartIndex":0}}"#
              );
              Some(FakeResponse::ok(body))
            }
            Some("2") => {
              // Unknown TotalRecordCount with full raw page (2 == limit) -> has_more = true.
              let body = format!(
                r#"{{"Items":[
                  {{"Id":"{EPISODE_ID}","Name":"Special Episode","Type":"Episode","SeriesId":"{SERIES_ID}","SeriesName":"Anthology"}},
                  {{"Id":"{nested_boxset_id}","Name":"Sub-Collection","Type":"BoxSet"}}
                ]}}"#
              );
              Some(FakeResponse::ok(body))
            }
            Some("4") => {
              // Unknown TotalRecordCount with partial raw page (1 < limit) -> has_more = false.
              let body = format!(
                r#"{{"Items":[
                  {{"Id":"{SERIES_ID}","Name":"Final Series","Type":"Series"}}
                ]}}"#
              );
              Some(FakeResponse::ok(body))
            }
            _ => Some(FakeResponse::ok(r#"{"Items":[],"TotalRecordCount":0}"#)),
          };
        }
        None
      });

      // Home loads shortcuts (keeping "boxsets") while skipping /Items/Latest for "boxsets".
      let (_home, shortcuts, latest_rows) = crate::home::load_home_data(Arc::new(c.clone())).await;
      let shortcuts = shortcuts.unwrap();
      assert_eq!(
        strs(&shortcuts, |s| &s.collection_type),
        ["movies", "boxsets"]
      );
      let latest_rows = latest_rows.unwrap();
      assert_eq!(strs(&latest_rows, |r| &r.library_id), [MOVIES_LIB_ID]);
      let home_reqs = srv.take_requests();
      assert!(home_reqs
        .iter()
        .filter(|r| r.path.ends_with("/Items/Latest"))
        .all(|r| r.q("parentId") != Some(boxsets_lib_id)));

      // BoxSet detail maps non-playable with no media_info.
      let detail = lib.item_detail(collection_id.into()).await.unwrap();
      assert_eq!(detail.id, collection_id);
      assert_eq!(detail.item_type, "BoxSet");
      assert!(!detail.can_play && !detail.can_resume && detail.media_info.is_none());
      assert_eq!(
        srv.img_tail(&detail.artwork_image_id, collection_id),
        "Primary?tag=boxset-primary"
      );
      let _ = srv.take_requests();

      // Page 1: verifies query params, raw-record truncation, and cursor advance over filtered item.
      let page1 = lib
        .collection_items_page(VideoCollectionItemsPageRequest {
          collection_id: collection_id.into(),
          start_index: -5,
          limit: 2,
        })
        .await
        .unwrap();
      assert_eq!(page1.collection_id, collection_id);
      assert_eq!(page1.start_index, 0);
      assert_eq!(page1.limit, 2);
      assert_eq!(page1.total_record_count, 5);
      assert_eq!(
        page1.next_start_index, 2,
        "cursor must advance by raw record count (2), not filtered items.len() (1)"
      );
      assert!(page1.has_more);
      assert_eq!(strs(&page1.items, |i| &i.id), [MOVIE_ID]);

      let reqs = srv.take_requests();
      assert_eq!(reqs.len(), 1);
      let req = &reqs[0];
      req.assert_params(&format!(
        "parentId={collection_id}&startIndex=0&limit=2&recursive=false&enableTotalRecordCount=true&enableUserData=true&enableImages=true&imageTypeLimit=1&!sortBy&!sortOrder&!mediaTypes"
      ));
      assert_eq!(
        req.q_values("includeItemTypes"),
        ["Movie", "Series", "Episode", "BoxSet"]
      );
      assert_eq!(
        req.q_values("enableImageTypes"),
        ["Primary", "Logo", "Backdrop", "Thumb"]
      );
      if provider == Jellyfin {
        req.assert_params("collapseBoxSetItems=false");
      } else {
        req.assert_params("groupItemsIntoCollections=false");
      }

      // Page 2: unknown total with full page keeps has_more = true and returns Episode + BoxSet.
      let page2 = lib
        .collection_items_page(VideoCollectionItemsPageRequest {
          collection_id: collection_id.into(),
          start_index: page1.next_start_index,
          limit: 2,
        })
        .await
        .unwrap();
      assert_eq!(
        (
          page2.start_index,
          page2.next_start_index,
          page2.total_record_count
        ),
        (2, 4, 4)
      );
      assert!(page2.has_more);
      assert_eq!(strs(&page2.items, |i| &i.item_type), ["Episode", "BoxSet"]);

      // Page 3: unknown total with partial page ends pagination.
      let page3 = lib
        .collection_items_page(VideoCollectionItemsPageRequest {
          collection_id: collection_id.into(),
          start_index: page2.next_start_index,
          limit: 2,
        })
        .await
        .unwrap();
      assert_eq!(
        (
          page3.start_index,
          page3.next_start_index,
          page3.total_record_count
        ),
        (4, 5, 5)
      );
      assert!(!page3.has_more);
      assert_eq!(strs(&page3.items, |i| &i.id), [SERIES_ID]);

      // Blank collection ID is rejected before network I/O.
      assert!(lib
        .collection_items_page(VideoCollectionItemsPageRequest {
          collection_id: "   ".into(),
          start_index: 0,
          limit: 24,
        })
        .await
        .is_err());
    }
  }
}
