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
