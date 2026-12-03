//! Translation of Jellyfin remote-control commands (Play/Playstate/General)
//! into playback intents and play actions. Sunk from the iced playback
//! surface (ADR 0029): display-free and pure so both frontends share it.

use jellypilot_session::{GeneralCommand, JellyfinCommand, PlayRequest, PlaystateRequest};

use jellypilot_sdk::remote::{translate_remote_command, RemoteCommand};

use crate::playback::PlaybackSelection;
use crate::playback_session::{AdjacentDirection, PlaybackIntent, SessionView, TracksView};

/// One translated remote-control command: either a playback intent applied to
/// the active session, or a request to resolve and play an item.
#[derive(Clone)]
pub enum RemoteCommandAction {
  Intent(RemotePlaybackIntent),
  Play {
    item_id: String,
    start_position_ticks: Option<i64>,
    selection: PlaybackSelection,
  },
}

/// Playback intent expressed in the provider's wire vocabulary (track indices
/// are provider stream indices until mapped onto MPV track ids).
#[derive(Clone, Copy)]
pub enum RemotePlaybackIntent {
  SetPaused(bool),
  TogglePaused,
  Seek(f64),
  SetVolume(f64),
  SetMuted(bool),
  SelectAudioStream(i64),
  SelectSubtitleStream(Option<i64>),
  Stop,
  PlayAdjacent(AdjacentDirection),
}

impl RemotePlaybackIntent {
  /// Maps provider stream indices onto the session's current MPV track ids;
  /// `None` when the required track mapping is not loaded.
  #[must_use]
  pub fn into_playback_intent(self, playback: &SessionView) -> Option<PlaybackIntent> {
    match self {
      Self::SetPaused(paused) => Some(PlaybackIntent::SetPaused(paused)),
      Self::TogglePaused => Some(PlaybackIntent::TogglePaused),
      Self::Seek(position) => Some(PlaybackIntent::Seek(position)),
      Self::SetVolume(volume) => Some(PlaybackIntent::SetVolume(volume)),
      Self::SetMuted(muted) => Some(PlaybackIntent::SetMuted(muted)),
      Self::SelectAudioStream(index) => {
        provider_track_id(playback, "audio", index).map(PlaybackIntent::SelectAudioTrack)
      }
      Self::SelectSubtitleStream(None) => Some(PlaybackIntent::SelectSubtitleTrack(None)),
      Self::SelectSubtitleStream(Some(index)) => provider_track_id(playback, "sub", index)
        .map(|id| PlaybackIntent::SelectSubtitleTrack(Some(id))),
      Self::Stop => Some(PlaybackIntent::Stop),
      Self::PlayAdjacent(direction) => Some(PlaybackIntent::PlayAdjacent(direction)),
    }
  }

  /// True when the intent ends or replaces the current item, invalidating any
  /// in-flight remote play resolution.
  #[must_use]
  pub const fn invalidates_remote_play(self) -> bool {
    matches!(self, Self::Stop | Self::PlayAdjacent(_))
  }
}

/// Translates a Jellyfin remote-control command into a playback action.
/// `playback` supplies the current mute state for toggle commands.
#[must_use]
pub fn remote_command_action(
  command: JellyfinCommand,
  playback: &SessionView,
) -> Option<RemoteCommandAction> {
  project_remote_command(
    translate_remote_command(command)?,
    playback.now_playing.as_ref().map(|playing| playing.muted),
  )
}

#[must_use]
pub fn remote_play_action(request: PlayRequest) -> Option<RemoteCommandAction> {
  project_remote_command(
    translate_remote_command(JellyfinCommand::Play(request))?,
    None,
  )
}

#[must_use]
pub fn remote_playstate_action(request: PlaystateRequest) -> Option<RemoteCommandAction> {
  project_remote_command(
    translate_remote_command(JellyfinCommand::Playstate(request))?,
    None,
  )
}

#[must_use]
pub fn remote_general_action(
  request: GeneralCommand,
  muted: Option<bool>,
) -> Option<RemoteCommandAction> {
  project_remote_command(
    translate_remote_command(JellyfinCommand::GeneralCommand(request))?,
    muted,
  )
}

fn project_remote_command(
  command: RemoteCommand,
  muted: Option<bool>,
) -> Option<RemoteCommandAction> {
  let intent = match command {
    RemoteCommand::Start {
      item_id,
      start_position_ticks,
      media_source_id,
      audio_stream_index,
      subtitle_stream_index,
    } => {
      return Some(RemoteCommandAction::Play {
        item_id,
        start_position_ticks,
        selection: PlaybackSelection {
          media_source_id,
          audio_stream_index,
          subtitle_stream_index,
        },
      });
    }
    RemoteCommand::Pause => RemotePlaybackIntent::SetPaused(true),
    RemoteCommand::Resume => RemotePlaybackIntent::SetPaused(false),
    RemoteCommand::TogglePause => RemotePlaybackIntent::TogglePaused,
    RemoteCommand::Stop => RemotePlaybackIntent::Stop,
    RemoteCommand::Seek { seconds } => RemotePlaybackIntent::Seek(seconds),
    RemoteCommand::Next => RemotePlaybackIntent::PlayAdjacent(AdjacentDirection::Next),
    RemoteCommand::Previous => RemotePlaybackIntent::PlayAdjacent(AdjacentDirection::Previous),
    RemoteCommand::SetVolume { volume } => RemotePlaybackIntent::SetVolume(volume),
    RemoteCommand::ToggleMute => RemotePlaybackIntent::SetMuted(!muted?),
    RemoteCommand::SetAudioTrack { index } => {
      RemotePlaybackIntent::SelectAudioStream(i64::from(index))
    }
    RemoteCommand::SetSubtitleTrack { index } => {
      RemotePlaybackIntent::SelectSubtitleStream((index >= 0).then_some(i64::from(index)))
    }
  };
  Some(RemoteCommandAction::Intent(intent))
}

/// Resolves a provider stream index to the session's current MPV track id.
#[must_use]
fn provider_track_id(playback: &SessionView, track_type: &str, provider_index: i64) -> Option<i64> {
  let TracksView::Ready { tracks, .. } = &playback.tracks else {
    return None;
  };
  tracks
    .iter()
    .find(|track| {
      track.track_type == track_type && track.provider_index.map(i64::from) == Some(provider_index)
    })
    .map(|track| track.id)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::playback::{NowPlayingItem, TrackInfo};
  use crate::playback_session::{NowPlayingView, PlaybackSession};

  fn general_action(
    name: &str,
    arguments: Option<serde_json::Value>,
    muted: Option<bool>,
  ) -> Option<RemoteCommandAction> {
    remote_general_action(
      GeneralCommand {
        name: name.to_owned(),
        arguments,
      },
      muted,
    )
  }

  #[test]
  fn remote_general_commands_clamp_volume_and_parse_wire_indices() {
    for (value, expected) in [
      (serde_json::json!("52.5"), 52.5),
      (serde_json::json!(125), 100.0),
      (serde_json::json!(-5), 0.0),
    ] {
      assert!(matches!(
        general_action("SetVolume", Some(serde_json::json!({ "Volume": value })), None),
        Some(RemoteCommandAction::Intent(RemotePlaybackIntent::SetVolume(volume)))
          if volume == expected
      ));
    }
    assert!(general_action("ToggleMute", None, None).is_none());
    assert!(matches!(
      general_action(
        "SetAudioStreamIndex",
        Some(serde_json::json!({ "Index": "4" })),
        None
      ),
      Some(RemoteCommandAction::Intent(
        RemotePlaybackIntent::SelectAudioStream(4)
      ))
    ));
    assert!(matches!(
      general_action(
        "SetSubtitleStreamIndex",
        Some(serde_json::json!({ "Index": -1 })),
        None
      ),
      Some(RemoteCommandAction::Intent(
        RemotePlaybackIntent::SelectSubtitleStream(None)
      ))
    ));
    assert!(matches!(
      general_action(
        "SetSubtitleStreamIndex",
        Some(serde_json::json!({ "Index": 7 })),
        None
      ),
      Some(RemoteCommandAction::Intent(
        RemotePlaybackIntent::SelectSubtitleStream(Some(7))
      ))
    ));
  }

  #[test]
  fn provider_stream_index_maps_to_current_mpv_track_id_and_rejects_unloaded_tracks() {
    let mut playback = PlaybackSession::default().view();
    assert!(RemotePlaybackIntent::SelectAudioStream(4)
      .into_playback_intent(&playback)
      .is_none());

    playback.tracks = TracksView::Ready {
      tracks: vec![
        TrackInfo {
          id: 2,
          codec: None,
          subtitle_role: None,
          track_type: "audio".to_owned(),
          title: None,
          language: None,
          selected: false,
          provider_index: Some(4),
        },
        TrackInfo {
          id: 6,
          codec: None,
          subtitle_role: None,
          track_type: "sub".to_owned(),
          title: None,
          language: None,
          selected: false,
          provider_index: Some(7),
        },
      ],
      audio: None,
      subtitle: None,
    };

    assert!(matches!(
      RemotePlaybackIntent::SelectAudioStream(4).into_playback_intent(&playback),
      Some(PlaybackIntent::SelectAudioTrack(2))
    ));
    assert!(matches!(
      RemotePlaybackIntent::SelectSubtitleStream(Some(7)).into_playback_intent(&playback),
      Some(PlaybackIntent::SelectSubtitleTrack(Some(6)))
    ));
    assert!(RemotePlaybackIntent::SelectSubtitleStream(Some(99))
      .into_playback_intent(&playback)
      .is_none());
  }

  #[test]
  fn toggle_mute_uses_the_sessions_current_mute_state() {
    let mut playback = PlaybackSession::default().view();
    let toggle = || {
      JellyfinCommand::GeneralCommand(GeneralCommand {
        name: "ToggleMute".to_owned(),
        arguments: None,
      })
    };
    assert!(remote_command_action(toggle(), &playback).is_none());

    playback.now_playing = Some(NowPlayingView {
      item: NowPlayingItem {
        item_id: "episode-1".to_owned(),
        title: "Pilot".to_owned(),
        item_type: "Episode".to_owned(),
        series_id: None,
        runtime_seconds: Some(1_800.0),
        start_position_seconds: 0.0,
        play_method: "Transcode".to_owned(),
        original_language: None,
      },
      paused: false,
      position_seconds: 0.0,
      duration_seconds: Some(1_800.0),
      volume: 75.0,
      muted: true,
    });

    assert!(matches!(
      remote_command_action(toggle(), &playback),
      Some(RemoteCommandAction::Intent(RemotePlaybackIntent::SetMuted(
        false
      )))
    ));
  }
}
