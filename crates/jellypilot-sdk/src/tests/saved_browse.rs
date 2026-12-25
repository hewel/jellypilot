use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use jellypilot_auth::AuthStore;
use jellypilot_core::browse_model::BrowsePreferences;
use jellypilot_media_server::{
    VideoLibraryFilters, VideoLibraryKind, VideoLibraryPlayedFilter, VideoLibraryQuality,
    VideoLibrarySort, VideoLibrarySortDirection,
};

use super::{
    controlled_http_server, test_candidate, test_sdk, test_session, HttpRequest, MemoryCredential,
};
use crate::browse::{BrowsePresentation, BrowseSource};
use crate::saved_browse::{SavedBrowseDraft, SavedBrowseError};
use crate::{Sdk, SdkConfig, SdkError, SdkHooks};

fn library_id() -> String {
    "00000000000000000000000000000001".to_owned()
}

fn draft(name: &str) -> SavedBrowseDraft {
    SavedBrowseDraft {
        name: name.to_owned(),
        library_id: library_id(),
        collection_type: VideoLibraryKind::Movies,
        library_name: "Original name".to_owned(),
        preferences: BrowsePreferences {
            sort: VideoLibrarySort::ReleaseDate,
            sort_direction: VideoLibrarySortDirection::Descending,
            played_filter: VideoLibraryPlayedFilter::Unplayed,
            favorites_only: true,
            filters: VideoLibraryFilters {
                quality: Some(VideoLibraryQuality::DolbyVision),
                country: Some("Old country".into()),
                genre: Some("Old genre".into()),
            },
        },
    }
}

fn directory(id: &str, kind: &str) -> String {
    serde_json::json!({"Items": [{"Id": id, "Name": "Renamed library", "CollectionType": kind, "Type": "CollectionFolder"}]}).to_string()
}

async fn request(
    requests: &mut tokio::sync::mpsc::UnboundedReceiver<HttpRequest<String>>,
) -> HttpRequest<String> {
    let request = tokio::time::timeout(Duration::from_secs(5), requests.recv())
        .await
        .expect("directory request arrives")
        .expect("fixture alive");
    assert!(
        request.headers.starts_with("GET /UserViews?"),
        "Apply must refresh the real directory: {}",
        request.headers.lines().next().unwrap_or_default()
    );
    request
}

#[tokio::test]
async fn scoped_local_crud_survives_profile_round_trip_and_rejects_foreign_tokens() {
    let (sdk, _dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", "https://media.example.test"));
    let old_token = sdk.new_operation_token().unwrap();
    let first = sdk
        .saved_browse_save(Arc::clone(&old_token), draft(" Cinema "))
        .await
        .unwrap();
    let renamed = sdk
        .saved_browse_rename(Arc::clone(&old_token), first.id, "Watch later".into())
        .await
        .unwrap();
    assert_eq!(renamed.id, first.id);
    sdk.adopt_test_session(test_session("grace", "https://media.example.test"));
    let second = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Watch later"))
        .await
        .unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(
        sdk.saved_browse_delete(old_token, first.id).await,
        Err(SavedBrowseError::Sdk(SdkError::Stale))
    );
    assert_eq!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await
            .unwrap(),
        vec![second]
    );
    sdk.adopt_test_session(test_session("ada", "https://media.example.test"));
    assert_eq!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await
            .unwrap(),
        vec![renamed]
    );
    let (other, _other_dir) = test_sdk();
    other.adopt_test_session(test_session("ada", "https://media.example.test"));
    other.adopt_test_session(test_session("grace", "https://media.example.test"));
    other.adopt_test_session(test_session("ada", "https://media.example.test"));
    let foreign = sdk.new_operation_token().unwrap();
    assert_eq!(
        foreign.scope_ref().unwrap(),
        other.new_operation_token().unwrap().scope_ref().unwrap()
    );
    assert!(matches!(
        other.saved_browse_save(foreign, draft("foreign")).await,
        Err(SavedBrowseError::Sdk(SdkError::Stale))
    ));
}

#[tokio::test]
async fn apply_always_refreshes_exact_library_and_preserves_unlisted_conditions() {
    let (url, mut requests, _server) = controlled_http_server().await;
    let (sdk, _dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));
    let filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
        .await
        .unwrap();
    for response in [
        directory(&library_id(), "movies"),
        directory(&library_id(), "tvshows"),
        directory("00000000000000000000000000000002", "movies"),
    ] {
        let success = response == directory(&library_id(), "movies");
        let (resolved, ()) = tokio::join!(
            sdk.open_saved_browser(
                sdk.new_operation_token().unwrap(),
                filter.id,
                BrowsePresentation::Desktop
            ),
            async {
                request(&mut requests).await.reply.send(response).unwrap();
            },
        );
        if success {
            let session = resolved.unwrap();
            let snapshot = session.snapshot().unwrap();
            assert_eq!(snapshot.saved.unwrap().filter, filter);
            assert!(
                matches!(snapshot.source, BrowseSource::Library { shortcut, .. } if shortcut.name == "Renamed library")
            );
            assert_eq!(
                snapshot.preferences.filters.genre.as_deref(),
                Some("Old genre")
            );
            // Adoption starts the one complete query immediately.
            let page = requests.recv().await.unwrap();
            assert!(!page.headers.starts_with("GET /UserViews?"));
            session.close();
        } else {
            assert!(matches!(
                resolved,
                Err(SavedBrowseError::LibraryUnavailable)
            ));
        }
    }
    let (failed, ()) = tokio::join!(
        sdk.open_saved_browser(
            sdk.new_operation_token().unwrap(),
            filter.id,
            BrowsePresentation::Desktop
        ),
        async {
            request(&mut requests)
                .await
                .reply
                .send("not a directory response".to_owned())
                .unwrap();
        },
    );
    assert!(matches!(
        failed,
        Err(SavedBrowseError::Sdk(SdkError::Request(_)))
    ));
    assert_eq!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await
            .unwrap(),
        vec![filter]
    );
}

#[tokio::test]
async fn apply_retires_directory_results_after_scope_change_or_explicit_cancel() {
    for switch_scope in [false, true] {
        let (url, mut requests, _server) = controlled_http_server().await;
        let (sdk, _dir) = test_sdk();
        sdk.adopt_test_session(test_session("ada", &url));
        let filter = sdk
            .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
            .await
            .unwrap();
        let token = sdk.new_operation_token().unwrap();
        let (result, ()) = tokio::join!(
            sdk.open_saved_browser(Arc::clone(&token), filter.id, BrowsePresentation::Desktop),
            async {
                let request = request(&mut requests).await;
                if switch_scope {
                    sdk.adopt_test_session(test_session("grace", &url));
                } else {
                    token.cancel();
                }
                let _ = request.reply.send(directory(&library_id(), "movies"));
            },
        );
        assert!(matches!(
            result,
            Err(SavedBrowseError::Sdk(SdkError::Cancelled | SdkError::Stale))
        ));
    }
}

#[tokio::test]
async fn disconnected_directory_remains_a_retryable_request_failure() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let (sdk, _dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));
    let filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Offline library"))
        .await
        .unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        sdk.open_saved_browser(
            sdk.new_operation_token().unwrap(),
            filter.id,
            BrowsePresentation::Desktop,
        ),
    )
    .await
    .expect("connection refusal is bounded");
    assert!(matches!(
        result,
        Err(SavedBrowseError::Sdk(SdkError::Request(_)))
    ));
    assert_eq!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await
            .unwrap(),
        vec![filter]
    );
}

#[tokio::test]
async fn rename_or_delete_during_apply_does_not_deliver_an_older_definition() {
    for delete in [false, true] {
        let (url, mut requests, _server) = controlled_http_server().await;
        let (sdk, _dir) = test_sdk();
        sdk.adopt_test_session(test_session("ada", &url));
        let filter = sdk
            .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
            .await
            .unwrap();
        let (result, ()) = tokio::join!(
            sdk.open_saved_browser(
                sdk.new_operation_token().unwrap(),
                filter.id,
                BrowsePresentation::Desktop
            ),
            async {
                let request = request(&mut requests).await;
                if delete {
                    assert!(sdk
                        .saved_browse_delete(sdk.new_operation_token().unwrap(), filter.id)
                        .await
                        .unwrap());
                    let replacement = sdk
                        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
                        .await
                        .unwrap();
                    assert_ne!(replacement.id, filter.id);
                } else {
                    sdk.saved_browse_rename(
                        sdk.new_operation_token().unwrap(),
                        filter.id,
                        "Renamed".into(),
                    )
                    .await
                    .unwrap();
                }
                request
                    .reply
                    .send(directory(&library_id(), "movies"))
                    .unwrap();
            },
        );
        if delete {
            assert!(matches!(result, Err(SavedBrowseError::Missing)));
        } else {
            assert!(matches!(
                result,
                Err(SavedBrowseError::Sdk(SdkError::Stale))
            ));
        }
    }
}

#[tokio::test]
async fn storage_failure_keeps_definition_and_retry_input_reusable() {
    let (sdk, dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", "https://media.example.test"));
    let saved = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
        .await
        .unwrap();
    let before = std::fs::read(dir.path().join("saved-browse.json")).unwrap();
    let temporary = dir.path().join("saved-browse.json.tmp");
    std::fs::create_dir(&temporary).unwrap();
    assert!(matches!(
        sdk.saved_browse_rename(
            sdk.new_operation_token().unwrap(),
            saved.id,
            "Retry this name".into()
        )
        .await,
        Err(SavedBrowseError::Sdk(SdkError::Storage(_)))
    ));
    assert_eq!(
        std::fs::read(dir.path().join("saved-browse.json")).unwrap(),
        before
    );
    assert_eq!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await
            .unwrap(),
        vec![saved.clone()]
    );
    std::fs::remove_dir(temporary).unwrap();
    assert_eq!(
        sdk.saved_browse_rename(
            sdk.new_operation_token().unwrap(),
            saved.id,
            "Retry this name".into()
        )
        .await
        .unwrap()
        .name,
        "Retry this name"
    );
}

#[test]
fn queued_write_checks_scope_cancellation_and_handoff_at_the_physical_mutation() {
    for retire in ["scope", "cancel", "handoff"] {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let sdk = Sdk::with_handle(
                SdkConfig {
                    storage_dir: dir.path().to_path_buf(),
                    device_name: "queued-saved-filter".into(),
                },
                AuthStore::with_credential(Arc::new(MemoryCredential::default())),
                None,
                runtime.handle().clone(),
            );
            sdk.adopt_test_session(test_session("ada", "https://media.example.test"));
            let token = sdk.new_operation_token().unwrap();
            let (entered, entered_rx) = tokio::sync::oneshot::channel();
            let (release, release_rx) = std::sync::mpsc::channel();
            let blocker = runtime.handle().spawn_blocking(move || {
                let _ = entered.send(());
                let _ = release_rx.recv();
            });
            entered_rx.await.unwrap();
            let mut write = Box::pin(sdk.saved_browse_save(Arc::clone(&token), draft("Queued")));
            std::future::poll_fn(|context| {
                assert!(write.as_mut().poll(context).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            match retire {
                "scope" => {
                    sdk.adopt_test_session(test_session("grace", "https://media.example.test"))
                }
                "cancel" => token.cancel(),
                _ => sdk.inner.state.lock().unwrap().handoff_in_progress = true,
            }
            release.send(()).unwrap();
            blocker.await.unwrap();
            assert!(write.await.is_err());
            assert!(!dir.path().join("saved-browse.json").exists());
        });
    }
}

#[tokio::test]
async fn failed_account_handoff_keeps_previous_filters_and_query_definition() {
    struct Declined;
    #[async_trait::async_trait]
    impl SdkHooks for Declined {
        async fn before_profile_handoff(&self) -> bool {
            false
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let sdk = Sdk::new(
        SdkConfig {
            storage_dir: dir.path().to_path_buf(),
            device_name: "failed-handoff".into(),
        },
        Arc::new(MemoryCredential::default()),
        Some(Arc::new(Declined)),
    )
    .unwrap();
    sdk.adopt_test_session(test_session("ada", "https://media.example.test"));
    let token = sdk.new_operation_token().unwrap();
    let saved = sdk
        .saved_browse_save(Arc::clone(&token), draft("Cinema"))
        .await
        .unwrap();
    let result = sdk
        .activate_candidate(
            test_candidate("grace", "https://other.example.test", dir.path()),
            true,
        )
        .await;
    assert!(matches!(result, Err(SdkError::HandoffAborted)));
    assert_eq!(sdk.saved_browse_list(token).await.unwrap(), vec![saved]);
}

#[tokio::test]
async fn adopted_saved_owner_preserves_baseline_through_rename_storage_failure_and_deletion() {
    use crate::browse::BrowseCondition;
    use jellypilot_core::config::{BrowseFilterSettings, SettingsStore};

    let (url, mut requests, _server) = controlled_http_server().await;
    let (sdk, dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));
    let mut defaults = SettingsStore::load_in_dir(dir.path().to_path_buf()).unwrap();
    defaults
        .set_browse_filters(
            BrowseFilterSettings::default().with_sort(VideoLibrarySort::RecentlyAdded),
        )
        .unwrap();
    let ordinary_bytes = std::fs::read(dir.path().join("config.json")).unwrap();
    let filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
        .await
        .unwrap();
    let manager = sdk.new_operation_token().unwrap();
    let (opened, ()) = tokio::join!(
        sdk.open_saved_browser(Arc::clone(&manager), filter.id, BrowsePresentation::Tv),
        async {
            request(&mut requests)
                .await
                .reply
                .send(directory(&library_id(), "movies"))
                .unwrap();
        },
    );
    let session = opened.unwrap();
    manager.cancel();
    let initial = session.snapshot().unwrap();
    assert_eq!(initial.preferences, filter.preferences);
    assert_eq!(initial.saved.as_ref().unwrap().filter, filter);
    assert!(!initial.saved.as_ref().unwrap().modified);

    session.remove_condition(BrowseCondition::Genre).unwrap();
    let modified = session.snapshot().unwrap();
    assert!(modified.saved.as_ref().unwrap().modified);
    session.suspend().unwrap();
    session
        .set_presentation(BrowsePresentation::Desktop)
        .unwrap();
    session.set_presentation(BrowsePresentation::Tv).unwrap();
    assert_eq!(
        session.snapshot().unwrap().preferences,
        modified.preferences
    );
    sdk.saved_browse_rename(
        sdk.new_operation_token().unwrap(),
        filter.id,
        "Renamed".into(),
    )
    .await
    .unwrap();
    let renamed = session.snapshot().unwrap().saved.unwrap();
    assert_eq!(renamed.filter.name, "Renamed");
    assert_eq!(renamed.filter.preferences, filter.preferences);
    assert!(renamed.modified);

    let saved_path = dir.path().join("saved-browse.json");
    let stored = std::fs::read(&saved_path).unwrap();
    std::fs::write(&saved_path, "invalid saved storage").unwrap();
    assert!(matches!(
        sdk.saved_browse_list(sdk.new_operation_token().unwrap())
            .await,
        Err(SavedBrowseError::Sdk(SdkError::Storage(_))),
    ));
    assert!(!session.snapshot().unwrap().saved.unwrap().deleted);
    std::fs::write(&saved_path, stored).unwrap();
    sdk.saved_browse_delete(sdk.new_operation_token().unwrap(), filter.id)
        .await
        .unwrap();
    let deleted = session.snapshot().unwrap();
    assert!(deleted.saved.as_ref().unwrap().deleted);
    assert_eq!(deleted.preferences, modified.preferences);
    assert_eq!(
        deleted.saved.unwrap().filter.preferences,
        filter.preferences
    );
    session.clear_conditions().unwrap();
    assert!(session.snapshot().unwrap().saved.unwrap().deleted);
    assert_eq!(
        std::fs::read(dir.path().join("config.json")).unwrap(),
        ordinary_bytes
    );
}

#[tokio::test]
async fn confirmed_external_absence_reconciles_without_replacing_current_conditions() {
    let (url, mut requests, _server) = controlled_http_server().await;
    let (sdk, dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));
    let filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
        .await
        .unwrap();
    let (opened, ()) = tokio::join!(
        sdk.open_saved_browser(
            sdk.new_operation_token().unwrap(),
            filter.id,
            BrowsePresentation::Desktop
        ),
        async {
            request(&mut requests)
                .await
                .reply
                .send(directory(&library_id(), "movies"))
                .unwrap();
        },
    );
    let session = opened.unwrap();
    let before = session.snapshot().unwrap();
    let mut store =
        jellypilot_core::saved_browse::SavedBrowseStore::load_in_dir(dir.path().to_path_buf())
            .unwrap();
    store.remove(&filter.scope, filter.id).unwrap();
    assert!(sdk
        .saved_browse_list(sdk.new_operation_token().unwrap())
        .await
        .unwrap()
        .is_empty());
    let after = session.snapshot().unwrap();
    assert!(after.saved.unwrap().deleted);
    assert_eq!(after.preferences, before.preferences);
    assert_eq!(after.identity, before.identity);
    assert_eq!(after.viewport_revision, before.viewport_revision);
}

#[test]
fn saved_adoption_rechecks_delivery_after_completed_worker_waits_unpolled() {
    for retire in ["cancel", "scope", "handoff"] {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let (url, mut requests, _server) = controlled_http_server::<String>().await;
            let dir = tempfile::tempdir().unwrap();
            let sdk = Sdk::with_handle(
                SdkConfig {
                    storage_dir: dir.path().to_path_buf(),
                    device_name: "saved-delivery-fence".into(),
                },
                AuthStore::with_credential(Arc::new(MemoryCredential::default())),
                None,
                runtime.handle().clone(),
            );
            sdk.adopt_test_session(test_session("ada", &url));
            let filter = sdk
                .saved_browse_save(sdk.new_operation_token().unwrap(), draft("Cinema"))
                .await
                .unwrap();
            let manager = sdk.new_operation_token().unwrap();
            let mut open = Box::pin(sdk.open_saved_browser(
                Arc::clone(&manager),
                filter.id,
                BrowsePresentation::Desktop,
            ));
            let directory_request = tokio::select! {
                result = &mut open => panic!("directory has not replied: {}", result.is_ok()),
                request = request(&mut requests) => request,
            };

            // Keep the adoption worker queued while polling the directory
            // result. The second live token proves its independent lifetime
            // has been minted and the same poll queued the final worker.
            let (entered, entered_rx) = tokio::sync::oneshot::channel();
            let (release, release_rx) = std::sync::mpsc::channel();
            let blocker = runtime.handle().spawn_blocking(move || {
                entered.send(()).unwrap();
                release_rx.recv().unwrap();
            });
            entered_rx.await.unwrap();
            directory_request
                .reply
                .send(directory(&library_id(), "movies"))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let queued = {
                        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                        assert!(open.as_mut().poll(&mut context).is_pending());
                        sdk.inner
                            .state
                            .lock()
                            .unwrap()
                            .tokens
                            .values()
                            .flatten()
                            .filter(|token| token.strong_count() > 0)
                            .count()
                            == 2
                    };
                    if queued {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("final adoption worker queues");
            release.send(()).unwrap();
            blocker.await.unwrap();
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if sdk
                        .inner
                        .state
                        .lock()
                        .unwrap()
                        .browsers
                        .iter()
                        .any(|browser| browser.strong_count() > 0)
                    {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("worker constructs the complete owner");
            // There is only one blocking thread. Once this barrier runs,
            // the adoption worker has returned, but `open` remains unpolled.
            runtime.handle().spawn_blocking(|| ()).await.unwrap();
            assert!(
                requests.try_recv().is_err(),
                "undelivered owners must not start page requests"
            );
            match retire {
                "cancel" => manager.cancel(),
                "scope" => sdk.adopt_test_session(test_session("grace", &url)),
                _ => sdk.inner.state.lock().unwrap().handoff_in_progress = true,
            }
            assert!(matches!(
                (retire, open.await),
                ("cancel", Err(SavedBrowseError::Sdk(SdkError::Cancelled)))
                    | ("scope", Err(SavedBrowseError::Sdk(SdkError::Stale)))
                    | (
                        "handoff",
                        Err(SavedBrowseError::Sdk(SdkError::OperationInProgress))
                    )
            ));
            assert!(sdk
                .inner
                .state
                .lock()
                .unwrap()
                .browsers
                .iter()
                .all(|browser| browser.strong_count() == 0));
            assert!(requests.try_recv().is_err());
        });
    }
}

#[tokio::test]
async fn mixed_saved_filter_and_existing_preset_movies_filter_coexist_on_jellyfin() {
    let (url, mut requests, _server) = controlled_http_server().await;
    let (sdk, _dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));

    let movies_shadow_id = "00000000000000000000000000000010";
    let mixed_folder_id = "00000000000000000000000000000020";
    let mut movies_draft = draft("Existing Movies");
    movies_draft.library_id = movies_shadow_id.to_owned();
    let movies_filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), movies_draft)
        .await
        .unwrap();

    let mixed_draft = SavedBrowseDraft {
        name: "Mixed All".to_owned(),
        library_id: mixed_folder_id.to_owned(),
        collection_type: VideoLibraryKind::Mixed,
        library_name: "Mixed".to_owned(),
        preferences: BrowsePreferences::default(),
    };
    let mixed_filter = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), mixed_draft)
        .await
        .unwrap();

    // Realistic Jellyfin /UserViews response when presetViews=movies,tvshows:
    // preset-matched libraries return a shadow UserView ID while unmatched Mixed
    // libraries return a CollectionFolder with omitted CollectionType.
    let dir_json = serde_json::json!({
        "Items": [
            {"Id": movies_shadow_id, "Name": "Movies", "CollectionType": "movies", "Type": "UserView"},
            {"Id": mixed_folder_id, "Name": "Mixed", "Type": "CollectionFolder"}
        ]
    })
    .to_string();

    for (filter_id, expected_kind) in [
        (movies_filter.id, VideoLibraryKind::Movies),
        (mixed_filter.id, VideoLibraryKind::Mixed),
    ] {
        let dir_reply = dir_json.clone();
        let (resolved, ()) = tokio::join!(
            sdk.open_saved_browser(
                sdk.new_operation_token().unwrap(),
                filter_id,
                BrowsePresentation::Desktop
            ),
            async {
                let req = request(&mut requests).await;
                let line = req.headers.lines().next().unwrap_or_default();
                assert!(
                    line.contains("presetViews=movies") && line.contains("presetViews=tvshows"),
                    "Jellyfin directory refresh must keep Movies/TV presetViews: {line}"
                );
                req.reply.send(dir_reply).unwrap();
            },
        );
        let session = resolved.expect("saved filter should apply");
        let snapshot = session.snapshot().unwrap();
        assert_eq!(
            snapshot.saved.unwrap().filter.collection_type,
            expected_kind
        );
        let page = tokio::time::timeout(Duration::from_secs(5), requests.recv())
            .await
            .expect("browse page request arrives")
            .expect("fixture alive");
        let page_line = page.headers.lines().next().unwrap_or_default();
        if expected_kind == VideoLibraryKind::Mixed {
            assert!(
                page_line.contains("includeItemTypes=Movie")
                    && page_line.contains("Series")
                    && !page_line.to_ascii_lowercase().contains("mediatypes="),
                "Mixed browse should request Movie and Series without MediaTypes: {page_line}"
            );
        }
        session.close();
    }
}

#[tokio::test]
async fn boxsets_saved_filter_round_trips_and_collection_items_page_tracks_cursor_and_cancel() {
    let (url, mut requests, _server) = controlled_http_server().await;
    let (sdk, _dir) = test_sdk();
    sdk.adopt_test_session(test_session("ada", &url));

    let boxsets_folder_id = "00000000000000000000000000000025";
    let collection_id = "00000000000000000000000000000070";
    let draft = SavedBrowseDraft {
        name: "Collections View".to_owned(),
        library_id: boxsets_folder_id.to_owned(),
        collection_type: VideoLibraryKind::BoxSets,
        library_name: "Collections".to_owned(),
        preferences: BrowsePreferences::default(),
    };
    let saved = sdk
        .saved_browse_save(sdk.new_operation_token().unwrap(), draft)
        .await
        .unwrap();
    assert_eq!(saved.collection_type, VideoLibraryKind::BoxSets);

    let (resolved, ()) = tokio::join!(
        sdk.open_saved_browser(
            sdk.new_operation_token().unwrap(),
            saved.id,
            BrowsePresentation::Desktop
        ),
        async {
            let req = request(&mut requests).await;
            req.reply
                .send(directory(boxsets_folder_id, "boxsets"))
                .unwrap();
        },
    );
    let session = resolved.expect("boxsets saved filter should apply");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(
        snapshot.saved.unwrap().filter.collection_type,
        VideoLibraryKind::BoxSets
    );
    let page = tokio::time::timeout(Duration::from_secs(5), requests.recv())
        .await
        .expect("boxsets browse page arrives")
        .expect("fixture alive");
    let page_line = page.headers.lines().next().unwrap_or_default();
    assert!(
        page_line.contains("includeItemTypes=BoxSet")
            && !page_line.to_ascii_lowercase().contains("mediatypes="),
        "BoxSets browse should request BoxSet without MediaTypes: {page_line}"
    );
    let _ = page
        .reply
        .send(r#"{"Items":[],"TotalRecordCount":0}"#.to_owned());
    session.close();

    // Sdk::collection_items_page queries direct members without overriding SortBy and
    // advances next_start_index using raw server records.
    let (collection_page, ()) = tokio::join!(
        sdk.collection_items_page(
            sdk.new_operation_token().unwrap(),
            collection_id.to_owned(),
            0,
            2,
        ),
        async {
            let req = tokio::time::timeout(Duration::from_secs(5), requests.recv())
                .await
                .expect("collection items request arrives")
                .expect("fixture alive");
            let line = req.headers.lines().next().unwrap_or_default();
            assert!(
                line.contains(&format!("parentId={collection_id}"))
                    && line.contains("recursive=false")
                    && line.contains("includeItemTypes=Movie")
                    && line.contains("Episode")
                    && line.contains("BoxSet")
                    && !line.to_ascii_lowercase().contains("sortby=")
                    && !line.to_ascii_lowercase().contains("sortorder="),
                "unexpected collection items request: {line}"
            );
            req.reply
                .send(
                    serde_json::json!({
                        "Items": [
                            {"Name": "Malformed"},
                            {"Id": "00000000000000000000000000000031", "Name": "First Movie", "Type": "Movie"}
                        ],
                        "TotalRecordCount": 5,
                        "StartIndex": 0
                    })
                    .to_string(),
                )
                .unwrap();
        },
    );
    let collection_page = collection_page.expect("collection items page succeeds");
    assert_eq!(collection_page.collection_id, collection_id);
    assert_eq!(collection_page.start_index, 0);
    assert_eq!(collection_page.next_start_index, 2);
    assert_eq!(collection_page.total_record_count, 5);
    assert!(collection_page.has_more);
    assert_eq!(collection_page.items.len(), 1);
    assert_eq!(collection_page.items[0].name, "First Movie");

    // Cancelling the OperationToken cancels an in-flight collection_items_page call.
    let cancel_token = sdk.new_operation_token().unwrap();
    let (cancelled, ()) = tokio::join!(
        sdk.collection_items_page(Arc::clone(&cancel_token), collection_id.to_owned(), 2, 2,),
        async {
            let _req = tokio::time::timeout(Duration::from_secs(5), requests.recv())
                .await
                .expect("second collection items request arrives")
                .expect("fixture alive");
            cancel_token.cancel();
        },
    );
    assert_eq!(cancelled.unwrap_err(), SdkError::Cancelled);
}
