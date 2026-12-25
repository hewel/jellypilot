use super::*;
use crate::app::test_support::{activate_sdk_fixture, open_saved_fixture, BrowseFixture};
use crate::app::update::update as run_update;
use iced::futures::StreamExt;
use jellypilot_media_server::{VideoLibraryFilters, VideoLibraryShortcut};
use std::time::Duration;

const LIBRARY: &str = "00000000000000000000000000000001";

fn send(s: &mut State, action: Action) -> Task<AppMessage> {
  let msg = AppMessage::SavedBrowse(Message::Action {
    target: target(s),
    action,
  });
  run_update(s, msg)
}

async fn output(task: Task<AppMessage>) -> AppMessage {
  let mut st = iced_runtime::task::into_stream(task).expect("saved-filter task");
  while let Some(a) = st.next().await {
    if let iced_runtime::Action::Output(m) = a {
      return m;
    }
  }
  panic!("saved-filter task completed without output");
}

async fn reject_handoff(s: &mut State, completion: AppMessage) {
  let sdk = Arc::clone(&s.kernel.sdk);
  let prev_p = sdk.active_profile().unwrap().key;
  let prev_s = s.kernel.request_gate.current_session();
  let prev_tok = s.saved_browse.token.as_ref().unwrap().clone();
  let disc = sdk.disconnect();
  tokio::pin!(disc);
  let hook = tokio::select! {
    _ = &mut disc => panic!("handoff must wait for physical teardown"),
    r = async { s.kernel.sdk_handoff.receiver.lock().await.recv().await } => r.unwrap(),
  };
  assert!(sdk.content_mutations_blocked());
  drop(run_update(s, completion));
  assert!(s.saved_browse.pending.is_none() && prev_tok.is_cancelled());
  drop(hook);
  assert!(disc.await.is_err() && !sdk.content_mutations_blocked());
  assert_eq!(sdk.active_profile().unwrap().key, prev_p);
  assert_eq!(s.kernel.request_gate.current_session(), prev_s);
}

#[tokio::test]
async fn failed_handoff_preserves_saved_browse_load_and_rename_draft_for_retry() {
  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    activate_sdk_fixture(&mut s.kernel, &fx);
    let lib = VideoLibraryShortcut {
      id: LIBRARY.into(),
      name: "Cinema".into(),
      collection_type: "movies".into(),
      artwork_image_id: None,
      item_count: None,
    };
    s.full.as_mut().unwrap().home.data.shortcuts = jellypilot_core::LoadState::Ready(vec![lib]);
    s.shell.destination = Destination::SavedBrowse;

    let comp = output(open(&mut s)).await;
    assert_eq!(s.saved_browse.pending, Some(PendingAction::Load));
    reject_handoff(&mut s, comp).await;
    assert!(!s.saved_browse.loaded && s.saved_browse.error.is_some());
    let comp = output(send(&mut s, Action::Reload)).await;
    drop(run_update(&mut s, comp));
    assert!(s.saved_browse.loaded && s.saved_browse.error.is_none());

    let filters = VideoLibraryFilters {
      genre: Some("Absent".into()),
      ..Default::default()
    };
    let prefs = BrowsePreferences {
      played_filter: VideoLibraryPlayedFilter::Played,
      filters,
      ..Default::default()
    };
    let draft = SavedBrowseDraft {
      name: "Original".into(),
      library_id: LIBRARY.into(),
      library_name: "Cinema".into(),
      collection_type: VideoLibraryKind::Movies,
      preferences: prefs.clone(),
    };
    let session = open_saved_fixture(&mut s.kernel, &mut fx, draft).await;
    let rec = session.snapshot().unwrap().saved.unwrap().filter;
    s.full.as_mut().unwrap().browse.session = Some(session.clone());
    s.saved_browse.records = vec![rec.clone()];
    drop(send(
      &mut s,
      Action::Record {
        id: rec.id,
        action: RecordAction::Rename,
      },
    ));
    drop(send(&mut s, Action::NameChanged("After rollback".into())));
    let comp = output(send(&mut s, Action::Submit)).await;
    reject_handoff(&mut s, comp).await;

    let ed = s.saved_browse.editor.as_ref().expect("draft retained");
    assert!(ed.name == "After rollback" && ed.error.is_some());
    assert_eq!(s.saved_browse.records, vec![rec]);
    assert_eq!(session.snapshot().unwrap().preferences, prefs);

    let comp = output(send(&mut s, Action::Submit)).await;
    drop(run_update(&mut s, comp));
    assert!(s.saved_browse.editor.is_none());
    let r = &s.saved_browse.records[0];
    assert!(r.name == "After rollback" && r.preferences == prefs);
  })
  .await
  .expect("handoff and retry finish");
}

#[tokio::test]
async fn mixed_saved_filter_round_trips_through_saved_fixture() {
  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    activate_sdk_fixture(&mut s.kernel, &fx);
    let draft = SavedBrowseDraft {
      name: "Mixed Shelf".into(),
      library_id: LIBRARY.into(),
      library_name: "Mixed".into(),
      collection_type: VideoLibraryKind::Mixed,
      preferences: BrowsePreferences::default(),
    };
    let session = open_saved_fixture(&mut s.kernel, &mut fx, draft).await;
    let snapshot = session.snapshot().expect("mixed saved snapshot");
    assert_eq!(
      snapshot.saved.expect("saved state").filter.collection_type,
      VideoLibraryKind::Mixed
    );
    session.close();
  })
  .await
  .expect("mixed saved fixture resolves");
}

#[tokio::test]
async fn boxsets_open_save_and_saved_fixture_round_trip() {
  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    activate_sdk_fixture(&mut s.kernel, &fx);
    let lib = VideoLibraryShortcut {
      id: LIBRARY.into(),
      name: "Collections".into(),
      collection_type: "boxsets".into(),
      artwork_image_id: None,
      item_count: Some(3),
    };
    s.full.as_mut().unwrap().home.data.shortcuts = jellypilot_core::LoadState::Ready(vec![lib]);
    s.shell.destination = Destination::Library {
      library_id: LIBRARY.into(),
      collection_type: "boxsets".into(),
    };

    let draft = SavedBrowseDraft {
      name: "Collections Filter".into(),
      library_id: LIBRARY.into(),
      library_name: "Collections".into(),
      collection_type: VideoLibraryKind::BoxSets,
      preferences: BrowsePreferences::default(),
    };
    let session = open_saved_fixture(&mut s.kernel, &mut fx, draft).await;
    let snapshot = session.snapshot().expect("boxsets saved snapshot");
    assert_eq!(
      snapshot
        .saved
        .as_ref()
        .expect("saved state")
        .filter
        .collection_type,
      VideoLibraryKind::BoxSets
    );
    s.full.as_mut().unwrap().browse.session = Some(session.clone());
    drop(crate::app::browse::sync_snapshot(
      &mut s.full.as_mut().unwrap().browse,
      &mut s.kernel,
    ));

    // open_save maps the "boxsets" shortcut into VideoLibraryKind::BoxSets.
    drop(send(&mut s, Action::SaveCurrent));
    let editor = s.saved_browse.editor.as_ref().expect("save editor opened");
    let EditorKind::Save(save_draft) = &editor.kind else {
      panic!("expected Save editor");
    };
    assert_eq!(save_draft.collection_type, VideoLibraryKind::BoxSets);
    assert_eq!(save_draft.library_id, LIBRARY);
    session.close();
  })
  .await
  .expect("boxsets open_save and saved fixture resolve");
}

#[tokio::test]
async fn pending_boxsets_saved_filter_apply_retired_and_rejected_on_desktop_to_tv_switch() {
  use jellypilot_core::config::{SettingsStore, UiMode};
  use std::time::{SystemTime, UNIX_EPOCH};

  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    let ns = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos();
    s.kernel.settings = SettingsStore::for_test(std::env::temp_dir().join(format!(
      "jp-saved-browse-boxsets-tv-{}-{ns}.json",
      std::process::id()
    )));
    activate_sdk_fixture(&mut s.kernel, &fx);
    let lib = VideoLibraryShortcut {
      id: LIBRARY.into(),
      name: "Collections".into(),
      collection_type: "boxsets".into(),
      artwork_image_id: None,
      item_count: Some(3),
    };
    s.full.as_mut().unwrap().home.data.shortcuts = jellypilot_core::LoadState::Ready(vec![lib]);
    s.shell.ui_mode = UiMode::Desktop;
    s.shell.destination = Destination::SavedBrowse;

    let draft = SavedBrowseDraft {
      name: "Collections Filter".into(),
      library_id: LIBRARY.into(),
      library_name: "Collections".into(),
      collection_type: VideoLibraryKind::BoxSets,
      preferences: BrowsePreferences::default(),
    };
    let boxsets_session_1 = open_saved_fixture(&mut s.kernel, &mut fx, draft.clone()).await;
    let rec = boxsets_session_1.snapshot().unwrap().saved.unwrap().filter;
    s.saved_browse.loaded = true;
    s.saved_browse.records = vec![rec.clone()];

    // Start applying the BoxSets saved filter on Desktop.
    let _apply_task = send(
      &mut s,
      Action::Record {
        id: rec.id,
        action: RecordAction::Apply,
      },
    );
    assert_eq!(s.saved_browse.pending, Some(PendingAction::Apply(rec.id)));
    let pending_token = s
      .saved_browse
      .token
      .as_ref()
      .expect("apply operation token")
      .clone();
    let pending_target = target(&s);
    let pending_sequence = s.saved_browse.sequence;

    // Switch Desktop -> TV while the BoxSets apply is in flight.
    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(s.tv_mode());
    assert!(s.saved_browse.pending.is_none());
    assert!(pending_token.is_cancelled());
    assert_eq!(s.shell.destination, Destination::SavedBrowse);

    // Late completion with an already-opened BoxSets session is ignored and closed.
    drop(run_update(
      &mut s,
      AppMessage::SavedBrowse(Message::Completed {
        target: pending_target,
        sequence: pending_sequence,
        result: Ok(Completion::Opened(boxsets_session_1.clone())),
      }),
    ));
    assert_eq!(s.shell.destination, Destination::SavedBrowse);
    assert!(s.full.as_ref().unwrap().browse.session.is_none());
    assert!(boxsets_session_1.snapshot().is_err());

    // Defense in depth: direct apply_saved_browse adoption in TV mode also rejects and closes it.
    let boxsets_session_2 = open_saved_fixture(
      &mut s.kernel,
      &mut fx,
      SavedBrowseDraft {
        name: "Collections Filter 2".into(),
        ..draft
      },
    )
    .await;
    drop(crate::app::shell::apply_saved_browse(
      &mut s,
      boxsets_session_2.clone(),
    ));
    assert_eq!(s.shell.destination, Destination::SavedBrowse);
    assert!(s.full.as_ref().unwrap().browse.session.is_none());
    assert!(boxsets_session_2.snapshot().is_err());

    // Direct RecordAction::Apply on a BoxSets record while already in TV mode is a no-op.
    drop(send(
      &mut s,
      Action::Record {
        id: rec.id,
        action: RecordAction::Apply,
      },
    ));
    assert!(s.saved_browse.pending.is_none());
    assert_eq!(s.shell.destination, Destination::SavedBrowse);
  })
  .await
  .expect("pending boxsets apply retired and rejected on TV switch");
}

#[tokio::test]
async fn pending_boxsets_rename_and_delete_settle_across_desktop_tv_desktop_switch() {
  use jellypilot_core::config::{SettingsStore, UiMode};
  use std::time::{SystemTime, UNIX_EPOCH};

  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    let ns = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos();
    s.kernel.settings = SettingsStore::for_test(std::env::temp_dir().join(format!(
      "jp-saved-browse-boxsets-write-tv-{}-{ns}.json",
      std::process::id()
    )));
    activate_sdk_fixture(&mut s.kernel, &fx);
    s.shell.ui_mode = UiMode::Desktop;
    s.shell.destination = Destination::SavedBrowse;

    let session_rename = open_saved_fixture(
      &mut s.kernel,
      &mut fx,
      SavedBrowseDraft {
        name: "Original Collections".into(),
        library_id: LIBRARY.into(),
        library_name: "Collections".into(),
        collection_type: VideoLibraryKind::BoxSets,
        preferences: BrowsePreferences::default(),
      },
    )
    .await;
    let rec_rename = session_rename.snapshot().unwrap().saved.unwrap().filter;
    session_rename.close();

    let session_delete = open_saved_fixture(
      &mut s.kernel,
      &mut fx,
      SavedBrowseDraft {
        name: "Temporary Collections".into(),
        library_id: LIBRARY.into(),
        library_name: "Collections".into(),
        collection_type: VideoLibraryKind::BoxSets,
        preferences: BrowsePreferences::default(),
      },
    )
    .await;
    let rec_delete = session_delete.snapshot().unwrap().saved.unwrap().filter;
    session_delete.close();

    s.saved_browse.loaded = true;
    s.saved_browse.records = vec![rec_rename.clone(), rec_delete.clone()];

    // Idle BoxSets Rename editor (not submitted) closes cleanly when entering TV mode.
    drop(send(
      &mut s,
      Action::Record {
        id: rec_rename.id,
        action: RecordAction::Rename,
      },
    ));
    assert!(s.saved_browse.editor.is_some());
    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(s.saved_browse.editor.is_none());
    drop(run_update(
      &mut s,
      AppMessage::UiModeSelected(UiMode::Desktop),
    ));

    // Pending BoxSets Rename is NOT cancelled on Desktop -> TV switch and settles accurately.
    drop(send(
      &mut s,
      Action::Record {
        id: rec_rename.id,
        action: RecordAction::Rename,
      },
    ));
    drop(send(
      &mut s,
      Action::NameChanged("Renamed Collections".into()),
    ));
    let rename_task = send(&mut s, Action::Submit);
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );
    let rename_token = s.saved_browse.token.as_ref().unwrap().clone();

    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(s.tv_mode());
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );
    assert!(!rename_token.is_cancelled());

    let rename_done = output(rename_task).await;
    drop(run_update(&mut s, rename_done));
    assert!(s.saved_browse.pending.is_none());
    assert!(s.saved_browse.editor.is_none());
    assert_eq!(
      s.saved_browse
        .records
        .iter()
        .find(|record| record.id == rec_rename.id)
        .map(|record| record.name.as_str()),
      Some("Renamed Collections")
    );

    // Returning to Desktop reflects the committed rename, and pending Delete also settles across TV.
    drop(run_update(
      &mut s,
      AppMessage::UiModeSelected(UiMode::Desktop),
    ));
    let delete_task = send(
      &mut s,
      Action::Record {
        id: rec_delete.id,
        action: RecordAction::Delete,
      },
    );
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Delete(rec_delete.id))
    );
    let delete_token = s.saved_browse.token.as_ref().unwrap().clone();

    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(!delete_token.is_cancelled());
    drop(run_update(
      &mut s,
      AppMessage::UiModeSelected(UiMode::Desktop),
    ));

    let delete_done = output(delete_task).await;
    drop(run_update(&mut s, delete_done));
    assert!(s.saved_browse.pending.is_none());
    assert_eq!(s.saved_browse.records.len(), 1);
    assert_eq!(s.saved_browse.records[0].id, rec_rename.id);
    assert_eq!(s.saved_browse.records[0].name, "Renamed Collections");
  })
  .await
  .expect("boxsets rename and delete settle across desktop-tv-desktop switch");
}

#[tokio::test]
async fn submitting_boxsets_rename_detaches_editor_in_tv_and_settles_success_and_failure() {
  use jellypilot_auth::login::ConnectionPhase;
  use jellypilot_core::config::{SettingsStore, UiMode};
  use jellypilot_core::tv_navigation::Input;
  use std::time::{SystemTime, UNIX_EPOCH};

  tokio::time::timeout(Duration::from_secs(5), async {
    let (mut fx, mut s) = (
      BrowseFixture::new(),
      crate::app::update::tests::test_state(),
    );
    let ns = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos();
    s.kernel.settings = SettingsStore::for_test(std::env::temp_dir().join(format!(
      "jp-saved-browse-boxsets-detach-tv-{}-{ns}.json",
      std::process::id()
    )));
    s.shell.window_id = Some(iced::window::Id::unique());
    s.kernel.connection = ConnectionPhase::Connected;
    activate_sdk_fixture(&mut s.kernel, &fx);
    s.shell.ui_mode = UiMode::Desktop;
    s.shell.destination = Destination::Home;

    let session_rename = open_saved_fixture(
      &mut s.kernel,
      &mut fx,
      SavedBrowseDraft {
        name: "Original Collections".into(),
        library_id: LIBRARY.into(),
        library_name: "Collections".into(),
        collection_type: VideoLibraryKind::BoxSets,
        preferences: BrowsePreferences::default(),
      },
    )
    .await;
    let rec_rename = session_rename.snapshot().unwrap().saved.unwrap().filter;
    session_rename.close();

    // Navigate Home -> SavedBrowse so TV Back leaves SavedBrowse via navigate_back.
    drop(crate::app::shell::navigate(
      &mut s,
      Destination::SavedBrowse,
    ));
    s.saved_browse.pending = None;
    s.saved_browse.token = None;
    s.saved_browse.loaded = true;
    s.saved_browse.records = vec![rec_rename.clone()];

    // Start submitting BoxSets Rename on Desktop, then switch to TV.
    drop(send(
      &mut s,
      Action::Record {
        id: rec_rename.id,
        action: RecordAction::Rename,
      },
    ));
    drop(send(
      &mut s,
      Action::NameChanged("Renamed Across TV Back".into()),
    ));
    let rename_task = send(&mut s, Action::Submit);
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );
    let rename_token = s.saved_browse.token.as_ref().unwrap().clone();

    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(s.tv_mode());
    assert!(s.saved_browse.editor.is_none());
    assert!(!crate::app::tv::saved_browse::overlay_open(&s));
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );
    assert!(!rename_token.is_cancelled());

    // Pressing TV Back leaves SavedBrowse without cancelling the in-flight Rename write.
    drop(run_update(
      &mut s,
      AppMessage::Tv(crate::app::tv::Message::Input(Input::Back)),
    ));
    assert_eq!(s.shell.destination, Destination::Home);
    assert!(!rename_token.is_cancelled());
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );

    // Reopening Saved Filters before the Rename completes preserves the write and queues a reload.
    drop(crate::app::shell::navigate(
      &mut s,
      Destination::SavedBrowse,
    ));
    assert_eq!(s.shell.destination, Destination::SavedBrowse);
    assert!(!rename_token.is_cancelled());
    assert_eq!(
      s.saved_browse.pending,
      Some(PendingAction::Rename(rec_rename.id))
    );
    assert!(s.saved_browse.reload_after_write);

    // Success completion settles into records and kicks off the deferred reload cleanly.
    let rename_done = output(rename_task).await;
    let reload_task = run_update(&mut s, rename_done);
    assert_eq!(s.saved_browse.pending, Some(PendingAction::Load));
    assert!(!s.saved_browse.reload_after_write);
    assert!(s.saved_browse.editor.is_none());
    assert!(!crate::app::tv::saved_browse::overlay_open(&s));
    assert_eq!(s.saved_browse.records[0].name, "Renamed Across TV Back");

    let reload_done = output(reload_task).await;
    drop(run_update(&mut s, reload_done));
    assert!(s.saved_browse.pending.is_none());
    assert!(s.saved_browse.loaded);
    assert!(s.saved_browse.error.is_none());
    assert_eq!(s.saved_browse.records.len(), 1);
    assert_eq!(s.saved_browse.records[0].name, "Renamed Across TV Back");

    // Failure case: submitting an invalid BoxSets Rename -> switch to TV -> Back -> reopen
    // Saved Filters before completion -> failure clears pending, never reopens the editor,
    // runs the deferred reload, and keeps the write failure visibly reported afterward.
    drop(run_update(
      &mut s,
      AppMessage::UiModeSelected(UiMode::Desktop),
    ));
    s.shell.destination = Destination::SavedBrowse;
    drop(send(
      &mut s,
      Action::Record {
        id: rec_rename.id,
        action: RecordAction::Rename,
      },
    ));
    drop(send(&mut s, Action::NameChanged("   ".into())));
    let fail_task = send(&mut s, Action::Submit);
    let fail_token = s.saved_browse.token.as_ref().unwrap().clone();

    drop(run_update(&mut s, AppMessage::UiModeSelected(UiMode::Tv)));
    assert!(s.saved_browse.editor.is_none());
    assert!(!crate::app::tv::saved_browse::overlay_open(&s));
    assert!(!fail_token.is_cancelled());

    drop(run_update(
      &mut s,
      AppMessage::Tv(crate::app::tv::Message::Input(Input::Back)),
    ));
    assert_eq!(s.shell.destination, Destination::Home);
    assert!(!fail_token.is_cancelled());
    drop(crate::app::shell::navigate(
      &mut s,
      Destination::SavedBrowse,
    ));
    assert!(!fail_token.is_cancelled());
    assert!(s.saved_browse.reload_after_write);

    let fail_done = output(fail_task).await;
    let fail_reload_task = run_update(&mut s, fail_done);
    assert_eq!(s.saved_browse.pending, Some(PendingAction::Load));
    assert!(s.saved_browse.editor.is_none());
    assert!(!crate::app::tv::saved_browse::overlay_open(&s));
    assert_eq!(
      s.saved_browse.error.as_ref().map(UiText::id),
      Some("saved-filters-invalid-name")
    );

    let fail_reload_done = output(fail_reload_task).await;
    drop(run_update(&mut s, fail_reload_done));
    assert!(s.saved_browse.pending.is_none());
    assert!(s.saved_browse.editor.is_none());
    assert!(!crate::app::tv::saved_browse::overlay_open(&s));
    assert_eq!(
      s.saved_browse.error.as_ref().map(UiText::id),
      Some("saved-filters-invalid-name")
    );
    assert_eq!(s.saved_browse.records.len(), 1);
    assert_eq!(s.saved_browse.records[0].name, "Renamed Across TV Back");
  })
  .await
  .expect("submitting boxsets rename detaches editor in TV and settles success/failure");
}
