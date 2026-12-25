//! Complete, bounded library snapshots for metadata the providers cannot query.
//!
//! Countries are production locations, never metadata language or server locale.
//! One active browse snapshot is retained per client. Facet-only scans cannot evict
//! it, and continuation requests never silently rebuild an invalidated snapshot.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;

use super::*;

const PAGE_SIZE: i32 = 100;
const MAX_ITEMS: usize = 20_000;
const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SCAN_BYTES: usize = 32 * 1024 * 1024;
const SCAN_TIMEOUT: Duration = Duration::from_secs(60);
const FRESH_FOR: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Cache {
  revision: AtomicU64,
  catalog: Mutex<Option<Catalog>>,
}

#[derive(Clone, Eq, PartialEq)]
struct Scope {
  provider: MediaServerProvider,
  server_url: String,
  user_id: String,
  authentication_epoch: u64,
}

impl Scope {
  fn capture(client: &JellyfinClient) -> Result<Self, JellyfinError> {
    let state = client.state.read();
    if state.access_token.is_none() {
      return Err(JellyfinError::NotConnected);
    }
    Ok(Self {
      provider: state.provider,
      server_url: state
        .server_url
        .clone()
        .ok_or(JellyfinError::NotConnected)?,
      user_id: state.user_id.clone().ok_or(JellyfinError::NotConnected)?,
      authentication_epoch: state.authentication_epoch,
    })
  }

  fn matches(&self, state: &ClientState) -> bool {
    self.provider == state.provider
      && state.server_url.as_deref() == Some(self.server_url.as_str())
      && state.user_id.as_deref() == Some(self.user_id.as_str())
      && self.authentication_epoch == state.authentication_epoch
      && state.access_token.is_some()
  }
}

#[derive(Eq, PartialEq)]
struct Key {
  scope: Scope,
  revision: u64,
  library_id: String,
  kind: VideoLibraryKind,
  sort: VideoLibrarySort,
  direction: VideoLibrarySortDirection,
  played: VideoLibraryPlayedFilter,
  favorites: bool,
}

impl Key {
  fn new(
    client: &JellyfinClient,
    request: &VideoLibraryPageRequest,
  ) -> Result<Self, JellyfinError> {
    if request.library_id.trim().is_empty() {
      return Err(failed("Library id is required for video filtering"));
    }
    Ok(Self {
      scope: Scope::capture(client)?,
      revision: client.filter_catalog.revision.load(Ordering::Acquire),
      library_id: request.library_id.clone(),
      kind: request.collection_type,
      sort: request.sort,
      direction: request.sort_direction,
      played: request.played_filter,
      favorites: request.favorites_only,
    })
  }

  fn validate(&self, client: &JellyfinClient) -> Result<(), JellyfinError> {
    if self.revision != client.filter_catalog.revision.load(Ordering::Acquire)
      || !self.scope.matches(&client.state.read())
    {
      return Err(stale());
    }
    Ok(())
  }

  fn same_library(&self, other: &Self) -> bool {
    self.scope == other.scope
      && self.revision == other.revision
      && self.library_id == other.library_id
      && self.kind == other.kind
  }
}

struct Catalog {
  key: Key,
  completed: Instant,
  entries: Vec<Entry>,
}

struct Entry {
  item: VideoLibraryItem,
  countries: Vec<String>,
  genres: Vec<String>,
  qualities: BTreeSet<VideoLibraryQuality>,
}

impl Entry {
  fn matches(&self, filters: &VideoLibraryFilters) -> bool {
    filters
      .quality
      .is_none_or(|quality| self.qualities.contains(&quality))
      && matches_label(&self.countries, filters.country.as_deref())
      && matches_label(&self.genres, filters.genre.as_deref())
  }
}

fn matches_label(values: &[String], selected: Option<&str>) -> bool {
  selected.is_none_or(|selected| {
    let selected = selected.trim().to_lowercase();
    selected.is_empty() || values.iter().any(|value| value.to_lowercase() == selected)
  })
}

impl JellyfinLibrary<'_> {
  /// Returns actual production countries, genres, and video raster classes from
  /// this user's complete library. Series have no quality choices. Scans fail
  /// explicitly above 20,000 items, 32 MiB of metadata, or 60 seconds; partial
  /// catalogs are never returned as complete results.
  pub async fn filter_options(
    &self,
    library_id: String,
    collection_type: VideoLibraryKind,
  ) -> Result<VideoLibraryFilterOptions, JellyfinError> {
    let request = VideoLibraryPageRequest {
      library_id,
      collection_type,
      start_index: 0,
      limit: PAGE_SIZE,
      sort: VideoLibrarySort::Title,
      sort_direction: VideoLibrarySortDirection::Ascending,
      played_filter: VideoLibraryPlayedFilter::All,
      favorites_only: false,
      filters: VideoLibraryFilters::default(),
    };
    let key = Key::new(self.client, &request)?;
    let mut cached = self.client.filter_catalog.catalog.lock().await;
    key.validate(self.client)?;
    if let Some(catalog) = cached.as_ref().filter(|catalog| {
      catalog.key.same_library(&key)
        && catalog.key.played == VideoLibraryPlayedFilter::All
        && !catalog.key.favorites
        && catalog.completed.elapsed() < FRESH_FOR
    }) {
      return Ok(options(catalog));
    }
    let catalog = scan(self.client, key).await?;
    let result = options(&catalog);
    // Opening and cancelling a filter panel must preserve ongoing pagination.
    if cached.is_none() {
      *cached = Some(catalog);
    }
    Ok(result)
  }

  /// Invalidates filter snapshots after explicit refresh or a confirmed user-data
  /// mutation. In-flight scans are fenced; existing continuation pages fail with
  /// a stale-snapshot error and must restart from index zero.
  pub fn invalidate_filter_catalog(&self) {
    self
      .client
      .filter_catalog
      .revision
      .fetch_add(1, Ordering::AcqRel);
  }
}

pub(super) async fn browse(
  client: &JellyfinClient,
  request: VideoLibraryPageRequest,
) -> Result<VideoLibraryPage, JellyfinError> {
  let key = Key::new(client, &request)?;
  let start_index = request.start_index.max(0);
  let limit = request.limit.clamp(1, PAGE_SIZE);
  let mut cached = client.filter_catalog.catalog.lock().await;
  key.validate(client)?;
  let matching = cached.as_ref().is_some_and(|catalog| catalog.key == key);
  if start_index > 0 && !matching {
    return Err(stale());
  }
  // Sparse page stores may request index zero again while retaining later pages.
  // Only explicit invalidation or a new query may replace this active snapshot.
  if !matching {
    *cached = Some(scan(client, key).await?);
  }
  let catalog = cached.as_ref().ok_or_else(stale)?;
  catalog.key.validate(client)?;
  let matches = catalog
    .entries
    .iter()
    .filter(|entry| entry.matches(&request.filters));
  let total_record_count = matches.clone().count() as i32;
  let items = matches
    .skip(start_index as usize)
    .take(limit as usize)
    .map(|entry| entry.item.clone())
    .collect::<Vec<_>>();
  Ok(VideoLibraryPage {
    library_id: request.library_id,
    collection_type: request.collection_type,
    start_index,
    limit,
    total_record_count,
    has_more: start_index.saturating_add(items.len() as i32) < total_record_count,
    items,
  })
}

fn options(catalog: &Catalog) -> VideoLibraryFilterOptions {
  let mut qualities = BTreeSet::new();
  let mut countries = BTreeMap::new();
  let mut genres = BTreeMap::new();
  for entry in &catalog.entries {
    qualities.extend(entry.qualities.iter().copied());
    for value in &entry.countries {
      countries
        .entry(value.to_lowercase())
        .or_insert_with(|| value.clone());
    }
    for value in &entry.genres {
      genres
        .entry(value.to_lowercase())
        .or_insert_with(|| value.clone());
    }
  }
  VideoLibraryFilterOptions {
    qualities: qualities.into_iter().collect(),
    countries: countries.into_values().collect(),
    genres: genres.into_values().collect(),
  }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Page {
  items: Vec<Value>,
  total_record_count: usize,
  start_index: Option<usize>,
}

async fn scan(client: &JellyfinClient, key: Key) -> Result<Catalog, JellyfinError> {
  tokio::time::timeout(SCAN_TIMEOUT, scan_complete(client, key))
    .await
    .map_err(|_| failed("Library filter scan exceeded 60 seconds; retry to refresh the library"))?
}

async fn scan_complete(client: &JellyfinClient, key: Key) -> Result<Catalog, JellyfinError> {
  let mut entries = Vec::new();
  let mut ids = HashSet::new();
  let mut expected_total = None;
  let mut bytes = 0;
  loop {
    key.validate(client)?;
    let (page, size) = fetch_page(client, &key, entries.len()).await?;
    bytes += size;
    if bytes > MAX_SCAN_BYTES || page.total_record_count > MAX_ITEMS {
      return Err(failed(
        "Library filter scan exceeds the 20,000-item or 32 MiB metadata limit",
      ));
    }
    if page.start_index.is_some_and(|start| start != entries.len())
      || expected_total.is_some_and(|total| total != page.total_record_count)
      || page.items.len() > PAGE_SIZE as usize
      || entries.len() + page.items.len() > page.total_record_count
      || (page.items.is_empty() && entries.len() < page.total_record_count)
    {
      return Err(failed(
        "Library changed or returned an incomplete filter scan; refresh and retry",
      ));
    }
    expected_total = Some(page.total_record_count);
    for raw in page.items {
      let entry = map_entry(&key, raw)?;
      if !ids.insert(entry.item.id.clone()) {
        return Err(failed(
          "Library returned duplicate items during filter scan; refresh and retry",
        ));
      }
      entries.push(entry);
    }
    if entries.len() == page.total_record_count {
      key.validate(client)?;
      return Ok(Catalog {
        key,
        completed: Instant::now(),
        entries,
      });
    }
  }
}

async fn fetch_page(
  client: &JellyfinClient,
  key: &Key,
  start: usize,
) -> Result<(Page, usize), JellyfinError> {
  let scope = &key.scope;
  let authorization = {
    let state = client.state.read();
    if !scope.matches(&state) {
      return Err(stale());
    }
    JellyfinClient::auth_header_from_parts(
      &state.device_name,
      &state.device_id,
      state.access_token.as_deref(),
    )
  };
  let (path, auth_name) = match scope.provider {
    MediaServerProvider::Jellyfin => ("/Items".to_string(), "Authorization"),
    MediaServerProvider::Emby => (
      format!("/Users/{}/Items", scope.user_id),
      "X-Emby-Authorization",
    ),
  };
  let mut query = emby_browse_items_query(EmbyBrowseItemsQuery {
    library_id: Some(key.library_id.clone()),
    collection_type: key.kind,
    search_term: None,
    start_index: start as i32,
    limit: PAGE_SIZE,
    sort: key.sort,
    sort_direction: key.direction,
    played_filter: key.played,
    favorites_only: key.favorites,
  });
  for (name, value) in &mut query {
    if *name == "Fields" {
      value.push_str(",ProductionLocations,Genres,MediaSources,MediaStreams,Width,Height");
    }
  }
  if scope.provider == MediaServerProvider::Jellyfin {
    for (name, value) in &mut query {
      if *name == "Fields" {
        value.push_str(",RecursiveItemCount");
      } else if *name == "EnableImageTypes" {
        *value = "Primary,Logo,Backdrop,Thumb".to_string();
      }
    }
    query.push(("UserId", scope.user_id.clone()));
    query.push(("CollapseBoxSetItems", "false".to_string()));
  }
  let mut response = client
    .authenticated_http
    .get(format!("{}{path}", scope.server_url))
    .header(
      header::USER_AGENT,
      JellyfinClient::request_user_agent_for(scope.provider),
    )
    .header(auth_name, authorization)
    .query(&query)
    .send()
    .await?;
  if !response.status().is_success() {
    return Err(failed(&format!(
      "Library filter scan returned HTTP {}",
      response.status()
    )));
  }
  if response
    .content_length()
    .is_some_and(|length| length > MAX_PAGE_BYTES as u64)
  {
    return Err(failed("Library filter metadata page exceeds 4 MiB"));
  }
  let mut body = Vec::new();
  while let Some(chunk) = response.chunk().await? {
    if body.len() + chunk.len() > MAX_PAGE_BYTES {
      return Err(failed("Library filter metadata page exceeds 4 MiB"));
    }
    body.extend_from_slice(&chunk);
  }
  key.validate(client)?;
  let page = serde_json::from_slice(&body)
    .map_err(|_| failed("Library returned malformed or incomplete filter metadata"))?;
  Ok((page, body.len()))
}

fn map_entry(key: &Key, raw: Value) -> Result<Entry, JellyfinError> {
  let item_type = raw.get("Type").and_then(Value::as_str);
  let type_matches = match key.kind {
    VideoLibraryKind::Movies => item_type == Some("Movie"),
    VideoLibraryKind::TvShows => item_type == Some("Series"),
    VideoLibraryKind::Mixed => matches!(item_type, Some("Movie" | "Series")),
    VideoLibraryKind::BoxSets => item_type == Some("BoxSet"),
  };
  if !type_matches {
    return Err(failed(
      "Library filter scan returned an unexpected item type",
    ));
  }
  let countries = labels(&raw, "ProductionLocations");
  let genres = labels(&raw, "Genres");
  let qualities = if matches!(key.kind, VideoLibraryKind::Movies | VideoLibraryKind::Mixed)
    && item_type == Some("Movie")
  {
    qualities(&raw, key.scope.provider)
  } else {
    BTreeSet::new()
  };
  let item = match key.scope.provider {
    MediaServerProvider::Jellyfin => {
      let dto = serde_json::from_value(raw)
        .map_err(|_| failed("Library returned invalid Jellyfin filter metadata"))?;
      map_video_library_item(&key.scope.server_url, dto)
    }
    MediaServerProvider::Emby => {
      let dto = serde_json::from_value(raw)
        .map_err(|_| failed("Library returned invalid Emby filter metadata"))?;
      map_emby_video_library_item(&key.scope.server_url, dto)
    }
  }
  .filter(|item| !item.id.is_empty())
  .ok_or_else(|| failed("Library filter scan returned an item without an identity"))?;
  Ok(Entry {
    item,
    countries,
    genres,
    qualities,
  })
}

fn labels(raw: &Value, key: &str) -> Vec<String> {
  raw
    .get(key)
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::trim)
    .filter(|value| !value.is_empty())
    .map(str::to_owned)
    .collect()
}

fn qualities(raw: &Value, provider: MediaServerProvider) -> BTreeSet<VideoLibraryQuality> {
  let mut result = BTreeSet::new();
  let sources = raw
    .get("MediaSources")
    .and_then(Value::as_array)
    .filter(|sources| !sources.is_empty());
  if let Some(sources) = sources {
    for source in sources {
      stream_qualities(source, provider, &mut result);
    }
  } else {
    stream_qualities(raw, provider, &mut result);
  }
  result
}

fn stream_qualities(
  raw: &Value,
  provider: MediaServerProvider,
  result: &mut BTreeSet<VideoLibraryQuality>,
) {
  for stream in raw
    .get("MediaStreams")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
  {
    if stream.get("Type").and_then(Value::as_str) != Some("Video") {
      continue;
    }
    let width = stream
      .get("Width")
      .and_then(Value::as_u64)
      .filter(|width| *width > 0);
    let dimension = width.or_else(|| stream.get("Height").and_then(Value::as_u64));
    let (hd, full_hd, uhd) = if width.is_some() {
      (1280, 1920, 3840)
    } else {
      (720, 1080, 2160)
    };
    let quality = match dimension {
      Some(value) if value >= uhd => VideoLibraryQuality::Uhd,
      Some(value) if value >= full_hd => VideoLibraryQuality::FullHd,
      Some(value) if value >= hd => VideoLibraryQuality::Hd,
      _ => continue,
    };
    result.insert(quality);
    let dolby_vision = match provider {
      MediaServerProvider::Jellyfin => matches!(
        stream.get("VideoRangeType").and_then(Value::as_str),
        Some(
          "DOVI"
            | "DOVIWithHDR10"
            | "DOVIWithHLG"
            | "DOVIWithSDR"
            | "DOVIWithEL"
            | "DOVIWithHDR10Plus"
            | "DOVIWithELHDR10Plus"
        )
      ),
      MediaServerProvider::Emby => {
        stream.get("ExtendedVideoType").and_then(Value::as_str) == Some("DolbyVision")
      }
    };
    if quality == VideoLibraryQuality::Uhd && dolby_vision {
      result.insert(VideoLibraryQuality::DolbyVision);
    }
  }
}

fn failed(message: &str) -> JellyfinError {
  JellyfinError::HttpError(message.to_string())
}

fn stale() -> JellyfinError {
  failed("Library filter snapshot is stale; refresh from the first page")
}

#[cfg(test)]
mod tests {
  use std::collections::VecDeque;
  use std::sync::Arc;

  use serde_json::json;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  use super::super::fake_server::{FakeMediaServer, FakeResponse};
  use super::*;
  use MediaServerProvider::{Emby, Jellyfin};

  async fn queued(
    provider: MediaServerProvider,
    responses: Vec<Value>,
  ) -> (FakeMediaServer, JellyfinClient) {
    let (srv, c) = FakeMediaServer::connected(provider).await;
    let q = Arc::new(parking_lot::Mutex::new(VecDeque::from(responses)));
    srv.set_override(move |_| {
      let next = q
        .lock()
        .pop_front()
        .map(|v| FakeResponse::ok(v.to_string()));
      Some(next.unwrap_or_else(|| FakeResponse::status("500 Unexpected Request", "null")))
    });
    (srv, c)
  }

  fn request() -> VideoLibraryPageRequest {
    VideoLibraryPageRequest {
      library_id: "00000000000000000000000000000002".into(),
      collection_type: VideoLibraryKind::Movies,
      start_index: 0,
      limit: 2,
      sort: VideoLibrarySort::Title,
      sort_direction: VideoLibrarySortDirection::Ascending,
      played_filter: VideoLibraryPlayedFilter::All,
      favorites_only: false,
      filters: VideoLibraryFilters {
        country: Some("Japan".into()),
        ..VideoLibraryFilters::default()
      },
    }
  }

  fn movie(index: u128, country: &str) -> Value {
    json!({
      "Id": Uuid::from_u128(index + 100).to_string(),
      "Type": "Movie", "Name": format!("Movie {index}"),
      "ProductionLocations": [country], "Genres": ["Drama"],
      "MediaSources": [{"Id": "version", "MediaStreams": [{"Type": "Video", "Width": 3840, "Height": 1600}]}]
    })
  }

  fn page(items: Vec<Value>, start: usize, total: usize) -> Value {
    json!({"Items": items, "StartIndex": start, "TotalRecordCount": total})
  }

  async fn blocking_client(
    body: Option<String>,
  ) -> (
    JellyfinClient,
    tokio::task::JoinHandle<()>,
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
  ) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (arrived_tx, arrived_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
      let (mut sock, _) = listener.accept().await.unwrap();
      let (mut raw, mut buf) = (Vec::new(), [0_u8; 4096]);
      while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut buf).await.unwrap();
        if n == 0 {
          break;
        }
        raw.extend_from_slice(&buf[..n]);
      }
      let _ = arrived_tx.send(());
      let _ = release_rx.await;
      if let Some(body) = body {
        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = sock.write_all(resp.as_bytes()).await;
      }
    });
    let c = JellyfinClient::new();
    {
      let mut s = c.state.write();
      s.provider = Jellyfin;
      s.server_url = Some(url);
      s.user_id = Some("00000000000000000000000000000001".into());
      s.replace_access_token(Some("test-token".into()));
    }
    (c, task, arrived_rx, release_tx)
  }

  async fn browse(
    c: &JellyfinClient,
    r: VideoLibraryPageRequest,
  ) -> Result<VideoLibraryPage, JellyfinError> {
    c.library().browse_video(r).await
  }

  fn names(page: &VideoLibraryPage) -> Vec<&str> {
    page.items.iter().map(|i| i.name.as_str()).collect()
  }

  fn next_req(start_index: i32) -> VideoLibraryPageRequest {
    let mut r = request();
    r.start_index = start_index;
    r
  }

  #[tokio::test]
  async fn both_providers_filter_the_complete_library_before_counting_and_paging() {
    for provider in [Jellyfin, Emby] {
      let items: Vec<_> = (0..205)
        .map(|i| movie(i, if i < 100 { "France" } else { "Japan" }))
        .collect();
      let pages = vec![
        page(items[..100].to_vec(), 0, 205),
        page(items[100..200].to_vec(), 100, 205),
        page(items[200..].to_vec(), 200, 205),
      ];
      let (srv, c) = queued(provider, pages).await;
      let mut req = request();
      req.sort = VideoLibrarySort::RecentlyAdded;
      req.sort_direction = VideoLibrarySortDirection::Descending;
      req.played_filter = VideoLibraryPlayedFilter::Unplayed;
      req.favorites_only = true;
      req.filters.genre = Some("drama".into());
      req.filters.quality = Some(VideoLibraryQuality::Uhd);

      let first = browse(&c, req.clone()).await.unwrap();
      assert!(first.total_record_count == 105 && first.has_more);
      assert_eq!(names(&first), ["Movie 100", "Movie 101"]);

      // TTL is intentionally ignored for every page in an active browse query.
      c.filter_catalog
        .catalog
        .lock()
        .await
        .as_mut()
        .unwrap()
        .completed = Instant::now() - FRESH_FOR - Duration::from_secs(1);
      req.start_index = 2;
      let second = browse(&c, req.clone()).await.unwrap();
      assert!(second.total_record_count == 105 && names(&second) == ["Movie 102", "Movie 103"]);
      req.start_index = 0;
      let reloaded = browse(&c, req).await.unwrap();
      assert!(reloaded.total_record_count == 105 && reloaded.items[0].id == first.items[0].id);

      let reqs = srv.take_requests();
      assert_eq!(
        reqs.len(),
        3,
        "continuation must reuse the same complete snapshot"
      );
      for (i, r) in reqs.iter().enumerate() {
        let spec = format!(
          "StartIndex={}&Limit=100&IsPlayed=false&IsFavorite=true&SortBy=DateCreated&SortOrder=Descending&ParentId=00000000000000000000000000000002",
          i * 100
        );
        r.assert_params(&spec);
        assert!(r
          .q("Fields")
          .unwrap()
          .contains("ProductionLocations,Genres,MediaSources,MediaStreams"));
        if provider == Jellyfin {
          assert!(
            r.raw_path == "/Items" && r.q("UserId") == Some("00000000000000000000000000000001")
          );
        } else {
          assert_eq!(r.raw_path, "/Users/00000000000000000000000000000001/Items");
        }
      }
    }
  }

  #[tokio::test]
  async fn facets_and_dolby_vision_use_actual_same_version_metadata_for_both_providers() {
    use VideoLibraryQuality::{DolbyVision, FullHd, Hd, Uhd};
    for provider in [Jellyfin, Emby] {
      let mut sep = movie(0, " Japan ");
      sep["MediaSources"] = json!([
        {"Id":"4k-sdr","MediaStreams":[{"Type":"Video","Width":3840,"Height":1600}]},
        {"Id":"1080-dv","MediaStreams":[{"Type":"Video","Width":1920,"Height":800,"VideoRangeType":"DOVI","ExtendedVideoType":"DolbyVision"}]}
      ]);
      let mut dv = movie(1, "France");
      dv["Genres"] = json!(["Action", "Drama"]);
      dv["MediaSources"][0]["MediaStreams"][0]["VideoRangeType"] = json!("DOVIWithHDR10");
      dv["MediaSources"][0]["MediaStreams"][0]["ExtendedVideoType"] = json!("DolbyVision");
      let mut unk = movie(2, "japan");
      unk["MediaSources"] = json!([]);
      unk["MediaStreams"] = json!([{"Type":"Video","Width":3840,"Height":2160,"VideoRangeType":"DOVIInvalid","ExtendedVideoType":"None"}]);
      let mut hd = movie(3, "France");
      hd["MediaSources"][0]["MediaStreams"] = json!([{"Type":"Video","Height":720}]);

      let (srv, c) = queued(provider, vec![page(vec![sep, dv, unk, hd], 0, 4)]).await;
      let mut req = request();
      let lib_id = req.library_id.clone();
      let facets = c
        .library()
        .filter_options(lib_id, VideoLibraryKind::Movies)
        .await
        .unwrap();
      assert!(facets.countries == ["France", "Japan"] && facets.genres == ["Action", "Drama"]);
      assert_eq!(facets.qualities, [Hd, FullHd, Uhd, DolbyVision]);

      req.filters = VideoLibraryFilters {
        quality: Some(DolbyVision),
        ..VideoLibraryFilters::default()
      };
      let filtered = browse(&c, req).await.unwrap();
      assert_eq!(
        filtered.total_record_count, 1,
        "DV cannot combine 4k SDR and 1080 DV versions"
      );
      assert!(filtered.items[0].name == "Movie 1" && srv.take_requests().len() == 1);
    }
  }

  #[tokio::test]
  async fn series_never_claim_episode_quality_but_keep_country_and_genre_facets() {
    for provider in [Jellyfin, Emby] {
      let mut series = movie(0, "Japan");
      series["Type"] = json!("Series");
      let (_srv, c) = queued(provider, vec![page(vec![series], 0, 1)]).await;
      let opts = c
        .library()
        .filter_options(request().library_id, VideoLibraryKind::TvShows)
        .await
        .unwrap();
      assert!(opts.qualities.is_empty() && opts.countries == ["Japan"] && opts.genres == ["Drama"]);
    }
  }

  #[tokio::test]
  async fn mixed_library_filters_extract_movie_quality_only_and_keep_series_for_country_and_genre()
  {
    for provider in [Jellyfin, Emby] {
      let film = movie(0, "Japan");
      let mut series = movie(1, "France");
      series["Type"] = json!("Series");
      series["Name"] = json!("Series 1");
      series["MediaSources"] = json!([
        {"Id": "ignored", "MediaStreams": [{"Type": "Video", "Height": 720}]}
      ]);
      let (srv, c) = queued(provider, vec![page(vec![film, series], 0, 2)]).await;
      let mut req = request();
      req.collection_type = VideoLibraryKind::Mixed;

      let opts = c
        .library()
        .filter_options(req.library_id.clone(), VideoLibraryKind::Mixed)
        .await
        .unwrap();
      assert_eq!(opts.qualities, [VideoLibraryQuality::Uhd]);
      assert_eq!(opts.countries, ["France", "Japan"]);
      assert_eq!(opts.genres, ["Drama"]);

      req.filters = VideoLibraryFilters {
        genre: Some("Drama".into()),
        ..VideoLibraryFilters::default()
      };
      let by_genre = browse(&c, req.clone()).await.unwrap();
      assert_eq!(names(&by_genre), ["Movie 0", "Series 1"]);

      req.filters = VideoLibraryFilters {
        quality: Some(VideoLibraryQuality::Uhd),
        ..VideoLibraryFilters::default()
      };
      let by_quality = browse(&c, req).await.unwrap();
      assert_eq!(names(&by_quality), ["Movie 0"]);

      let reqs = srv.take_requests();
      assert_eq!(reqs.len(), 1);
      assert_eq!(reqs[0].q("IncludeItemTypes"), Some("Movie,Series"));
      assert!(reqs[0].q("MediaTypes").is_none());
    }
  }

  #[tokio::test]
  async fn boxset_library_filters_scan_boxsets_without_media_types_or_quality_facets() {
    for provider in [Jellyfin, Emby] {
      let mut collection = movie(0, "Japan");
      collection["Type"] = json!("BoxSet");
      collection["Name"] = json!("Collection 0");
      let (srv, c) = queued(provider, vec![page(vec![collection], 0, 1)]).await;
      let mut req = request();
      req.collection_type = VideoLibraryKind::BoxSets;

      let opts = c
        .library()
        .filter_options(req.library_id.clone(), VideoLibraryKind::BoxSets)
        .await
        .unwrap();
      assert!(opts.qualities.is_empty());
      assert_eq!(opts.countries, ["Japan"]);
      assert_eq!(opts.genres, ["Drama"]);

      let filtered = browse(&c, req).await.unwrap();
      assert_eq!(names(&filtered), ["Collection 0"]);
      assert_eq!(filtered.collection_type, VideoLibraryKind::BoxSets);

      let reqs = srv.take_requests();
      assert_eq!(reqs.len(), 1);
      assert_eq!(reqs[0].q("IncludeItemTypes"), Some("BoxSet"));
      assert!(reqs[0].q("MediaTypes").is_none());
    }
  }

  #[tokio::test]
  async fn facet_scan_preserves_an_active_restricted_browse_snapshot() {
    let items = vec![movie(0, "Japan"), movie(1, "Japan"), movie(2, "Japan")];
    let (srv, c) = queued(
      Jellyfin,
      vec![page(items, 0, 3), page(vec![movie(3, "France")], 0, 1)],
    )
    .await;
    let mut req = request();
    req.played_filter = VideoLibraryPlayedFilter::Unplayed;
    assert_eq!(browse(&c, req.clone()).await.unwrap().total_record_count, 3);
    let facets = c
      .library()
      .filter_options(req.library_id.clone(), req.collection_type)
      .await
      .unwrap();
    assert_eq!(facets.countries, ["France"]);
    req.start_index = 2;
    let next = browse(&c, req).await.unwrap();
    assert!(next.items[0].name == "Movie 2" && next.total_record_count == 3);
    let reqs = srv.take_requests();
    assert!(reqs.len() == 2 && reqs[1].q("IsPlayed").is_none());
  }

  #[tokio::test]
  async fn incomplete_duplicate_and_over_limit_scans_never_publish_partial_results() {
    let cases = vec![
      vec![page(vec![movie(0, "Japan")], 0, 2), page(vec![], 1, 2)],
      vec![page(vec![movie(0, "Japan")], 0, 2)],
      vec![
        page(vec![movie(0, "Japan")], 0, 2),
        page(vec![movie(1, "Japan")], 1, 3),
      ],
      vec![page(vec![movie(0, "Japan"), movie(0, "Japan")], 0, 2)],
      vec![page(vec![], 0, MAX_ITEMS + 1)],
      vec![json!({"Items":[movie(0,"Japan")],"StartIndex":0})],
      vec![page(vec![movie(0, "Japan")], 10, 1)],
    ];
    for responses in cases {
      let (srv, c) = queued(Jellyfin, responses).await;
      assert!(browse(&c, request()).await.is_err());
      let _ = srv.take_requests();
      assert!(browse(&c, next_req(1)).await.is_err() && srv.take_requests().is_empty());
    }
  }

  #[tokio::test]
  async fn invalidation_and_session_changes_reject_continuation_without_rescanning() {
    let pages = vec![
      page(
        vec![movie(0, "Japan"), movie(1, "Japan"), movie(2, "Japan")],
        0,
        3,
      ),
      page(vec![movie(3, "Japan")], 0, 1),
      page(vec![movie(4, "Japan")], 0, 1),
    ];
    let (srv, c) = queued(Jellyfin, pages).await;
    browse(&c, request()).await.unwrap();
    c.library().invalidate_filter_catalog();
    let err = browse(&c, next_req(2)).await.unwrap_err().to_string();
    assert!(err.contains("stale") && srv.take_requests().len() == 1);
    assert_eq!(
      browse(&c, request()).await.unwrap().items[0].name,
      "Movie 3"
    );

    // Even reauthentication as the same server/user has a distinct epoch.
    c.state
      .write()
      .replace_access_token(Some("new-session-token".into()));
    assert!(browse(&c, next_req(2)).await.is_err() && srv.take_requests().len() == 1);
    assert_eq!(
      browse(&c, request()).await.unwrap().items[0].name,
      "Movie 4"
    );
    assert!(srv.take_requests()[0].has_auth(Jellyfin, Some("new-session-token")));
  }

  #[tokio::test]
  async fn confirmed_user_data_mutations_invalidate_shared_filter_snapshots() {
    for provider in [Jellyfin, Emby] {
      let pages = vec![
        page(vec![movie(0, "Japan"), movie(1, "Japan")], 0, 2),
        json!({"Key":"item","IsFavorite":true,"Played":false}),
        page(vec![movie(0, "Japan"), movie(1, "Japan")], 0, 2),
        Value::Null,
      ];
      let (srv, c) = queued(provider, pages).await;
      let first = browse(&c, request()).await.unwrap();
      let upd = VideoUserDataUpdateRequest {
        item_id: first.items[0].id.clone(),
        action: VideoUserDataAction::Favorite,
      };
      c.library().update_user_data(upd).await.unwrap();
      assert!(browse(&c, next_req(1)).await.is_err() && srv.take_requests().len() == 2);

      browse(&c, request()).await.unwrap();
      let stop = PlaybackStopInfo {
        item_id: first.items[0].id.clone(),
        media_source_id: None,
        play_session_id: None,
        position_ticks: Some(1_000_000),
      };
      c.playback().report_playback_stop(&stop).await.unwrap();
      assert!(browse(&c, next_req(1)).await.is_err() && srv.take_requests().len() == 2);
    }
  }

  #[tokio::test]
  async fn cancelled_scan_releases_the_cache_without_publishing_partial_metadata() {
    let (c, srv, arrived, release) = blocking_client(None).await;
    let scanning = c.clone();
    let task = tokio::spawn(async move { browse(&scanning, request()).await });
    arrived.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let res = tokio::time::timeout(Duration::from_secs(1), browse(&c, next_req(1))).await;
    assert!(res
      .expect("cache lock released after cancellation")
      .is_err());
    drop(release);
    srv.abort();
  }

  #[tokio::test]
  async fn session_change_during_http_scan_cannot_publish_old_metadata() {
    let body = page(vec![movie(0, "Japan")], 0, 1).to_string();
    let (c, srv, arrived, release) = blocking_client(Some(body)).await;
    let scanning = c.clone();
    let task = tokio::spawn(async move { browse(&scanning, request()).await });
    arrived.await.unwrap();
    {
      let mut s = c.state.write();
      s.user_id = Some("00000000000000000000000000000003".into());
      s.replace_access_token(Some("other-account".into()));
    }
    release.send(()).unwrap();
    let err = task.await.unwrap().unwrap_err().to_string();
    assert!(err.contains("stale"));
    assert!(browse(&c, next_req(1)).await.is_err());
    srv.abort();
  }
}
