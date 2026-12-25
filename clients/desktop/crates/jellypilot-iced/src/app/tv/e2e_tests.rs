//! End-to-end 10-foot TV remote session suite driving real `State` and
//! `crate::app::update::update` across living-room journeys.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::futures::StreamExt;
use iced::{Size, Task};
use jellypilot_auth::{login::ConnectionPhase, SensitiveSavedSession};
use jellypilot_core::browse_model::{BrowsePreferences, BrowseSource};
use jellypilot_core::config::{LocalPreference, PlaybackBackend, SettingsStore, UiMode};
use jellypilot_core::detail::{append_season_page, DetailContent};
use jellypilot_core::intro_skipper::IntroSkipMode;
use jellypilot_core::rendering::RenderBackend;
use jellypilot_core::tv_navigation::Input;
use jellypilot_core::tv_player::{Control, Panel};
use jellypilot_core::viewing_queue::{QueueMove, QueuePlacement};
use jellypilot_core::watchlist::{WatchlistRecord, WatchlistStore};
use jellypilot_core::LoadState;
use jellypilot_media_server::{
  IntroSkipKind, IntroSkipRange, MediaServerProvider, SavedSession, VideoItemDetail,
  VideoLibraryFilters, VideoLibraryItem, VideoLibraryKind, VideoLibraryPlayedFilter,
  VideoLibraryQuality, VideoLibraryShortcut, VideoLibrarySort, VideoLibrarySortDirection,
  VideoSeason, VideoSeasonEpisodesPage, VideoShowDetail,
};
use jellypilot_mpv::playback::tools::{
  AbLoopView, PlaybackFileToken, PlaybackToolAction, SecondarySubtitleView, SubtitleRole, ToolState,
};
use jellypilot_mpv::playback::{NowPlayingItem, PlaybackStartPosition, TrackInfo};
use jellypilot_mpv::playback_session::{
  NowPlayingView, PlaybackEvent, PlaybackInput, PlaybackIntent, TracksView,
};
use jellypilot_sdk::{browse::BrowsePresentation, saved_browse::SavedBrowseDraft};

use crate::app::accounts::{self, ConfirmationKind, Message as AccMsg};
use crate::app::message::{DetailMessage, Message as AppMsg, PlaybackMessage};
use crate::app::personal_lists::{self, Route as ListRoute};
use crate::app::playback;
use crate::app::state::{Destination, FullUi, State};
use crate::app::test_support::{
  activate_sdk_fixture, drain_state_task, open_saved_fixture, BrowseFixture, FixtureReply,
  FixtureRequest,
};
use crate::app::{item_actions, saved_browse as shared_saved_browse};

use super::player::Message as PlayMsg;
use super::search::Message as SearchMsg;
use super::settings::Message as SetMsg;
use super::{
  account, detail, filters, lists, navigation, player, saved_browse, search, settings, text_entry,
  Focus, Message as TvMsg,
};

const LIB_ID: &str = "00000000000000000000000000000001";

fn temp_path(label: &str, ext: &str) -> std::path::PathBuf {
  let ns = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap()
    .as_nanos();
  std::env::temp_dir().join(format!(
    "jp-tv-e2e-{label}-{}-{ns}.{ext}",
    std::process::id()
  ))
}

fn tv_state(label: &str) -> State {
  let mut s = crate::app::update::tests::test_state();
  s.full = Some(FullUi::default());
  s.shell.ui_mode = UiMode::Tv;
  s.shell.window_id = Some(iced::window::Id::unique());
  s.shell.window_size = Size::new(1920.0, 1080.0);
  s.shell.images_visible = true;
  s.kernel.connection = ConnectionPhase::Connected;
  s.kernel.settings = SettingsStore::for_test(temp_path(label, "json"));
  let ev = PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true)));
  s.playback.session.handle(ev, Instant::now());
  s.playback.view = s.playback.session.view();
  s
}

fn video_item(id: &str, kind: &str) -> VideoLibraryItem {
  VideoLibraryItem {
    id: id.into(),
    name: format!("Title {id}"),
    item_type: kind.into(),
    production_year: Some(2026),
    premiere_date: None,
    runtime_seconds: Some(1_800.0),
    community_rating: None,
    episode_count: None,
    last_played_date: None,
    played: false,
    favorite: false,
    artwork_image_id: None,
    backdrop_image_id: None,
    logo_image_id: None,
    series_poster_image_id: None,
    episode_thumb_image_id: None,
    series_thumb_image_id: None,
    series_backdrop_image_id: None,
    season_poster_image_id: None,
    season_number: None,
    episode_number: None,
    index_number_end: None,
    series_id: None,
    series_name: None,
    end_year: None,
    series_continuing: false,
    unplayed_item_count: None,
    resume_position_seconds: None,
    played_percentage: None,
    overview: None,
  }
}

fn send(s: &mut State, msg: AppMsg) -> Task<AppMsg> {
  crate::app::update::update(s, msg)
}
fn remote(s: &mut State, input: Input) -> Task<AppMsg> {
  send(s, AppMsg::Tv(TvMsg::Input(input)))
}
fn press(s: &mut State, inputs: &[Input]) {
  for &i in inputs {
    drop(remote(s, i));
  }
}
fn play_cmd(s: &mut State, m: PlayMsg) -> Task<AppMsg> {
  send(s, AppMsg::Tv(TvMsg::Player(m)))
}
fn set_cmd(s: &mut State, m: SetMsg) -> Task<AppMsg> {
  send(s, AppMsg::Tv(TvMsg::Settings(m)))
}

fn mpv_opt(s: &State, name: &str) -> Option<String> {
  s.kernel
    .settings
    .snapshot()
    .mpv_args()
    .iter()
    .rev()
    .find_map(|a| {
      a.trim_start_matches('-')
        .split_once('=')
        .and_then(|(k, v)| (k == name).then(|| v.to_owned()))
    })
}

async fn outputs(task: Task<AppMsg>) -> Vec<AppMsg> {
  let Some(mut st) = iced_runtime::task::into_stream(task) else {
    return Vec::new();
  };
  let mut out = Vec::new();
  while let Some(a) = st.next().await {
    if let iced_runtime::Action::Output(m) = a {
      out.push(m);
    }
  }
  out
}

async fn settle_item_actions(s: &mut State, task: Task<AppMsg>) {
  for m in outputs(task).await {
    if let AppMsg::ItemActions(a) = m {
      let msg = match a {
        item_actions::Message::Settled { .. } => item_actions::Message::SettledFocused {
          completion: Box::new(a),
          focus: None,
        },
        other => other,
      };
      drop(send(s, AppMsg::ItemActions(msg)));
    }
  }
}

fn filter_reply(req: &FixtureRequest) -> FixtureReply {
  let t = req.target();
  if t.contains("Fields=Genres") || t.contains("ProductionLocations") {
    let body = concat!(
      r#"{"Items":[{"Id":"00000000000000000000000000000010","Name":"Drama","Type":"Movie","ProductionLocations":["Canada"],"Genres":["Drama"],"MediaStreams":[{"Type":"Video","Width":3840,"Height":2160}]},"#,
      r#"{"Id":"00000000000000000000000000000011","Name":"Comedy","Type":"Movie","ProductionLocations":["Japan"],"Genres":["Comedy"],"MediaStreams":[{"Type":"Video","Width":1920,"Height":1080}]}],"TotalRecordCount":2,"StartIndex":0}"#,
    );
    FixtureReply::Json(body.into())
  } else {
    FixtureReply::Page {
      total: 40,
      artwork: false,
    }
  }
}

fn mk_track(id: i64, tt: &str, codec: Option<&str>, role: Option<SubtitleRole>) -> TrackInfo {
  TrackInfo {
    id,
    track_type: tt.into(),
    title: Some(format!("{tt}-{id}")),
    language: None,
    selected: role.is_some() || (tt == "audio" && id == 1),
    provider_index: None,
    codec: codec.map(str::to_owned),
    subtitle_role: role,
  }
}

/// Journey 1: TV Home rail/shelf navigation, 650 ms long-press context menu,
/// Detail return with reordered shelf relocation, and Search OSK/IME.
#[tokio::test]
async fn journey_home_rail_long_press_and_search_osk() {
  let mut s = tv_state("home-search");
  let (first, second) = (video_item("first", "Movie"), video_item("second", "Movie"));
  s.full.as_mut().unwrap().home.data.rows[0].items =
    LoadState::Ready(vec![first.clone(), second.clone()]);
  drop(super::reconcile(&mut s));

  s.tv.focus = Focus::Shelf { row: 0, item: 0 };
  drop(remote(&mut s, Input::Right));
  assert_eq!(s.tv.focus, Focus::Shelf { row: 0, item: 1 });
  let shelf_id = navigation::shelf_id(0);
  drop(send(
    &mut s,
    AppMsg::Tv(TvMsg::HorizontalScrolled(shelf_id.clone(), 344.0)),
  ));

  // Short Confirm opens Detail; stale ConfirmHeld cannot open menu.
  drop(super::update(&mut s, TvMsg::ConfirmPressed));
  let tok = s.tv.press.as_ref().unwrap().token;
  let rel = outputs(super::update(&mut s, TvMsg::ConfirmReleased)).await;
  assert!(rel
    .iter()
    .any(|m| matches!(m, AppMsg::OpenDetail(i) if i.id == "second")));
  drop(super::update(&mut s, TvMsg::ConfirmHeld(tok)));
  assert!(!lists::menu_open(&s));

  // Detail return relocates reordered Home item by identity and keeps horizontal offset.
  s.shell.destination = Destination::Detail("second".into());
  drop(super::reconcile(&mut s));
  s.full.as_mut().unwrap().home.data.rows[0].items = LoadState::Ready(vec![second, first]);
  s.shell.destination = Destination::Home;
  drop(super::reconcile(&mut s));
  assert_eq!(
    (s.tv.focus, &s.tv.horizontal[..]),
    (Focus::Shelf { row: 0, item: 0 }, &[(shelf_id, 344.0)][..])
  );

  // 650 ms hold opens context menu without leaving Home; moving focus retires pending hold.
  drop(super::update(&mut s, TvMsg::ConfirmPressed));
  let hold = s.tv.press.as_ref().unwrap().token;
  drop(super::update(&mut s, TvMsg::ConfirmHeld(hold)));
  assert!(lists::menu_open(&s) && s.shell.destination == Destination::Home);
  assert!(outputs(super::update(&mut s, TvMsg::ConfirmReleased))
    .await
    .is_empty());
  drop(remote(&mut s, Input::Back));
  drop(super::update(&mut s, TvMsg::ConfirmPressed));
  let moved = s.tv.press.as_ref().unwrap().token;
  drop(remote(&mut s, Input::Right));
  drop(super::update(&mut s, TvMsg::ConfirmHeld(moved)));
  assert!(!lists::menu_open(&s) && s.tv.focus == Focus::Shelf { row: 0, item: 1 });

  // Search OSK/IME: blank submit stays open, Back restores shelf focus, unicode backspace
  // deletes one codepoint, native Back exits IME first, and Home Back enters rail.
  let sm = |s: &mut State, m| drop(send(s, AppMsg::Tv(TvMsg::Search(m))));
  drop(search::open(&mut s));
  sm(
    &mut s,
    SearchMsg::Entry(text_entry::Message::Changed("  ".into())),
  );
  sm(&mut s, SearchMsg::Submit);
  assert!(s.tv.search.open && s.shell.destination == Destination::Home);
  drop(remote(&mut s, Input::Back));
  assert!(!s.tv.search.open && s.tv.focus == Focus::Shelf { row: 0, item: 1 });

  drop(search::open(&mut s));
  sm(
    &mut s,
    SearchMsg::Entry(text_entry::Message::Changed("用户名".into())),
  );
  sm(&mut s, SearchMsg::Entry(text_entry::Message::Key(4, 3)));
  sm(&mut s, SearchMsg::Entry(text_entry::Message::Native));
  drop(remote(&mut s, Input::Back));
  assert!(s.tv.search.open);
  sm(&mut s, SearchMsg::Submit);
  assert!(!s.tv.search.open && s.shell.destination == Destination::Search("用户".into()));

  s.shell.destination = Destination::Home;
  drop(super::reconcile(&mut s));
  drop(remote(&mut s, Input::Back));
  assert!(matches!(s.tv.focus, Focus::Rail(_)));
}

/// Journey 2: TV Library grid scroll memory, Advanced Filter draft/cancel/reset/apply,
/// and Saved Filters retained across Detail navigation & TV <-> Desktop mode switches.
#[tokio::test]
async fn journey_library_filters_and_saved_filters() {
  let mut s = tv_state("library-filters");
  let mut fixture = BrowseFixture::new();
  activate_sdk_fixture(&mut s.kernel, &fixture);
  let sc = VideoLibraryShortcut {
    id: LIB_ID.into(),
    name: "Movies".into(),
    collection_type: "movies".into(),
    item_count: None,
    artwork_image_id: None,
  };
  s.full.as_mut().unwrap().home.data.shortcuts = LoadState::Ready(vec![sc.clone()]);
  let lib_dest = Destination::Library {
    library_id: LIB_ID.into(),
    collection_type: "movies".into(),
  };
  s.shell.destination = lib_dest.clone();
  let cur = s.kernel.request_gate.current_session();
  let browse = &mut s.full.as_mut().unwrap().browse;
  browse.presentation = BrowsePresentation::Tv;
  let start = crate::app::browse::start(
    browse,
    &mut s.kernel,
    Some(BrowseSource::Library {
      session: cur,
      shortcut: sc,
    }),
  );
  drain_state_task(&mut s, &mut fixture, start, &mut filter_reply).await;
  drop(super::reconcile(&mut s));

  // Detail return keeps grid focus & scroll; sort reset fences stale scroll deliveries.
  s.tv.focus = Focus::Grid(12);
  s.tv.offset = 400.0;
  s.shell.destination = Destination::Detail("detail".into());
  drop(super::reconcile(&mut s));
  s.shell.destination = lib_dest.clone();
  drop(super::reconcile(&mut s));
  assert_eq!((s.tv.focus, s.tv.offset), (Focus::Grid(12), 400.0));

  let old = super::browse_currency(&s);
  let sess = s.full.as_ref().unwrap().browse.session.clone().unwrap();
  let mut p = sess.snapshot().unwrap().preferences;
  p.sort = VideoLibrarySort::RecentlyAdded;
  sess.set_preferences(p).unwrap();
  drop(crate::app::browse::sync_snapshot(
    &mut s.full.as_mut().unwrap().browse,
    &mut s.kernel,
  ));
  drop(super::reconcile(&mut s));
  drop(send(
    &mut s,
    AppMsg::Tv(TvMsg::Scrolled {
      offset: 8_000.0,
      browse: old,
    }),
  ));
  assert_eq!(s.tv.offset, 0.0);

  // Advanced Filters: draft + Back discards; reopen + select + reset dimension + Apply commits.
  s.tv.focus = Focus::Header(2);
  s.tv.offset = 280.0;
  let open = filters::open(&mut s);
  drain_state_task(&mut s, &mut fixture, open, &mut filter_reply).await;
  press(&mut s, &[Input::Right, Input::Right, Input::Confirm]);
  assert_eq!(
    s.full.as_ref().unwrap().browse.preferences().filters,
    VideoLibraryFilters::default()
  );
  drop(remote(&mut s, Input::Back));
  assert!(!filters::is_open(&s) && s.tv.offset == 280.0);

  let reopen = filters::open(&mut s);
  drain_state_task(&mut s, &mut fixture, reopen, &mut filter_reply).await;
  press(
    &mut s,
    &[
      Input::Right,
      Input::Right,
      Input::Confirm,
      Input::Down,
      Input::Right,
      Input::Confirm,
      Input::Left,
      Input::Confirm,
      Input::Down,
      Input::Right,
      Input::Confirm,
      Input::Down,
    ],
  );
  let apply = remote(&mut s, Input::Confirm);
  drain_state_task(&mut s, &mut fixture, apply, &mut filter_reply).await;
  let f = s.full.as_ref().unwrap().browse.preferences().filters;
  assert_eq!(
    (f.quality, f.country.as_deref(), f.genre.as_deref()),
    (Some(VideoLibraryQuality::Uhd), None, Some("Comedy"))
  );
  assert_eq!(filters::active_count(&f), 2);

  // Saved Filter apply, naming overlay nested Back, and retained conditions across Detail & mode switch.
  let saved_prefs = BrowsePreferences {
    sort: VideoLibrarySort::ReleaseDate,
    sort_direction: VideoLibrarySortDirection::Descending,
    played_filter: VideoLibraryPlayedFilter::Played,
    favorites_only: true,
    filters: VideoLibraryFilters {
      quality: Some(VideoLibraryQuality::Uhd),
      country: Some("Retained Country".into()),
      genre: Some("Retained Genre".into()),
    },
  };
  let draft = SavedBrowseDraft {
    name: "Cinema 4K".into(),
    library_id: LIB_ID.into(),
    library_name: "Movies".into(),
    collection_type: VideoLibraryKind::Movies,
    preferences: saved_prefs.clone(),
  };
  let saved = open_saved_fixture(&mut s.kernel, &mut fixture, draft).await;
  drop(crate::app::shell::apply_saved_browse(&mut s, saved));
  drop(super::reconcile(&mut s));
  drop(saved_browse::save_current(&mut s));
  drop(super::reconcile(&mut s));
  press(&mut s, &[Input::Confirm, Input::Back]);
  assert!(saved_browse::overlay_open(&s) && s.saved_browse.editor.is_some());
  drop(remote(&mut s, Input::Back));
  assert!(!saved_browse::overlay_open(&s));

  let cur_p = shared_saved_browse::current_preferences(&s).unwrap();
  assert_eq!(shared_saved_browse::conditions(&s, &cur_p).len(), 7);
  s.shell.destination = Destination::Detail("detail-1".into());
  drop(super::reconcile(&mut s));
  s.shell.destination = lib_dest;
  drop(super::reconcile(&mut s));
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(
    shared_saved_browse::current_preferences(&s).unwrap(),
    saved_prefs
  );
}

/// Journey 3a: TV Series & Episode Detail, season switch, pagination focus
/// transfer, and parent series navigation.
#[tokio::test]
async fn journey_detail_season_paging_and_parent_series() {
  let fixture = BrowseFixture::new();
  let mut s = tv_state("detail");
  s.kernel.client = Some(fixture.client());
  let mk_page = |start: i32, end: i32, total: i32| VideoSeasonEpisodesPage {
    series_id: "show".into(),
    season_id: Some("season-2".into()),
    season_number: Some(2),
    start_index: start,
    limit: 30,
    total_record_count: total,
    next_start_index: end,
    has_more: end < total,
    episodes: (start..end)
      .map(|i| video_item(&format!("ep-{i}"), "Episode"))
      .collect(),
  };
  s.shell.destination = Destination::Detail("show".into());
  let seasons = (1..=2)
    .map(|n| VideoSeason {
      id: format!("season-{n}"),
      name: format!("Season {n}"),
      season_number: Some(n),
      played: false,
      favorite: false,
      artwork_image_id: None,
    })
    .collect();
  {
    let d = &mut s.full.as_mut().unwrap().detail.data;
    d.content = LoadState::Ready(DetailContent::Show(Box::new(VideoShowDetail {
      id: "show".into(),
      name: "Show".into(),
      overview: Some("Synopsis.".into()),
      production_year: Some(2026),
      genres: vec![],
      played: false,
      favorite: false,
      can_play: true,
      artwork_image_id: None,
      backdrop_image_id: None,
      logo_image_id: None,
      next_episode: None,
      seasons,
      metadata: Default::default(),
      original_language: None,
    })));
    d.selected_season_id = Some("season-2".into());
    d.season_episodes = LoadState::Ready(mk_page(0, 30, 35));
  }
  drop(super::reconcile(&mut s));

  let sw = outputs(navigation::activate(&mut s, Focus::Season(0))).await;
  assert!(sw
    .iter()
    .any(|m| matches!(m, AppMsg::Detail(DetailMessage::SeasonSelected(id)) if id == "season-1")));
  s.tv.focus = Focus::Episode(29);
  drop(remote(&mut s, Input::Right));
  assert_eq!(s.tv.focus, Focus::DetailEpisodesMore);
  s.full.as_mut().unwrap().detail.data.season_append = LoadState::Loading;
  assert!(
    outputs(navigation::activate(&mut s, Focus::DetailEpisodesMore))
      .await
      .is_empty()
  );
  {
    let d = &mut s.full.as_mut().unwrap().detail.data;
    let LoadState::Ready(loaded) = &mut d.season_episodes else {
      panic!("page");
    };
    assert!(append_season_page(loaded, mk_page(30, 35, 35)));
    d.season_append = LoadState::Idle;
  }
  drop(super::reconcile(&mut s));
  assert_eq!(s.tv.focus, Focus::Episode(30));

  s.shell.destination = Destination::Detail("ep-self".into());
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(VideoItemDetail {
      id: "ep-self".into(),
      name: "Ep 3".into(),
      item_type: "Episode".into(),
      overview: None,
      original_language: None,
      production_year: None,
      runtime_seconds: Some(4_080.0),
      series_id: Some("show".into()),
      series_name: Some("Show".into()),
      season_number: Some(2),
      episode_number: Some(3),
      genres: vec![],
      played: false,
      favorite: false,
      played_percentage: None,
      resume_position_seconds: Some(1_860.0),
      can_resume: true,
      can_play: true,
      artwork_image_id: None,
      backdrop_image_id: None,
      logo_image_id: None,
      series_poster_image_id: None,
      media_info: None,
      metadata: Default::default(),
    })));
  drop(super::reconcile(&mut s));
  assert!(detail::play_label(&s).contains("S02E03"));
  let play = outputs(navigation::activate(&mut s, Focus::DetailPlay)).await;
  assert!(play.iter().any(|m| matches!(m, AppMsg::Playback(PlaybackMessage::Intent(i)) if matches!(**i, PlaybackIntent::Start { position: PlaybackStartPosition::Resume, .. }))));
  drop(send(&mut s, AppMsg::Detail(DetailMessage::OpenSeries)));
  assert_eq!(s.shell.destination, Destination::Detail("show".into()));
}

/// Journey 3b: Personal Lists Watchlist removal against real WatchlistStore,
/// Undo expiry pause while focused, and Undo restoration + focus recovery.
#[tokio::test]
async fn journey_personal_lists_removal_and_undo() {
  let fixture = BrowseFixture::new();
  let mut s = tv_state("lists-undo");
  s.kernel.client = Some(fixture.client());
  item_actions::sync_scope(&mut s.kernel);
  s.shell.destination = Destination::PersonalLists(ListRoute::Watchlist);
  let scope = personal_lists::active_scope(&s.kernel).expect("scope");
  let store_path = temp_path("watchlist", "json");
  let mut store = WatchlistStore::for_test(store_path.clone()).expect("store");
  for (i, id) in ["first", "middle", "last"].iter().enumerate() {
    store
      .add(
        WatchlistRecord::from_item(scope.clone(), &video_item(id, "Movie"), 3 - i as u64).unwrap(),
      )
      .unwrap();
  }
  let records = store.records_for(&scope);
  s.watchlist = personal_lists::Runtime::for_test(store);
  drop(super::reconcile(&mut s));
  {
    let pl = &mut s.full.as_mut().unwrap().personal_lists;
    drop(personal_lists::apply_watchlist_snapshot(
      pl,
      &mut s.kernel,
      &s.watchlist,
      &scope,
      0,
      records,
    ));
    pl.watchlist
      .entries
      .iter_mut()
      .for_each(|e| e.item = Some(video_item(&e.id, "Movie")));
    pl.watchlist.loading = false;
    pl.membership_loaded = true;
    pl.favorites.total = 3;
  }
  s.tv.focus = Focus::Lists(lists::Focus::Card(1));
  let ids = |s: &State| -> Vec<String> {
    s.full
      .as_ref()
      .unwrap()
      .personal_lists
      .watchlist
      .entries
      .iter()
      .map(|e| e.id.clone())
      .collect()
  };

  drop(lists::open_focused_menu(&mut s));
  let remove = remote(&mut s, Input::Confirm);
  settle_item_actions(&mut s, remove).await;
  assert!(!lists::menu_open(&s) && ids(&s) == ["first", "last"]);
  assert_eq!(
    (
      s.full.as_ref().unwrap().personal_lists.favorites.total,
      s.tv.focus
    ),
    (3, Focus::Lists(lists::Focus::Card(1)))
  );

  let notice = s.kernel.undo.queue.visible().next().expect("undo notice");
  assert!(lists::focus_feedback(&mut s));
  assert!(s
    .kernel
    .undo
    .queue
    .advance(Duration::from_secs(60))
    .is_empty());
  let undo_task = remote(&mut s, Input::Confirm);
  settle_item_actions(&mut s, undo_task).await;
  assert_eq!(ids(&s), ["first", "middle", "last"]);
  assert_eq!(s.tv.focus, Focus::Lists(lists::Focus::Card(1)));
  assert!(!s.kernel.undo.notices.contains_key(&notice));
  let _ = std::fs::remove_file(store_path);
}

/// Journey 4: TV Player controls reveal/idle hide, seek preview, Audio/Secondary
/// Subtitles, A-B Loop MarkA, session-only Intro Skip, and Viewing Queue.
#[tokio::test]
async fn journey_player_controls_tracks_queue_tools_and_session_intro() {
  let fixture = BrowseFixture::new();
  let mut s = tv_state("player");
  s.kernel.client = Some(fixture.client());
  s.shell.destination = Destination::NowPlaying;
  s.playback.view.lifecycle.playback_active = true;
  s.playback.view.now_playing = Some(NowPlayingView {
    item: NowPlayingItem {
      item_id: "episode-1".into(),
      title: "Pilot".into(),
      item_type: "Episode".into(),
      series_id: Some("series-1".into()),
      runtime_seconds: Some(600.0),
      start_position_seconds: 0.0,
      play_method: "DirectPlay".into(),
      original_language: None,
    },
    paused: false,
    position_seconds: 15.0,
    duration_seconds: Some(600.0),
    volume: 80.0,
    muted: false,
  });
  let r = IntroSkipRange {
    kind: IntroSkipKind::Introduction,
    start_seconds: 10.0,
    end_seconds: 90.0,
  };
  s.playback.view.intro_ranges = Arc::from([r]);
  let subs = vec![
    mk_track(1, "sub", Some("ass"), Some(SubtitleRole::Primary)),
    mk_track(2, "sub", Some("subrip"), Some(SubtitleRole::Secondary)),
    mk_track(3, "sub", Some("hdmv_pgs_subtitle"), None),
    mk_track(4, "sub", None, None),
    mk_track(5, "sub", Some("webvtt"), None),
  ];
  let mut tracks = vec![
    mk_track(1, "audio", None, None),
    mk_track(2, "audio", None, None),
  ];
  tracks.extend(subs.clone());
  s.playback.view.tracks = TracksView::Ready {
    tracks,
    audio: Some(1),
    subtitle: Some(1),
  };
  s.playback.view.tools.file = Some(PlaybackFileToken::default());
  s.playback.view.tools.tracks = subs;
  s.playback.view.tools.secondary = ToolState::Ready(SecondarySubtitleView {
    selected: Some(2),
    eligible: true,
  });
  s.playback.view.tools.ab_loop = ToolState::Ready(AbLoopView {
    a_seconds: None,
    b_seconds: None,
    enabled: false,
    editable: true,
  });
  drop(super::reconcile(&mut s));

  // Idle hide while playing -> first press reveals without pausing -> seek cancel stays paused.
  assert!(s.tv.player.remote.full());
  drop(play_cmd(
    &mut s,
    PlayMsg::Wake(Instant::now() + Duration::from_secs(30)),
  ));
  assert!(!s.tv.player.remote.full());
  drop(remote(&mut s, Input::Confirm));
  assert!(s.tv.player.remote.full() && !s.playback.view.now_playing.as_ref().unwrap().paused);
  s.playback.view.now_playing.as_mut().unwrap().paused = true;
  drop(super::reconcile(&mut s));
  press(&mut s, &[Input::Back, Input::Confirm]);
  drop(play_cmd(&mut s, PlayMsg::Seek));
  press(&mut s, &[Input::Right, Input::Back]);
  assert!(s.playback.view.now_playing.as_ref().unwrap().paused);
  if !s.tv.player.remote.full() {
    drop(remote(&mut s, Input::Confirm));
  }

  // Audio panel: prepended track preserves choice identity; busy close restores Control::Audio.
  drop(play_cmd(&mut s, PlayMsg::Activate(Control::Audio)));
  s.tv.player.remote.focus_choice(1);
  if let TracksView::Ready { tracks, .. } = &mut s.playback.view.tracks {
    tracks.insert(0, mk_track(3, "audio", None, None));
  }
  drop(super::reconcile(&mut s));
  assert_eq!(s.tv.player.remote.panel().unwrap().focused, 2);
  s.playback.view.busy = true;
  drop(play_cmd(&mut s, PlayMsg::Choice(3)));
  assert!(
    s.tv.player.remote.panel().is_none() && s.tv.player.remote.focused() == Some(Control::Audio)
  );
  s.playback.view.busy = false;

  // Secondary Subtitles excludes PGS/unknown/primary (6 rows: 0..=5); A-B Loop MarkA captures 15.0s.
  drop(play_cmd(&mut s, PlayMsg::Activate(Control::Subtitles)));
  drop(play_cmd(&mut s, PlayMsg::Choice(1)));
  assert_eq!(
    s.tv.player.remote.panel().unwrap().kind,
    Panel::SecondarySubtitles
  );
  press(&mut s, &[Input::Down; 10]);
  assert_eq!(s.tv.player.remote.panel().unwrap().focused, 5);
  press(&mut s, &[Input::Back, Input::Back]);

  drop(play_cmd(&mut s, PlayMsg::Activate(Control::Settings)));
  drop(play_cmd(&mut s, PlayMsg::Choice(6)));
  let marks = outputs(play_cmd(&mut s, PlayMsg::Choice(1))).await;
  assert!(marks.iter().any(|m| matches!(
    m, AppMsg::Tv(TvMsg::Player(PlayMsg::Dispatch { command, .. }))
      if matches!(command.as_ref(), AppMsg::Playback(PlaybackMessage::Tools(
        playback::tools::Message::Execute { action: PlaybackToolAction::MarkA(p), .. }
      )) if (*p - 15.0).abs() < f64::EPSILON)
  )));
  drop(remote(&mut s, Input::Back));

  // Session-only Intro Skip updates session without writing desktop series/global settings,
  // survives TV <-> Desktop mode switch, and fences stale generation.
  let saved_series = playback::series_intro_mode(&s.playback, &s.kernel).expect("series mode");
  let saved_global = s.kernel.settings.snapshot().intro_mode();
  let scope = personal_lists::active_scope(&s.kernel).expect("scope");
  for m in outputs(play_cmd(&mut s, PlayMsg::Choice(5))).await {
    if let AppMsg::Tv(TvMsg::Player(d @ PlayMsg::Dispatch { .. })) = m {
      drop(player::update(&mut s, d));
    }
  }
  assert_eq!(s.playback.session.intro_mode(), IntroSkipMode::Automatic);
  assert_eq!(
    s.kernel
      .settings
      .snapshot()
      .series_intro_mode("series-1", &scope),
    saved_series
  );
  assert_eq!(s.kernel.settings.snapshot().intro_mode(), saved_global);
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  let stale = PlayMsg::Dispatch {
    session: s.kernel.request_gate.current_session(),
    generation: s.playback.view.lifecycle.replacement_generation + 99,
    presentation: None,
    command: Box::new(AppMsg::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::SetIntroMode(IntroSkipMode::Off),
    )))),
  };
  drop(play_cmd(&mut s, stale));
  assert_eq!(s.playback.session.intro_mode(), IntroSkipMode::Automatic);

  // Viewing Queue: reorder keeps focus identity and Back closes cleanly.
  for id in ["one", "two", "three"] {
    let rev = s.playback.session.view().upcoming.revision;
    s.playback
      .session
      .queue_insert(
        rev,
        video_item(id, "Movie").into(),
        PlaybackStartPosition::Beginning,
        QueuePlacement::Last,
      )
      .unwrap();
  }
  s.playback.view = s.playback.session.view();
  drop(player::upcoming::open(&mut s));
  drop(super::reconcile(&mut s));
  drop(remote(&mut s, Input::Down));
  let moved = s.playback.view.upcoming.entries[1].id;
  s.playback
    .session
    .queue_move(s.playback.view.upcoming.revision, moved, QueueMove::Up)
    .unwrap();
  s.playback.view = s.playback.session.view();
  drop(super::reconcile(&mut s));
  assert_eq!(s.playback.view.upcoming.entries[0].id, moved);
  drop(remote(&mut s, Input::Back));
  assert!(!player::upcoming::is_open(&s));
}

/// Journey 5a: TV Settings decoder/renderer save & rollback on write failure
/// and stale-apply fencing on close.
#[tokio::test]
async fn journey_settings_decoder_renderer_rollback() {
  let mut s = tv_state("settings");
  s.full.as_mut().unwrap().home.data.rows[0].items =
    LoadState::Ready(vec![video_item("hero", "Movie")]);
  let dir = temp_path("settings-dir", "d");
  std::fs::create_dir_all(&dir).unwrap();
  let cfg = dir.join("config.json");
  s.kernel.settings = SettingsStore::for_test(cfg.clone());
  s.kernel
    .settings
    .set_mpv_option("hwdec", "auto-safe")
    .unwrap();
  let saved_bytes = std::fs::read(&cfg).unwrap();

  let dec = || SetMsg::Activate {
    row: 3,
    action: settings::Action::Choose(settings::Setting::Decoder),
  };
  s.tv.focus = Focus::Shelf { row: 0, item: 0 };
  drop(settings::open(&mut s));
  press(&mut s, &[Input::Left, Input::Right]);
  drop(set_cmd(&mut s, dec()));
  press(&mut s, &[Input::Down, Input::Back]);
  assert!(s.tv.settings.open && mpv_opt(&s, "hwdec").as_deref() == Some("auto-safe"));

  std::fs::remove_file(&cfg).unwrap();
  std::fs::create_dir(&cfg).unwrap();
  drop(set_cmd(&mut s, dec()));
  drop(remote(&mut s, Input::Down));
  let fail_t = remote(&mut s, Input::Confirm);
  for m in outputs(fail_t).await {
    if matches!(m, AppMsg::Tv(TvMsg::Settings(_))) {
      drop(send(&mut s, m));
    }
  }
  assert_eq!(mpv_opt(&s, "hwdec").as_deref(), Some("auto-safe"));
  std::fs::remove_dir(&cfg).unwrap();
  std::fs::write(&cfg, saved_bytes).unwrap();
  let retry_t = remote(&mut s, Input::Confirm);
  for m in outputs(retry_t).await {
    if matches!(m, AppMsg::Tv(TvMsg::Settings(_))) {
      drop(send(&mut s, m));
    }
  }
  assert_eq!(mpv_opt(&s, "hwdec").as_deref(), Some("no"));

  s.kernel
    .settings
    .set_playback_backend(PlaybackBackend::Embedded)
    .unwrap();
  s.kernel
    .settings
    .set_local_preference(LocalPreference::RenderBackend(RenderBackend::Auto))
    .unwrap();
  let before = s.kernel.settings.snapshot().clone();
  let bad = set_cmd(
    &mut s,
    SetMsg::Activate {
      row: 0,
      action: settings::Action::Change(settings::Change::Renderer(RenderBackend::Software)),
    },
  );
  for m in outputs(bad).await {
    if matches!(m, AppMsg::Tv(TvMsg::Settings(_))) {
      drop(send(&mut s, m));
    }
  }
  assert_eq!(s.kernel.settings.snapshot(), &before);

  let stale = outputs(set_cmd(
    &mut s,
    SetMsg::Activate {
      row: 0,
      action: settings::Action::Change(settings::Change::AutoNext(false)),
    },
  ))
  .await;
  press(&mut s, &[Input::Back, Input::Back]);
  drop(settings::open(&mut s));
  for m in stale {
    drop(send(&mut s, m));
  }
  assert!(s.kernel.settings.snapshot().auto_next_episode());
  settings::close(&mut s);
  assert_eq!(s.tv.focus, Focus::Shelf { row: 0, item: 0 });
  let _ = std::fs::remove_dir_all(dir);
}

/// Journey 5b: Account sign-out Back cancel safety and synchronous confirmation
/// fencing across profiles.
#[tokio::test]
async fn journey_account_sign_out_cancel_safety() {
  let mut s = tv_state("account");
  s.kernel.connection = ConnectionPhase::SignedOut;
  s.login.flow.profiles_loading = false;
  let mut keys = Vec::new();
  for user in ["alice", "bob"] {
    let sess = SavedSession {
      provider: MediaServerProvider::Jellyfin,
      server_url: "https://tv.example.test".into(),
      access_token: "saved-token".into(),
      user_id: user.into(),
      user_name: user.into(),
      server_name: None,
      device_id: None,
    };
    let (k, p) = s
      .kernel
      .auth_store
      .save_session(SensitiveSavedSession::from_saved_session(sess))
      .await
      .unwrap();
    s.kernel.profile_avatars.insert(
      k.clone(),
      iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]),
    );
    keys.push(k);
    s.login.flow.profiles = p;
  }

  drop(send(
    &mut s,
    AppMsg::Account(AccMsg::AskSignOut(keys[0].clone())),
  ));
  assert!(account::modal_open(&s));
  drop(send(&mut s, AppMsg::Account(AccMsg::ToggleDeleteWatchlist)));
  press(&mut s, &[Input::Right, Input::Back]);
  assert!(
    !account::modal_open(&s) && s.kernel.auth_store.load_profiles().await.unwrap().len() == 2
  );

  drop(send(
    &mut s,
    AppMsg::Account(AccMsg::AskSignOut(keys[0].clone())),
  ));
  drop(remote(&mut s, Input::Right));
  let task = remote(&mut s, Input::Confirm);
  assert!(!account::modal_open(&s));
  let mut done = None;
  let mut stream = iced_runtime::task::into_stream(task).expect("sign-out task");
  while let Some(a) = stream.next().await {
    if let iced_runtime::Action::Output(m) = a {
      if matches!(m, AppMsg::Account(AccMsg::SignOutFinished { .. })) {
        done = Some(m);
        break;
      }
      drop(send(&mut s, m));
    }
  }
  let done = done.expect("sign-out finished");
  drop(send(&mut s, done.clone()));
  drop(send(
    &mut s,
    AppMsg::Account(AccMsg::AskSignOut(keys[1].clone())),
  ));
  drop(send(&mut s, done));
  assert_eq!(
    accounts::view(&s).confirmation.unwrap().kind,
    ConfirmationKind::SignOut
  );
  assert_eq!(
    s.kernel.auth_store.load_profiles().await.unwrap()[0].key(),
    &keys[1]
  );
}

#[test]
fn tv_shortcuts_filter_out_boxsets_without_removing_them_from_desktop_home_data() {
  let mut s = tv_state("tv-boxsets-filter");
  let movies = VideoLibraryShortcut {
    id: "lib-movies".into(),
    name: "Movies".into(),
    collection_type: "movies".into(),
    item_count: Some(12),
    artwork_image_id: None,
  };
  let collections = VideoLibraryShortcut {
    id: "lib-boxsets".into(),
    name: "Collections".into(),
    collection_type: "boxsets".into(),
    item_count: Some(4),
    artwork_image_id: None,
  };
  let shows = VideoLibraryShortcut {
    id: "lib-shows".into(),
    name: "Shows".into(),
    collection_type: "tvshows".into(),
    item_count: Some(7),
    artwork_image_id: None,
  };
  s.full.as_mut().unwrap().home.data.shortcuts = LoadState::Ready(vec![movies, collections, shows]);

  // TV mode omits "boxsets" from its shortcuts and rail actions.
  let tv_shortcuts = navigation::shortcuts(&s);
  let ids: Vec<_> = tv_shortcuts.iter().map(|lib| lib.id.as_str()).collect();
  assert_eq!(ids, ["lib-movies", "lib-shows"]);
  let rail_libs: Vec<_> = navigation::rail_actions(&s)
    .into_iter()
    .filter(|action| matches!(action, navigation::RailAction::Library(_)))
    .collect();
  assert_eq!(rail_libs.len(), 2);

  // Desktop home shortcuts retain all three entries including "boxsets".
  let LoadState::Ready(desktop_shortcuts) = &s.full.as_ref().unwrap().home.data.shortcuts else {
    panic!("expected ready shortcuts");
  };
  assert_eq!(desktop_shortcuts.len(), 3);
  assert_eq!(desktop_shortcuts[1].collection_type, "boxsets");
}

#[test]
fn tv_blocks_boxsets_in_saved_filters_card_menu_presentation_switch_and_allows_overview_focus() {
  use jellypilot_core::saved_browse::{SavedBrowseFilter, SavedBrowseId};
  use jellypilot_core::watchlist::ProfileScope;
  use jellypilot_media_server::VideoItemDetail;

  let mut s = tv_state("tv-boxsets-guards");
  let scope = ProfileScope::new(
    jellypilot_media_server::MediaServerProvider::Jellyfin,
    "https://example.test",
    "u-1",
  )
  .unwrap();
  let movies_filter = SavedBrowseFilter {
    id: SavedBrowseId(1),
    name: "Movies Filter".into(),
    scope: scope.clone(),
    library_id: "lib-movies".into(),
    collection_type: VideoLibraryKind::Movies,
    library_name: "Movies".into(),
    preferences: Default::default(),
  };
  let boxsets_filter = SavedBrowseFilter {
    id: SavedBrowseId(2),
    name: "Collections Filter".into(),
    scope,
    library_id: "lib-boxsets".into(),
    collection_type: VideoLibraryKind::BoxSets,
    library_name: "Collections".into(),
    preferences: Default::default(),
  };
  s.saved_browse.loaded = true;
  s.saved_browse.records = vec![movies_filter.clone(), boxsets_filter.clone()];
  s.shell.destination = Destination::SavedBrowse;
  drop(super::reconcile(&mut s));

  // TV Saved Filters omits VideoLibraryKind::BoxSets while desktop store keeps both.
  assert_eq!(s.saved_browse.records.len(), 2);
  assert_eq!(saved_browse::tv_records(&s), vec![&movies_filter]);
  drop(saved_browse::activate(
    &mut s,
    saved_browse::Focus::Record(boxsets_filter.id, saved_browse::RecordAction::Apply),
  ));
  assert_eq!(s.shell.destination, Destination::SavedBrowse);
  assert!(s.saved_browse.pending.is_none());

  // TV card-action sheet refuses BoxSet items (both direct open_menu and OpenMenu input).
  let boxset_item = crate::app::test_support::test_video_item("boxset-1", "Space Saga", "BoxSet");
  drop(lists::open_menu(&mut s, boxset_item.clone()));
  assert!(!lists::menu_open(&s));
  s.shell.destination = Destination::Home;
  s.full.as_mut().unwrap().home.data.rows[0].items = LoadState::Ready(vec![boxset_item.clone()]);
  s.tv.focus = Focus::Shelf { row: 0, item: 0 };
  drop(send(&mut s, AppMsg::Tv(TvMsg::OpenMenu)));
  assert!(!lists::menu_open(&s));

  // Switching Desktop -> TV falls back to Home when on a BoxSets library or BoxSet detail.
  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = Destination::Library {
    library_id: "lib-boxsets".into(),
    collection_type: "boxsets".into(),
  };
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);

  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = Destination::Detail(boxset_item.id.clone());
  s.full
    .as_mut()
    .unwrap()
    .detail
    .items
    .insert(boxset_item.id.clone(), boxset_item.clone());
  let boxset_detail = VideoItemDetail {
    id: boxset_item.id.clone(),
    name: boxset_item.name.clone(),
    item_type: "BoxSet".into(),
    overview: Some("A long collection overview.".into()),
    original_language: None,
    production_year: Some(2024),
    runtime_seconds: None,
    series_id: None,
    series_name: None,
    season_number: None,
    episode_number: None,
    genres: Vec::new(),
    played: false,
    favorite: false,
    played_percentage: None,
    resume_position_seconds: None,
    can_resume: false,
    can_play: false,
    artwork_image_id: None,
    backdrop_image_id: None,
    logo_image_id: None,
    series_poster_image_id: None,
    media_info: None,
    metadata: Default::default(),
  };
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail.clone())));
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);

  // Even if a BoxSet detail is present in TV mode, DetailBack -> Down/Right reaches
  // DetailOverview (no focus trap), Confirm toggles overview, and Up/Left returns to DetailBack.
  s.shell.destination = Destination::Detail(boxset_item.id.clone());
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail)));
  s.tv.focus = Focus::DetailPlay;
  drop(super::reconcile(&mut s));
  assert_eq!(s.tv.focus, Focus::DetailBack);

  drop(remote(&mut s, Input::Down));
  assert_eq!(s.tv.focus, Focus::DetailOverview);
  drop(remote(&mut s, Input::Down));
  assert_eq!(s.tv.focus, Focus::DetailOverview);
  let toggle = remote(&mut s, Input::Confirm);
  assert!(
    iced_runtime::task::into_stream(toggle).is_some(),
    "Confirm on DetailOverview dispatches OverviewToggled"
  );
  drop(remote(&mut s, Input::Up));
  assert_eq!(s.tv.focus, Focus::DetailBack);
  drop(remote(&mut s, Input::Right));
  assert_eq!(s.tv.focus, Focus::DetailOverview);
  drop(remote(&mut s, Input::Left));
  assert_eq!(s.tv.focus, Focus::DetailBack);
}

#[tokio::test]
async fn desktop_boxset_member_detail_switch_to_tv_back_skips_boxset_destinations() {
  use crate::app::message::HomeMessage;

  let boxset_item = crate::app::test_support::test_video_item("boxset-1", "Space Saga", "BoxSet");
  let movie_item = crate::app::test_support::test_video_item("movie-1", "Space Saga I", "Movie");
  let boxset_detail = VideoItemDetail {
    id: boxset_item.id.clone(),
    name: boxset_item.name.clone(),
    item_type: "BoxSet".into(),
    overview: Some("A collection.".into()),
    original_language: None,
    production_year: Some(2024),
    runtime_seconds: None,
    series_id: None,
    series_name: None,
    season_number: None,
    episode_number: None,
    genres: Vec::new(),
    played: false,
    favorite: false,
    played_percentage: None,
    resume_position_seconds: None,
    can_resume: false,
    can_play: false,
    artwork_image_id: None,
    backdrop_image_id: None,
    logo_image_id: None,
    series_poster_image_id: None,
    media_info: None,
    metadata: Default::default(),
  };
  let movie_detail = VideoItemDetail {
    id: movie_item.id.clone(),
    name: movie_item.name.clone(),
    item_type: "Movie".into(),
    can_play: true,
    ..boxset_detail.clone()
  };

  // Case 1: Desktop Home -> BoxSets library -> BoxSet detail -> member Movie detail
  // -> switch Desktop -> TV -> Desktop preserves Collection history on stack;
  // switching back to TV and pressing Back skips BoxSet detail & BoxSets library and restores Home.
  let mut s = tv_state("tv-boxset-back-home");
  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = Destination::Home;
  drop(send(
    &mut s,
    AppMsg::Home(HomeMessage::Navigate(Destination::Library {
      library_id: "lib-boxsets".into(),
      collection_type: "boxsets".into(),
    })),
  ));
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(boxset_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail.clone())));
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(movie_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(movie_detail.clone())));
  assert_eq!(s.shell.navigation_stack.len(), 3);

  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(
    s.shell.destination,
    Destination::Detail(movie_item.id.clone())
  );
  assert_eq!(s.shell.navigation_stack.len(), 3);

  // Returning to Desktop without navigating preserves Desktop Back history.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  assert_eq!(
    s.shell.destination,
    Destination::Detail(movie_item.id.clone())
  );
  assert_eq!(s.shell.navigation_stack.len(), 3);
  drop(send(&mut s, AppMsg::Detail(DetailMessage::Back)));
  assert_eq!(
    s.shell.destination,
    Destination::Detail(boxset_item.id.clone())
  );
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(movie_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(movie_detail.clone())));
  assert_eq!(s.shell.navigation_stack.len(), 3);

  // Pressing Back in TV mode skips BoxSet detail & BoxSets library and restores Home.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  for msg in outputs(remote(&mut s, Input::Back)).await {
    drop(send(&mut s, msg));
  }
  assert_eq!(s.shell.destination, Destination::Home);

  // Case 2: Stack has ONLY BoxSets library + BoxSet detail (no Home underneath)
  // -> switch to TV -> press Back -> falls back cleanly to Home instead of trapping on Detail.
  let mut s = tv_state("tv-boxset-back-empty");
  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = Destination::Library {
    library_id: "lib-boxsets".into(),
    collection_type: "boxsets".into(),
  };
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(boxset_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail.clone())));
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(movie_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(movie_detail.clone())));
  assert_eq!(s.shell.navigation_stack.len(), 2);

  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(
    s.shell.destination,
    Destination::Detail(movie_item.id.clone())
  );
  assert_eq!(s.shell.navigation_stack.len(), 2);

  for msg in outputs(remote(&mut s, Input::Back)).await {
    drop(send(&mut s, msg));
  }
  assert_eq!(s.shell.destination, Destination::Home);
  assert!(s.shell.navigation_stack.is_empty());

  // Case 3: Skipping BoxSets / BoxSet entries restores the previous supported destination
  // even when boxset_item is no longer in detail.items (detected via PageState::Detail).
  let mut s = tv_state("tv-boxset-back-direct");
  let movies_dest = Destination::Library {
    library_id: "lib-movies".into(),
    collection_type: "movies".into(),
  };
  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = movies_dest.clone();
  drop(send(
    &mut s,
    AppMsg::Home(HomeMessage::Navigate(Destination::Library {
      library_id: "lib-boxsets".into(),
      collection_type: "boxsets".into(),
    })),
  ));
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(boxset_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail.clone())));
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(movie_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(movie_detail)));
  // Remove boxset_item from detail.items cache to also exercise PageState::Detail detection.
  s.full
    .as_mut()
    .unwrap()
    .detail
    .items
    .remove(&boxset_item.id);
  s.shell.ui_mode = UiMode::Tv;

  for msg in outputs(remote(&mut s, Input::Back)).await {
    drop(send(&mut s, msg));
  }
  assert_eq!(s.shell.destination, movies_dest);

  // Case 4: Same-series Detail A (Season 1) -> BoxSet -> Detail A (Season 2 loading)
  // -> TV Back skips BoxSet and restores Detail A (Season 1) while retiring Season 2's
  // in-flight request so the late Season 2 response cannot overwrite Season 1.
  let mut fx = BrowseFixture::new();
  let mut s = tv_state("tv-boxset-back-same-detail");
  activate_sdk_fixture(&mut s.kernel, &fx);
  s.shell.ui_mode = UiMode::Desktop;

  let series_id = "000000000000000000000000000000a1";
  let season1_id = "000000000000000000000000000000b1";
  let season2_id = "000000000000000000000000000000b2";
  let series_item = video_item(series_id, "Series");
  let show_detail = VideoShowDetail {
    id: series_id.into(),
    name: "Star Voyage".into(),
    overview: Some("A multi-season show.".into()),
    original_language: None,
    production_year: Some(2024),
    genres: Vec::new(),
    played: false,
    favorite: false,
    can_play: true,
    artwork_image_id: None,
    backdrop_image_id: None,
    logo_image_id: None,
    seasons: vec![
      VideoSeason {
        id: season1_id.into(),
        name: "Season 1".into(),
        season_number: Some(1),
        played: false,
        favorite: false,
        artwork_image_id: None,
      },
      VideoSeason {
        id: season2_id.into(),
        name: "Season 2".into(),
        season_number: Some(2),
        played: false,
        favorite: false,
        artwork_image_id: None,
      },
    ],
    next_episode: None,
    metadata: Default::default(),
  };
  let season1_page = VideoSeasonEpisodesPage {
    series_id: series_id.into(),
    season_id: Some(season1_id.into()),
    season_number: Some(1),
    start_index: 0,
    limit: 50,
    total_record_count: 1,
    next_start_index: 1,
    has_more: false,
    episodes: vec![video_item("ep-101", "Episode")],
  };

  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(series_item.clone())),
  ));
  {
    let detail = &mut s.full.as_mut().unwrap().detail.data;
    detail.content = LoadState::Ready(DetailContent::Show(Box::new(show_detail.clone())));
    detail.selected_season_id = Some(season1_id.into());
    detail.season_episodes = LoadState::Ready(season1_page.clone());
    detail.similar_items = LoadState::Ready(Vec::new());
  }

  // Navigate to BoxSet, then reopen the same Series A and start loading Season 2.
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(boxset_item.clone())),
  ));
  s.full.as_mut().unwrap().detail.data.content =
    LoadState::Ready(DetailContent::Item(Box::new(boxset_detail)));

  drop(send(&mut s, AppMsg::OpenDetail(Box::new(series_item))));
  {
    let detail = &mut s.full.as_mut().unwrap().detail.data;
    detail.content = LoadState::Ready(DetailContent::Show(Box::new(show_detail)));
    detail.selected_season_id = Some(season1_id.into());
    detail.season_episodes = LoadState::Ready(season1_page);
    detail.similar_items = LoadState::Ready(Vec::new());
  }

  let season2_task = send(
    &mut s,
    AppMsg::Detail(DetailMessage::SeasonSelected(season2_id.into())),
  );
  assert_eq!(
    s.full
      .as_ref()
      .unwrap()
      .detail
      .data
      .selected_season_id
      .as_deref(),
    Some(season2_id)
  );
  let season2_body = serde_json::json!({
    "Items": [{
      "Id": "ep-201",
      "Name": "Season 2 Episode 1",
      "Type": "Episode",
      "SeriesId": series_id,
      "ParentIndexNumber": 2,
      "IndexNumber": 1
    }],
    "TotalRecordCount": 1
  })
  .to_string();
  let season2_msgs = fx
    .run_task(season2_task, |_| FixtureReply::Json(season2_body.clone()))
    .await;
  let season2_loaded = season2_msgs
    .into_iter()
    .find(|msg| matches!(msg, AppMsg::Detail(DetailMessage::SeasonLoaded { .. })))
    .expect("season 2 loaded message");

  // Switch to TV and press Back: skips BoxSet and restores the earlier Season 1 entry
  // while retiring Season 2's in-flight request token.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  for msg in outputs(remote(&mut s, Input::Back)).await {
    drop(send(&mut s, msg));
  }
  assert_eq!(s.shell.destination, Destination::Detail(series_id.into()));
  assert_eq!(
    s.full
      .as_ref()
      .unwrap()
      .detail
      .data
      .selected_season_id
      .as_deref(),
    Some(season1_id)
  );

  // Delivering the late Season 2 completion must be ignored; Season 1 stays intact.
  drop(send(&mut s, season2_loaded));
  let detail = &s.full.as_ref().unwrap().detail.data;
  assert_eq!(detail.selected_season_id.as_deref(), Some(season1_id));
  let LoadState::Ready(page) = &detail.season_episodes else {
    panic!("expected restored season 1 episodes");
  };
  assert_eq!(page.season_id.as_deref(), Some(season1_id));
  assert_eq!(page.episodes[0].id, "ep-101");
}

#[tokio::test]
async fn desktop_active_boxset_and_saved_filter_preserved_across_tv_roundtrip() {
  use crate::app::message::HomeMessage;
  use jellypilot_media_server::VideoCollectionItemsPage;

  let mut fx = BrowseFixture::new();
  let mut s = tv_state("tv-boxset-displaced-roundtrip");
  activate_sdk_fixture(&mut s.kernel, &fx);
  s.shell.ui_mode = UiMode::Desktop;
  s.shell.destination = Destination::Home;

  let movies_shortcut = VideoLibraryShortcut {
    id: "00000000000000000000000000000002".into(),
    name: "Movies".into(),
    collection_type: "movies".into(),
    item_count: Some(10),
    artwork_image_id: None,
  };
  let boxsets_shortcut = VideoLibraryShortcut {
    id: LIB_ID.into(),
    name: "Collections".into(),
    collection_type: "boxsets".into(),
    item_count: Some(3),
    artwork_image_id: None,
  };
  s.full.as_mut().unwrap().home.data.shortcuts =
    LoadState::Ready(vec![movies_shortcut.clone(), boxsets_shortcut]);

  // Home -> applied BoxSets Saved Filter -> Collection Detail.
  let saved_session = open_saved_fixture(
    &mut s.kernel,
    &mut fx,
    SavedBrowseDraft {
      name: "Collections Filter".into(),
      library_id: LIB_ID.into(),
      library_name: "Collections".into(),
      collection_type: VideoLibraryKind::BoxSets,
      preferences: BrowsePreferences::default(),
    },
  )
  .await;
  drop(crate::app::shell::apply_saved_browse(&mut s, saved_session));
  let boxsets_dest = Destination::Library {
    library_id: LIB_ID.into(),
    collection_type: "boxsets".into(),
  };
  assert_eq!(s.shell.destination, boxsets_dest);
  assert_eq!(s.shell.navigation_stack.len(), 1);
  assert_eq!(
    s.full
      .as_ref()
      .unwrap()
      .browse
      .saved()
      .expect("applied boxsets filter")
      .filter
      .name,
    "Collections Filter"
  );

  let boxset_item = crate::app::test_support::test_video_item("boxset-1", "Space Saga", "BoxSet");
  let boxset_detail = VideoItemDetail {
    id: boxset_item.id.clone(),
    name: boxset_item.name.clone(),
    item_type: "BoxSet".into(),
    overview: Some("A collection.".into()),
    original_language: None,
    production_year: Some(2024),
    runtime_seconds: None,
    series_id: None,
    series_name: None,
    season_number: None,
    episode_number: None,
    genres: Vec::new(),
    played: false,
    favorite: false,
    played_percentage: None,
    resume_position_seconds: None,
    can_resume: false,
    can_play: false,
    artwork_image_id: None,
    backdrop_image_id: None,
    logo_image_id: None,
    series_poster_image_id: None,
    media_info: None,
    metadata: Default::default(),
  };
  let collection_page = VideoCollectionItemsPage {
    collection_id: boxset_item.id.clone(),
    start_index: 0,
    next_start_index: 1,
    limit: 30,
    total_record_count: 1,
    has_more: false,
    items: vec![video_item("movie-1", "Movie")],
  };
  drop(send(
    &mut s,
    AppMsg::OpenDetail(Box::new(boxset_item.clone())),
  ));
  {
    let detail = &mut s.full.as_mut().unwrap().detail.data;
    detail.content = LoadState::Ready(DetailContent::Item(Box::new(boxset_detail)));
    detail.collection_items = LoadState::Ready(collection_page);
  }
  assert_eq!(s.shell.navigation_stack.len(), 2);

  // Switch Desktop -> TV: lands on Home without truncating navigation_stack.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);
  assert_eq!(s.shell.navigation_stack.len(), 2);

  // Pressing TV Back on Home stays safely on Home (moves focus to Rail).
  drop(remote(&mut s, Input::Back));
  assert_eq!(s.shell.destination, Destination::Home);
  assert!(matches!(s.tv.focus, Focus::Rail(_)));

  // Switch TV -> Desktop without navigating away: restores Collection Detail and full history.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  assert_eq!(
    s.shell.destination,
    Destination::Detail(boxset_item.id.clone())
  );
  assert!(matches!(
    &s.full.as_ref().unwrap().detail.data.collection_items,
    LoadState::Ready(page) if page.items.len() == 1 && page.items[0].id == "movie-1"
  ));
  assert_eq!(s.shell.navigation_stack.len(), 2);

  // Desktop Back from Collection Detail restores the applied BoxSets Saved Filter query and Home history.
  drop(send(&mut s, AppMsg::Detail(DetailMessage::Back)));
  assert_eq!(s.shell.destination, boxsets_dest);
  assert_eq!(
    s.full
      .as_ref()
      .unwrap()
      .browse
      .saved()
      .expect("saved boxsets filter preserved across TV roundtrip")
      .filter
      .name,
    "Collections Filter"
  );
  assert_eq!(s.shell.navigation_stack.len(), 1);

  // Direct Desktop -> TV -> Desktop from applied BoxSets library also preserves the saved session.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);
  assert_eq!(s.shell.navigation_stack.len(), 1);
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  assert_eq!(s.shell.destination, boxsets_dest);
  assert_eq!(
    s.full
      .as_ref()
      .unwrap()
      .browse
      .saved()
      .expect("saved boxsets filter preserved from active library")
      .filter
      .name,
    "Collections Filter"
  );

  // Navigating away in TV clears the displaced Desktop stash so returning to Desktop does not snap back.
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);
  let movies_dest = Destination::Library {
    library_id: movies_shortcut.id,
    collection_type: movies_shortcut.collection_type,
  };
  drop(send(
    &mut s,
    AppMsg::Home(HomeMessage::Navigate(movies_dest.clone())),
  ));
  assert_eq!(s.shell.destination, movies_dest);
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Desktop)));
  assert_eq!(s.shell.destination, movies_dest);

  // Direct shell::navigate_back in TV from displaced Home skips stacked BoxSets entries safely.
  s.shell.destination = Destination::Home;
  s.shell.navigation_stack.clear();
  drop(send(
    &mut s,
    AppMsg::Home(HomeMessage::Navigate(boxsets_dest)),
  ));
  drop(send(&mut s, AppMsg::OpenDetail(Box::new(boxset_item))));
  drop(send(&mut s, AppMsg::UiModeSelected(UiMode::Tv)));
  assert_eq!(s.shell.destination, Destination::Home);
  drop(crate::app::shell::navigate_back(&mut s));
  assert_eq!(s.shell.destination, Destination::Home);
}
