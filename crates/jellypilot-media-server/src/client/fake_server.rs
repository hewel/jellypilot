use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Barrier};

use super::{JellyfinClient, MediaServerProvider};
use crate::image_ref::{decode_image_id, image_id_for_url, ImageRefKind};

pub(super) const USER_ID: &str = "00000000000000000000000000000001";
pub(super) const MOVIES_LIB_ID: &str = "00000000000000000000000000000020";
pub(super) const SHOWS_LIB_ID: &str = "00000000000000000000000000000021";
pub(super) const MOVIE_ID: &str = "00000000000000000000000000000030";
pub(super) const TMDB_MOVIE_ID: &str = "00000000000000000000000000000050";
pub(super) const TMDB_EPISODE_ID: &str = "00000000000000000000000000000055";
pub(super) const TMDB_SERIES_ID: &str = "00000000000000000000000000000056";
pub(super) const SERIES_ID: &str = "00000000000000000000000000000060";
pub(super) const SEASON_ID: &str = "00000000000000000000000000000061";
pub(super) const EPISODE_ID: &str = "00000000000000000000000000000062";
pub(super) const EPISODE_2_ID: &str = "00000000000000000000000000000063";
pub(super) const EPISODE_3_ID: &str = "00000000000000000000000000000064";

type RouteOverride = Arc<dyn Fn(&CapturedRequest) -> Option<FakeResponse> + Send + Sync>;

#[derive(Debug, Clone)]
pub(super) struct CapturedRequest {
  pub(super) method: String,
  pub(super) target: String,
  pub(super) raw_path: String,
  pub(super) path: String,
  pub(super) query: Vec<(String, String)>,
  pub(super) headers: Vec<(String, String)>,
  pub(super) body: String,
}

impl CapturedRequest {
  pub(super) fn header(&self, name: &str) -> Option<&str> {
    self
      .headers
      .iter()
      .find(|(k, _)| k.eq_ignore_ascii_case(name))
      .map(|(_, v)| v.as_str())
  }
  pub(super) fn q(&self, name: &str) -> Option<&str> {
    self
      .query
      .iter()
      .find(|(k, _)| k.eq_ignore_ascii_case(name))
      .map(|(_, v)| v.as_str())
  }
  pub(super) fn q_values(&self, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in &self.query {
      if k.eq_ignore_ascii_case(name) {
        out.extend(v.split(',').map(str::to_owned));
      }
    }
    out
  }
  pub(super) fn assert_params(&self, spec: &str) {
    for part in spec.split('&') {
      if let Some(key) = part.strip_prefix('!') {
        assert_eq!(self.q(key), None, "unexpected {key} in {}", self.target);
      } else if let Some((k, v)) = part.split_once('=') {
        assert_eq!(self.q(k), Some(v), "query {k} in {}", self.target);
      }
    }
  }
  pub(super) fn has_chrome_ua(&self) -> bool {
    self.header("user-agent").is_some_and(|ua| {
      let ua = ua.to_ascii_lowercase();
      ua.contains("mozilla/5.0") && ua.contains("chrome/") && ua.contains("jellypilot/")
    })
  }
  pub(super) fn has_auth(&self, provider: MediaServerProvider, token: Option<&str>) -> bool {
    let hdr = match provider {
      MediaServerProvider::Jellyfin => "authorization",
      MediaServerProvider::Emby => "x-emby-authorization",
    };
    self.header(hdr).is_some_and(|a| {
      a.trim_start().starts_with("MediaBrowser ")
        && token.is_none_or(|t| a.contains(&format!("Token=\"{t}\"")))
    })
  }
  pub(super) fn device_id(&self) -> Option<String> {
    let a = self
      .header("authorization")
      .or_else(|| self.header("x-emby-authorization"))?;
    let rest = a.split_once("DeviceId=\"")?.1;
    Some(rest[..rest.find('"')?].to_owned())
  }
}

pub(super) enum FakeResponse {
  Json(&'static str, String),
  Raw(&'static str, &'static str, Vec<u8>),
  Redirect(String),
  Disconnect,
}

impl FakeResponse {
  pub(super) fn ok(body: impl Into<String>) -> Self {
    Self::Json("200 OK", body.into())
  }
  pub(super) fn status(code: &'static str, body: impl Into<String>) -> Self {
    Self::Json(code, body.into())
  }
}

pub(super) struct FakeServerState {
  pub(super) provider: MediaServerProvider,
  pub(super) base_path: String,
  pub(super) user_id: String,
  pub(super) user_name: String,
  pub(super) access_token: String,
  pub(super) strict_modern_jellyfin_auth: bool,
  pub(super) route_override: Option<RouteOverride>,
  pub(super) barrier: Option<(Vec<String>, Arc<Barrier>)>,
}

pub(super) struct FakeMediaServer {
  addr: std::net::SocketAddr,
  pub(super) state: Arc<Mutex<FakeServerState>>,
  requests: Arc<Mutex<Vec<CapturedRequest>>>,
  task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeMediaServer {
  fn drop(&mut self) {
    self.task.abort();
  }
}

impl FakeMediaServer {
  pub(super) async fn start(provider: MediaServerProvider) -> Self {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let tok = if provider == MediaServerProvider::Jellyfin {
      "token-1"
    } else {
      "emby-token"
    };
    let state = Arc::new(Mutex::new(FakeServerState {
      provider,
      base_path: String::new(),
      user_id: USER_ID.into(),
      user_name: "Ada".into(),
      access_token: tok.into(),
      strict_modern_jellyfin_auth: false,
      route_override: None,
      barrier: None,
    }));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (s, r) = (Arc::clone(&state), Arc::clone(&requests));
    let task = tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(handle_connection(stream, Arc::clone(&s), Arc::clone(&r)));
      }
    });
    Self {
      addr,
      state,
      requests,
      task,
    }
  }

  pub(super) async fn connected(provider: MediaServerProvider) -> (Self, JellyfinClient) {
    let s = Self::start(provider).await;
    let c = s.connect_client();
    (s, c)
  }

  pub(super) fn origin_url(&self) -> String {
    format!("http://{}", self.addr)
  }
  pub(super) fn url(&self) -> String {
    format!("http://{}{}", self.addr, self.state.lock().base_path)
  }
  pub(super) fn set_base_path(&self, base_path: &str) {
    self.state.lock().base_path = base_path.into();
  }
  pub(super) fn clear_override(&self) {
    self.state.lock().route_override = None;
  }
  pub(super) fn take_requests(&self) -> Vec<CapturedRequest> {
    std::mem::take(&mut *self.requests.lock())
  }
  pub(super) fn set_override<
    F: Fn(&CapturedRequest) -> Option<FakeResponse> + Send + Sync + 'static,
  >(
    &self,
    f: F,
  ) {
    self.state.lock().route_override = Some(Arc::new(f));
  }
  pub(super) fn fail_all(&self, code: &'static str, body: &'static str) {
    self.set_override(move |_| Some(FakeResponse::status(code, body)));
  }
  pub(super) fn set_barrier(&self, paths: Vec<String>) {
    self.state.lock().barrier = Some((paths.clone(), Arc::new(Barrier::new(paths.len()))));
  }
  pub(super) fn connect_client(&self) -> JellyfinClient {
    let c = JellyfinClient::new();
    self.attach_client(&c);
    c
  }
  pub(super) fn attach_client(&self, client: &JellyfinClient) {
    let snap = self.state.lock();
    let mut s = client.state.write();
    s.provider = snap.provider;
    s.server_url = Some(format!("http://{}{}", self.addr, snap.base_path));
    s.replace_access_token(Some(snap.access_token.clone()));
    s.user_id = Some(snap.user_id.clone());
    s.user_name = Some(snap.user_name.clone());
  }
  pub(super) fn image_id(&self, path: &str, kind: ImageRefKind) -> String {
    let provider = self.state.lock().provider;
    let base = self.url();
    let url = if path.starts_with("http") {
      path.into()
    } else {
      format!("{base}{path}")
    };
    image_id_for_url(provider, &base, url, kind).unwrap()
  }
  pub(super) fn img_tail(&self, id: &Option<String>, item: &str) -> String {
    let u = decode_image_id(id.as_deref().expect("image id"))
      .unwrap()
      .remote_url;
    let prefix = format!("{}/Items/{item}/Images/", self.url());
    u.strip_prefix(&prefix)
      .unwrap_or_else(|| panic!("expected {prefix}, got {u}"))
      .to_owned()
  }
}

pub(super) struct OffOriginTarget {
  pub(super) url: String,
  signal: Option<oneshot::Sender<()>>,
  task: tokio::task::JoinHandle<bool>,
}

impl OffOriginTarget {
  pub(super) async fn start() -> Self {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = oneshot::channel();
    let task = tokio::spawn(async move {
      let _ = rx.await;
      let hit = tokio::time::timeout(Duration::from_millis(150), listener.accept()).await;
      matches!(hit, Ok(Ok(_)))
    });
    Self {
      url: format!("http://{addr}/capture"),
      signal: Some(tx),
      task,
    }
  }

  pub(super) async fn assert_never_contacted(mut self) {
    let _ = self.signal.take().map(|tx| tx.send(()));
    assert!(!self.task.await.unwrap(), "redirect target contacted");
  }
}

async fn handle_connection(
  mut stream: TcpStream,
  state: Arc<Mutex<FakeServerState>>,
  requests: Arc<Mutex<Vec<CapturedRequest>>>,
) {
  let base_path = state.lock().base_path.clone();
  let Some(req) = read_request(&mut stream, &base_path).await else {
    return;
  };
  let barrier = state.lock().barrier.as_ref().and_then(|(paths, b)| {
    let hit = paths
      .iter()
      .any(|p| req.path.starts_with(p) || req.raw_path.starts_with(p));
    hit.then(|| Arc::clone(b))
  });
  if let Some(b) = barrier {
    b.wait().await;
  }
  requests.lock().push(req.clone());
  let resp = {
    let g = state.lock();
    g.route_override
      .as_ref()
      .and_then(|f| f(&req))
      .unwrap_or_else(|| route(&g, &req))
  };
  let (status, ct, extra, body) = match resp {
    FakeResponse::Disconnect => return,
    FakeResponse::Json(s, b) => (s, "application/json", String::new(), b.into_bytes()),
    FakeResponse::Raw(s, ct, b) => (s, ct, String::new(), b),
    FakeResponse::Redirect(loc) => (
      "302 Found",
      "application/json",
      format!("location: {loc}\r\n"),
      br#"{"Message":"redirect"}"#.to_vec(),
    ),
  };
  let head = format!("HTTP/1.1 {status}\r\n{extra}content-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
  let _ = stream.write_all(head.as_bytes()).await;
  if !body.is_empty() {
    let _ = stream.write_all(&body).await;
  }
}

async fn read_request(stream: &mut TcpStream, base: &str) -> Option<CapturedRequest> {
  let (mut buf, mut chunk) = (Vec::with_capacity(2048), [0_u8; 2048]);
  let end = loop {
    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
      break pos + 4;
    }
    let n = stream.read(&mut chunk).await.ok()?;
    if n == 0 {
      return None;
    }
    buf.extend_from_slice(&chunk[..n]);
  };
  let head = String::from_utf8_lossy(&buf[..end - 4]).into_owned();
  let mut lines = head.lines();
  let mut parts = lines.next()?.split_whitespace();
  let (method, target) = (parts.next()?.to_owned(), parts.next()?.to_owned());
  let (mut headers, mut len) = (Vec::new(), 0usize);
  for line in lines {
    if let Some((k, v)) = line.split_once(':') {
      let (key, val) = (k.trim().to_ascii_lowercase(), v.trim().to_owned());
      if key == "content-length" {
        len = val.parse().unwrap_or(0);
      }
      headers.push((key, val));
    }
  }
  let mut body = buf[end..].to_vec();
  while body.len() < len {
    let n = stream.read(&mut chunk).await.ok()?;
    if n == 0 {
      break;
    }
    body.extend_from_slice(&chunk[..n]);
  }
  body.truncate(len);
  let parsed = url::Url::parse(&format!("http://localhost{target}")).ok()?;
  let raw_path = parsed.path().to_owned();
  let path = strip_base(&raw_path, base).unwrap_or(&raw_path).to_owned();
  let query = parsed.query_pairs().into_owned().collect();
  let body = String::from_utf8_lossy(&body).into_owned();
  Some(CapturedRequest {
    method,
    target,
    raw_path,
    path,
    query,
    headers,
    body,
  })
}

fn strip_base<'a>(raw_path: &'a str, base: &str) -> Option<&'a str> {
  if base.is_empty() {
    return Some(raw_path);
  }
  match raw_path.strip_prefix(base)? {
    "" => Some("/"),
    rest if rest.starts_with('/') => Some(rest),
    _ => None,
  }
}

fn route(state: &FakeServerState, req: &CapturedRequest) -> FakeResponse {
  use FakeResponse as R;
  if let Some(rest) = req.raw_path.strip_prefix("/3/") {
    if req.q("api_key") != Some("tmdb-key-1") {
      return R::status("401 Unauthorized", r#"{"status_code":7}"#);
    }
    return match rest {
      "movie/1339713" => R::ok(r#"{"id":1339713,"original_language":"en"}"#),
      "tv/279323" => R::ok(r#"{"id":279323,"original_language":"ko"}"#),
      _ => R::status("404 Not Found", "{}"),
    };
  }
  if !state.base_path.is_empty() && strip_base(&req.raw_path, &state.base_path).is_none() {
    return R::status("404 Not Found", "{}");
  }
  if state.strict_modern_jellyfin_auth {
    let by_q = req
      .query
      .iter()
      .any(|(k, v)| k.eq_ignore_ascii_case("ApiKey") && v == &state.access_token);
    let ok = req.has_auth(MediaServerProvider::Jellyfin, Some(&state.access_token)) || by_q;
    return if ok {
      R::ok(format!(r#"{{"Name":"{}"}}"#, state.user_name))
    } else {
      R::status("401 Unauthorized", "{}")
    };
  }

  let (m, p) = (req.method.as_str(), req.path.as_str());
  let sub = p
    .strip_prefix("/Users/")
    .and_then(|r| r.split_once('/').map(|(_, s)| s));
  let jf = state.provider == MediaServerProvider::Jellyfin;
  let (sname, sid, ver) = if jf {
    ("Jellyfin Home", "jf-1", "10.11.0")
  } else {
    ("Emby Home", "emby-1", "4.9.3.0")
  };
  let (uid, uname, tok) = (&state.user_id, &state.user_name, &state.access_token);
  let auth = format!(
    r#"{{"User":{{"Id":"{uid}","Name":"{uname}"}},"AccessToken":"{tok}","ServerId":"{sid}"}}"#
  );
  let user = format!(r#"{{"Id":"{uid}","Name":"{uname}"}}"#);
  let json = match (m, p, sub) {
    ("GET", "/System/Info/Public" | "/System/Info", _) => format!(r#"{{"ServerName":"{sname}","Version":"{ver}","Id":"{sid}"}}"#),
    ("POST", "/Users/AuthenticateByName", _) => {
      let b: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
      if b["Pw"].as_str() == Some("correct horse battery staple") { auth } else { return R::status("401 Unauthorized", "{}"); }
    }
    ("GET", "/Users/Me", _) => user,
    ("GET", p, None) if p.starts_with("/Users/") => user,
    ("POST", "/QuickConnect/Initiate", _) => r#"{"Code":"ABCD12","Secret":"secret-123"}"#.into(),
    ("GET", "/QuickConnect/Connect", _) => format!(r#"{{"Authenticated":true,"Code":"ABCD12","Secret":"{}"}}"#, req.q("secret").unwrap_or("secret-123")),
    ("POST", "/Users/AuthenticateWithQuickConnect", _) => auth,
    ("POST", "/Sessions/Capabilities/Full", _) => return R::Raw("204 No Content", "application/json", vec![]),
    ("GET", "/Sessions", _) => format!(r#"[{{"DeviceId":"{}","DeviceName":"JellyPilot","Client":"JellyPilot","SupportsMediaControl":true,"SupportsRemoteControl":true}}]"#, req.device_id().unwrap_or_else(|| "jp".into())),
    ("GET", "/UserItems/Resume", _) | ("GET", _, Some("Items/Resume")) => resume_fixture(state.provider),
    ("GET", "/Shows/NextUp", _) => format!(r#"{{"Items":[{{"Id":"{EPISODE_ID}","Name":"Next Episode","Type":"Episode","SeriesId":"{SERIES_ID}","SeriesName":"Example Show","ParentIndexNumber":2,"IndexNumber":7,"RunTimeTicks":18000000000,"ImageTags":{{"Primary":"next-primary"}},"UserData":{{"Key":"k","PlaybackPositionTicks":300000000,"Played":false}}}}],"TotalRecordCount":1}}"#),
    ("GET", "/UserViews", _) | ("GET", _, Some("Views")) => format!(r#"{{"Items":[{{"Id":"{MOVIES_LIB_ID}","Name":"Movies","Type":"CollectionFolder","CollectionType":"movies","RecursiveItemCount":8}},{{"Id":"{SHOWS_LIB_ID}","Name":"Shows","Type":"CollectionFolder","CollectionType":"tvshows","RecursiveItemCount":5}},{{"Id":"00000000000000000000000000000022","Name":"Music","Type":"CollectionFolder","CollectionType":"music","RecursiveItemCount":99}}],"TotalRecordCount":3}}"#),
    ("GET", "/Items/Latest", _) | ("GET", _, Some("Items/Latest")) => format!(r#"[{{"Id":"{SERIES_ID}","Name":"Grouped Show","Type":"Series","ChildCount":3,"ProductionYear":2018,"EndDate":"2024-06-01T00:00:00Z","Status":"Continuing","ImageTags":{{"Primary":"series-primary"}},"UserData":{{"Key":"k","UnplayedItemCount":7}}}},{{"Id":"{EPISODE_ID}","Name":"Two Parts","Type":"Episode","SeriesId":"{SERIES_ID}","SeriesPrimaryImageTag":"series-primary","ParentPrimaryImageItemId":"{SEASON_ID}","ParentPrimaryImageTag":"season-primary","PrimaryImageItemId":"{SEASON_ID}","PrimaryImageTag":"season-primary","ParentIndexNumber":6,"IndexNumber":1,"IndexNumberEnd":2,"ImageTags":{{"Primary":"episode-primary"}}}},{{"Id":"{MOVIE_ID}","Name":"Latest Movie","Type":"Movie","ProductionYear":2025,"ImageTags":{{"Primary":"movie-primary"}}}}]"#),
    ("GET", "/Items", _) | ("GET", _, Some("Items")) => items_fixture(req),
    (_, p, s) if p.starts_with("/UserFavoriteItems/") || s.is_some_and(|x| x.starts_with("FavoriteItems/")) => format!(r#"{{"Key":"k","IsFavorite":{},"Played":false}}"#, m == "POST"),
    (_, p, s) if p.starts_with("/UserPlayedItems/") || s.is_some_and(|x| x.starts_with("PlayedItems/")) => format!(r#"{{"Key":"k","IsFavorite":false,"Played":{}}}"#, m == "POST"),
    ("GET", p, _) if p.starts_with("/Items/") && p.contains("/Images/") => return R::Raw("200 OK", "image/png", b"image-bytes".to_vec()),
    ("POST", p, _) if p.starts_with("/Items/") && p.ends_with("/PlaybackInfo") => r#"{"MediaSources":[],"PlaySessionId":"session-1"}"#.into(),
    ("GET", p, _) if p.starts_with("/Items/") && p.ends_with("/Similar") => similar_fixture(p.trim_start_matches("/Items/").trim_end_matches("/Similar")),
    ("GET", _, Some(s)) if s.starts_with("Items/") && !s[6..].contains('/') => return item_fixture(state.provider, &s[6..], req),
    ("GET", p, _) if p.starts_with("/Items/") && !p[7..].contains('/') => return item_fixture(state.provider, &p[7..], req),
    ("GET", p, _) if p.starts_with("/Shows/") && p.ends_with("/Seasons") => format!(r#"{{"Items":[{{"Id":"{SEASON_ID}","Name":"Season 1","Type":"Season","IndexNumber":1,"ImageTags":{{"Primary":"poster-season"}},"UserData":{{"Key":"k","IsFavorite":false,"Played":false}}}}],"TotalRecordCount":1}}"#),
    ("GET", p, _) if p.starts_with("/Shows/") && p.ends_with("/Episodes") => episodes_fixture(req),
    ("GET", p, _) if p.starts_with("/MediaSegments/") => r#"{"Items":[{"Type":"Intro","StartTicks":85000000,"EndTicks":682500000},{"Type":"Intro","StartTicks":1000000000,"EndTicks":1200000000},{"Type":"Outro","StartTicks":12000000000,"EndTicks":12600000000}],"TotalRecordCount":3,"StartIndex":0}"#.into(),
    _ => return R::status("404 Not Found", format!(r#"{{"Message":"unhandled: {m} {p}"}}"#)),
  };
  R::ok(json)
}

fn resume_fixture(provider: MediaServerProvider) -> String {
  let (extra, total) = if provider == MediaServerProvider::Emby {
    (
      format!(
        r#",{{"Id":"{EPISODE_3_ID}","Name":"Inherited Primary Episode","Type":"Episode","SeriesId":"{SERIES_ID}","ParentThumbItemId":"{SEASON_ID}","ParentThumbImageTag":"season-thumb","PrimaryImageItemId":"{SEASON_ID}","PrimaryImageTag":"season-primary","UserData":{{"PlaybackPositionTicks":100000000,"Played":false}}}}"#
      ),
      4,
    )
  } else {
    (String::new(), 3)
  };
  format!(
    r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Resume Movie","Type":"Movie","ProductionYear":2024,"RunTimeTicks":72000000000,"ImageTags":{{"Thumb":"thumb-1","Primary":"poster-movie","Logo":"movie-logo"}},"UserData":{{"Key":"k","PlaybackPositionTicks":1200000000,"PlayedPercentage":25.0,"IsFavorite":true,"Played":false}}}},{{"Id":"{EPISODE_ID}","Name":"Resume Episode","Type":"Episode","SeriesName":"Example Show","SeriesId":"{SERIES_ID}","ParentIndexNumber":1,"IndexNumber":1,"ImageTags":{{"Primary":"episode-primary","Thumb":"episode-thumb"}},"SeriesThumbImageTag":"series-thumb","ParentThumbItemId":"{SERIES_ID}","ParentThumbImageTag":"series-thumb","ParentBackdropItemId":"{SERIES_ID}","ParentBackdropImageTags":["series-backdrop"],"ParentLogoItemId":"{SERIES_ID}","ParentLogoImageTag":"series-logo","PrimaryImageItemId":"{SEASON_ID}","PrimaryImageTag":"season-primary","UserData":{{"Key":"k","PlaybackPositionTicks":600000000,"PlayedPercentage":10.0,"IsFavorite":false,"Played":false}}}},{{"Id":"{EPISODE_2_ID}","Name":"Logo-less Movie","Type":"Movie","UserData":{{"Key":"k","PlaybackPositionTicks":300000000,"Played":false}}}}{extra}],"TotalRecordCount":{total}}}"#
  )
}

fn items_fixture(req: &CapturedRequest) -> String {
  let start = req.q("startIndex").unwrap_or("0");
  if req.q("sortBy") == Some("DatePlayed") {
    return if req.q("isPlayed") == Some("true") {
      format!(
        r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Completed newest","Type":"Movie","ImageTags":{{"Primary":"movie-poster"}},"BackdropImageTags":["movie-backdrop"],"UserData":{{"Key":"p1","Played":true,"LastPlayedDate":"2026-08-01T12:00:00Z"}}}},{{"Id":"00000000000000000000000000000031","Name":"Completed tie","Type":"Movie","CommunityRating":8.5,"UserData":{{"Key":"p2","Played":true,"LastPlayedDate":"2026-08-01T12:00:00+02:00"}}}},{{"Id":"00000000000000000000000000000032","Name":"Completed older","Type":"Episode","SeriesId":"{SERIES_ID}","ImageTags":{{"Primary":"ep-p","Thumb":"ep-thumb"}},"SeriesThumbImageTag":"series-thumb","ParentThumbItemId":"{SERIES_ID}","ParentThumbImageTag":"series-thumb","ParentBackdropItemId":"{SERIES_ID}","ParentBackdropImageTags":["series-backdrop"],"UserData":{{"Key":"p3","Played":true,"LastPlayedDate":"2026-08-01T08:00:00Z"}}}},{{"Id":"00000000000000000000000000000033","Name":"Completed unknown date","Type":"Movie","UserData":{{"Key":"p4","Played":true,"LastPlayedDate":null}}}}],"TotalRecordCount":4}}"#
      )
    } else {
      r#"{"Items":[{"Id":"00000000000000000000000000000040","Name":"Partial newest","Type":"Episode","CommunityRating":null,"UserData":{"Key":"r1","Played":false,"PlaybackPositionTicks":4500000000,"LastPlayedDate":"2026-08-01T11:00:00Z"}},{"Id":"00000000000000000000000000000041","Name":"Partial tie","Type":"Movie","UserData":{"Key":"r2","Played":false,"PlaybackPositionTicks":7800000000,"LastPlayedDate":"2026-08-01T10:00:00Z"}},{"Id":"00000000000000000000000000000042","Name":"Partial unknown date","Type":"Movie","UserData":{"Key":"r3","Played":false,"PlaybackPositionTicks":100000000,"LastPlayedDate":null}}],"TotalRecordCount":3}"#.into()
    };
  }
  if !req.q_values("ids").is_empty() {
    return format!(
      r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Existing Movie","Type":"Movie","ImageTags":{{"Primary":"movie-poster"}},"BackdropImageTags":["movie-backdrop"]}}],"TotalRecordCount":1}}"#
    );
  }
  if req.q("searchTerm").is_some() {
    return format!(
      r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Search Movie","Type":"Movie","ImageTags":{{"Primary":"poster-search"}}}},{{"Id":"{SERIES_ID}","Name":"Search Show","Type":"Series"}},{{"Id":"{EPISODE_ID}","Name":"Search Episode","Type":"Episode","UserData":{{"Key":"k","Played":false}}}}],"TotalRecordCount":5,"StartIndex":0}}"#
    );
  }
  if req.q("parentId").is_none() && req.q("isFavorite") == Some("true") {
    return format!(
      r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Favorite Movie","Type":"Movie","UserData":{{"Key":"k","IsFavorite":true}}}},{{"Id":"{SERIES_ID}","Name":"Favorite Show","Type":"Series","CommunityRating":7.5,"ChildCount":2,"RecursiveItemCount":24,"UserData":{{"Key":"k","IsFavorite":true}}}},{{"Id":"00000000000000000000000000000069","Name":"Unknown Count Show","Type":"Series","ChildCount":3,"RecursiveItemCount":null,"UserData":{{"Key":"k","IsFavorite":true}}}},{{"Id":"{EPISODE_ID}","Name":"Favorite Episode","Type":"Episode","SeriesName":"Example Show","ParentIndexNumber":1,"IndexNumber":2,"UserData":{{"Key":"k","IsFavorite":true}}}}],"TotalRecordCount":6,"StartIndex":{start}}}"#
    );
  }
  match req.q("parentId") {
    Some(SHOWS_LIB_ID) => format!(
      r#"{{"Items":[{{"Id":"{SERIES_ID}","Name":"Paged Show","Type":"Series","ImageTags":{{"Primary":"poster-show"}},"UserData":{{"Key":"k","IsFavorite":false,"Played":true}}}}],"TotalRecordCount":1,"StartIndex":0}}"#
    ),
    Some(_) => format!(
      r#"{{"Items":[{{"Id":"{MOVIE_ID}","Name":"Paged Movie","Type":"Movie","ProductionYear":2025,"RunTimeTicks":54000000000,"ImageTags":{{"Primary":"poster-movie"}},"UserData":{{"Key":"k","IsFavorite":true,"Played":false}}}}],"TotalRecordCount":24,"StartIndex":{start}}}"#
    ),
    None => r#"{"Items":[],"TotalRecordCount":0,"StartIndex":0}"#.into(),
  }
}

fn item_fixture(provider: MediaServerProvider, id: &str, req: &CapturedRequest) -> FakeResponse {
  let jf = provider == MediaServerProvider::Jellyfin;
  let creator = if jf { "Creator" } else { "Director" };
  let video = if jf {
    r#"{"Type":"Video","Codec":"hevc","Width":3840,"Height":2160,"VideoRangeType":"DOVI","AverageFrameRate":23.976,"RealFrameRate":24.0}"#
  } else {
    r#"{"Type":"Video","Codec":"h264","Width":1920,"Height":1080,"VideoRange":"HDR10","RealFrameRate":25.0}"#
  };
  let body = match id.replace('-', "").to_ascii_lowercase().as_str() {
    MOVIE_ID if req.q("fields") == Some("MediaStreams") => format!(
      r#"{{"Id":"{MOVIE_ID}","Type":"Movie","OriginalLanguage":"en","ProviderIds":{{"Tmdb":"1339713"}},"MediaStreams":[{{"Index":0,"Type":"Video","Codec":"h264"}},{{"Index":1,"Type":"Audio","Language":"eng","DisplayTitle":"English - AAC 2.0","Codec":"aac","IsDefault":true}},{{"Index":2,"Type":"Audio","Language":"jpn","Codec":"flac"}},{{"Index":3,"Type":"Subtitle","Language":"eng","DisplayTitle":"English - SRT","Codec":"srt","IsExternal":true}}]}}"#
    ),
    MOVIE_ID => format!(
      r#"{{"Id":"{MOVIE_ID}","Name":"Detail Movie","Type":"Movie","OriginalLanguage":"en","Overview":"A movie overview.","ProductionYear":2024,"RunTimeTicks":72000000000,"Genres":["Drama","Mystery"],"CommunityRating":8.7,"OfficialRating":"PG-13","People":[{{"Name":"  Director A  ","Type":"Director"}},{{"Name":"Director A","Type":"{creator}"}},{{"Name":" First ","Role":" Lead ","Type":"Actor","Id":"ABCDEF00-0000-0000-0000-000000000001","PrimaryImageTag":"portrait"}},{{"Name":"No ID","Role":" ","Type":"Actor","PrimaryImageTag":"orphan"}},{{"Name":"No image","Type":"Actor","Id":"00000000000000000000000000000002"}},{{"Name":"First","Role":"Lead","Type":"Actor"}},{{"Name":"First","Role":"Other character","Type":"Actor"}},{{"Name":"Empty tag","Type":"Actor","Id":"00000000000000000000000000000003","PrimaryImageTag":" "}},{{"Name":" ","Type":"Actor"}},{{"Role":"Unnamed","Type":"Actor"}},{{"Name":"Writer W","Type":"Writer"}}],"ImageTags":{{"Primary":"poster-detail","Logo":"movie-logo"}},"UserData":{{"Key":"k","PlaybackPositionTicks":1200000000,"PlayedPercentage":25.0,"IsFavorite":true,"Played":false}},"MediaSources":[{{"Container":"mkv","Size":123456,"Bitrate":987654,"MediaStreams":[{video},{{"Type":"Audio","Codec":"aac","Language":"eng","Channels":2,"ChannelLayout":"stereo","IsDefault":true,"DisplayTitle":"English - AAC 2.0"}},{{"Type":"Subtitle","Codec":"srt","Language":"eng","DisplayTitle":"English - SRT"}}]}},{{"Container":"mp4","Size":1,"Bitrate":1,"MediaStreams":[]}}],"MediaStreams":[{{"Type":"Audio","Codec":"fallback-should-not-win"}}]}}"#
    ),
    EPISODE_ID => format!(
      r#"{{"Id":"{EPISODE_ID}","Name":"Detail Episode","Type":"Episode","SeriesId":"{SERIES_ID}","SeriesName":"Example Show","ParentIndexNumber":2,"IndexNumber":3,"Genres":["Sci-Fi"],"CommunityRating":9.1,"OfficialRating":"TV-14","People":[{{"Name":"Episode Director","Type":"Director"}},{{"Name":"Guest Actor","Type":"Actor"}}],"UserData":{{"Key":"k","PlaybackPositionTicks":0,"PlayedPercentage":0.0,"IsFavorite":false,"Played":true}},"MediaSources":[],"MediaStreams":[{{"Type":"Audio","Codec":"opus","Channels":6}},{{"Type":"Subtitle","Codec":"ass","Language":"jpn"}}]}}"#
    ),
    SERIES_ID => format!(
      r#"{{"Id":"{SERIES_ID}","Name":"Example Show","Type":"Series","OriginalLanguage":"ja","Overview":"A show overview.","ProductionYear":2023,"Genres":["Drama"],"CommunityRating":8.2,"OfficialRating":"TV-MA","People":[{{"Name":"Show Creator","Type":"{creator}"}},{{"Name":"Pilot Director","Type":"Director"}},{{"Name":"Series Actor","Type":"Actor"}}],"ImageTags":{{"Primary":"poster-show","Logo":"logo-show"}},"UserData":{{"Key":"k","IsFavorite":true,"Played":false}}}}"#
    ),
    TMDB_MOVIE_ID => format!(
      r#"{{"Id":"{TMDB_MOVIE_ID}","Type":"Movie","ProviderIds":{{"Tmdb":"1339713"}},"MediaStreams":[{{"Index":2,"Type":"Audio","Language":"rus","IsDefault":true}},{{"Index":6,"Type":"Audio","Language":"eng"}}]}}"#
    ),
    TMDB_EPISODE_ID => format!(
      r#"{{"Id":"{TMDB_EPISODE_ID}","Type":"Episode","SeriesId":"{TMDB_SERIES_ID}","ProviderIds":{{"Tmdb":"999"}},"MediaStreams":[{{"Index":1,"Type":"Audio","Language":"eng","IsDefault":true}},{{"Index":4,"Type":"Audio","Language":"kor"}}]}}"#
    ),
    TMDB_SERIES_ID => {
      format!(r#"{{"Id":"{TMDB_SERIES_ID}","Type":"Series","ProviderIds":{{"Tmdb":"279323"}}}}"#)
    }
    _ => {
      return FakeResponse::status(
        "404 Not Found",
        format!(r#"{{"Message":"unknown item {id}"}}"#),
      )
    }
  };
  FakeResponse::ok(body)
}

fn episodes_fixture(req: &CapturedRequest) -> String {
  match req.q("startIndex") {
    Some("20") => format!(
      r#"{{"Items":[{{"Id":"{EPISODE_ID}","Name":"Episode 21","Type":"Episode"}}],"TotalRecordCount":25,"StartIndex":20}}"#
    ),
    Some("10") => format!(
      r#"{{"Items":[{{"Id":"{EPISODE_ID}","Name":"Episode 11","Type":"Episode"}},{{"Id":"{EPISODE_2_ID}","Name":"Episode 12","Type":"Episode"}}],"TotalRecordCount":12,"StartIndex":10}}"#
    ),
    Some("30") => r#"{"Items":[],"TotalRecordCount":60,"StartIndex":30}"#.into(),
    _ => format!(
      r#"{{"Items":[{{"Id":"{EPISODE_ID}","Name":"Exact Episode","Type":"Episode","Overview":"Episode synopsis.","RunTimeTicks":18000000000,"ParentIndexNumber":1,"IndexNumber":1,"ImageTags":{{"Primary":"poster-episode"}},"UserData":{{"Key":"k","IsFavorite":false,"Played":false}}}}],"TotalRecordCount":1}}"#
    ),
  }
}

fn similar_fixture(current_id: &str) -> String {
  if current_id == "000000000000000000000000000000ff" {
    let items: Vec<_> = (0..14)
      .map(|i| {
        format!(
          r#"{{"Id":"000000000000000000000000000000a{i:x}","Name":"Similar {i}","Type":"Movie"}}"#
        )
      })
      .collect();
    return format!(r#"{{"Items":[{}],"TotalRecordCount":14}}"#, items.join(","));
  }
  format!(
    r#"{{"Items":[{{"Id":"00000000000000000000000000000091","Name":"Similar Movie","Type":"Movie","UserData":{{"Key":"k","IsFavorite":true,"Played":false}}}},{{"Id":"{current_id}","Name":"Current Movie","Type":"Movie"}},{{"Id":"00000000000000000000000000000092","Name":"Similar Show","Type":"Series","UserData":{{"Key":"k","Played":true}}}},{{"Id":"00000000000000000000000000000093","Name":"Similar Episode","Type":"Episode"}},{{"Id":"00000000000000000000000000000094","Name":"Similar Book","Type":"Book"}},{{"Id":"00000000000000000000000000000095","Name":"Similar Trailer","Type":"Trailer"}}],"TotalRecordCount":6}}"#
  )
}
