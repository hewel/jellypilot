//! Cohesive desktop end-to-end user-journey suites driving real `State`,
//! `crate::app::update::update`, real stores, and `BrowseFixture` HTTP seams.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iced::futures::StreamExt;
use iced::{Size, Task};
use jellypilot_auth::login::ConnectionPhase;
use jellypilot_auth::SensitiveSavedSession;
use jellypilot_core::browse_model::{BrowsePreferences, LibraryBrowseView};
use jellypilot_core::config::{
  AppMode, IntroMode, LocalPreference, PlaybackBackend, SettingsStore, UiMode,
};
use jellypilot_core::detail::DetailContent;
use jellypilot_core::diagnostics::DiagnosticCategory;
use jellypilot_core::intro_skipper::IntroSkipMode;
use jellypilot_core::rendering::RenderBackend;
use jellypilot_core::request_gate::SessionToken;
use jellypilot_core::viewing_queue::{QueueMove, QueuePlacement};
use jellypilot_core::watchlist::{ProfileScope, WatchlistRecord, WatchlistStore};
use jellypilot_core::LoadState as LS;
use jellypilot_media_server::artwork::{ArtworkRaster, ArtworkSizeClass, DerivedArtwork};
use jellypilot_media_server::{
  image_id_for_url, ImageRefKind, MediaItem, MediaServerProvider, VideoLibraryItem,
  VideoLibraryPlayedFilter as PF, VideoLibrarySort as VS,
};
use jellypilot_mpv::playback::tools::{
  AbLoopView, PlaybackFileToken, PlaybackToolAction as TA, SecondarySubtitleView, SubtitleRole,
  ToolState,
};
use jellypilot_mpv::playback::{
  Playable, PlaybackEndReason, PlaybackError, PlaybackOutcome, PlaybackRefreshOutcome,
  PlaybackRefreshState, PlaybackShutdownOutcome, PlaybackSnapshot, PlaybackStartOutcome,
  PlaybackStartPosition, PlaybackStopOutcome, TrackInfo,
};
use jellypilot_mpv::playback_session::{
  AdjacentDirection, ControllerSettlement as CS, EffectId, IntroAvailability, PlaybackEvent,
  PlaybackIntent as PI,
};
use jellypilot_ui::widgets::notice_interaction::NoticeInteraction;

use crate::app::accounts::{self, ConfirmationKind, Message as AM};
use crate::app::artwork::{ArtworkSurface, ImagePriority, ImageSpec, ImageStatus};
use crate::app::browse::ViewMode;
use crate::app::collections;
use crate::app::embedded_player::{self, Message as EM};
use crate::app::item_actions::Message as IA;
use crate::app::login::{self, CandidateMessage as CM};
use crate::app::message::{
  BrowseMessage as BM, DetailMessage as DM, HomeMessage as HM, LoginMessage as LM, Message,
  PlaybackMessage as PM, QuickConnectEvent, SettingsMessage as SM, ShellMessage as Sh,
  WindowMessage as WM,
};
use crate::app::personal_lists::{self, ItemAvailability, Route as LR};
use crate::app::playback::{self, tools, viewing_queue, QueueState};
use crate::app::saved_browse::{self, Action as SA, RecordAction as RA};
use crate::app::state::{
  Destination as D, LoginMethod, QuickConnectState, State, UserDataActionKind,
};
use crate::app::test_support::{
  activate_sdk_fixture, drain_state_task, fixture_item_id, test_episode, test_playback_snapshot,
  test_saved_session, test_video_item, BrowseFixture, FixtureReply as FR, FixtureRequest,
};
use crate::app::undo;
use crate::tray::{Tray, TrayAction};

const USER_ADA: &str = "000000000000000000000000000000a1";
const USER_GRACE: &str = "000000000000000000000000000000b2";
const MOVIES_LIB: &str = "00000000000000000000000000000101";
const SHOWS_LIB: &str = "00000000000000000000000000000102";
const SHOW_ID: &str = "00000000000000000000000000000201";
const SEASON_1_ID: &str = "00000000000000000000000000000211";
const SEASON_2_ID: &str = "00000000000000000000000000000212";
const EP_S2E1: &str = "0000000000000000000000000000000f";
const EP_S1E1: &str = "00000000000000000000000000000301";
const EP_S1E2: &str = "00000000000000000000000000000302";
const EP_S1E3: &str = "00000000000000000000000000000303";

struct TestDir(PathBuf);
impl TestDir {
  fn new(label: &str) -> Self {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("jp-e2e-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    Self(p)
  }
  fn wl(&self) -> PathBuf {
    self.0.join("watchlist.json")
  }
}
impl Drop for TestDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

/// Black-box desktop app driver backed by real `State`, real stores, and `BrowseFixture`.
struct App {
  dir: TestDir,
  fx: BrowseFixture,
  s: State,
}

impl App {
  fn new(label: &str, with_tray: bool) -> Self {
    let dir = TestDir::new(label);
    let fx = BrowseFixture::new();
    let mut s = crate::app::update::tests::test_state();
    let cfg = SettingsStore::for_test(dir.0.join("config.json"));
    s.settings.view = crate::app::state::SettingsState::from_settings(cfg.snapshot());
    s.login.flow = crate::app::state::LoginState::from_settings(cfg.snapshot());
    s.kernel.settings = cfg;
    let wl = personal_lists::Runtime::for_test(WatchlistStore::for_test(dir.wl()).unwrap());
    let auth = crate::app::kernel::test_auth_store();
    let (sdk, h) = crate::app::kernel::test_account_runtime_with_watchlist(&auth, &wl);
    s.kernel.auth_store = auth;
    s.kernel.sdk = sdk;
    s.kernel.sdk_handoff = h;
    s.watchlist = wl;
    s.shell.window_id = Some(iced::window::Id::unique());
    s.shell.window_size = Size::new(1440.0, 900.0);
    s.shell.images_visible = true;
    if with_tray {
      s.kernel.tray = Some(Tray::stub());
    }
    Self { dir, fx, s }
  }
  fn connected(label: &str, with_tray: bool) -> Self {
    let mut a = Self::new(label, with_tray);
    activate_sdk_fixture(&mut a.s.kernel, &a.fx);
    a.s.kernel.connection = ConnectionPhase::Connected;
    a
  }

  fn go(&mut self, msg: Message) -> Task<Message> {
    crate::app::update::update(&mut self.s, msg)
  }
  fn fire(&mut self, msg: Message) {
    drop(self.go(msg));
  }
  fn login(&mut self, m: LM) {
    self.fire(Message::Login(m));
  }
  fn acct(&mut self, m: AM) {
    self.fire(Message::Account(m));
  }
  fn browse(&mut self, m: BM) {
    self.fire(Message::Browse(m));
  }
  fn pb(&mut self, m: PM) {
    self.fire(Message::Playback(m));
  }
  fn cfg(&mut self, m: SM) {
    self.fire(Message::Settings(m));
  }
  fn win(&mut self, m: WM) {
    self.fire(Message::Window(m));
  }
  fn saved(&mut self, a: SA) -> Task<Message> {
    let msg = saved_browse::message(&self.s, a);
    self.go(msg)
  }
  fn saved_fire(&mut self, a: SA) {
    drop(self.saved(a));
  }
  fn user(&self) -> Option<&str> {
    let id = self.s.kernel.connected_identity.as_ref()?;
    Some(id.user_name.as_str())
  }
  fn conn(&self) -> ConnectionPhase {
    self.s.kernel.connection
  }
  fn dest(&self) -> &D {
    &self.s.shell.destination
  }
  fn full(&self) -> &crate::app::state::FullUi {
    self.s.full.as_ref().expect("full UI")
  }
  fn wl_store(&self) -> WatchlistStore {
    WatchlistStore::for_test(self.dir.wl()).unwrap()
  }
  fn disk_cfg(&self) -> SettingsStore {
    SettingsStore::load_in_dir(self.dir.0.clone()).unwrap()
  }
  fn hero(&self) -> Option<&str> {
    self.full().home.data.featured_item().map(|i| i.id.as_str())
  }
  fn np_id(&self) -> Option<&str> {
    let np = self.s.playback.view.now_playing.as_ref()?;
    Some(np.item.item_id.as_str())
  }
  fn paused(&self) -> bool {
    self.s.playback.view.now_playing.as_ref().unwrap().paused
  }
  fn saved_id(&self, name: &str) -> jellypilot_core::saved_browse::SavedBrowseId {
    let rec = self.s.saved_browse.records.iter().find(|r| r.name == name);
    rec.unwrap().id
  }
  fn first_browse(&self) -> (VideoLibraryItem, String) {
    let LibraryBrowseView::Ready { visible_items, .. } = &self.full().browse.view else {
      panic!()
    };
    let item = visible_items[0].item.clone().unwrap();
    let img = item.artwork_image_id.clone().unwrap();
    (item, img)
  }
  fn seed_wl(&mut self, rows: &[(&ProfileScope, &str, &str, u64)]) {
    let mut store = self.wl_store();
    for (sc, id, name, ts) in rows {
      let item = test_video_item(id, name, "Movie");
      let rec = WatchlistRecord::from_item((*sc).clone(), &item, *ts).unwrap();
      store.add(rec).unwrap();
    }
    self.s.watchlist = personal_lists::Runtime::for_test(store);
  }
  fn intro_mode(&self) -> Option<IntroMode> {
    playback::series_intro_mode(&self.s.playback, &self.s.kernel)
  }
  fn hero_fav(&self) -> Option<bool> {
    collections::controls(&self.s, collections::Source::Hero).favorite
  }
  fn settle_active(&mut self, id: EffectId, s: PlaybackSnapshot) -> Task<Message> {
    self.settle(id, ref_ok(s, PlaybackRefreshState::Active), None)
  }
  fn settle_tool(
    &mut self,
    msgs: &[Message],
    tools: jellypilot_mpv::playback::tools::PlaybackToolsView,
  ) {
    let cs = CS::ToolApplied {
      tools,
      seeked: None,
    };
    drop(self.settle(first_ctrl(msgs).0, cs, None));
  }
  fn q_now(&mut self, session: SessionToken, action: viewing_queue::Action) -> Task<Message> {
    let rev = self.s.playback.view.upcoming.revision;
    self.q_edit(session, rev, action)
  }
  fn seed_card(&mut self, img: &str, val: u8) {
    let r = ArtworkRaster::from_raw_for_test(2, 3, vec![val; 24]);
    self
      .s
      .kernel
      .artwork_adapter
      .seed_raster_for_test(img, ArtworkSizeClass::Card, r);
  }
  fn observe_card(&mut self, key: &str, image_id: &str) {
    let epoch = self.full().browse.artwork.epoch();
    let spec = ImageSpec {
      key: key.into(),
      image_id: image_id.into(),
      size_class: ArtworkSizeClass::Card,
      derived: DerivedArtwork::default(),
    };
    let msg = Message::ImageObserved {
      surface: ArtworkSurface::Browse,
      epoch,
      spec,
      priority: Some(ImagePriority::Visible),
    };
    self.fire(msg);
  }

  async fn pump(&mut self, initial: Task<Message>, r: &mut dyn FnMut(&FixtureRequest) -> FR) {
    let mut streams = iced::futures::stream::SelectAll::new();
    if let Some(st) = iced_runtime::task::into_stream(initial) {
      streams.push(st);
    }
    let deadline = tokio::time::sleep(Duration::from_secs(10));
    tokio::pin!(deadline);
    let handoff = Arc::clone(&self.s.kernel.sdk_handoff.receiver);
    while !streams.is_empty() {
      tokio::select! {
        () = &mut deadline => panic!("desktop e2e pump timed out"),
        action = streams.next() => match action {
          Some(iced_runtime::Action::Output(msg)) => {
            let t = dispatch_headless(&mut self.s, msg);
            if let Some(st) = iced_runtime::task::into_stream(t) {
              streams.push(st);
            }
          }
          Some(_) => {}
          None => break,
        },
        req = self.fx.receive_request() => {
          let reply = r(&req);
          req.reply(reply);
        },
        hook = async { handoff.lock().await.recv().await } => if let Some(h) = hook {
          let t = self.go(Message::Account(AM::HandoffRequested(h)));
          if let Some(st) = iced_runtime::task::into_stream(t) {
            streams.push(st);
          }
        },
      }
    }
  }
  async fn p_msg(&mut self, msg: Message, r: &mut dyn FnMut(&FixtureRequest) -> FR) {
    let t = self.go(msg);
    self.pump(t, r).await;
  }
  async fn p_empty(&mut self, msg: Message) {
    self.p_msg(msg, &mut empty_home_reply).await;
  }
  async fn p_nav(&mut self, dest: D, r: &mut dyn FnMut(&FixtureRequest) -> FR) {
    self.p_msg(Message::Home(HM::Navigate(dest)), r).await;
  }
  async fn p_saved(&mut self, a: SA, r: &mut dyn FnMut(&FixtureRequest) -> FR) {
    let t = self.saved(a);
    self.pump(t, r).await;
  }
  async fn d_msg(&mut self, msg: Message, r: &mut dyn FnMut(&FixtureRequest) -> FR) {
    let t = self.go(msg);
    drain_state_task(&mut self.s, &mut self.fx, t, r).await;
  }
  async fn load_wl(&mut self) {
    let pl = &mut self.s.full.as_mut().unwrap().personal_lists;
    let t = personal_lists::load_membership(pl, &mut self.s.kernel, &self.s.watchlist);
    self.pump(t, &mut empty_home_reply).await;
  }
  fn settle(&mut self, id: EffectId, s: CS, started: Option<Box<Playable>>) -> Task<Message> {
    let msg = Message::Playback(PM::ControllerSettled {
      id,
      settlement: Box::new(s),
      started,
    });
    self.go(msg)
  }
  fn settle_ok(&mut self, id: EffectId, item: &str, title: &str, pos: f64, vol: f64, paused: bool) {
    drop(self.settle(id, ctrl_ok(item, title, pos, vol, paused), None));
  }
  async fn run_intent(&mut self, intent: PI) -> (EffectId, Option<Box<Playable>>) {
    let out = collect(self.go(Message::Playback(PM::Intent(Box::new(intent))))).await;
    first_ctrl(&out)
  }
  fn q_edit(
    &mut self,
    session: SessionToken,
    revision: u64,
    action: viewing_queue::Action,
  ) -> Task<Message> {
    let msg = viewing_queue::Message::Edit {
      session,
      revision,
      action,
    };
    self.go(Message::Playback(PM::ViewingQueue(msg)))
  }
  async fn tool_exec(
    &mut self,
    session: SessionToken,
    file: PlaybackFileToken,
    action: TA,
  ) -> Vec<Message> {
    let msg = tools::Message::Execute {
      session,
      file,
      action,
    };
    collect(self.go(Message::Playback(PM::Tools(msg)))).await
  }
  async fn start_ep(&mut self, item: VideoLibraryItem, pos: f64, vol: f64) -> Task<Message> {
    let (id, title) = (item.id.clone(), item.name.clone());
    let intro = IntroAvailability {
      mode: IntroSkipMode::Off,
      skipper_available: false,
    };
    let intent = PI::Start {
      item: Playable::Library(item),
      position: PlaybackStartPosition::Beginning,
      intro,
      selection: Box::default(),
    };
    let (sid, started) = self.run_intent(intent).await;
    let specs = [
      (1, "audio", "English", "eng", true, "aac", None),
      (
        2,
        "sub",
        "English",
        "eng",
        true,
        "subrip",
        Some(SubtitleRole::Primary),
      ),
      (3, "sub", "Chinese", "zho", false, "ass", None),
    ];
    let tracks = specs
      .into_iter()
      .map(
        |(tid, kind, name, lang, selected, codec, subtitle_role)| TrackInfo {
          id: tid,
          track_type: kind.into(),
          title: Some(name.into()),
          language: Some(lang.into()),
          selected,
          provider_index: Some(tid as i32),
          codec: Some(codec.into()),
          subtitle_role,
        },
      )
      .collect();
    let playback = PlaybackOutcome {
      snapshot: snap(&id, &title, pos, vol, false),
      warnings: vec![],
    };
    let ok = PlaybackStartOutcome {
      playback,
      tracks: Ok(tracks),
    };
    self.settle(sid, CS::Started(Ok(ok)), started)
  }
}

fn dispatch_headless(state: &mut State, msg: Message) -> Task<Message> {
  let msg = match msg {
    Message::ItemActions(c @ IA::Settled { .. }) => Message::ItemActions(IA::SettledFocused {
      completion: Box::new(c),
      focus: None,
    }),
    Message::Undo(
      c @ (undo::Message::HistoryRemoved { .. } | undo::Message::HistoryRestored { .. }),
    ) => Message::Undo(undo::Message::Focused {
      completion: Box::new(c),
      focus: None,
    }),
    other => other,
  };
  crate::app::update::update(state, msg)
}

async fn collect(task: Task<Message>) -> Vec<Message> {
  let Some(mut st) = iced_runtime::task::into_stream(task) else {
    return Vec::new();
  };
  let work = async move {
    let mut out = Vec::new();
    while let Some(a) = st.next().await {
      if let iced_runtime::Action::Output(msg) = a {
        out.push(msg);
      }
    }
    out
  };
  tokio::time::timeout(Duration::from_secs(5), work)
    .await
    .unwrap()
}

fn first_ctrl(msgs: &[Message]) -> (EffectId, Option<Box<Playable>>) {
  let hit = msgs.iter().find_map(|m| match m {
    Message::Playback(PM::ControllerSettled { id, started, .. }) => Some((*id, started.clone())),
    _ => None,
  });
  hit.expect("expected controller effect")
}
fn ep(id: &str, name: &str, season: i32, num: i32) -> VideoLibraryItem {
  test_episode(id, name, SHOW_ID, season, num)
}
fn snap(id: &str, title: &str, pos: f64, vol: f64, paused: bool) -> PlaybackSnapshot {
  test_playback_snapshot(id, title, SHOW_ID, pos, vol, paused)
}
fn media_ep(id: &str, title: &str, num: i32) -> MediaItem {
  MediaItem {
    id: id.into(),
    name: title.into(),
    item_type: "Episode".into(),
    series_id: Some(SHOW_ID.into()),
    series_name: Some("Orbit".into()),
    season_name: Some("Season 1".into()),
    index_number: Some(num),
    parent_index_number: Some(1),
    run_time_ticks: Some(18_000_000_000),
    overview: None,
    series_primary_image_tag: None,
  }
}
fn ctrl_ok(id: &str, title: &str, pos: f64, vol: f64, paused: bool) -> CS {
  let snapshot = snap(id, title, pos, vol, paused);
  CS::Controlled(Ok(PlaybackOutcome {
    snapshot,
    warnings: vec![],
  }))
}
fn ref_ok(snapshot: PlaybackSnapshot, state: PlaybackRefreshState) -> CS {
  let outcome = PlaybackRefreshOutcome {
    snapshot,
    state,
    warnings: vec![],
  };
  CS::Refreshed {
    outcome,
    client_messages: vec![],
  }
}
fn stop_ok() -> CS {
  CS::Stopped(Ok(PlaybackStopOutcome { warnings: vec![] }))
}
fn q_u32(target: &str, key: &str, def: u32) -> u32 {
  qparam(target, key)
    .and_then(|s| s.parse().ok())
    .unwrap_or(def)
}
fn qparam<'a>(target: &'a str, key: &str) -> Option<&'a str> {
  target.split_once('?')?.1.split('&').find_map(|p| {
    let (k, v) = p.split_once('=')?;
    k.eq_ignore_ascii_case(key).then_some(v)
  })
}
fn auth_reply(req: &FixtureRequest, uid: &str, name: &str, tok: &str) -> FR {
  if req.method() == "POST" && req.target().starts_with("/Users/AuthenticateByName") {
    FR::Json(format!(
      r#"{{"User":{{"Id":"{uid}","Name":"{name}"}},"AccessToken":"{tok}","ServerId":"s1"}}"#
    ))
  } else {
    empty_home_reply(req)
  }
}
fn empty_home_reply(req: &FixtureRequest) -> FR {
  let t = req.target();
  if t.starts_with("/System/Info/Public") {
    FR::Json(r#"{"ServerName":"Home Jellyfin","Version":"10.10.0","Id":"s1"}"#.into())
  } else if t.starts_with("/UserViews") || t.contains("/Views") {
    FR::Json(r#"{"Items":[],"TotalRecordCount":0}"#.into())
  } else if t.contains("/Items/Latest") {
    FR::Json("[]".into())
  } else {
    FR::Json(r#"{"Items":[],"TotalRecordCount":0,"StartIndex":0}"#.into())
  }
}

/// Journey 1: Auto-login restore, invalid URL rejection, Quick Connect cancel &
/// Emby switch fence, password login + prefill persistence, adding candidate
/// without displacing active profile, Profile Switch, inactive vs active Sign Out
/// with Watchlist cleanup, and auto-login / renderer settings compatibility.
#[tokio::test]
async fn journey_auth_profiles_quick_connect_and_sign_out() {
  let mut app = App::new("auth-journey", false);
  let url = app.fx.server_url().to_owned();

  // 1. Startup auto-login restores Ada once; repeated ProfilesLoaded never re-validates.
  let ada = SensitiveSavedSession::from_saved_session(test_saved_session(&url, USER_ADA, "Ada"));
  let store = app.s.kernel.auth_store.clone();
  let (ada_key, _) = store.save_session(ada).await.unwrap();
  store
    .record_successful_activation(ada_key.clone())
    .await
    .unwrap();
  let load = login::load_saved_profiles(&app.s.login.flow, &app.s.kernel).map(Message::Login);
  let me_calls = Cell::new(0usize);
  let mut ada_me = |req: &FixtureRequest| {
    if req.target().starts_with("/Users/Me") {
      me_calls.set(me_calls.get() + 1);
      FR::Json(format!(r#"{{"Id":"{USER_ADA}","Name":"Ada"}}"#))
    } else {
      empty_home_reply(req)
    }
  };
  app.pump(load, &mut ada_me).await;
  assert_eq!(app.conn(), ConnectionPhase::Connected);
  assert_eq!(app.s.kernel.active_profile.as_ref(), Some(&ada_key));
  assert!(app.dest() == &D::Home && me_calls.get() == 1);

  let profiles = app.s.kernel.sdk.saved_profiles().await.unwrap();
  let (revision, seq0) = (app.s.login.flow.profiles_revision, app.s.login.request_seq);
  let loaded = Message::Login(LM::ProfilesLoaded {
    revision,
    result: Ok(profiles),
  });
  let mut no_me = |req: &FixtureRequest| {
    assert!(!req.target().starts_with("/Users/Me"), "no second restore");
    FR::Failure
  };
  app.p_msg(loaded, &mut no_me).await;
  assert!(app.s.login.request_seq == seq0 && app.s.login.flow.busy_profile.is_none());

  // 2. Disconnect -> invalid URL rejection -> Quick Connect cancel / Emby fence.
  app.p_empty(Message::Account(AM::Disconnect)).await;
  assert!(app.conn() == ConnectionPhase::SignedOut && app.s.kernel.active_profile.is_none());

  app.login(LM::ServerUrlChanged("not a server".into()));
  for submit in [LM::QuickConnectSubmitted, LM::PasswordSubmitted] {
    let task = app.go(Message::Login(submit));
    assert!(collect(task).await.is_empty() && app.s.login.flow.error.is_some());
    assert_eq!(app.conn(), ConnectionPhase::SignedOut);
  }

  app.login(LM::ServerUrlChanged("http://127.0.0.1:1".into()));
  let qc1 = app.go(Message::Login(LM::QuickConnectSubmitted));
  let stale_qc = app.s.login.qc_seq;
  app.login(LM::QuickConnectCancelled);
  assert_eq!(app.s.login.flow.quick_connect, QuickConnectState::Idle);
  let _ = collect(qc1).await;

  let qc2 = app.go(Message::Login(LM::QuickConnectSubmitted));
  let emby_qc = app.s.login.qc_seq;
  app.login(LM::ProviderSelected(MediaServerProvider::Emby));
  assert_eq!(app.s.login.flow.method, LoginMethod::Password);
  assert_eq!(app.s.login.flow.quick_connect, QuickConnectState::Idle);
  let _ = collect(qc2).await;
  for session in [stale_qc, emby_qc] {
    let event = QuickConnectEvent::Code("LATE99".into());
    app.login(LM::QuickConnectEvent { session, event });
  }
  assert_eq!(app.s.login.flow.quick_connect, QuickConnectState::Idle);
  assert_eq!(app.conn(), ConnectionPhase::SignedOut);

  // 3. Password login over real HTTP with remembered prefill persistence.
  let steps = [
    LM::ProviderSelected(MediaServerProvider::Jellyfin),
    LM::ServerUrlChanged(url.clone()),
    LM::UsernameChanged("ada".into()),
    LM::PasswordChanged("secret".into()),
    LM::RememberToggled,
  ];
  steps.into_iter().for_each(|m| app.login(m));
  let mut ada_auth = |req: &FixtureRequest| auth_reply(req, USER_ADA, "Ada", "ada-fresh-token");
  app
    .p_msg(Message::Login(LM::PasswordSubmitted), &mut ada_auth)
    .await;
  assert!(app.conn() == ConnectionPhase::Connected && app.user() == Some("Ada"));
  let reloaded = app.disk_cfg();
  assert!(reloaded.snapshot().remembers_login_prefill());
  assert_eq!(reloaded.snapshot().login_prefill().username(), "ada");

  // 4. Add candidate ("Grace"): failed login keeps Ada intact; valid activates Grace.
  let ada_tok = app.s.kernel.request_gate.current_session();
  app.acct(AM::AddAccount);
  assert!(accounts::blocking_modal(&app.s.accounts));
  for m in [
    CM::ServerUrlChanged(url.clone()),
    CM::UsernameChanged("grace".into()),
    CM::PasswordChanged("wrong".into()),
  ] {
    app.acct(AM::AddLogin(m));
  }
  let submit_cand = Message::Account(AM::AddLogin(CM::PasswordSubmitted));
  app.p_msg(submit_cand.clone(), &mut |_| FR::Failure).await;
  assert!(app.user() == Some("Ada") && app.s.kernel.request_gate.current_session() == ada_tok);
  assert!(accounts::blocking_modal(&app.s.accounts));

  app.acct(AM::AddLogin(CM::PasswordChanged("ok".into())));
  let mut grace_auth = |req: &FixtureRequest| auth_reply(req, USER_GRACE, "Grace", "grace-token");
  app.p_msg(submit_cand, &mut grace_auth).await;
  assert!(app.user() == Some("Grace") && app.s.login.flow.profiles.len() == 2);
  let grace_key = app.s.kernel.active_profile.clone().expect("Grace key");
  assert_ne!(grace_key, ada_key);

  // 5. Seed Watchlists, switch back to Ada, sign out inactive Grace, then active Ada.
  let ada_sc = ProfileScope::new(MediaServerProvider::Jellyfin, &url, USER_ADA).unwrap();
  let grace_sc = ProfileScope::new(MediaServerProvider::Jellyfin, &url, USER_GRACE).unwrap();
  app.seed_wl(&[
    (&ada_sc, "ada-film", "Ada", 10),
    (&grace_sc, "grace-film", "Grace", 20),
  ]);
  let (sdk, h) = crate::app::kernel::test_account_runtime_with_watchlist(
    &app.s.kernel.auth_store,
    &app.s.watchlist,
  );
  sdk.adopt_test_session(test_saved_session(&url, USER_GRACE, "Grace"));
  (app.s.kernel.sdk, app.s.kernel.sdk_handoff) = (sdk, h);

  let sw_ada = Message::Account(AM::SwitchProfile(ada_key.clone()));
  app.p_msg(sw_ada, &mut ada_me).await;
  if accounts::view(&app.s).confirmation.is_some() {
    app.p_msg(Message::Account(AM::Confirm), &mut ada_me).await;
  }
  assert_eq!(app.s.kernel.active_profile.as_ref(), Some(&ada_key));

  app.acct(AM::AskSignOut(grace_key));
  let kind = accounts::view(&app.s).confirmation.map(|c| c.kind);
  assert_eq!(kind, Some(ConfirmationKind::SignOut));
  app.acct(AM::ToggleDeleteWatchlist);
  app.p_empty(Message::Account(AM::Confirm)).await;
  assert!(app.conn() == ConnectionPhase::Connected && app.s.login.flow.profiles.len() == 1);
  assert_eq!(app.s.kernel.active_profile.as_ref(), Some(&ada_key));
  let wl = app.wl_store();
  assert!(wl.contains(&ada_sc, "ada-film") && !wl.contains(&grace_sc, "grace-film"));

  app.acct(AM::AskSignOut(ada_key));
  app.acct(AM::ToggleDeleteWatchlist);
  app.p_empty(Message::Account(AM::Confirm)).await;
  assert!(app.conn() == ConnectionPhase::SignedOut && app.s.kernel.active_profile.is_none());
  assert!(app.s.login.flow.profiles.is_empty() && !app.wl_store().contains(&ada_sc, "ada-film"));

  // 6. Auto-login toggle & Embedded vs External Software renderer compatibility.
  let before_auto = app.s.kernel.settings.snapshot().auto_login();
  app.cfg(SM::AutoLoginToggled);
  assert_eq!(app.disk_cfg().snapshot().auto_login(), !before_auto);
  let sw = SM::LocalPreferenceSelected(LocalPreference::RenderBackend(RenderBackend::Software));
  app.cfg(SM::PlaybackBackendSelected(PlaybackBackend::Embedded));
  app.cfg(sw.clone());
  assert_eq!(
    app.s.kernel.settings.snapshot().render_backend(),
    RenderBackend::Auto
  );
  assert!(app.s.settings.view.error.is_some());
  app.cfg(SM::PlaybackBackendSelected(PlaybackBackend::External));
  app.cfg(sw);
  assert_eq!(
    app.s.kernel.settings.snapshot().render_backend(),
    RenderBackend::Software
  );
}

/// Journey 2: Video Home load (partial failure isolation + sticky Hero selection),
/// Library Browser filter/sort/scroll & Grid<->List independence, Saved Filters
/// lifecycle, Search draft vs submit, and Detail -> Back restoring cached results.
#[tokio::test]
async fn journey_home_browse_search_saved_filters_and_back_navigation() {
  let mut app = App::connected("browse-journey", false);
  let mut home_reply = |req: &FixtureRequest| {
    let t = req.target();
    if t.starts_with("/UserItems/Resume") || t.contains("/Items/Resume") {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{EP_S1E1}","Name":"Pilot","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":1,"IndexNumber":1,"RunTimeTicks":18000000000,"UserData":{{"Key":"k1","PlaybackPositionTicks":1200000000,"PlayedPercentage":10.0,"Played":false}}}},{{"Id":"{EP_S1E2}","Name":"Drift","Type":"Episode","SeriesId":"00000000000000000000000000000202","SeriesName":"Beacon","ParentIndexNumber":1,"IndexNumber":2,"RunTimeTicks":18000000000,"UserData":{{"Key":"k2","PlaybackPositionTicks":2400000000,"PlayedPercentage":20.0,"Played":false}}}}],"TotalRecordCount":2}}"#
      ))
    } else if t.starts_with("/Shows/NextUp") {
      FR::Json(r#"{"Items":[],"TotalRecordCount":0}"#.into())
    } else if t.starts_with("/UserViews") {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{MOVIES_LIB}","Name":"Movies","Type":"CollectionFolder","CollectionType":"movies","RecursiveItemCount":240}},{{"Id":"{SHOWS_LIB}","Name":"Shows","Type":"CollectionFolder","CollectionType":"tvshows","RecursiveItemCount":12}}],"TotalRecordCount":2}}"#
      ))
    } else if t.contains("/Items/Latest") {
      if qparam(t, "parentId") == Some(SHOWS_LIB) {
        FR::Failure
      } else {
        let id = fixture_item_id(1);
        FR::Json(format!(
          r#"[{{"Id":"{id}","Name":"Arrival","Type":"Movie","ProductionYear":2016}}]"#
        ))
      }
    } else {
      FR::Page {
        total: 240,
        artwork: true,
      }
    }
  };

  // 1. Video Home partial failure isolation + sticky Hero selection across refresh.
  app
    .p_msg(Message::Shell(Sh::RefreshCurrent), &mut home_reply)
    .await;
  let h = &app.full().home.data;
  assert!(matches!(h.shortcuts, LS::Ready(ref s) if s.len() == 2));
  assert!(matches!(h.rows()[0].items, LS::Ready(ref i) if i.len() == 2));
  assert!(matches!(h.rows()[2].items, LS::Ready(ref i) if i.len() == 1));
  assert!(matches!(h.rows()[3].items, LS::Failed(_)));
  app.fire(Message::Home(HM::HeroSelected(EP_S1E2.into())));
  assert_eq!(app.hero(), Some(EP_S1E2));
  app
    .p_msg(Message::Shell(Sh::RefreshCurrent), &mut home_reply)
    .await;
  assert_eq!(app.hero(), Some(EP_S1E2));

  // 2. Movies Library -> artwork observation -> filter/sort -> scroll -> Grid<->List.
  let mut p240 = |_: &FixtureRequest| FR::Page {
    total: 240,
    artwork: true,
  };
  let movies = D::Library {
    library_id: MOVIES_LIB.into(),
    collection_type: "movies".into(),
  };
  app
    .d_msg(Message::Home(HM::Navigate(movies)), &mut p240)
    .await;
  let (first_item, first_img) = app.first_browse();
  let first_id = first_item.id;
  app.seed_card(&first_img, 200);
  app.observe_card(&first_id, &first_img);
  let cell = app.full().browse.artwork.get(&first_id).unwrap();
  assert!(cell.state == ImageStatus::Ready && cell.image_id == first_img);

  app.browse(BM::PlayedFilterChanged(PF::All));
  let st = app.full().browse.artwork.get(&first_id).map(|c| c.state);
  assert_eq!(st, Some(ImageStatus::Ready));
  for m in [
    BM::PlayedFilterChanged(PF::Unplayed),
    BM::SortChanged(VS::ReleaseDate),
    BM::FavoritesToggled,
  ] {
    app.d_msg(Message::Browse(m), &mut p240).await;
  }
  let dir0 = saved_browse::current_preferences(&app.s)
    .unwrap()
    .sort_direction;
  app
    .d_msg(Message::Browse(BM::SortDirectionToggled), &mut p240)
    .await;
  let prefs = saved_browse::current_preferences(&app.s).unwrap();
  assert!(prefs.played_filter == PF::Unplayed && prefs.sort == VS::ReleaseDate);
  assert!(prefs.favorites_only && prefs.sort_direction != dir0);

  let epoch = app.full().browse.artwork.epoch();
  let viewport_revision = app.full().browse.viewport_revision();
  let scroll = BM::GridViewportMeasured {
    epoch,
    viewport_revision,
    offset_y: 2_800.0,
    height: 900.0,
  };
  app.d_msg(Message::Browse(scroll), &mut p240).await;
  assert!(matches!(
    &app.full().browse.view,
    LibraryBrowseView::Ready { visible_start, visible_items, .. }
      if *visible_start > 0 && *visible_start + visible_items.len() as u32 <= 240
  ));

  let grid_scroll = app.full().browse.scroll_id.clone();
  app.browse(BM::ViewModeSelected(ViewMode::List));
  assert!(app.full().browse.mode == ViewMode::List && app.full().browse.scroll_id != grid_scroll);
  app.browse(BM::ViewModeSelected(ViewMode::Grid));
  assert!(app.full().browse.mode == ViewMode::Grid && app.full().browse.scroll_id == grid_scroll);
  assert_eq!(
    saved_browse::current_preferences(&app.s),
    Some(prefs.clone())
  );

  // 3. Saved Filters: save, apply, modify, clear, duplicate-rename error, rename, delete.
  for name in ["Sci-Fi Picks", "Classics"] {
    app.saved_fire(SA::SaveCurrent);
    app.saved_fire(SA::NameChanged(name.into()));
    app.p_saved(SA::Submit, &mut home_reply).await;
  }
  app.p_nav(D::SavedBrowse, &mut home_reply).await;
  assert_eq!(app.s.saved_browse.records.len(), 2);
  let (sci_id, cls_id) = (app.saved_id("Sci-Fi Picks"), app.saved_id("Classics"));

  let apply_sci = SA::Record {
    id: sci_id,
    action: RA::Apply,
  };
  app.p_saved(apply_sci, &mut home_reply).await;
  drain_state_task(&mut app.s, &mut app.fx, Task::none(), &mut home_reply).await;
  assert_eq!(
    saved_browse::current_preferences(&app.s),
    Some(prefs.clone())
  );
  assert!(!saved_browse::modified(&app.s));

  let played = Message::Browse(BM::PlayedFilterChanged(PF::Played));
  app.d_msg(played, &mut home_reply).await;
  assert!(saved_browse::modified(&app.s));
  let clr = app.saved(SA::ClearConditions);
  drain_state_task(&mut app.s, &mut app.fx, clr, &mut home_reply).await;
  assert_eq!(
    saved_browse::current_preferences(&app.s),
    Some(BrowsePreferences::default())
  );
  assert!(saved_browse::modified(&app.s));
  let saved_rec = app
    .s
    .saved_browse
    .records
    .iter()
    .find(|r| r.id == sci_id)
    .unwrap();
  assert_eq!(saved_rec.preferences, prefs);

  app.saved_fire(SA::Record {
    id: sci_id,
    action: RA::Rename,
  });
  app.saved_fire(SA::NameChanged("classics".into()));
  app.p_saved(SA::Submit, &mut home_reply).await;
  let ed = app.s.saved_browse.editor.as_ref().unwrap();
  assert_eq!(
    ed.error.as_ref().map(|e| e.id()),
    Some("saved-filters-duplicate-name")
  );
  app.saved_fire(SA::NameChanged("Top Unplayed".into()));
  app.p_saved(SA::Submit, &mut home_reply).await;
  assert!(app.s.saved_browse.editor.is_none());
  assert!(app
    .s
    .saved_browse
    .records
    .iter()
    .any(|r| r.id == sci_id && r.name == "Top Unplayed"));

  let del_cls = SA::Record {
    id: cls_id,
    action: RA::Delete,
  };
  app.p_saved(del_cls, &mut home_reply).await;
  assert!(!app.s.saved_browse.records.iter().any(|r| r.id == cls_id));

  // 4. Search draft vs submit -> Detail -> Back restoring results & cached artwork without reload.
  app.browse(BM::SearchInputChanged("arrival".into()));
  assert!(!matches!(app.dest(), D::Search(_)));
  let mut p24 = |_: &FixtureRequest| FR::Page {
    total: 24,
    artwork: true,
  };
  app
    .d_msg(Message::Browse(BM::SearchSubmitted), &mut p24)
    .await;
  assert_eq!(app.dest(), &D::Search("arrival".into()));

  let (first, art) = app.first_browse();
  app.seed_card(&art, 120);
  app.browse(BM::SearchInputChanged("unsubmitted".into()));
  app.fire(Message::Shell(Sh::ClearSearch));
  assert!(app.dest() == &D::Search("arrival".into()) && app.full().browse.search_input.is_empty());

  app.fire(Message::OpenDetail(Box::new(first.clone())));
  assert_eq!(app.dest(), &D::Detail(first.id.clone()));
  let mut fail_reload = |req: &FixtureRequest| panic!("no reload: {}", req.target());
  app.p_msg(Message::Detail(DM::Back), &mut fail_reload).await;
  assert_eq!(app.dest(), &D::Search("arrival".into()));
  assert!(matches!(
    &app.full().browse.view,
    LibraryBrowseView::Ready { visible_items, .. }
      if visible_items[0].item.as_ref().map(|i| i.id.as_str()) == Some(first.id.as_str())
  ));
  app.observe_card(&first.id, &art);
  let cell = app.full().browse.artwork.get(&first.id).unwrap();
  assert!(cell.handle().is_some());
}

/// Journey 3: Episode Detail & neighbor pagination (>30, retry, exclude current)
/// -> Parent Series preselecting season & retiring stale append on season switch
/// -> Favorite/Watched/Watchlist live cross-surface propagation -> Watchlist,
/// Favorites, and Watch History removals with Undo hover/focus pause & restore.
#[tokio::test]
async fn journey_detail_seasons_personal_lists_and_undo() {
  let mut app = App::connected("detail-lists-undo", false);
  let scope = personal_lists::active_scope(&app.s.kernel).expect("active scope");
  let (older_id, middle_id, missing_id) = (
    fixture_item_id(10),
    fixture_item_id(20),
    fixture_item_id(30),
  );
  app.seed_wl(&[
    (&scope, &older_id, "Older", 10),
    (&scope, &middle_id, "Middle", 20),
    (&scope, &missing_id, "Missing", 30),
  ]);
  app.load_wl().await;

  let (srv_fav, srv_played, fail_once) = (Cell::new(false), Cell::new(false), Cell::new(true));
  let mut reply = |req: &FixtureRequest| {
    let t = req.target();
    let (fav, played) = (srv_fav.get(), srv_played.get());
    let ud = |f, p| format!(r#"{{"Key":"k","IsFavorite":{f},"Played":{p}}}"#);
    if t.contains("FavoriteItems") || t.contains("UserFavoriteItems") {
      srv_fav.set(req.method() == "POST");
      FR::Json(ud(srv_fav.get(), played))
    } else if t.contains("PlayedItems") || t.contains("UserPlayedItems") {
      srv_played.set(req.method() == "POST");
      FR::Json(ud(fav, srv_played.get()))
    } else if t.contains("/Similar") || t.starts_with("/Shows/NextUp") {
      FR::Json(r#"{"Items":[],"TotalRecordCount":0}"#.into())
    } else if t.starts_with(&format!("/Shows/{SHOW_ID}/Seasons")) {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{SEASON_1_ID}","Name":"Season 1","Type":"Season","IndexNumber":1}},{{"Id":"{SEASON_2_ID}","Name":"Season 2","Type":"Season","IndexNumber":2}}],"TotalRecordCount":2}}"#
      ))
    } else if t.starts_with(&format!("/Shows/{SHOW_ID}/Episodes")) {
      let (start, limit) = (q_u32(t, "startIndex", 0), q_u32(t, "limit", 30));
      if start >= 30 && fail_once.replace(false) {
        return FR::Failure;
      }
      let snum = if qparam(t, "seasonId") == Some(SEASON_1_ID) {
        1
      } else {
        2
      };
      let items: Vec<_> = (start..(start + limit).min(35))
        .map(|i| serde_json::json!({"Id": format!("{i:032x}"), "Name": format!("S{snum} Ep {i}"), "Type": "Episode", "SeriesId": SHOW_ID, "SeriesName": "Orbit", "ParentIndexNumber": snum, "IndexNumber": i + 1}))
        .collect();
      let body = serde_json::json!({"Items": items, "TotalRecordCount": 35, "StartIndex": start});
      FR::Json(body.to_string())
    } else if t.contains(EP_S2E1) && !t.contains("Items?") {
      FR::Json(format!(
        r#"{{"Id":"{EP_S2E1}","Name":"Return to Orbit","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":2,"IndexNumber":16,"RunTimeTicks":18000000000,"UserData":{{"Key":"k","IsFavorite":false,"Played":false}}}}"#
      ))
    } else if t.contains(SHOW_ID) && !t.contains("Items?") && !t.contains("Shows/") {
      let u = ud(fav, played);
      FR::Json(format!(
        r#"{{"Id":"{SHOW_ID}","Name":"Orbit","Type":"Series","ProductionYear":2024,"UserData":{u}}}"#
      ))
    } else if t.starts_with("/UserItems/Resume") || t.contains("/Items/Resume") {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{EP_S1E1}","Name":"Pilot","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":1,"IndexNumber":1,"RunTimeTicks":18000000000,"UserData":{{"Key":"k1","PlaybackPositionTicks":1200000000,"PlayedPercentage":10.0,"Played":false}}}}],"TotalRecordCount":1}}"#
      ))
    } else if t.contains("/Items?") {
      if qparam(t, "isFavorite") == Some("true") {
        let u = ud(fav, played);
        let body = if fav {
          format!(
            r#"{{"Items":[{{"Id":"{SHOW_ID}","Name":"Orbit","Type":"Series","UserData":{u}}}],"TotalRecordCount":1,"StartIndex":0}}"#
          )
        } else {
          r#"{"Items":[],"TotalRecordCount":0,"StartIndex":0}"#.into()
        };
        FR::Json(body)
      } else if qparam(t, "ids").is_some() {
        let norm: String = t.chars().filter(|c| *c != '-').collect();
        let mut items = Vec::new();
        if norm.contains(SHOW_ID) {
          items.push(serde_json::json!({"Id": SHOW_ID, "Name": "Orbit", "Type": "Series", "UserData": {"Key": "k", "IsFavorite": fav, "Played": played}}));
        }
        for (id, name) in [(&older_id, "Older"), (&middle_id, "Middle")] {
          if norm.contains(id.as_str()) {
            items.push(serde_json::json!({"Id": id, "Name": name, "Type": "Movie"}));
          }
        }
        FR::Json(serde_json::json!({"Items": items, "TotalRecordCount": items.len()}).to_string())
      } else {
        let id = fixture_item_id(40);
        FR::Json(format!(
          r#"{{"Items":[{{"Id":"{id}","Name":"Watched Film","Type":"Movie","UserData":{{"Key":"k","Played":true,"LastPlayedDate":"2026-09-08T20:15:00Z"}}}}],"TotalRecordCount":1,"StartIndex":0}}"#
        ))
      }
    } else {
      empty_home_reply(req)
    }
  };

  // 1. Episode Detail + neighbor paging past 30 with retry.
  let open_ep = Message::OpenDetail(Box::new(ep(EP_S2E1, "Return to Orbit", 2, 16)));
  app.p_msg(open_ep, &mut reply).await;
  let d = &app.full().detail.data;
  assert!(matches!(&d.content, LS::Ready(DetailContent::Item(i)) if i.id == EP_S2E1));
  assert!(matches!(
    &d.season_neighbors,
    LS::Ready(p) if p.episodes.len() == 29 && p.has_more && !p.episodes.iter().any(|e| e.id == EP_S2E1)
  ));
  let more_n = Message::Detail(DM::LoadMoreNeighbors);
  app.p_msg(more_n.clone(), &mut reply).await;
  assert!(matches!(
    app.full().detail.data.neighbors_append,
    LS::Failed(_)
  ));
  app.p_msg(more_n, &mut reply).await;
  assert!(
    matches!(&app.full().detail.data.season_neighbors, LS::Ready(p) if p.episodes.len() == 34 && !p.has_more)
  );

  // 2. Parent Series preselects Season 2; switching to Season 1 retires parked Season 2 append.
  app.p_msg(Message::Detail(DM::OpenSeries), &mut reply).await;
  assert_eq!(app.dest(), &D::Detail(SHOW_ID.into()));
  assert_eq!(
    app.full().detail.data.selected_season_id.as_deref(),
    Some(SEASON_2_ID)
  );
  assert!(
    matches!(&app.full().detail.data.season_episodes, LS::Ready(p) if p.episodes.len() == 30 && p.has_more)
  );

  let t = app.go(Message::Detail(DM::LoadMoreSeason));
  let mut stale = iced_runtime::task::into_stream(t).unwrap();
  let parked = tokio::select! {
    _ = stale.next() => panic!("append settled before parked reply"),
    req = app.fx.receive_request() => req,
  };
  let switch_s1 = app.go(Message::Detail(DM::SeasonSelected(SEASON_1_ID.into())));
  parked.reply(FR::Json(r#"{"Items":[{"Id":"00000000000000000000000000000999","Name":"Stale S2","Type":"Episode"}],"TotalRecordCount":31,"StartIndex":30}"#.into()));
  while let Some(a) = stale.next().await {
    if let iced_runtime::Action::Output(msg) = a {
      app.fire(msg);
    }
  }
  app.pump(switch_s1, &mut reply).await;
  let d = &app.full().detail.data;
  assert_eq!(d.selected_season_id.as_deref(), Some(SEASON_1_ID));
  assert!(
    matches!(&d.season_episodes, LS::Ready(p) if !p.episodes.iter().any(|e| e.id == "00000000000000000000000000000999"))
  );

  // 3. Home Hero loads SHOW_ID -> Show Detail toggles Favorite, Played, Watchlist -> live sync.
  app.p_nav(D::Home, &mut reply).await;
  assert_eq!(app.hero_fav(), Some(false));
  let open_show = Message::OpenDetail(Box::new(test_video_item(SHOW_ID, "Orbit", "Series")));
  app.p_msg(open_show, &mut reply).await;
  for msg in [
    Message::ItemActions(IA::Detail(UserDataActionKind::Favorite)),
    Message::ItemActions(IA::Detail(UserDataActionKind::Played)),
    Message::ItemActions(IA::DetailWatchlist),
  ] {
    app.p_msg(msg, &mut reply).await;
  }
  assert!(
    matches!(&app.full().detail.data.content, LS::Ready(DetailContent::Show(s)) if s.favorite && s.played)
  );
  assert!(app.full().personal_lists.watchlist_ids.contains(SHOW_ID));
  assert!(app.wl_store().contains(&scope, SHOW_ID) && app.hero_fav() == Some(true));

  // 4. Personal Lists & Undo: Watchlist (hover/focus pause + restore), Favorites, Watch History.
  let orig = app.wl_store().records_for(&scope);
  assert_eq!(orig.len(), 4);
  app.p_nav(D::PersonalLists(LR::Watchlist), &mut reply).await;
  let wl = &app.full().personal_lists.watchlist.entries;
  let miss = wl
    .iter()
    .find(|e| e.id == missing_id)
    .map(|e| e.availability);
  assert!(wl.len() == 4 && miss == Some(ItemAvailability::Unavailable));
  let rm_wl = Message::ItemActions(IA::WatchlistRemove(middle_id.clone()));
  app.p_msg(rm_wl, &mut reply).await;
  assert_eq!(app.wl_store().records_for(&scope).len(), 3);
  let wl_n = app.s.kernel.undo.queue.visible().next().unwrap();
  for (hovered, focused, paused) in [
    (true, false, true),
    (false, true, true),
    (false, false, false),
  ] {
    let i = NoticeInteraction { hovered, focused };
    app.fire(Message::Undo(undo::Message::Interaction(wl_n, i)));
    assert_eq!(app.s.kernel.undo.queue.next_expiration().is_none(), paused);
  }
  app
    .p_msg(Message::Undo(undo::Message::Restore(wl_n)), &mut reply)
    .await;
  assert!(app.wl_store().records_for(&scope) == orig && !app.s.kernel.undo.queue.contains(wl_n));

  app.p_nav(D::PersonalLists(LR::Favorites), &mut reply).await;
  assert_eq!(app.full().personal_lists.favorites.entries.len(), 1);
  let unfav = collections::CollectionMessage::Favorite {
    session: app.s.kernel.request_gate.current_session(),
    item_id: SHOW_ID.into(),
    favorite: false,
  };
  app.p_msg(Message::Collections(unfav), &mut reply).await;
  assert!(!srv_fav.get());
  let fav_n = app.s.kernel.undo.queue.visible().next().unwrap();
  app
    .p_msg(Message::Undo(undo::Message::Restore(fav_n)), &mut reply)
    .await;
  assert!(srv_fav.get() && !app.s.kernel.undo.queue.contains(fav_n));

  app.p_nav(D::PersonalLists(LR::History), &mut reply).await;
  let watched = test_video_item(&fixture_item_id(40), "Watched Film", "Movie");
  let rm_hist = Message::Undo(undo::Message::RemoveHistory(Box::new(watched)));
  app.p_msg(rm_hist, &mut reply).await;
  let hist_n = app.s.kernel.undo.queue.visible().next().unwrap();
  app
    .p_msg(Message::Undo(undo::Message::Restore(hist_n)), &mut reply)
    .await;
  assert!(!app.s.kernel.undo.queue.contains(hist_n));
}

/// Journey 4: Season queue load & reuse -> seek/volume preview & commit across
/// refresh ticks -> Viewing Queue edit/stale-fence/play-now/clear -> Playback
/// tools (A-B repeat & secondary subtitle) -> per-series Intro Skipper persistence
/// -> Stop & EOF cleanup -> embedded overlays & Back-waits-for-stop (incl. retry).
#[tokio::test]
async fn journey_playback_queue_seek_volume_tools_and_intro_skip() {
  use viewing_queue::Action as QA;

  let mut app = App::connected("playback-journey", false);
  let scope = personal_lists::active_scope(&app.s.kernel).unwrap();
  app.load_wl().await;
  app.pb(PM::Event(Box::new(PlaybackEvent::EngineAvailability(true))));
  assert!(app.s.playback.view.engine_available);

  // 1. Season queue loads once and is reused across same-season episodes.
  let fetches = Cell::new(0usize);
  let mut reply = |req: &FixtureRequest| {
    let t = req.target();
    if t.starts_with(&format!("/Shows/{SHOW_ID}/Episodes")) {
      if !t.contains("StartItemId") && !t.contains("MediaSources") {
        fetches.set(fetches.get() + 1);
      }
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{EP_S1E1}","Name":"Ep 1","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":1,"IndexNumber":1}},{{"Id":"{EP_S1E2}","Name":"Ep 2","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":1,"IndexNumber":2}},{{"Id":"{EP_S1E3}","Name":"Ep 3","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":1,"IndexNumber":3}}],"TotalRecordCount":3}}"#
      ))
    } else {
      empty_home_reply(req)
    }
  };
  let f1 = app.start_ep(ep(EP_S1E1, "Ep 1", 1, 1), 10.0, 75.0).await;
  for msg in app.fx.run_task(f1, &mut reply).await {
    if matches!(msg, Message::Playback(PM::QueueLoaded { .. })) {
      app.fire(msg);
    }
  }
  assert_eq!(fetches.get(), 1);
  assert!(
    matches!(&app.s.playback.queue, QueueState::Ready(v) if v.len() == 3 && v[1].id == EP_S1E2)
  );
  let f2 = app.start_ep(ep(EP_S1E2, "Ep 2", 1, 2), 10.0, 75.0).await;
  let _ = app.fx.run_task(f2, &mut reply).await;
  assert_eq!(fetches.get(), 1, "same-season start reuses ready queue");

  // 2. Seek & volume preview/commit across refresh tick + discrete adjustment.
  let (ref_id, _) = app.run_intent(PI::Tick).await;
  assert!(!app.s.playback.view.busy);
  app.pb(PM::SeekChanged(120.0));
  assert_eq!(app.s.playback.adjustments.view().seek_preview, Some(120.0));
  app.pb(PM::SeekReleased);

  let s12 = snap(EP_S1E2, "Ep 2", 12.0, 75.0, false);
  let after = collect(app.settle_active(ref_id, s12)).await;
  assert!(app.s.playback.view.busy);
  assert_eq!(app.s.playback.adjustments.view().seek_preview, Some(120.0));
  app.settle_ok(first_ctrl(&after).0, EP_S1E2, "Ep 2", 120.0, 75.0, false);

  app.pb(PM::VolumeChanged(45.0));
  let vol = collect(app.go(Message::Playback(PM::VolumeReleased))).await;
  app.settle_ok(first_ctrl(&vol).0, EP_S1E2, "Ep 2", 120.0, 45.0, false);
  let np = app.s.playback.view.now_playing.as_ref().unwrap();
  assert_eq!((np.position_seconds, np.volume), (120.0, 45.0));
  let adj_v = app.s.playback.adjustments.view();
  assert!(adj_v.seek_preview.is_none() && adj_v.volume_preview.is_none());

  let adj = collect(app.go(Message::Playback(PM::SeekAdjusted(200.0)))).await;
  assert!(!app.s.playback.adjustments.view().seek_dragging);
  app.settle_ok(first_ctrl(&adj).0, EP_S1E2, "Ep 2", 200.0, 45.0, false);

  // 3. Viewing Queue: insert, stale-revision rejection, reorder, play-now, clear.
  app.pb(PM::ViewingQueue(viewing_queue::Message::Open));
  assert!(app.s.playback.viewing_queue.open);
  let session = app.s.kernel.request_gate.current_session();
  let rev0 = app.s.playback.view.upcoming.revision;
  for (id, title, num) in [(EP_S1E1, "Ep 1", 1), (EP_S1E3, "Ep 3", 3)] {
    let ins = QA::Insert {
      item: Box::new(Playable::Media(media_ep(id, title, num))),
      position: PlaybackStartPosition::Resume,
      placement: QueuePlacement::Last,
    };
    drop(app.q_now(session, ins));
  }
  assert_eq!(app.s.playback.view.upcoming.entries.len(), 2);
  let second = app.s.playback.view.upcoming.entries[1].id;
  drop(app.q_edit(session, rev0, QA::Clear));
  assert_eq!(app.s.playback.view.upcoming.entries.len(), 2);
  assert!(app.s.playback.viewing_queue.error.is_some());

  drop(app.q_now(session, QA::Move(second, QueueMove::Up)));
  assert_eq!(app.s.playback.view.upcoming.entries[0].item_id, EP_S1E3);
  let pq = collect(app.q_now(session, QA::PlayNow(second))).await;
  let (pq_id, pq_st) = first_ctrl(&pq);
  let playback = PlaybackOutcome {
    snapshot: snap(EP_S1E3, "Ep 3", 0.0, 45.0, false),
    warnings: vec![],
  };
  let pq_ok = PlaybackStartOutcome {
    playback,
    tracks: Err(PlaybackError::TrackUnavailable),
  };
  drop(app.settle(pq_id, CS::Started(Ok(pq_ok)), pq_st));
  assert_eq!(app.np_id(), Some(EP_S1E3));
  drop(app.q_now(session, QA::Clear));
  assert!(app.s.playback.view.upcoming.entries.is_empty());

  // 4. Playback tools (A-B repeat & secondary subtitle) with file-token fencing.
  let file = PlaybackFileToken::default();
  let mut tsnap = snap(EP_S1E3, "Ep 3", 15.0, 45.0, false);
  tsnap.tools.file = Some(file);
  tsnap.tools.ab_loop = ToolState::Ready(AbLoopView {
    a_seconds: Some(5.0),
    b_seconds: Some(25.0),
    enabled: true,
    editable: true,
  });
  let sec = |selected| {
    ToolState::Ready(SecondarySubtitleView {
      selected,
      eligible: true,
    })
  };
  tsnap.tools.secondary = sec(None);
  let (tid, _) = app.run_intent(PI::Tick).await;
  drop(app.settle_active(tid, tsnap.clone()));

  app.pb(PM::Tools(tools::Message::OpenLoop));
  assert!(app.s.playback.tools.open);
  let bad = app
    .tool_exec(session, PlaybackFileToken::default(), TA::ClearLoop)
    .await;
  assert!(bad.is_empty() && !app.s.playback.view.tools.busy);

  let clr = app.tool_exec(session, file, TA::ClearLoop).await;
  assert!(app.s.playback.view.tools.busy);
  let mut cleared = tsnap.tools;
  cleared.ab_loop = ToolState::Ready(AbLoopView {
    a_seconds: None,
    b_seconds: None,
    enabled: false,
    editable: true,
  });
  app.settle_tool(&clr, cleared.clone());
  assert!(!app.s.playback.view.tools.busy);
  assert!(matches!(
    app.s.playback.view.tools.ab_loop,
    ToolState::Ready(AbLoopView { enabled: false, .. })
  ));

  let sub = app
    .tool_exec(session, file, TA::SelectSecondarySubtitle(Some(3)))
    .await;
  cleared.secondary = sec(Some(3));
  app.settle_tool(&sub, cleared);
  assert!(matches!(
    app.s.playback.view.tools.secondary,
    ToolState::Ready(SecondarySubtitleView {
      selected: Some(3),
      ..
    })
  ));

  // 5. Per-series Intro Skipper override persists on disk.
  assert_eq!(app.intro_mode(), Some(IntroMode::Manual));
  app.pb(PM::IntroModeChanged(true));
  assert_eq!(app.intro_mode(), Some(IntroMode::Automatic));
  assert_eq!(
    app.disk_cfg().snapshot().series_intro_mode(SHOW_ID, &scope),
    IntroMode::Automatic
  );

  // 6. Stop and EOF produce clean idle state without error notices.
  let (sid, _) = app.run_intent(PI::Stop).await;
  drop(app.settle(sid, stop_ok(), None));
  assert!(app.np_id().is_none() && app.s.playback.notice.is_none());
  assert!(app.s.kernel.active_toast.is_none());

  let _ = app.start_ep(ep(EP_S1E1, "Ep 1", 1, 1), 1799.0, 50.0).await;
  let (eid, _) = app.run_intent(PI::Tick).await;
  let end = PlaybackRefreshState::Ended(PlaybackEndReason::EndOfFile);
  drop(app.settle(
    eid,
    ref_ok(snap(EP_S1E1, "Ep 1", 1800.0, 50.0, false), end),
    None,
  ));
  assert!(app.np_id().is_none() && app.s.playback.notice.is_none());
  assert!(app.s.kernel.active_toast.is_none());

  // 7. Embedded presentation overlays & Back waits for Stop (recovers on failure, returns on Ok).
  let _ = app.start_ep(ep(EP_S1E2, "Ep 2", 1, 2), 20.0, 60.0).await;
  app.fire(Message::UiModeSelected(UiMode::Tv));
  app.fire(Message::Home(HM::Navigate(D::NowPlaying)));
  assert_eq!(app.dest(), &D::NowPlaying);
  app.fire(Message::EmbeddedPlayer(EM::OptionsToggled));
  assert!(embedded_player::options_open(&app.s));
  app.fire(Message::EmbeddedPlayer(EM::OptionsDismissed));
  assert!(!embedded_player::options_open(&app.s));

  let fail_back = collect(app.go(Message::EmbeddedPlayer(EM::Back))).await;
  assert!(embedded_player::controls_blocked(&app.s) && app.dest() == &D::NowPlaying);
  drop(app.settle(
    first_ctrl(&fail_back).0,
    CS::Stopped(Err(PlaybackError::MpvControlFailed)),
    None,
  ));
  assert!(!embedded_player::controls_blocked(&app.s) && app.dest() == &D::NowPlaying);

  let ok_back = collect(app.go(Message::EmbeddedPlayer(EM::Back))).await;
  assert_eq!(app.dest(), &D::NowPlaying);
  drop(app.settle(first_ctrl(&ok_back).0, stop_ok(), None));
  assert_eq!(app.dest(), &D::Home);
}

/// Journey 5: Active playback -> close main window with tray enters Background
/// Residency -> deferred tray Play/Next/Pause handling & cancellation -> tray Show
/// restores Full state without auto-resuming -> Full <-> Control-Only <-> TV mode
/// switching preserving playback & stashed geometry -> orderly Quit.
#[tokio::test]
async fn journey_background_residency_modes_and_orderly_quit() {
  let mut app = App::connected("residency-modes-quit", true);
  app.pb(PM::Event(Box::new(PlaybackEvent::EngineAvailability(true))));
  let win_id = app.s.shell.window_id.expect("initial desktop window");
  let full_size = Size::new(1400.0, 900.0);
  app.win(WM::Resized(win_id, full_size));

  let art_url = format!("{}/Items/{EP_S1E1}/Images/Primary", app.fx.server_url());
  let art_id = image_id_for_url(
    MediaServerProvider::Jellyfin,
    app.fx.server_url(),
    art_url,
    ImageRefKind::Artwork,
  )
  .unwrap();
  app.seed_card(&art_id, 180);
  let mut ep1 = ep(EP_S1E1, "Ep 1", 1, 1);
  ep1.artwork_image_id = Some(art_id);

  let mut p12 = |_: &FixtureRequest| FR::Page {
    total: 12,
    artwork: false,
  };
  app
    .d_msg(
      Message::Home(HM::Navigate(D::Search("orbit".into()))),
      &mut p12,
    )
    .await;

  let followup = app.start_ep(ep1, 40.0, 70.0).await;
  let mut next_id = None;
  let ep_reply = |req: &FixtureRequest| {
    if req.target().contains("/Shows/") && req.target().contains("/Episodes") {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{EP_S1E1}","Name":"Ep 1","Type":"Episode","SeriesId":"{SHOW_ID}","ParentIndexNumber":1,"IndexNumber":1}},{{"Id":"{EP_S1E2}","Name":"Ep 2","Type":"Episode","SeriesId":"{SHOW_ID}","ParentIndexNumber":1,"IndexNumber":2}}],"TotalRecordCount":2}}"#
      ))
    } else {
      empty_home_reply(req)
    }
  };
  for msg in app.fx.run_task(followup, ep_reply).await {
    if let Message::Playback(PM::AdjacentSettled {
      direction: AdjacentDirection::Next,
      id,
      ..
    }) = &msg
    {
      next_id = Some(*id);
    }
    app.fire(msg);
  }
  if let Some(id) = next_id {
    let remote = app.s.playback.remote.token();
    let play = app.s.kernel.request_gate.begin_remote_play();
    let result = Ok(Some(media_ep(EP_S1E2, "Ep 2", 2)));
    let adj = PM::AdjacentSettled {
      remote,
      play,
      id,
      direction: AdjacentDirection::Next,
      result,
      detail: None,
    };
    app.pb(adj);
  }
  assert!(!app.s.playback.artwork.is_empty());

  // 1. Close main window with active tray -> Background Residency.
  app.cfg(SM::Open);
  assert!(app.s.shell.settings_open);
  for msg in collect(app.go(Message::Window(WM::CloseRequested(win_id)))).await {
    if let Message::Playback(PM::ControllerSettled { id, .. }) = msg {
      app.settle_ok(id, EP_S1E1, "Ep 1", 40.0, 70.0, true);
    }
  }
  assert!(app.s.shell.window_id.is_none() && !app.s.shell.images_visible);
  assert!(!app.s.shell.settings_open && !app.s.shell.quit_requested);
  assert!(app.s.playback.artwork.is_empty() && !app.s.playback.artwork_enabled);
  assert!(app.s.full.is_some() && app.dest() == &D::Search("orbit".into()));

  // Pause & hold presentation to verify deferred tray Play/Next/Pause handling.
  let (pid, _) = app.run_intent(PI::SetPaused(true)).await;
  app.settle_ok(pid, EP_S1E1, "Ep 1", 40.0, 70.0, true);
  app
    .s
    .playback
    .presentation_hold
    .store(true, Ordering::Release);
  assert!(app.paused());

  app.win(WM::ShowForPlayback);
  assert!(app.s.shell.pending_window_id.is_none() && app.s.shell.window_id.is_none());

  let start_remote = playback::start_remote_session(&mut app.s.playback, &mut app.s.kernel);

  // 2. Deferred tray PlayPause cancelled by explicit Pause; deferred Next times out cleanly.
  app.fire(Message::Tray(TrayAction::PlayPause));
  assert!(playback::play_pending(&app.s.playback));
  let (pid2, _) = app.run_intent(PI::SetPaused(true)).await;
  app.settle_ok(pid2, EP_S1E1, "Ep 1", 40.0, 70.0, true);
  assert!(!playback::play_pending(&app.s.playback));

  let deferred = collect(app.go(Message::Tray(TrayAction::Next))).await;
  assert!(playback::play_pending(&app.s.playback));
  for m in deferred {
    if matches!(m, Message::Window(WM::ShowForPlayback)) {
      app.fire(m);
    }
  }
  let timed_out = app
    .s
    .shell
    .pending_window_id
    .expect("deferred play requested window");
  app.win(WM::OpenTimedOut(timed_out));
  assert!(!playback::play_pending(&app.s.playback) && app.s.shell.pending_window_id.is_none());
  assert!(app
    .s
    .kernel
    .diagnostics
    .rows()
    .any(|r| r.category == DiagnosticCategory::Player));

  // 3. Tray Show restores Full window & artwork WITHOUT auto-resuming paused playback.
  for msg in collect(app.go(Message::Tray(TrayAction::Show))).await {
    app.fire(msg);
  }
  let restored = app
    .s
    .shell
    .pending_window_id
    .expect("Tray Show opens fresh window");
  app.win(WM::ShowRequested(Some(restored)));
  assert_eq!(app.s.shell.window_id, Some(restored));
  assert!(app.s.shell.images_visible && app.s.playback.artwork_enabled && app.paused());
  assert_eq!(app.dest(), &D::Search("orbit".into()));
  app.win(WM::Resized(restored, full_size));

  // 4. Full <-> Control-Only <-> TV mode switching preserving playback & stashed geometry.
  let session_before = app.s.kernel.request_gate.current_session();
  app.cfg(SM::AppModeSelected(AppMode::ControlOnly));
  assert!(app.s.app_mode() == AppMode::ControlOnly && app.s.full.is_none());
  assert!(app.s.playback.view.lifecycle.playback_active);
  assert!(app.dest() == &D::NowPlaying && app.s.shell.full_window_size == Some(full_size));

  app.fire(Message::Home(HM::Navigate(D::Home)));
  app.fire(Message::OpenDetail(Box::new(ep(EP_S1E2, "Ep 2", 1, 2))));
  assert_eq!(app.dest(), &D::NowPlaying);

  app.fire(Message::TvLaunch);
  assert!(app.s.tv_mode() && app.s.app_mode() == AppMode::Full && app.s.full.is_some());
  assert_eq!(app.dest(), &D::NowPlaying);
  let snap_cfg = app.s.kernel.settings.snapshot();
  assert!(snap_cfg.app_mode() == AppMode::ControlOnly && snap_cfg.ui_mode() == UiMode::Desktop);
  assert_eq!(app.s.kernel.request_gate.current_session(), session_before);

  app.fire(Message::UiModeSelected(UiMode::Desktop));
  assert!(!app.s.tv_mode() && app.s.app_mode() == AppMode::ControlOnly);
  assert_eq!(app.s.shell.full_window_size, Some(full_size));

  app.cfg(SM::AppModeSelected(AppMode::Full));
  assert!(app.s.app_mode() == AppMode::Full && app.s.full.is_some());
  assert!(app.s.shell.full_window_size.is_none() && app.dest() == &D::Home);

  app.browse(BM::SearchInputChanged("kept draft".into()));
  app.fire(Message::UiModeSelected(UiMode::Tv));
  assert!(app.s.tv_mode() && app.full().browse.search_input == "kept draft");
  assert_eq!(app.disk_cfg().snapshot().ui_mode(), UiMode::Tv);
  app.fire(Message::UiModeSelected(UiMode::Desktop));
  assert!(!app.s.tv_mode());

  // 5. Orderly Quit waits for playback shutdown + remote teardown; foreign close never quits.
  assert!(!app.s.playback.remote.view().quiescent);
  app.win(WM::CloseRequested(iced::window::Id::unique()));
  assert!(!app.s.shell.quit_requested);

  let quit_out = collect(app.go(Message::Tray(TrayAction::Quit))).await;
  assert!(app.s.shell.quit_requested && !playback::quit_may_exit(&app.s.playback, true));
  for msg in quit_out {
    match msg {
      Message::Playback(PM::ControllerSettled { id, .. }) => {
        let sd = PlaybackShutdownOutcome {
          cleanup: Ok(()),
          warnings: vec![],
        };
        drop(app.settle(id, CS::Shutdown(sd), None));
      }
      Message::Remote(r) => app.fire(Message::Remote(r)),
      _ => {}
    }
  }
  app.pump(start_remote, &mut |_| FR::Failure).await;
  assert!(app.s.playback.view.quit_may_proceed && app.s.playback.remote.view().quiescent);
  assert!(playback::quit_may_exit(
    &app.s.playback,
    app.s.shell.quit_requested
  ));

  // Closing the main window WITHOUT a tray immediately starts orderly quit.
  let mut no_tray = App::new("no-tray-quit", false);
  let live = no_tray.s.shell.window_id.expect("live window");
  no_tray.win(WM::CloseRequested(live));
  assert!(no_tray.s.shell.quit_requested && no_tray.s.playback.view.quit_may_proceed);
}

#[tokio::test]
async fn journey_home_latest_season_opens_parent_series_detail() {
  let mut app = App::connected("latest-season", false);
  let scope = personal_lists::active_scope(&app.s.kernel).expect("active scope");
  app.load_wl().await;

  let mut reply = |req: &FixtureRequest| {
    let t = req.target();
    if t.starts_with("/UserItems/Resume")
      || t.contains("/Items/Resume")
      || t.starts_with("/Shows/NextUp")
      || t.contains("/Similar")
    {
      FR::Json(r#"{"Items":[],"TotalRecordCount":0}"#.into())
    } else if t.starts_with("/UserViews") {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{SHOWS_LIB}","Name":"Shows","Type":"CollectionFolder","CollectionType":"tvshows","RecursiveItemCount":12}}],"TotalRecordCount":1}}"#
      ))
    } else if t.contains("/Items/Latest") {
      FR::Json(format!(
        r#"[
          {{"Id":"{SEASON_2_ID}","Name":"Season 2","Type":"Season","IndexNumber":2,"ProductionYear":2024,"SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ImageTags":{{"Primary":"s2-poster"}},"SeriesPrimaryImageTag":"show-poster","UserData":{{"Key":"k","UnplayedItemCount":10,"IsFavorite":false,"Played":false}}}},
          {{"Id":"00000000000000000000000000000999","Name":"Ignored BoxSet","Type":"BoxSet"}}
        ]"#
      ))
    } else if t.starts_with(&format!("/Shows/{SHOW_ID}/Seasons")) {
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{SEASON_1_ID}","Name":"Season 1","Type":"Season","IndexNumber":1}},{{"Id":"{SEASON_2_ID}","Name":"Season 2","Type":"Season","IndexNumber":2}}],"TotalRecordCount":2}}"#
      ))
    } else if t.starts_with(&format!("/Shows/{SHOW_ID}/Episodes")) {
      let snum = if qparam(t, "seasonId") == Some(SEASON_1_ID) {
        1
      } else {
        2
      };
      FR::Json(format!(
        r#"{{"Items":[{{"Id":"{EP_S2E1}","Name":"S{snum} Ep 1","Type":"Episode","SeriesId":"{SHOW_ID}","SeriesName":"Orbit","ParentIndexNumber":{snum},"IndexNumber":1}}],"TotalRecordCount":1,"StartIndex":0}}"#
      ))
    } else if t.contains(SEASON_2_ID) && !t.contains("Items?") && !t.contains("Shows/") {
      FR::Json(format!(
        r#"{{"Id":"{SEASON_2_ID}","Name":"Season 2","Type":"Season","IndexNumber":2,"SeriesId":"{SHOW_ID}","SeriesName":"Orbit"}}"#
      ))
    } else if t.contains(SHOW_ID) && !t.contains("Items?") && !t.contains("Shows/") {
      FR::Json(format!(
        r#"{{"Id":"{SHOW_ID}","Name":"Orbit","Type":"Series","ProductionYear":2024,"UserData":{{"Key":"k","IsFavorite":false,"Played":false}}}}"#
      ))
    } else {
      empty_home_reply(req)
    }
  };

  // 1. Video Home loads Latest row with a Jellyfin Season entry normalized to its parent Series.
  app
    .p_msg(Message::Shell(Sh::RefreshCurrent), &mut reply)
    .await;
  let latest_items = match &app.full().home.data.rows()[2].items {
    LS::Ready(items) => items.clone(),
    _ => panic!("expected ready latest shows row"),
  };
  assert_eq!(latest_items.len(), 1);
  assert_eq!(latest_items[0].id, SHOW_ID);
  assert_eq!(latest_items[0].name, "Orbit");
  assert_eq!(latest_items[0].item_type, "Series");
  assert_eq!(latest_items[0].season_number, Some(2));
  assert_eq!(latest_items[0].unplayed_item_count, Some(10));

  // 2. Opening that Latest card loads the parent Series detail and preselects Season 2.
  app
    .p_msg(
      Message::OpenDetail(Box::new(latest_items[0].clone())),
      &mut reply,
    )
    .await;
  assert_eq!(app.dest(), &D::Detail(SHOW_ID.into()));
  assert!(matches!(
    &app.full().detail.data.content,
    LS::Ready(DetailContent::Show(show)) if show.id == SHOW_ID
  ));
  assert_eq!(
    app.full().detail.data.selected_season_id.as_deref(),
    Some(SEASON_2_ID)
  );

  // Adding the opened series to Watchlist persists a whole-series record without a season number.
  app
    .p_msg(Message::ItemActions(IA::DetailWatchlist), &mut reply)
    .await;
  let saved = app.wl_store().records_for(&scope);
  assert_eq!(saved.len(), 1);
  assert_eq!(saved[0].item_id(), SHOW_ID);
  assert_eq!(saved[0].item_type(), "Series");
  assert_eq!(saved[0].season_number(), None);

  // 3. Defense-in-depth: even a raw Season VideoLibraryItem routes to the parent Series detail.
  let mut raw_season = test_video_item(SEASON_2_ID, "Season 2", "Season");
  raw_season.series_id = Some(SHOW_ID.into());
  raw_season.series_name = Some("Orbit".into());
  raw_season.episode_number = Some(2);
  app
    .p_msg(Message::OpenDetail(Box::new(raw_season)), &mut reply)
    .await;
  assert_eq!(app.dest(), &D::Detail(SHOW_ID.into()));
  assert!(matches!(
    &app.full().detail.data.content,
    LS::Ready(DetailContent::Show(show)) if show.id == SHOW_ID
  ));
  assert_eq!(
    app.full().detail.data.selected_season_id.as_deref(),
    Some(SEASON_2_ID)
  );
}
