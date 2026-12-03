//! Bounded collection metadata for the featured item and the current playback item.

use std::collections::HashMap;
use std::sync::Arc;

use iced::{task, Task};
use jellypilot_core::collections::{collection_target, CollectionTarget};
use jellypilot_core::request_gate::SessionToken;
use jellypilot_media_server::{VideoLibraryItem, VideoUserDataUpdate};
use jellypilot_mpv::playback::Playable;

use super::accounts;
use super::message::Message;
use super::personal_lists;
use super::state::{Destination, FullUi, State};

#[derive(Clone, Copy)]
pub(crate) enum Source {
  Hero,
  NowPlaying,
}

pub(crate) struct Controls {
  pub favorite: Option<bool>,
  pub watchlisted: Option<bool>,
  pub favorite_action: Option<Message>,
  pub watchlist_action: Option<Message>,
  pub favorite_label: String,
  pub watchlist_label: String,
}

struct Entry {
  generation: u64,
  is_series: bool,
  item: Option<VideoLibraryItem>,
  pending: Option<task::Handle>,
  confirmed_during_load: Option<VideoUserDataUpdate>,
}

impl Drop for Entry {
  fn drop(&mut self) {
    if let Some(handle) = &self.pending {
      handle.abort();
    }
  }
}

#[derive(Default)]
pub(crate) struct Surface {
  session: Option<SessionToken>,
  entries: HashMap<String, Entry>,
}

#[derive(Clone)]
pub(crate) enum CollectionMessage {
  Loaded {
    session: SessionToken,
    generation: u64,
    item_id: String,
    result: Result<Vec<VideoLibraryItem>, String>,
  },
  Favorite {
    session: SessionToken,
    item_id: String,
    favorite: bool,
  },
  Watchlist {
    session: SessionToken,
    item_id: String,
    watchlisted: bool,
  },
}

fn hero_target(home: &super::home::Surface) -> Option<CollectionTarget<'_>> {
  let item = home.data.featured_item()?;
  collection_target(&item.id, &item.item_type, item.series_id.as_deref())
}

fn playing_target(playback: &super::playback::Surface) -> Option<CollectionTarget<'_>> {
  let now = playback.view.now_playing.as_ref()?;
  let playable = playback.playable.as_ref()?;
  if playable.item_id() != now.item.item_id {
    return None;
  }
  match playable {
    Playable::Library(item) => {
      collection_target(&item.id, &item.item_type, item.series_id.as_deref())
    }
    Playable::Detail(item) => {
      collection_target(&item.id, &item.item_type, item.series_id.as_deref())
    }
    Playable::Media(item) => {
      collection_target(&item.id, &item.item_type, item.series_id.as_deref())
    }
  }
}

fn target(state: &State, source: Source) -> Option<CollectionTarget<'_>> {
  match source {
    Source::Hero => hero_target(&state.full.as_ref()?.home),
    Source::NowPlaying => playing_target(&state.playback),
  }
}

pub(crate) fn controls(state: &State, source: Source) -> Controls {
  let current = target(state, source);
  let session = state.kernel.request_gate.current_session();
  let full = state.full.as_ref();
  let entry = current.and_then(|target| {
    full
      .filter(|full| full.collections.session == Some(session))?
      .collections
      .entries
      .get(target.item_id)
  });
  let item = entry.and_then(|entry| entry.item.as_ref());
  let favorite = item.map(|item| item.favorite);
  let watchlisted = full.and_then(|full| {
    item
      .filter(|_| full.personal_lists.membership_loaded)
      .map(|item| full.personal_lists.watchlist_ids.contains(&item.id))
  });
  let busy = current.is_some_and(|target| super::item_actions::busy(&state.kernel, target.item_id));
  let enabled = !busy
    && !accounts::content_mutations_blocked(&state.kernel)
    && !state.shell.quit_requested
    && state.kernel.client.is_some();
  let favorite_action = item.filter(|_| enabled).map(|item| {
    Message::Collections(CollectionMessage::Favorite {
      session,
      item_id: item.id.clone(),
      favorite: !item.favorite,
    })
  });
  let watchlist_action = item.filter(|_| enabled).and_then(|item| {
    watchlisted.map(|value| {
      Message::Collections(CollectionMessage::Watchlist {
        session,
        item_id: item.id.clone(),
        watchlisted: !value,
      })
    })
  });
  let is_series = current.is_some_and(|target| target.is_series);
  let unavailable = if entry.is_some_and(|entry| entry.pending.is_some()) {
    "collection-loading"
  } else {
    "collection-unavailable"
  };
  let favorite_label = state.t(if busy {
    "collection-updating"
  } else {
    match (favorite, is_series) {
      (Some(true), true) => "collection-series-unfavorite",
      (Some(false), true) => "collection-series-favorite",
      (Some(true), false) => "collection-movie-unfavorite",
      (Some(false), false) => "collection-movie-favorite",
      (None, _) => unavailable,
    }
  });
  let watchlist_label = state.t(if busy {
    "collection-updating"
  } else {
    match (watchlisted, is_series) {
      (Some(true), true) => "collection-series-watchlist-remove",
      (Some(false), true) => "collection-series-watchlist-add",
      (Some(true), false) => "collection-movie-watchlist-remove",
      (Some(false), false) => "collection-movie-watchlist-add",
      (None, _) => unavailable,
    }
  });
  Controls {
    favorite,
    watchlisted,
    favorite_action,
    watchlist_action,
    favorite_label,
    watchlist_label,
  }
}

/// Admits at most two metadata requests for the currently presented collection targets.
pub(crate) fn reconcile(state: &mut State) -> Task<Message> {
  let Some(full) = state.full.as_mut() else {
    return Task::none();
  };
  let session = state.kernel.request_gate.current_session();
  if full.collections.session != Some(session) || state.kernel.client.is_none() {
    full.collections = Surface {
      session: Some(session),
      ..Surface::default()
    };
  }
  let mut tasks = Vec::new();
  let desired = [hero_target(&full.home), playing_target(&state.playback)];
  full
    .collections
    .entries
    .retain(|id, _| desired.iter().flatten().any(|target| target.item_id == id));
  if !state.shell.images_visible || accounts::content_mutations_blocked(&state.kernel) {
    return Task::batch(tasks);
  }
  let Some(client) = state.kernel.client.as_ref() else {
    return Task::batch(tasks);
  };
  for target in desired.into_iter().flatten() {
    if full.collections.entries.contains_key(target.item_id)
      || super::item_actions::busy(&state.kernel, target.item_id)
    {
      continue;
    }
    let generation = state.watchlist.next_generation();
    let item_id = target.item_id.to_owned();
    let result_id = item_id.clone();
    let request_id = item_id.clone();
    let client = Arc::clone(client);
    let (task, pending) = Task::perform(
      async move {
        client
          .library()
          .video_items_by_ids(vec![request_id])
          .await
          .map_err(|error| error.to_string())
      },
      move |result| {
        Message::Collections(CollectionMessage::Loaded {
          session,
          generation,
          item_id: result_id,
          result,
        })
      },
    )
    .abortable();
    full.collections.entries.insert(
      item_id,
      Entry {
        generation,
        is_series: target.is_series,
        item: None,
        pending: Some(pending),
        confirmed_during_load: None,
      },
    );
    tasks.push(task);
  }
  Task::batch(tasks)
}

pub(crate) fn apply_confirmed(surface: &mut Surface, update: &VideoUserDataUpdate) {
  if let Some(entry) = surface.entries.get_mut(&update.item_id) {
    if let Some(item) = &mut entry.item {
      item.favorite = update.favorite;
      item.played = update.played;
    }
    if entry.pending.is_some() {
      entry.confirmed_during_load = Some(update.clone());
    }
  }
}

pub(crate) fn invalidate(state: &mut State) {
  if let Some(full) = state.full.as_mut() {
    full.collections.entries.clear();
  }
}

pub(crate) fn update(state: &mut State, message: CollectionMessage) -> Task<Message> {
  if let CollectionMessage::Loaded {
    session,
    generation,
    item_id,
    result,
  } = message
  {
    if !state.kernel.request_gate.is_current_session(session) {
      return Task::none();
    }
    let Some(entry) = state.full.as_mut().and_then(|full| {
      full
        .collections
        .entries
        .get_mut(&item_id)
        .filter(|entry| entry.generation == generation)
    }) else {
      return Task::none();
    };
    entry.pending = None;
    match result {
      Ok(items) => {
        entry.item = items.into_iter().find(|item| {
          item.id == item_id
            && item
              .item_type
              .eq_ignore_ascii_case(if entry.is_series { "series" } else { "movie" })
        });
        if let (Some(item), Some(update)) = (&mut entry.item, entry.confirmed_during_load.take()) {
          item.favorite = update.favorite;
          item.played = update.played;
        }
      }
      Err(error) => {
        tracing::warn!(error = %jellypilot_core::diagnostics::sanitize_message(&error), "Collection metadata request failed");
      }
    }
    return Task::none();
  }
  let (session, item_id) = match &message {
    CollectionMessage::Favorite {
      session, item_id, ..
    }
    | CollectionMessage::Watchlist {
      session, item_id, ..
    } => (*session, item_id),
    CollectionMessage::Loaded { .. } => return Task::none(),
  };
  if !state.kernel.request_gate.is_current_session(session) || state.shell.quit_requested {
    return Task::none();
  }
  let Some(full) = state.full.as_mut() else {
    return Task::none();
  };
  if super::item_actions::busy(&state.kernel, item_id) {
    return Task::none();
  }
  match message {
    CollectionMessage::Favorite {
      item_id, favorite, ..
    } => {
      if !favorite_is_known(full, &state.shell.destination, session, &item_id) {
        return Task::none();
      }
      super::item_actions::start_server(
        state,
        item_id,
        if favorite {
          jellypilot_media_server::VideoUserDataAction::Favorite
        } else {
          jellypilot_media_server::VideoUserDataAction::Unfavorite
        },
        super::item_actions::Origin::Other,
      )
    }
    CollectionMessage::Watchlist { watchlisted, .. } => {
      if full.collections.session != Some(session) {
        return Task::none();
      }
      let Some(item) = full
        .collections
        .entries
        .get(item_id)
        .and_then(|entry| entry.item.as_ref())
      else {
        return Task::none();
      };
      if !full.personal_lists.membership_loaded
        || full.personal_lists.watchlist_ids.contains(&item.id) == watchlisted
      {
        return Task::none();
      }
      let item = item.clone();
      super::item_actions::update(
        state,
        super::item_actions::Message::WatchlistToggle(Box::new(item)),
      )
    }
    CollectionMessage::Loaded { .. } => Task::none(),
  }
}

fn favorite_is_known(
  full: &FullUi,
  destination: &Destination,
  session: SessionToken,
  item_id: &str,
) -> bool {
  if full.collections.session == Some(session)
    && full
      .collections
      .entries
      .get(item_id)
      .is_some_and(|entry| entry.item.is_some())
  {
    return true;
  }
  match destination {
    Destination::Library { .. } | Destination::Search(_) => {
      let jellypilot_core::browse_model::LibraryBrowseView::Ready { visible_items, .. } =
        &full.browse.view
      else {
        return false;
      };
      visible_items
        .iter()
        .any(|slot| slot.item.as_ref().is_some_and(|item| item.id == item_id))
    }
    Destination::PersonalLists(route) => {
      let lists = &full.personal_lists;
      let pages: &[&personal_lists::ListPage] = match route {
        personal_lists::Route::Overview => &[&lists.favorites, &lists.watchlist, &lists.history],
        personal_lists::Route::Favorites => &[&lists.favorites],
        personal_lists::Route::Watchlist => &[&lists.watchlist],
        personal_lists::Route::History => &[&lists.history],
      };
      pages.iter().any(|page| {
        page
          .entries
          .iter()
          .any(|entry| entry.item.as_ref().is_some_and(|item| item.id == item_id))
      })
    }
    _ => false,
  }
}
