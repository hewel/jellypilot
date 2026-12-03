//! End-to-end playback tests driving the real `JellyfinClient` -> `PlaybackController`
//! -> `MpvIpc` -> `PlaybackSession` pipeline over loopback HTTP and duplex JSON IPC.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use jellypilot_core::audio_tracks::{AudioTrackKey, AudioTrackStore};
use jellypilot_core::intro_skipper::IntroSkipMode;
use jellypilot_core::viewing_queue::QueuePlacement;
use jellypilot_core::volume_memory::{SeasonVolumeKey, SeasonVolumeStore};
use jellypilot_core::watchlist::ProfileScope;
use jellypilot_media_server::{
  IntroSkipKind, JellyfinClient, MediaItem, MediaServerProvider, SavedSession, VideoLibraryItem,
};
use serde_json::{json, Value};
use tokio::io::{
  duplex, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf,
};
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore};

use super::tools::{
  AbLoopView, PlaybackFileToken, PlaybackToolAction as ToolAct, PlaybackToolError as ToolErr,
  PlaybackToolsView, SecondarySubtitleView, ToolState,
};
use super::*;
use crate::playback_session::{
  AdjacentDirection, ControllerCommand as Cmd, ControllerSettlement as Res, IntroAvailability,
  IntroPromptView, PlaybackEffect, PlaybackEvent, PlaybackInput, PlaybackIntent as In,
  PlaybackSession,
};

const SECRET: &str = "super-secret-e2e-token";
const USER_ID: &str = "000000000000000000000000000000aa";
const SERIES_ID: &str = "00000000000000000000000000000050";
const EP1_ID: &str = "00000000000000000000000000000001";
const EP2_ID: &str = "00000000000000000000000000000002";
const EP3_ID: &str = "00000000000000000000000000000003";
const MOVIE_ID: &str = "00000000000000000000000000000099";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct Gate(Arc<Semaphore>, Arc<Semaphore>);

impl Gate {
  fn new() -> Self {
    Self(Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)))
  }
  fn release(&self) {
    self.1.add_permits(1);
  }
  async fn arrived(&self) {
    self.0.acquire().await.expect("arrived").forget();
  }
  async fn pause(&self) {
    self.0.add_permits(1);
    self.1.acquire().await.expect("release").forget();
  }
}

// ---------------------------------------------------------------------------
// Real loopback HTTP/1.1 fake Jellyfin server
// ---------------------------------------------------------------------------

fn audio_s(idx: i32, lang: &str, title: &str, def: bool) -> Value {
  json!({"Index": idx, "Type": "Audio", "Language": lang, "DisplayTitle": title, "IsDefault": def})
}

fn sub_s(idx: i32, lang: &str, title: &str, codec: &str, ext: bool) -> Value {
  json!({"Index": idx, "Type": "Subtitle", "Language": lang, "DisplayTitle": title, "Codec": codec, "IsExternal": ext})
}

fn default_streams() -> Vec<Value> {
  vec![
    audio_s(1, "eng", "English", true),
    audio_s(2, "jpn", "Japanese", false),
    sub_s(5, "eng", "English", "subrip", false),
  ]
}

#[derive(Clone, Default)]
struct ItemMediaCfg {
  streams: Vec<Value>,
  default_audio: Option<i32>,
  default_sub: Option<i32>,
  original_language: Option<String>,
  segments: Vec<Value>,
}

#[derive(Default)]
struct HttpState {
  items: HashMap<String, ItemMediaCfg>,
  info_reqs: Vec<(String, Value)>,
  ctx_reqs: Vec<String>,
  starts: Vec<Value>,
  progress: Vec<Value>,
  stops: Vec<Value>,
  fail_start: bool,
  fail_progress: bool,
  fail_stop: bool,
  info_gate: Option<Gate>,
  stop_gate: Option<Gate>,
}

struct FakeHttpServer {
  base_url: String,
  state: Arc<Mutex<HttpState>>,
  task: tokio::task::JoinHandle<()>,
}

impl FakeHttpServer {
  async fn start() -> Self {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let state = Arc::new(Mutex::new(HttpState::default()));
    let shared = Arc::clone(&state);
    let task = tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        let state = Arc::clone(&shared);
        tokio::spawn(async move {
          let mut r = BufReader::new(stream);
          let mut head = String::new();
          if r.read_line(&mut head).await.unwrap_or(0) == 0 {
            return;
          }
          let mut len = 0usize;
          let mut line = String::new();
          while r.read_line(&mut line).await.unwrap_or(0) > 0 && line != "\r\n" {
            if let Some((k, v)) = line.split_once(':') {
              if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
              }
            }
            line.clear();
          }
          let mut body = vec![0_u8; len];
          if len > 0 && r.read_exact(&mut body).await.is_err() {
            return;
          }
          let mut parts = head.split_whitespace();
          let (m, t) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
          let (status, resp) = route_http(&state, m, t, &String::from_utf8_lossy(&body)).await;
          let wire = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
            resp.len()
          );
          let _ = r.into_inner().write_all(wire.as_bytes()).await;
        });
      }
    });
    Self {
      base_url: format!("http://{addr}"),
      state,
      task,
    }
  }

  fn client(&self) -> Arc<JellyfinClient> {
    let client = Arc::new(JellyfinClient::new());
    client.login().adopt_validated_session(&SavedSession {
      provider: MediaServerProvider::Jellyfin,
      server_url: self.base_url.clone(),
      access_token: SECRET.into(),
      user_id: USER_ID.into(),
      user_name: "tester".into(),
      server_name: Some("Loopback".into()),
      device_id: Some("e2e-device".into()),
    });
    client
  }

  fn with<T>(&self, f: impl FnOnce(&mut HttpState) -> T) -> T {
    f(&mut self.state.lock().expect("http"))
  }

  fn stop_ids(&self) -> Vec<String> {
    self.with(|s| {
      s.stops
        .iter()
        .filter_map(|v| v["ItemId"].as_str().map(str::to_owned))
        .collect()
    })
  }
}

impl Drop for FakeHttpServer {
  fn drop(&mut self) {
    self.task.abort();
  }
}

async fn route_http(
  state: &Arc<Mutex<HttpState>>,
  method: &str,
  target: &str,
  body: &str,
) -> (&'static str, String) {
  let (path, query) = target.split_once('?').unwrap_or((target, ""));
  let json_body: Value = serde_json::from_str(body).unwrap_or_default();
  let streams_of = |c: &ItemMediaCfg| {
    if c.streams.is_empty() {
      default_streams()
    } else {
      c.streams.clone()
    }
  };
  let ok_or_500 = |fail| {
    if fail {
      ("500 Internal Server Error", "{}".into())
    } else {
      ("204 No Content", String::new())
    }
  };

  if method == "POST" && path.starts_with("/Items/") && path.ends_with("/PlaybackInfo") {
    let id = path
      .trim_start_matches("/Items/")
      .trim_end_matches("/PlaybackInfo")
      .to_owned();
    let gate = {
      let mut s = state.lock().expect("http");
      s.info_reqs.push((id.clone(), json_body));
      s.info_gate.take()
    };
    if let Some(g) = gate {
      g.pause().await;
    }
    let cfg = state
      .lock()
      .expect("http")
      .items
      .get(&id)
      .cloned()
      .unwrap_or_default();
    let resp = json!({
      "PlaySessionId": format!("session-{id}"),
      "MediaSources": [{
        "Id": format!("source-{id}"), "Protocol": "Http", "Container": "mkv",
        "RunTimeTicks": 1_500 * 10_000_000_i64, "SupportsDirectPlay": true,
        "SupportsDirectStream": true, "SupportsTranscoding": false,
        "DefaultAudioStreamIndex": cfg.default_audio,
        "DefaultSubtitleStreamIndex": cfg.default_sub,
        "MediaStreams": streams_of(&cfg),
      }]
    });
    return ("200 OK", resp.to_string());
  }
  if method == "GET" && path.starts_with("/Items/") {
    let id = path.trim_start_matches("/Items/").to_owned();
    let cfg = {
      let mut s = state.lock().expect("http");
      s.ctx_reqs.push(id.clone());
      s.items.get(&id).cloned().unwrap_or_default()
    };
    let kind = if id == MOVIE_ID { "Movie" } else { "Episode" };
    let resp = json!({"Id": id, "Name": format!("Item {id}"), "Type": kind, "OriginalLanguage": cfg.original_language, "MediaStreams": streams_of(&cfg)});
    return ("200 OK", resp.to_string());
  }
  if method == "GET" && path.starts_with("/MediaSegments/") {
    let id = path.trim_start_matches("/MediaSegments/");
    let segs = state
      .lock()
      .expect("http")
      .items
      .get(id)
      .map(|c| c.segments.clone())
      .unwrap_or_default();
    return (
      "200 OK",
      json!({"Items": segs, "TotalRecordCount": segs.len()}).to_string(),
    );
  }
  if method == "GET" && path.starts_with("/Shows/") && path.ends_with("/Episodes") {
    let ep = |id, name, s, e| json!({"Id": id, "Name": name, "Type": "Episode", "SeriesId": SERIES_ID, "SeriesName": "Show", "SeasonName": format!("Season {s}"), "ParentIndexNumber": s, "IndexNumber": e, "RunTimeTicks": 1_500 * 10_000_000_i64});
    let mut eps = vec![
      ep(EP1_ID, "Pilot", 1, 1),
      ep(EP2_ID, "Second", 1, 2),
      ep(EP3_ID, "Third", 2, 1),
    ];
    if let Some(sid) = query
      .split('&')
      .find_map(|p| p.strip_prefix("StartItemId="))
    {
      eps = eps
        .iter()
        .position(|e| e["Id"] == sid)
        .map(|p| eps.into_iter().skip(p).take(2).collect())
        .unwrap_or_default();
    }
    return (
      "200 OK",
      json!({"Items": eps, "TotalRecordCount": eps.len()}).to_string(),
    );
  }
  match (method, path) {
    ("POST", "/Sessions/Playing") => {
      let mut s = state.lock().expect("http");
      s.starts.push(json_body);
      ok_or_500(s.fail_start)
    }
    ("POST", "/Sessions/Playing/Progress") => {
      let mut s = state.lock().expect("http");
      s.progress.push(json_body);
      ok_or_500(s.fail_progress)
    }
    ("POST", "/Sessions/Playing/Stopped") => {
      let (gate, fail) = {
        let mut s = state.lock().expect("http");
        s.stops.push(json_body);
        (s.stop_gate.take(), s.fail_stop)
      };
      if let Some(g) = gate {
        g.pause().await;
      }
      ok_or_500(fail)
    }
    _ => ("404 Not Found", "{}".into()),
  }
}

// ---------------------------------------------------------------------------
// Realistic duplex MPV JSON IPC peer (real MPV wire protocol only)
// ---------------------------------------------------------------------------

fn sarg(cmd: &[Value], idx: usize) -> Option<&str> {
  cmd.get(idx).and_then(Value::as_str)
}

#[derive(Default)]
struct MpvFaults {
  sid_noop: bool,
  sec_noop: bool,
  fail_cmd: Option<Vec<Value>>,
  fail_quit: bool,
  unload_vol: Option<f64>,
  cmd_gate: Option<(String, Option<String>, Gate)>,
  bump_on_read: Option<String>,
}

struct MpvState {
  paused: bool,
  time_pos: f64,
  duration: f64,
  volume: f64,
  speed: f64,
  muted: bool,
  fullscreen: bool,
  audio_track: i64,
  sub_track: Option<i64>,
  sec_sub: Option<i64>,
  playlist_entry: i64,
  loaded: bool,
  req_gen: String,
  loaded_gen: String,
  vol_observer: Option<i64>,
  ext_sub_codec: Value,
  props: HashMap<String, Value>,
  ext_subs: Vec<(i64, String, Option<String>, Option<String>)>,
  faults: MpvFaults,
  received: Vec<Vec<Value>>,
}

impl Default for MpvState {
  fn default() -> Self {
    Self {
      paused: false,
      time_pos: 0.0,
      duration: 1_500.0,
      volume: 100.0,
      speed: 1.0,
      muted: false,
      fullscreen: false,
      audio_track: 1,
      sub_track: None,
      sec_sub: None,
      playlist_entry: 0,
      loaded: false,
      req_gen: "0".into(),
      loaded_gen: "0".into(),
      vol_observer: None,
      ext_sub_codec: json!("subrip"),
      props: HashMap::from([
        ("ab-loop-a".into(), json!("no")),
        ("ab-loop-b".into(), json!("no")),
        ("ab-loop-count".into(), json!(0)),
        ("seekable".into(), json!(true)),
        ("partially-seekable".into(), json!(false)),
      ]),
      ext_subs: Vec::new(),
      faults: MpvFaults::default(),
      received: Vec::new(),
    }
  }
}

struct FakeMpvServer {
  client: MpvClient,
  state: Arc<Mutex<MpvState>>,
  writer: Arc<tokio::sync::Mutex<WriteHalf<DuplexStream>>>,
  peer: tokio::task::JoinHandle<()>,
}

impl FakeMpvServer {
  async fn connect(client: MpvClient) -> Self {
    let (c_io, p_io) = duplex(128 * 1024);
    let (r, w) = tokio::io::split(c_io);
    client.install_ipc_for_test(MpvClient::from_io_for_test(r, w).await.expect("duplex"));
    let (pr, pw) = tokio::io::split(p_io);
    let writer = Arc::new(tokio::sync::Mutex::new(pw));
    let state = Arc::new(Mutex::new(MpvState::default()));
    let (tw, ts) = (Arc::clone(&writer), Arc::clone(&state));

    let peer = tokio::spawn(async move {
      let mut lines = BufReader::new(pr).lines();
      while let Ok(Some(line)) = lines.next_line().await {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
          continue;
        };
        let Some(req_id) = msg["request_id"].as_i64() else {
          continue;
        };
        let cmd = msg["command"].as_array().cloned().unwrap_or_default();
        let name = sarg(&cmd, 0).unwrap_or_default().to_owned();
        let arg1 = sarg(&cmd, 1).map(str::to_owned);

        let (failed, replacing, gate, data) = {
          let mut st = ts.lock().expect("mpv");
          st.received.push(cmd.clone());
          let failed =
            st.faults.fail_cmd.as_ref() == Some(&cmd) || (st.faults.fail_quit && name == "quit");
          let replacing = name == "loadfile" && st.loaded;
          let gate = st
            .faults
            .cmd_gate
            .as_ref()
            .is_some_and(|(gc, ga, _)| *gc == name && (ga.is_none() || *ga == arg1))
            .then(|| st.faults.cmd_gate.take().unwrap().2);
          if name == "get_property"
            && st.faults.bump_on_read.is_some()
            && st.faults.bump_on_read == arg1
          {
            st.playlist_entry += 1;
            st.faults.bump_on_read = None;
          }
          let data = if replacing || failed {
            Value::Null
          } else {
            apply_ipc(&mut st, &cmd)
          };
          (failed, replacing, gate, data)
        };
        if let Some(g) = gate {
          g.pause().await;
        }
        let mut w = tw.lock().await;
        let err = if failed {
          format!("mpv error leaking {SECRET}")
        } else {
          "success".into()
        };
        send_json(
          &mut w,
          &json!({"request_id": req_id, "error": err, "data": data}),
        )
        .await;
        if failed {
          continue;
        }
        if replacing || name == "stop" {
          emit_unload(&mut w, &ts, "stop").await;
          if replacing {
            {
              let mut st = ts.lock().expect("mpv");
              apply_ipc(&mut st, &cmd);
              st.loaded = true;
            }
            send_json(&mut w, &json!({"event": "start-file"})).await;
            send_json(&mut w, &json!({"event": "file-loaded"})).await;
          }
          continue;
        }
        let vol_ev = {
          let st = ts.lock().expect("mpv");
          let push = name == "observe_property"
            || (name == "set_property" && arg1.as_deref() == Some("volume"));
          push
            .then(|| st.vol_observer.map(|id| (id, st.volume)))
            .flatten()
        };
        if let Some((id, vol)) = vol_ev {
          send_json(
            &mut w,
            &json!({"event": "property-change", "id": id, "name": "volume", "data": vol}),
          )
          .await;
        }
        if name == "loadfile" {
          ts.lock().expect("mpv").loaded = true;
          send_json(&mut w, &json!({"event": "start-file"})).await;
          send_json(&mut w, &json!({"event": "file-loaded"})).await;
        }
      }
    });
    Self {
      client,
      state,
      writer,
      peer,
    }
  }

  async fn respawn(&self) -> Self {
    Self::connect(self.client.clone()).await
  }
  fn with<T>(&self, f: impl FnOnce(&mut MpvState) -> T) -> T {
    f(&mut self.state.lock().expect("mpv"))
  }
  fn cmds(&self) -> Vec<Vec<Value>> {
    self.with(|s| s.received.clone())
  }
  async fn emit(&self, ev: Value) {
    send_json(&mut *self.writer.lock().await, &ev).await;
    let _ = self.client.get_property("pause").await;
  }
  async fn emit_end(&self, reason: &str) {
    emit_unload(&mut *self.writer.lock().await, &self.state, reason).await;
    let _ = self.client.get_property("pause").await;
  }
}

impl Drop for FakeMpvServer {
  fn drop(&mut self) {
    self.peer.abort();
  }
}

async fn send_json(w: &mut WriteHalf<DuplexStream>, msg: &Value) {
  let _ = w.write_all(format!("{msg}\n").as_bytes()).await;
}

async fn emit_unload(w: &mut WriteHalf<DuplexStream>, state: &Arc<Mutex<MpvState>>, reason: &str) {
  let (gen, vol, muted, obs) = {
    let mut st = state.lock().expect("mpv");
    if let Some(v) = st.faults.unload_vol.take() {
      st.volume = v;
    }
    let out = (st.loaded_gen.clone(), st.volume, st.muted, st.vol_observer);
    (st.volume, st.muted, st.loaded) = (100.0, false, false);
    out
  };
  let args = [
    "jellypilot-volume-unload",
    &gen,
    &vol.to_string(),
    &muted.to_string(),
  ];
  send_json(w, &json!({"event": "client-message", "args": args})).await;
  if let Some(id) = obs {
    send_json(
      w,
      &json!({"event": "property-change", "id": id, "name": "volume", "data": 100.0}),
    )
    .await;
  }
  send_json(w, &json!({"event": "end-file", "reason": reason})).await;
}

fn sub_json(
  st: &MpvState,
  id: i64,
  title: &str,
  lang: Option<&str>,
  codec: &Value,
  ext: bool,
) -> Value {
  let sel = st.sub_track == Some(id) || st.sec_sub == Some(id);
  let main_sel = (st.sub_track == Some(id))
    .then_some(0)
    .or_else(|| (st.sec_sub == Some(id)).then_some(1));
  json!({"id": id, "type": "sub", "title": title, "lang": lang, "external": ext, "selected": sel, "main-selection": main_sel, "codec": codec})
}

fn apply_ipc(st: &mut MpvState, cmd: &[Value]) -> Value {
  match sarg(cmd, 0) {
    Some("loadfile") => {
      st.playlist_entry += 1;
      st.loaded_gen.clone_from(&st.req_gen);
      st.ext_subs.clear();
      (st.sub_track, st.sec_sub) = (None, None);
      for opt in sarg(cmd, 4).unwrap_or_default().split(',') {
        if let Some(v) = opt.strip_prefix("pause=") {
          st.paused = v == "yes";
        } else if let Some(v) = opt.strip_prefix("start=") {
          st.time_pos = v.parse().unwrap_or(0.0);
        } else if let Some(v) = opt.strip_prefix("aid=") {
          st.audio_track = v.parse().unwrap_or(st.audio_track);
        } else if let Some(v) = opt.strip_prefix("sid=") {
          st.sub_track = (v != "no").then(|| v.parse().ok()).flatten();
        }
      }
      Value::Null
    }
    Some("observe_property") => {
      if sarg(cmd, 2) == Some("volume") {
        st.vol_observer = cmd.get(1).and_then(Value::as_i64);
      }
      Value::Null
    }
    Some("unobserve_property") => {
      if cmd.get(1).and_then(Value::as_i64) == st.vol_observer {
        st.vol_observer = None;
      }
      Value::Null
    }
    Some("set_property") => {
      let raw = sarg(cmd, 1).unwrap_or_default();
      let prop = raw.strip_prefix("file-local-options/").unwrap_or(raw);
      let val = cmd.get(2).cloned().unwrap_or(Value::Null);
      let parse_id = |v: &Value| {
        v.as_i64()
          .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
      };
      match prop {
        "user-data/jellypilot-volume-generation" => {
          st.req_gen = val.as_str().unwrap_or_default().into()
        }
        "pause" => st.paused = val.as_bool().unwrap_or(st.paused),
        "volume" => st.volume = val.as_f64().unwrap_or(st.volume),
        "speed" => st.speed = val.as_f64().unwrap_or(st.speed),
        "mute" => st.muted = val.as_bool().unwrap_or(st.muted),
        "fullscreen" => st.fullscreen = val.as_bool().unwrap_or(st.fullscreen),
        "aid" => st.audio_track = val.as_i64().unwrap_or(st.audio_track),
        "sid" => {
          let req = parse_id(&val);
          if (req.is_none() || req != st.sec_sub) && !st.faults.sid_noop {
            st.sub_track = req;
          }
        }
        "secondary-sid" => {
          let req = parse_id(&val);
          if (req.is_none() || req != st.sub_track) && !st.faults.sec_noop {
            st.sec_sub = req;
          }
        }
        other => {
          let parsed = val
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(val);
          st.props.insert(other.into(), parsed);
        }
      }
      Value::Null
    }
    Some("seek") => {
      st.time_pos = cmd.get(1).and_then(Value::as_f64).unwrap_or(st.time_pos);
      Value::Null
    }
    Some("sub-add") => {
      let id = 4 + st.ext_subs.len() as i64;
      st.ext_subs.push((
        id,
        sarg(cmd, 1).unwrap_or_default().to_owned(),
        sarg(cmd, 3).filter(|t| !t.is_empty()).map(str::to_owned),
        sarg(cmd, 4).map(str::to_owned),
      ));
      if sarg(cmd, 2) == Some("select") {
        st.sub_track = Some(id);
      }
      Value::Null
    }
    Some("get_property") => match sarg(cmd, 1) {
      Some("playlist") => json!([{"id": st.playlist_entry, "playing": true}]),
      Some("sid") => st.sub_track.map_or(json!(false), |id| json!(id)),
      Some("secondary-sid") => st.sec_sub.map_or(json!(false), |id| json!(id)),
      Some("pause") => json!(st.paused),
      Some("time-pos") => json!(st.time_pos),
      Some("duration") => json!(st.duration),
      Some("volume") => json!(st.volume),
      Some("speed") => json!(st.speed),
      Some("mute") => json!(st.muted),
      Some("fullscreen") => json!(st.fullscreen),
      Some("track-list") => {
        let mut tracks = vec![
          json!({"id": 1, "type": "audio", "title": "English", "lang": "eng", "selected": st.audio_track == 1}),
          json!({"id": 2, "type": "audio", "title": "Japanese", "lang": "jpn", "selected": st.audio_track == 2}),
          sub_json(st, 3, "English", Some("eng"), &json!("subrip"), false),
        ];
        for (id, url, title, lang) in &st.ext_subs {
          tracks.push(sub_json(
            st,
            *id,
            title.as_deref().unwrap_or(url),
            lang.as_deref(),
            &st.ext_sub_codec,
            true,
          ));
        }
        json!(tracks)
      }
      Some(other) => st.props.get(other).cloned().unwrap_or(Value::Null),
      None => Value::Null,
    },
    _ => Value::Null,
  }
}

// ---------------------------------------------------------------------------
// Shared E2E fixtures & full Session + Controller + HTTP + Duplex IPC rig
// ---------------------------------------------------------------------------

struct TempStore(PathBuf);

impl TempStore {
  fn new() -> Self {
    let n = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("jellypilot-mpv-e2e-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    Self(dir)
  }
  fn scope() -> ProfileScope {
    ProfileScope::new(MediaServerProvider::Jellyfin, "http://127.0.0.1", USER_ID).expect("scope")
  }
  fn volume(&self) -> SeasonVolumeStore {
    SeasonVolumeStore::load_from(self.0.join("vol.json"), Self::scope()).expect("vol store")
  }
  fn audio(&self) -> AudioTrackStore {
    AudioTrackStore::load_from(self.0.join("tracks.json"), Self::scope()).expect("audio store")
  }
}

impl Drop for TempStore {
  fn drop(&mut self) {
    let _ = std::fs::remove_dir_all(&self.0);
  }
}

fn ext_cfg() -> PlaybackControllerConfig {
  PlaybackControllerConfig::default().with_mpv_path("mpv".into())
}

fn media_item(id: &str, name: &str, item_type: &str, series_id: Option<String>) -> MediaItem {
  MediaItem {
    id: id.into(),
    name: name.into(),
    item_type: item_type.into(),
    series_id,
    series_name: Some("Show".into()),
    season_name: None,
    index_number: None,
    parent_index_number: None,
    run_time_ticks: None,
    overview: None,
    series_primary_image_tag: None,
  }
}

fn video_item(id: &str, ep: Option<(i32, i32)>) -> Playable {
  let (season, episode) = ep.map_or((None, None), |(s, e)| (Some(s), Some(e)));
  Playable::Library(VideoLibraryItem {
    id: id.into(),
    name: ep.map_or_else(|| "Feature Film".into(), |(_, e)| format!("Episode {e}")),
    item_type: if ep.is_some() { "Episode" } else { "Movie" }.into(),
    production_year: Some(2025),
    premiere_date: None,
    community_rating: None,
    episode_count: None,
    last_played_date: None,
    runtime_seconds: Some(1_500.0),
    played: false,
    favorite: false,
    artwork_image_id: Some(format!("art-{id}")),
    backdrop_image_id: None,
    logo_image_id: None,
    series_poster_image_id: ep.map(|_| "series-poster".into()),
    episode_thumb_image_id: None,
    series_thumb_image_id: None,
    series_backdrop_image_id: None,
    season_poster_image_id: None,
    season_number: season,
    episode_number: episode,
    index_number_end: None,
    series_id: ep.map(|_| SERIES_ID.into()),
    series_name: ep.map(|_| "Show".into()),
    end_year: None,
    series_continuing: false,
    unplayed_item_count: None,
    resume_position_seconds: Some(45.0),
    played_percentage: None,
    overview: None,
  })
}

struct E2eRig {
  http: FakeHttpServer,
  client: Arc<JellyfinClient>,
  mpv: FakeMpvServer,
  controller: PlaybackController,
  session: PlaybackSession,
  now: Instant,
}

impl E2eRig {
  async fn new(embedded: bool) -> Self {
    let http = FakeHttpServer::start().await;
    let client = http.client();
    let mpv_client = if embedded {
      MpvClient::embedded(PathBuf::from("/tmp/jellypilot-e2e-embedded.sock"))
    } else {
      MpvClient::new(None)
    };
    let mpv = FakeMpvServer::connect(mpv_client).await;
    let controller = PlaybackController::from_mpv(client.clone(), mpv.client.clone(), Vec::new());
    let mut session = PlaybackSession::default();
    let now = Instant::now();
    let _ = session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true))),
      now,
    );
    Self {
      http,
      client,
      mpv,
      controller,
      session,
      now,
    }
  }

  async fn set_cfg(&mut self, cfg: PlaybackControllerConfig) {
    self
      .controller
      .configure_for_next_start(cfg)
      .await
      .expect("cfg");
  }
  async fn play(&mut self, id: &str, ep: Option<(i32, i32)>) -> PlaybackOutcome {
    self
      .controller
      .play(video_item(id, ep), PlaybackStartPosition::Beginning)
      .await
      .expect("play")
  }
  async fn play_ep(&mut self, id: &str, s: i32, e: i32) -> PlaybackOutcome {
    self.play(id, Some((s, e))).await
  }
  async fn tool(&mut self, file: PlaybackFileToken, action: ToolAct) -> PlaybackToolsView {
    self.controller.execute_tool(file, action).await.0
  }
  async fn tool_err(&mut self, file: PlaybackFileToken, action: ToolAct) -> Option<ToolErr> {
    self.tool(file, action).await.error
  }
  fn fail_mpv(&self, cmd: Value) {
    self
      .mpv
      .with(|s| s.faults.fail_cmd = Some(cmd.as_array().expect("array").clone()));
  }
  fn now_id(&self) -> Option<String> {
    self.session.view().now_playing.map(|n| n.item.item_id)
  }
  fn last_load_opts(&self) -> String {
    self
      .mpv
      .cmds()
      .into_iter()
      .rev()
      .find(|c| c[0] == "loadfile")
      .unwrap()[4]
      .as_str()
      .unwrap()
      .into()
  }
  fn set_seekable(&self, seekable: Value, partial: Value) {
    self.mpv.with(|s| {
      s.props.insert("seekable".into(), seekable);
      s.props.insert("partially-seekable".into(), partial);
    });
  }
  fn set_intro_segments(&self, segs: Vec<Value>) {
    self
      .http
      .with(|s| s.items.entry(EP1_ID.into()).or_default().segments = segs);
  }
  fn last_start(&self, k: &str) -> Value {
    self.http.with(|s| s.starts.last().unwrap()[k].clone())
  }
  fn last_prog(&self, k: &str) -> Value {
    self.http.with(|s| s.progress.last().unwrap()[k].clone())
  }
  async fn tick(&mut self) {
    self.now += Duration::from_secs(1);
    self.drive(In::Tick).await;
  }
  async fn start_ep(&mut self, id: &str, pos: PlaybackStartPosition, mode: IntroSkipMode) {
    let intro = IntroAvailability {
      mode,
      skipper_available: mode != IntroSkipMode::Off,
    };
    let intent = In::Start {
      item: video_item(id, Some((1, 1))),
      position: pos,
      intro,
      selection: Box::default(),
    };
    self.drive(intent).await;
  }

  async fn drive(&mut self, initial: In) {
    let mut queue = self
      .session
      .handle(PlaybackInput::Intent(Box::new(initial)), self.now)
      .effects;
    while !queue.is_empty() {
      let mut next = Vec::new();
      for effect in queue {
        let ev = match effect {
          PlaybackEffect::Controller(id, cmd) => {
            if matches!(cmd, Cmd::Start { .. }) && !self.controller.mpv.is_connected() {
              self.mpv = self.mpv.respawn().await;
            }
            let settlement = self
              .controller
              .execute(cmd, Arc::new(AtomicBool::new(false)))
              .await;
            PlaybackEvent::ControllerSettled { id, settlement }
          }
          PlaybackEffect::FetchIntroRanges(id, item_id) => {
            let result = self
              .client
              .playback()
              .get_intro_skipper_ranges(&item_id)
              .await
              .map_err(|_| ());
            PlaybackEvent::IntroRangesSettled { id, result }
          }
          PlaybackEffect::LookupAdjacent(id, direction) => {
            let cur = self.session.view().now_playing.map(|np| {
              media_item(
                &np.item.item_id,
                &np.item.title,
                &np.item.item_type,
                np.item.series_id,
              )
            });
            let result = match cur {
              Some(item) => match direction {
                AdjacentDirection::Next => self.client.playback().get_next_episode(&item).await,
                AdjacentDirection::Previous => {
                  self.client.playback().get_previous_episode(&item).await
                }
              }
              .map_err(|_| ()),
              None => Ok(None),
            };
            PlaybackEvent::AdjacentSettled {
              id,
              direction,
              result,
            }
          }
        };
        next.extend(
          self
            .session
            .handle(PlaybackInput::Event(Box::new(ev)), self.now)
            .effects,
        );
      }
      queue = next;
    }
  }

  async fn setup_tools(&mut self) -> PlaybackFileToken {
    self.http.with(|s| {
      s.items.entry(EP1_ID.into()).or_default().streams = vec![
        audio_s(1, "eng", "English", false),
        sub_s(5, "eng", "English", "subrip", false),
        sub_s(6, "jpn", "Japanese", "srt", true),
      ];
    });
    let _ = self.play_ep(EP1_ID, 1, 1).await;
    let _ = self
      .controller
      .select_subtitle_track(Some(3))
      .await
      .expect("primary");
    self.controller.refresh_tools().await;
    self.controller.tools.file.expect("file token")
  }

  fn tool_writes_since(&self, from: usize) -> Vec<Vec<Value>> {
    self
      .mpv
      .cmds()
      .into_iter()
      .skip(from)
      .filter(|c| {
        c.first() == Some(&json!("set_property"))
          && sarg(c, 1).is_some_and(|p| p.starts_with("file-local-options/"))
      })
      .collect()
  }
}

// ---------------------------------------------------------------------------
// 1. Lifecycle, per-load options, cadence, speed & auto-next
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_per_load_options_allowlist_and_user_agent_without_process_injection() {
  for embedded in [false, true] {
    let mut r = E2eRig::new(embedded).await;
    for (idx, (hwdec, cache)) in [("auto-safe", "128MiB"), ("no", "1GiB")]
      .into_iter()
      .enumerate()
    {
      let args = vec![
        "--script=/tmp/untrusted.lua".into(),
        "--audio-spdif=ac3,dts".into(),
        "--hwdec=no,script=/tmp/injected.lua".into(),
        "--demuxer-max-bytes=1GiB\npause=no".into(),
        format!("--hwdec={hwdec}"),
        format!("--demuxer-max-bytes={cache}"),
      ];
      let cfg = if embedded {
        PlaybackControllerConfig::default()
          .with_embedded_ipc("/tmp/unused.sock".into())
          .with_embedded_preferences(&args)
      } else {
        ext_cfg().with_extra_args(args)
      };
      r.set_cfg(cfg).await;
      assert_eq!(
        r.mpv.cmds().iter().filter(|c| c[0] == "loadfile").count(),
        idx
      );

      let _ = r.play_ep(EP1_ID, 1, 1).await;
      let raw = r.last_load_opts();
      let opts: Vec<&str> = raw.split(',').collect();
      assert!(
        opts.contains(&format!("hwdec={hwdec}").as_str())
          && opts.contains(&format!("demuxer-max-bytes={cache}").as_str())
      );
      assert_eq!(
        opts
          .iter()
          .filter(|o| o.starts_with("demuxer-max-bytes="))
          .count(),
        1
      );
      assert!(opts.contains(&"cache-on-disk=yes") && opts.contains(&"pause=yes"));
      assert!(opts
        .iter()
        .all(|o| !o.starts_with("script=") && !o.starts_with("audio-spdif=") && !o.contains('\n')));
    }

    if !embedded {
      let args = [
        "--hwdec=no",
        "--hwdec=vaapi",
        "--demuxer-max-bytes=512MiB",
        "--demuxer-max-bytes=768MiB",
        "--user-agent=CustomUA",
        "--cache=no",
      ]
      .into_iter()
      .map(str::to_owned)
      .collect();
      r.set_cfg(ext_cfg().with_extra_args(args)).await;
      let before = r.mpv.cmds().len();
      let _ = r.play_ep(EP1_ID, 1, 1).await;
      assert!(!r.mpv.cmds()[before..]
        .iter()
        .any(|c| c[0] == "set_property" && c[1] == "user-agent"));
      assert!(!r
        .last_load_opts()
        .split(',')
        .any(|o| o.starts_with("hwdec=")
          || o.starts_with("demuxer-max-bytes=")
          || o.starts_with("cache=")));
    }
  }
}

#[tokio::test]
async fn e2e_episode_lifecycle_syncs_properties_and_passive_cadence() {
  let mut r = E2eRig::new(false).await;
  r.set_cfg(ext_cfg().with_progress_report_interval(Duration::from_secs(30)))
    .await;

  r.start_ep(EP1_ID, PlaybackStartPosition::Resume, IntroSkipMode::Off)
    .await;
  assert_eq!(r.now_id().as_deref(), Some(EP1_ID));
  r.http.with(|s| {
    let (id, req) = s.info_reqs.last().expect("PlaybackInfo");
    assert_eq!(id, EP1_ID);
    assert_eq!(
      (&req["EnableTranscoding"], &req["AutoOpenLiveStream"]),
      (&json!(false), &json!(false))
    );
    assert_eq!(s.starts.last().unwrap()["PositionTicks"], 450_000_000);
  });
  assert!(r.last_load_opts().contains("start=45"));
  assert!(r
    .mpv
    .cmds()
    .iter()
    .any(|c| c[0] == "set_property" && c[1] == "user-agent" && c[2] == "mpv"));

  // Passive cadence obeys 30s interval; immediate transport controls report right away.
  let count = |r: &E2eRig| r.http.with(|s| s.progress.len());
  let base = count(&r);
  r.controller.last_progress_report_at = Some(Instant::now() - Duration::from_secs(15));
  let _ = r.controller.refresh().await;
  assert_eq!(count(&r), base);
  r.controller.last_progress_report_at = Some(Instant::now() - Duration::from_secs(31));
  let _ = r.controller.refresh().await;
  assert_eq!(count(&r), base + 1);
  let _ = r.controller.refresh().await;
  assert_eq!(count(&r), base + 1);
  let _ = r.controller.set_paused(true).await.expect("pause");
  assert_eq!(count(&r), base + 2);

  // Initial track-list failure surfaces inside tracks without failing playback start.
  r.fail_mpv(json!(["get_property", "track-list"]));
  let cmd = Cmd::Start {
    item: video_item(EP2_ID, Some((1, 2))),
    position: PlaybackStartPosition::Beginning,
    selection: PlaybackSelection::default(),
    continue_playback: false,
  };
  let res = r
    .controller
    .execute(cmd, Arc::new(AtomicBool::new(false)))
    .await;
  assert!(matches!(
    res,
    Res::Started(Ok(PlaybackStartOutcome {
      tracks: Err(PlaybackError::MpvControlFailed),
      ..
    }))
  ));
}

#[tokio::test]
async fn e2e_speed_control_preserves_pause_and_rejects_invalid_or_unconfirmed() {
  let mut r = E2eRig::new(false).await;
  let _ = r.play(MOVIE_ID, None).await;
  let _ = r.controller.set_paused(true).await.expect("pause");
  assert!(
    r.controller
      .set_speed(1.5)
      .await
      .expect("speed")
      .snapshot
      .transport
      .paused
  );
  assert_eq!(r.mpv.with(|s| s.speed), 1.5);

  let before = r.mpv.cmds().len();
  for bad in [f64::NAN, f64::INFINITY, -1.0, 0.24, 4.01] {
    assert_eq!(
      r.controller.set_speed(bad).await.unwrap_err(),
      PlaybackError::MpvControlFailed
    );
  }
  assert_eq!(r.mpv.cmds().len(), before);
  r.fail_mpv(json!(["get_property", "speed"]));
  assert_eq!(
    r.controller.set_speed(2.0).await.unwrap_err(),
    PlaybackError::MpvControlFailed
  );
}

#[tokio::test]
async fn e2e_eof_auto_next_carries_fullscreen_and_honors_viewing_queue_priority() {
  let mut r = E2eRig::new(false).await;
  r.start_ep(EP1_ID, PlaybackStartPosition::Beginning, IntroSkipMode::Off)
    .await;

  r.mpv.client.set_fullscreen(true).await.expect("fs");
  r.mpv.emit_end("eof").await;
  r.tick().await;
  assert_eq!(r.now_id().as_deref(), Some(EP2_ID));
  assert_eq!(r.http.stop_ids(), vec![EP1_ID.to_owned()]);
  assert!(r.mpv.with(|s| s.fullscreen));

  let rev = r.session.view().upcoming.revision;
  let _ = r
    .session
    .queue_insert(
      rev,
      video_item(MOVIE_ID, None),
      PlaybackStartPosition::Beginning,
      QueuePlacement::Next,
    )
    .unwrap();
  r.mpv.emit_end("eof").await;
  r.tick().await;
  assert_eq!(r.now_id().as_deref(), Some(MOVIE_ID));
  assert!(r.session.view().upcoming.entries.is_empty());
}

// ---------------------------------------------------------------------------
// 2. Track & season volume memory E2E + sub-add cancellation
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_original_audio_and_global_subtitle_preferences_remember_across_season() {
  let mut r = E2eRig::new(false).await;
  let cfg = ItemMediaCfg {
    streams: vec![
      audio_s(1, "eng", "English", true),
      audio_s(2, "jpn", "Japanese", false),
      sub_s(5, "eng", "English", "subrip", false),
      sub_s(6, "spa", "Spanish", "subrip", false),
    ],
    default_audio: Some(1),
    original_language: Some("jpn".into()),
    ..Default::default()
  };
  r.http.with(|s| {
    s.items.insert(EP1_ID.into(), cfg.clone());
    s.items.insert(EP2_ID.into(), cfg);
  });
  let store = TempStore::new();
  r.controller.set_audio_track_memory(store.audio());
  r.set_cfg(
    ext_cfg()
      .with_original_audio_enabled(true)
      .with_subtitle_languages(vec!["spa".into(), "eng".into()]),
  )
  .await;

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  assert_eq!(r.http.with(|s| s.ctx_reqs.clone()), vec![EP1_ID.to_owned()]);
  assert_eq!(
    (
      r.last_start("AudioStreamIndex"),
      r.last_start("SubtitleStreamIndex")
    ),
    (json!(2), json!(6))
  );

  let _ = r.controller.select_audio_track(1).await.expect("eng");
  let _ = r.play_ep(EP2_ID, 1, 2).await;
  assert_eq!(r.last_start("AudioStreamIndex"), 1);

  let before_ctx = r.http.with(|s| s.ctx_reqs.len());
  let sel = PlaybackSelection {
    media_source_id: None,
    audio_stream_index: Some(2),
    subtitle_stream_index: Some(5),
  };
  let _ = r
    .controller
    .play_selected(
      video_item(EP2_ID, Some((1, 2))),
      PlaybackStartPosition::Beginning,
      sel,
    )
    .await
    .unwrap();
  assert_eq!(
    (
      r.http.with(|s| s.ctx_reqs.len()),
      r.last_start("AudioStreamIndex")
    ),
    (before_ctx, json!(2))
  );

  // Explicit subtitle disable persists as sid=no and reports -1 on progress and next start.
  let _ = r
    .controller
    .select_subtitle_track(None)
    .await
    .expect("disable");
  let _ = r.controller.seek(30.0).await.expect("seek");
  assert_eq!(r.last_prog("SubtitleStreamIndex"), -1);
  let _ = r.play_ep(EP2_ID, 1, 2).await;
  assert_eq!(r.last_start("SubtitleStreamIndex"), -1);
  assert!(r.last_load_opts().contains("sid=no"));
}

#[tokio::test]
async fn e2e_external_subtitles_sub_add_cancellation_and_provider_reporting() {
  let mut r = E2eRig::new(false).await;
  let cfg = ItemMediaCfg {
    streams: vec![
      audio_s(1, "eng", "English", false),
      sub_s(2, "eng", "English", "subrip", false),
      sub_s(10, "fra", "French", "srt", true),
      sub_s(11, "spa", "Spanish", "srt", true),
    ],
    default_audio: Some(1),
    default_sub: Some(11),
    ..Default::default()
  };
  r.http.with(|s| s.items.insert(EP1_ID.into(), cfg));

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  let subs: Vec<_> = r
    .mpv
    .cmds()
    .into_iter()
    .filter(|c| c[0] == "sub-add")
    .collect();
  assert_eq!(subs.len(), 2);
  assert_eq!(
    (&subs[0][2], &subs[0][3]),
    (&json!("auto"), &json!("French"))
  );
  assert_eq!(
    (&subs[1][2], &subs[1][3]),
    (&json!("select"), &json!("Spanish"))
  );
  assert!(subs[0][1]
    .as_str()
    .unwrap()
    .contains("/Subtitles/10/Stream.srt"));

  let _ = r.controller.select_subtitle_track(Some(4)).await.unwrap();
  let _ = r.controller.seek(60.0).await.unwrap();
  assert_eq!(r.last_prog("SubtitleStreamIndex"), 10);
  let bad = r
    .controller
    .select_subtitle_track(Some(99))
    .await
    .unwrap_err();
  assert_eq!(bad, PlaybackError::TrackUnavailable);

  let gate = Gate::new();
  r.mpv
    .with(|s| s.faults.cmd_gate = Some(("sub-add".into(), None, gate.clone())));
  {
    let mut start = Box::pin(r.controller.play(
      video_item(EP1_ID, Some((1, 1))),
      PlaybackStartPosition::Beginning,
    ));
    tokio::select! { _ = &mut start => panic!("finished early"), () = gate.arrived() => {} }
    drop(start);
  }
  gate.release();
  let tracks = r.controller.tracks().await.unwrap();
  assert_eq!(
    tracks
      .iter()
      .find(|t| t.id == 4)
      .and_then(|t| t.provider_index),
    Some(10)
  );
}

#[tokio::test]
async fn e2e_season_volume_memory_restores_before_unpause_and_handles_toggles() {
  let mut r = E2eRig::new(false).await;
  let store = TempStore::new();
  let (s1, s2) = (
    SeasonVolumeKey::new(SERIES_ID, 1).unwrap(),
    SeasonVolumeKey::new(SERIES_ID, 2).unwrap(),
  );
  let mut seeded = store.volume();
  seeded.remember(&s1, 125.5).expect("seed");
  r.mpv
    .client
    .set_volume(63.0)
    .await
    .expect("startup default");
  let pref = VolumeMemoryPreference::new(true);
  r.controller.set_volume_memory_preference(pref.clone());
  r.controller.set_volume_memory(seeded);

  assert_eq!(
    r.play_ep(EP1_ID, 1, 1).await.snapshot.transport.volume,
    125.5
  );
  let cmds = r.mpv.cmds();
  let pos = |p: fn(&Vec<Value>) -> bool| cmds.iter().position(p).unwrap();
  assert!(
    pos(|c| c[0] == "loadfile")
      < pos(|c| c[0] == "set_property" && c[1] == "volume" && c[2] == 125.5)
  );
  assert!(
    pos(|c| c[0] == "set_property" && c[1] == "volume" && c[2] == 125.5)
      < pos(|c| c[0] == "set_property" && c[1] == "pause" && c[2] == false)
  );

  let _ = r.controller.set_volume(0.0).await.expect("zero");
  assert_eq!(r.play_ep(EP2_ID, 1, 2).await.snapshot.transport.volume, 0.0);
  assert_eq!(
    r.play_ep(EP3_ID, 2, 1).await.snapshot.transport.volume,
    63.0
  );
  assert_eq!(r.play(MOVIE_ID, None).await.snapshot.transport.volume, 63.0);
  assert_eq!(
    (store.volume().get(&s1), store.volume().get(&s2)),
    (Some(0.0), None)
  );

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  let _ = r.controller.set_volume(45.0).await.unwrap();
  let gate = Gate::new();
  r.http.with(|s| s.info_gate = Some(gate.clone()));
  let (outcome, ()) = tokio::join!(
    r.controller.play(
      video_item(EP2_ID, Some((1, 2))),
      PlaybackStartPosition::Beginning
    ),
    async {
      gate.arrived().await;
      pref.set_enabled(false);
      r.mpv.client.set_volume(81.0).await.expect("disabled local");
      gate.release();
    }
  );
  assert_eq!(
    (
      outcome.expect("play").snapshot.transport.volume,
      store.volume().get(&s1)
    ),
    (100.0, Some(45.0))
  );

  pref.set_enabled(true);
  r.controller.synchronize_volume_memory_preference().await;
  r.mpv.client.set_volume(52.0).await.expect("enabled local");
  r.mpv
    .emit(json!({"event": "property-change", "id": 1, "name": "volume", "data": 9.0}))
    .await;
  let _ = r.controller.refresh().await;
  assert_eq!(store.volume().get(&s1), Some(52.0));
}

#[tokio::test]
async fn e2e_local_volume_finalizes_at_eof_unload_and_disconnect_without_leaking_mute() {
  let mut r = E2eRig::new(false).await;
  let store = TempStore::new();
  let s1 = SeasonVolumeKey::new(SERIES_ID, 1).unwrap();
  r.controller.set_volume_memory(store.volume());

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  r.mpv.client.set_volume(142.25).await.unwrap();
  r.mpv.client.set_mute(true).await.unwrap();
  r.mpv.emit_end("eof").await;
  assert_eq!(
    r.controller.refresh().await.state,
    PlaybackRefreshState::Ended(PlaybackEndReason::EndOfFile)
  );
  assert_eq!(store.volume().get(&s1), Some(142.25));

  r.mpv = r.mpv.respawn().await;
  let cont = r.play_ep(EP2_ID, 1, 2).await.snapshot.transport;
  assert_eq!((cont.volume, cont.muted), (142.25, true));

  r.mpv.with(|s| s.faults.unload_vol = Some(47.25));
  assert_eq!(
    r.play_ep(EP1_ID, 1, 1).await.snapshot.transport.volume,
    47.25
  );
  assert_eq!(store.volume().get(&s1), Some(47.25));

  r.mpv.client.set_mute(true).await.unwrap();
  r.mpv.emit_end("error").await;
  assert_eq!(
    r.controller.refresh().await.state,
    PlaybackRefreshState::Ended(PlaybackEndReason::Error)
  );
  r.mpv = r.mpv.respawn().await;
  assert!(!r.play_ep(EP1_ID, 1, 1).await.snapshot.transport.muted);

  r.mpv.client.set_volume(137.0).await.unwrap();
  let _ = r.mpv.client.get_property("pause").await;
  r.mpv.client.stop().await;
  assert_eq!(
    r.controller.refresh().await.state,
    PlaybackRefreshState::Ended(PlaybackEndReason::Disconnected)
  );
  assert_eq!(store.volume().get(&s1), Some(137.0));
}

// ---------------------------------------------------------------------------
// 3. Presentation lease & audio-leak fence on the real duplex wire
// ---------------------------------------------------------------------------

async fn run_revoked_behind_barrier(
  r: &mut E2eRig,
  cmd: Cmd,
  lease: Arc<AtomicBool>,
  wait_info: bool,
) -> Res {
  let barrier = Arc::new(Notify::new());
  r.mpv
    .client
    .enqueue_writer_barrier(Arc::clone(&barrier))
    .expect("barrier");
  let before = r.http.with(|s| s.info_reqs.len());
  let mut fut = std::pin::pin!(r.controller.execute(cmd, Arc::clone(&lease)));
  for _ in 0..20 {
    assert!(std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await);
    if !wait_info || r.http.with(|s| s.info_reqs.len() > before) {
      break;
    }
    tokio::task::yield_now().await;
  }
  lease.store(true, Ordering::Release);
  barrier.notify_one();
  fut.await
}

#[tokio::test]
async fn e2e_presentation_lease_holds_start_and_downgrades_revoked_resumes_on_wire() {
  let mut r = E2eRig::new(false).await;
  let start_cmd = || Cmd::Start {
    item: video_item(EP1_ID, Some((1, 1))),
    position: PlaybackStartPosition::Beginning,
    selection: PlaybackSelection::default(),
    continue_playback: false,
  };
  let unpauses = |m: &FakeMpvServer| {
    m.cmds()
      .iter()
      .filter(|c| c[0] == "set_property" && c[1] == "pause" && c[2] == false)
      .count()
  };

  let hold = Arc::new(AtomicBool::new(true));
  let Res::Started(Ok(s)) = r.controller.execute(start_cmd(), Arc::clone(&hold)).await else {
    panic!("started")
  };
  assert!(s.playback.snapshot.transport.paused && unpauses(&r.mpv) == 0);
  let Res::Controlled(Ok(v)) = r.controller.execute(Cmd::SetPaused(false), hold).await else {
    panic!("ctrl")
  };
  assert!(v.snapshot.transport.paused && unpauses(&r.mpv) == 0);

  let Res::Started(Ok(mid)) =
    run_revoked_behind_barrier(&mut r, start_cmd(), Arc::new(AtomicBool::new(false)), true).await
  else {
    panic!("mid start")
  };
  assert!(mid.playback.snapshot.transport.paused && unpauses(&r.mpv) == 0);

  let fresh = Arc::new(AtomicBool::new(false));
  let Res::Controlled(Ok(ok)) = r
    .controller
    .execute(Cmd::SetPaused(false), Arc::clone(&fresh))
    .await
  else {
    panic!("resume")
  };
  assert!(!ok.snapshot.transport.paused && unpauses(&r.mpv) == 1);

  let Res::Controlled(Ok(q)) =
    run_revoked_behind_barrier(&mut r, Cmd::SetPaused(false), fresh, false).await
  else {
    panic!("queued")
  };
  assert!(q.snapshot.transport.paused && unpauses(&r.mpv) == 1);
}

// ---------------------------------------------------------------------------
// 4. Replacement, cancellation, shutdown ordering & HTTP failure warnings
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_replacement_reports_stop_and_cancelled_unload_protects_season_volume() {
  let mut r = E2eRig::new(false).await;
  let store = TempStore::new();
  let (s1, s2) = (
    SeasonVolumeKey::new(SERIES_ID, 1).unwrap(),
    SeasonVolumeKey::new(SERIES_ID, 2).unwrap(),
  );
  let mut vol = store.volume();
  vol.remember(&s1, 45.0).unwrap();
  r.controller.set_volume_memory(vol);

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  r.http.with(|s| s.fail_stop = true);
  let repl = r.play_ep(EP2_ID, 1, 2).await;
  assert_eq!(
    repl.warnings,
    vec![PlaybackWarning::PreviousPlaybackStopNotReported]
  );
  assert_eq!(r.http.stop_ids(), vec![EP1_ID.to_owned()]);
  r.http.with(|s| s.fail_stop = false);

  let gate = Gate::new();
  r.mpv.with(|s| {
    s.faults.cmd_gate = Some(("set_property".into(), Some("volume".into()), gate.clone()))
  });
  {
    let mut start = Box::pin(r.controller.play(
      video_item(EP3_ID, Some((2, 1))),
      PlaybackStartPosition::Beginning,
    ));
    tokio::select! { () = gate.arrived() => {} res = &mut start => panic!("settled early: {res:?}") }
    drop(start);
  }
  gate.release();
  assert!(r.controller.shutdown().await.cleanup.is_ok());
  assert_eq!(
    (store.volume().get(&s1), store.volume().get(&s2)),
    (Some(45.0), None)
  );
}

#[tokio::test]
async fn e2e_destructive_post_load_failures_clean_mpv_and_report_previous_stop() {
  for fail_cmd in [
    json!(["set_property", "volume", 100.0]),
    json!(["get_property", "volume"]),
    json!(["set_property", "pause", false]),
  ] {
    let mut r = E2eRig::new(false).await;
    let _ = r.play_ep(EP1_ID, 1, 1).await;
    r.fail_mpv(fail_cmd);
    let err = r
      .controller
      .play(
        video_item(EP2_ID, Some((1, 2))),
        PlaybackStartPosition::Beginning,
      )
      .await
      .unwrap_err();
    assert_eq!(err, PlaybackError::MpvLoadFailed);
    assert!(r.controller.active.is_none() && !r.mpv.client.is_connected());
    assert_eq!(r.http.stop_ids(), vec![EP1_ID.to_owned()]);
  }
}

#[tokio::test]
async fn e2e_shutdown_reports_stop_before_quit_and_retry_avoids_double_report() {
  let mut r = E2eRig::new(false).await;
  let _ = r.play_ep(EP1_ID, 1, 1).await;
  let gate = Gate::new();
  r.http.with(|s| s.stop_gate = Some(gate.clone()));
  r.mpv.client.fail_next_cleanup_for_test();

  let first = {
    let mut shut = Box::pin(r.controller.shutdown());
    tokio::select! { () = gate.arrived() => {} out = &mut shut => panic!("raced stop: {out:?}") }
    assert!(!r.mpv.cmds().iter().any(|c| c[0] == "quit"));
    gate.release();
    shut.await
  };
  assert_eq!(first.cleanup, Err(PlaybackCleanupError::MpvCleanupFailed));
  assert!(r.mpv.cmds().iter().any(|c| c[0] == "quit"));
  assert_eq!(r.controller.shutdown().await.cleanup, Ok(()));
  assert_eq!(r.http.stop_ids(), vec![EP1_ID.to_owned()]);

  let mut r2 = E2eRig::new(false).await;
  r2.mpv.with(|s| s.faults.fail_quit = true);
  assert_eq!(r2.controller.shutdown().await.cleanup, Ok(()));
}

#[tokio::test]
async fn e2e_http_reporting_failures_surface_sanitized_warnings() {
  let mut r = E2eRig::new(false).await;
  r.http
    .with(|s| (s.fail_start, s.fail_progress, s.fail_stop) = (true, true, true));
  assert_eq!(
    r.play_ep(EP1_ID, 1, 1).await.warnings,
    vec![PlaybackWarning::PlaybackStartNotReported]
  );
  assert_eq!(
    r.controller.set_paused(true).await.unwrap().warnings,
    vec![PlaybackWarning::PlaybackProgressNotReported]
  );
  let shut = r.controller.shutdown().await;
  assert_eq!(
    shut,
    PlaybackShutdownOutcome {
      warnings: vec![PlaybackWarning::PlaybackStopNotReported],
      cleanup: Ok(())
    }
  );
  assert!(r.mpv.cmds().iter().any(|c| c[0] == "quit"));
}

// ---------------------------------------------------------------------------
// 5. Intro/outro skip, OSD prompts & MPV client-message triggers E2E
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_intro_segments_auto_skip_and_user_seek_suppression() {
  let mut r = E2eRig::new(false).await;
  r.set_intro_segments(vec![
    json!({"Type": "Intro", "StartTicks": 100_000_000_i64, "EndTicks": 300_000_000_i64}),
    json!({"Type": "Outro", "StartTicks": 12_000_000_000_i64, "EndTicks": 14_000_000_000_i64}),
  ]);
  r.start_ep(
    EP1_ID,
    PlaybackStartPosition::Beginning,
    IntroSkipMode::Automatic,
  )
  .await;
  assert_eq!(r.session.view().intro_ranges.len(), 2);

  r.mpv.with(|s| s.time_pos = 15.0);
  r.tick().await;
  assert_eq!(r.mpv.with(|s| s.time_pos), 30.0);

  r.now += Duration::from_secs(1);
  r.drive(In::Seek(18.0)).await;
  r.tick().await;
  assert_eq!(r.mpv.with(|s| s.time_pos), 18.0);
}

#[tokio::test]
async fn e2e_manual_intro_prompt_osd_across_external_and_embedded_backends() {
  for embedded in [false, true] {
    let mut r = E2eRig::new(embedded).await;
    r.set_intro_segments(vec![
      json!({"Type": "Intro", "StartTicks": 100_000_000_i64, "EndTicks": 300_000_000_i64}),
    ]);
    r.start_ep(
      EP1_ID,
      PlaybackStartPosition::Beginning,
      IntroSkipMode::Manual,
    )
    .await;
    r.mpv.with(|s| s.time_pos = 12.0);
    r.tick().await;
    let prompt = Some(IntroPromptView {
      kind: IntroSkipKind::Introduction,
    });
    assert_eq!(r.session.view().intro_prompt, prompt);
    let shown = |r: &E2eRig| r.mpv.cmds().iter().filter(|c| c[0] == "show-text").count();
    assert_eq!(shown(&r), usize::from(!embedded));

    let show = Cmd::ShowText {
      text: "Volume".into(),
      duration_ms: 1_000,
    };
    let _ = r
      .controller
      .execute(show, Arc::new(AtomicBool::new(false)))
      .await;
    assert_eq!(shown(&r), usize::from(!embedded) + 1);
  }
}

#[tokio::test]
async fn e2e_client_messages_drive_intro_skip_and_adjacent_navigation() {
  let mut r = E2eRig::new(false).await;
  r.set_intro_segments(vec![
    json!({"Type": "Intro", "StartTicks": 100_000_000_i64, "EndTicks": 300_000_000_i64}),
  ]);
  r.start_ep(
    EP1_ID,
    PlaybackStartPosition::Beginning,
    IntroSkipMode::Manual,
  )
  .await;
  r.mpv.with(|s| s.time_pos = 14.0);
  r.tick().await;

  r.mpv
    .emit(json!({"event": "client-message", "args": ["jellypilot-skip-intro"]}))
    .await;
  r.tick().await;
  assert_eq!(r.mpv.with(|s| s.time_pos), 30.0);
  assert!(r
    .mpv
    .cmds()
    .iter()
    .any(|c| c[0] == "show-text" && c[1] == "Skipped segment"));

  r.mpv
    .emit(json!({"event": "client-message", "args": ["jellypilot-next"]}))
    .await;
  r.tick().await;
  assert_eq!(r.now_id().as_deref(), Some(EP2_ID));
}

// ---------------------------------------------------------------------------
// 6. Playback tools & preview safety E2E
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_secondary_subtitles_promote_safely_and_reject_bitmap_or_noop() {
  use ToolAct::{SelectPrimarySubtitle as Pri, SelectSecondarySubtitle as Sec};
  use ToolErr::{CommandFailed, InvalidTrack};

  let mut r = E2eRig::new(false).await;
  let file = r.setup_tools().await;
  let store = TempStore::new();
  r.controller.set_audio_track_memory(store.audio());
  let key = AudioTrackKey::new(SERIES_ID).unwrap();

  let v = r.tool(file, Sec(Some(4))).await;
  assert!(
    v.error.is_none()
      && matches!(
        v.secondary,
        ToolState::Ready(SecondarySubtitleView {
          selected: Some(4),
          ..
        })
      )
  );
  assert_eq!(store.audio().get_subtitle(&key), None);

  let from = r.mpv.cmds().len();
  assert_eq!(r.tool_err(file, Pri(Some(4))).await, None);
  let slice = &r.mpv.cmds()[from..];
  let clear_i = slice
    .iter()
    .position(|c| c[1] == "file-local-options/secondary-sid" && c[2] == "no")
    .unwrap();
  let pri_i = slice
    .iter()
    .position(|c| c[1] == "sid" && c[2] == 4)
    .unwrap();
  assert!(clear_i < pri_i);
  let saved = store.audio().get_subtitle(&key);
  assert!(saved.is_some());

  r.mpv.with(|s| s.faults.sid_noop = true);
  assert_eq!(r.tool_err(file, Pri(Some(3))).await, Some(CommandFailed));
  assert_eq!(store.audio().get_subtitle(&key), saved);
  r.mpv.with(|s| s.faults.sid_noop = false);
  let _ = r.tool(file, Pri(Some(3))).await;

  for codec in [json!("dvd_subtitle"), json!("unknown"), Value::Null] {
    r.mpv.with(|s| s.ext_sub_codec = codec);
    assert_eq!(r.tool_err(file, Sec(Some(4))).await, Some(InvalidTrack));
  }
  r.mpv.with(|s| s.ext_sub_codec = json!("subrip"));
  assert_eq!(r.tool_err(file, Sec(Some(3))).await, Some(InvalidTrack));
  r.mpv.with(|s| s.faults.sec_noop = true);
  assert_eq!(r.tool_err(file, Sec(Some(4))).await, Some(CommandFailed));
  r.mpv.with(|s| s.faults.sec_noop = false);

  let _ = r.tool(file, Pri(None)).await;
  assert!(matches!(
    r.controller.tools.secondary,
    ToolState::Ready(SecondarySubtitleView {
      selected: None,
      eligible: false
    })
  ));
  r.fail_mpv(json!(["get_property", "secondary-sid"]));
  r.controller.refresh_tools().await;
  assert_eq!(r.controller.tools.secondary, ToolState::Unavailable);
  assert!(r.controller.select_subtitle_track(Some(3)).await.is_ok());
}

#[tokio::test]
async fn e2e_ab_loop_seekability_confirmed_order_and_partial_failure_recovery() {
  use ToolAct::{ClearLoop, MarkA, MarkB, RestartFromA, SetLoopEnabled as SetEn};
  use ToolErr::{CommandFailed, InvalidRange, Unavailable};

  let mut r = E2eRig::new(false).await;
  let file = r.setup_tools().await;
  let _ = r.controller.set_paused(true).await.unwrap();
  let lp = |v: &PlaybackToolsView| match &v.ab_loop {
    ToolState::Ready(l) => l.clone(),
    other => panic!("expected ready loop: {other:?}"),
  };

  for bad in [f64::NAN, f64::INFINITY, -1.0, 1_501.0] {
    let from = r.mpv.cmds().len();
    assert_eq!(r.tool_err(file, MarkA(bad)).await, Some(InvalidRange));
    assert!(r.tool_writes_since(from).is_empty());
  }
  for (s, p) in [
    (json!(false), json!(false)),
    (Value::Null, json!(false)),
    (json!(true), json!(true)),
  ] {
    r.set_seekable(s, p);
    let from = r.mpv.cmds().len();
    assert_eq!(r.tool_err(file, MarkA(5.0)).await, Some(Unavailable));
    assert!(r.tool_writes_since(from).is_empty());
  }
  r.set_seekable(json!(true), json!(false));

  let from = r.mpv.cmds().len();
  assert_eq!(r.tool_err(file, MarkA(10.0)).await, None);
  assert_eq!(r.tool_err(file, MarkB(9.0)).await, Some(InvalidRange));
  assert_eq!(r.tool_err(file, MarkB(20.0)).await, None);
  assert!(!lp(&r.tool(file, SetEn(false)).await).enabled);
  let re_from = r.mpv.cmds().len();
  assert!(lp(&r.tool(file, SetEn(true)).await).enabled);
  let w = |p, v| {
    vec![
      json!("set_property"),
      json!(format!("file-local-options/{p}")),
      json!(v),
    ]
  };
  assert_eq!(
    r.tool_writes_since(re_from),
    vec![
      w("ab-loop-count", "0"),
      w("ab-loop-b", "no"),
      w("ab-loop-count", "inf"),
      w("ab-loop-a", "10"),
      w("ab-loop-b", "20")
    ]
  );
  assert!(!r.mpv.cmds()[from..]
    .iter()
    .any(|c| c[0] == "seek" || c.get(1) == Some(&json!("pause"))));

  let (view, seeked) = r.controller.execute_tool(file, RestartFromA).await;
  let seeked = seeked.expect("seek");
  assert!(
    view.error.is_none()
      && seeked.snapshot.transport.paused
      && seeked.snapshot.transport.time_pos == 10.0
  );

  r.set_seekable(Value::Null, json!(false));
  let dis = r.tool(file, SetEn(false)).await;
  assert!(dis.error.is_none() && !lp(&dis).editable && !lp(&dis).enabled);
  let clr = r.tool(file, ClearLoop).await;
  assert_eq!(
    (clr.error, lp(&clr).a_seconds, lp(&clr).b_seconds),
    (None, None, None)
  );

  r.set_seekable(json!(true), json!(false));
  let _ = r.tool(file, MarkA(10.0)).await;
  r.fail_mpv(json!([
    "set_property",
    "file-local-options/ab-loop-b",
    "20"
  ]));
  let part = r.tool(file, MarkB(20.0)).await;
  assert_eq!(
    (part.error, lp(&part).a_seconds, lp(&part).b_seconds),
    (Some(CommandFailed), Some(10.0), None)
  );
  assert!(r.controller.active.is_some());
}

#[tokio::test]
async fn e2e_stale_file_token_and_mid_read_file_change_abort_tools() {
  let mut r = E2eRig::new(false).await;
  let old = r.setup_tools().await;
  let _ = r.tool(old, ToolAct::MarkA(10.0)).await;
  let _ = r.tool(old, ToolAct::MarkB(20.0)).await;

  let _ = r.play_ep(EP1_ID, 1, 1).await;
  assert_ne!(r.controller.tools.file, Some(old));
  assert!(matches!(
    r.controller.tools.ab_loop,
    ToolState::Ready(AbLoopView {
      a_seconds: None,
      b_seconds: None,
      ..
    })
  ));
  let from = r.mpv.cmds().len();
  let (stale, seeked) = r.controller.execute_tool(old, ToolAct::MarkA(99.0)).await;
  assert_eq!(stale.error, Some(ToolErr::StaleFile));
  assert!(seeked.is_none() && r.mpv.cmds().len() == from);

  let cur = r.controller.tools.file.unwrap();
  r.mpv
    .with(|s| s.faults.bump_on_read = Some("track-list".into()));
  let from = r.mpv.cmds().len();
  assert!(r
    .tool(cur, ToolAct::SelectSecondarySubtitle(Some(4)))
    .await
    .file
    .is_none());
  assert!(r.tool_writes_since(from).is_empty());
}

#[tokio::test]
async fn e2e_preview_capability_revokes_before_terminal_property_reads() {
  for ended in [true, false] {
    let mut r = E2eRig::new(false).await;
    let _ = r.play_ep(EP1_ID, 1, 1).await;
    let src = r.controller.seek_preview_source().expect("preview");
    assert!(src.item_id() == EP1_ID && src.seekable() && !format!("{src:?}").contains(SECRET));

    let alive = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&alive);
    src
      .bind(move || flag.store(false, Ordering::SeqCst), |_| ())
      .expect("bind");

    let gate = Gate::new();
    r.mpv.with(|s| {
      s.faults.cmd_gate = Some((
        "get_property".into(),
        Some("fullscreen".into()),
        gate.clone(),
      ))
    });
    r.controller.pending_end_reason = Some(PlaybackEndReason::Disconnected);
    let mut cleanup = Box::pin(async {
      if ended {
        let _ = r
          .controller
          .finish_ended_playback(PlaybackEndReason::Disconnected)
          .await;
      } else {
        let _ = r.controller.settle_disconnected_previous().await;
      }
    });
    tokio::select! { () = gate.arrived() => {} () = &mut cleanup => panic!("bypassed gate") }
    assert!(!src.is_current() && !alive.load(Ordering::SeqCst) && src.admit(|| ()).is_none());
    gate.release();
    cleanup.await;
  }
}

// ---------------------------------------------------------------------------
// 7. URL / credential redaction & compact parser/playable helpers
// ---------------------------------------------------------------------------

#[tokio::test]
async fn e2e_urls_credentials_and_errors_are_redacted_across_boundaries() {
  let mut r = E2eRig::new(false).await;
  let outcome = r.play_ep(EP1_ID, 1, 1).await;
  let preview = r.controller.seek_preview_source().expect("preview");
  let raw_url = preview.bind(|| {}, str::to_owned).expect("bound url");
  assert!(raw_url.contains(SECRET));

  let auth = AuthenticatedUrl::new(raw_url);
  for s in [
    format!("{auth:?}"),
    format!("{preview:?}"),
    format!("{:?}", outcome.snapshot.now_playing),
  ] {
    assert!(!s.contains(SECRET), "secret leaked in: {s}");
  }
  r.fail_mpv(json!(["set_property", "pause", true]));
  let err = r.controller.set_paused(true).await.unwrap_err();
  assert!(!err.to_string().contains(SECRET) && !format!("{err:?}").contains(SECRET));

  r.mpv.client.fail_next_cleanup_for_test();
  let cerr = r.controller.shutdown().await.cleanup.unwrap_err();
  assert_eq!(cerr, PlaybackCleanupError::MpvCleanupFailed);
  assert!(!cerr.to_string().contains(SECRET));
}

#[test]
fn track_list_parser_and_rich_playable_helpers() {
  let parsed = parse_track_list(
    r#"[{"id":1,"type":"audio","title":"English","lang":"eng","selected":true},{"id":2,"type":"sub","title":"Spanish","lang":"spa","selected":false},{"id":3,"type":"video"}]"#,
  ).expect("parse");
  assert_eq!(
    (
      parsed.len(),
      parsed[0].id,
      parsed[0].selected,
      parsed[1].language.as_deref()
    ),
    (2, 1, true, Some("spa"))
  );
  assert!(parse_track_list("not-json").is_err());

  let bare = Playable::Media(media_item(
    EP2_ID,
    "Second",
    "Episode",
    Some(SERIES_ID.into()),
  ));
  let enriched = rich_playable(&[None, Some(video_item(EP2_ID, Some((1, 2))))], &bare);
  assert!(matches!(enriched, Playable::Library(ref l) if l.series_poster_image_id.is_some()));
}
