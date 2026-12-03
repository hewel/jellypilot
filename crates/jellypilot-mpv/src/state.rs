//! Portable MPV transport state and collection.

use serde::{Deserialize, Serialize};

use crate::{MpvClient, MpvError, PropertyValue};

/// Player transport state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
  pub connected: bool,
  pub paused: bool,
  pub muted: bool,
  pub time_pos: f64,
  pub duration: f64,
  pub volume: f64,
}

impl Default for PlayerState {
  fn default() -> Self {
    Self {
      connected: false,
      paused: true,
      muted: false,
      time_pos: 0.0,
      duration: 0.0,
      volume: 100.0,
    }
  }
}

/// Authoritative transport snapshot maintained from MPV property observations.
#[derive(Debug, Clone, Copy, Default)]
pub struct TransportSnapshot {
  connected: bool,
  paused: bool,
  muted: bool,
  time_pos: f64,
  volume: f64,
  observed_duration: Option<f64>,
}

impl TransportSnapshot {
  /// Record one observed MPV property change.
  pub fn apply_property(&mut self, property_name: &str, data: &serde_json::Value) {
    match property_name {
      "pause" => {
        if let Some(paused) = data.as_bool() {
          self.paused = paused;
          self.connected = true;
        }
      }
      "volume" => {
        if let Some(volume) = data.as_f64() {
          if volume.is_finite() && volume >= 0.0 {
            self.volume = volume;
            self.connected = true;
          }
        }
      }
      "mute" => {
        if let Some(muted) = data.as_bool() {
          self.muted = muted;
          self.connected = true;
        }
      }
      "time-pos" => {
        if let Some(position) = data.as_f64() {
          if position.is_finite() {
            self.time_pos = position;
            self.connected = true;
          }
        }
      }
      "duration" => {
        self.observed_duration = match data.as_f64() {
          Some(duration) if duration.is_finite() && duration >= 0.0 => Some(duration),
          _ => None,
        };
        self.connected = true;
      }
      _ => {}
    }
  }

  /// Drop stale transport state when playback disconnects or goes idle.
  pub fn clear(&mut self) {
    *self = Self::default();
  }

  /// Mark transport connected before the first property observation arrives.
  pub fn mark_connected(&mut self) {
    self.connected = true;
  }

  /// Return the current muted state.
  pub fn muted(&self) -> bool {
    self.muted
  }

  /// Re-seed transport for a newly started playback session.
  pub fn reset_for_new_session(&mut self, start_position_seconds: f64) {
    *self = Self {
      connected: true,
      paused: false,
      muted: self.muted,
      time_pos: if start_position_seconds.is_finite() {
        start_position_seconds.max(0.0)
      } else {
        0.0
      },
      volume: self.volume,
      observed_duration: None,
    };
  }

  /// Project the snapshot, falling back to the media runtime for duration.
  pub fn project(&self, media_runtime_seconds: Option<f64>) -> PlayerState {
    let duration = self
      .observed_duration
      .filter(|duration| duration.is_finite() && *duration >= 0.0)
      .or_else(|| media_runtime_seconds.filter(|runtime| runtime.is_finite() && *runtime >= 0.0))
      .unwrap_or(0.0);

    PlayerState {
      connected: self.connected,
      paused: self.paused,
      muted: self.muted,
      time_pos: self.time_pos,
      duration,
      volume: self.volume,
    }
  }
}

type PropertyQueryResult = Result<PropertyValue, MpvError>;

/// A best-effort MPV property sample with connectivity kept separate from
/// individual property availability.
///
/// MPV can reject a valid property query while its IPC connection remains
/// healthy (for example, `duration` for a live stream). Consumers should merge
/// this sample over their last coherent state instead of replacing missing
/// values with transport defaults.
#[derive(Debug, Clone)]
pub struct PlayerStateSample {
  connected: bool,
  paused: Option<bool>,
  muted: Option<bool>,
  time_pos: Option<f64>,
  duration: Option<f64>,
  volume: Option<f64>,
}

impl PlayerStateSample {
  fn disconnected() -> Self {
    Self {
      connected: false,
      paused: None,
      muted: None,
      time_pos: None,
      duration: None,
      volume: None,
    }
  }

  /// Whether MPV's IPC transport remained connected after the sample.
  pub fn is_connected(&self) -> bool {
    self.connected
  }

  /// Merge successfully observed properties over a previous coherent state.
  pub fn merge(self, previous: &PlayerState) -> PlayerState {
    if !self.connected {
      return PlayerState::default();
    }

    PlayerState {
      connected: true,
      paused: self.paused.unwrap_or(previous.paused),
      muted: self.muted.unwrap_or(previous.muted),
      time_pos: self.time_pos.unwrap_or(previous.time_pos),
      duration: self.duration.unwrap_or(previous.duration),
      volume: self.volume.unwrap_or(previous.volume),
    }
  }
}

struct PropertySample {
  paused: PropertyQueryResult,
  time_pos: PropertyQueryResult,
  duration: PropertyQueryResult,
  volume: PropertyQueryResult,
  muted: PropertyQueryResult,
}

impl PropertySample {
  fn transport_is_healthy(&self) -> bool {
    [
      &self.paused,
      &self.time_pos,
      &self.duration,
      &self.volume,
      &self.muted,
    ]
    .into_iter()
    .all(|result| matches!(result, Ok(_) | Err(MpvError::CommandFailed)))
  }

  fn into_sample(self, connected: bool) -> PlayerStateSample {
    let paused = match self.paused {
      Ok(PropertyValue::Bool(paused)) => Some(paused),
      Ok(_) => None,
      Err(error) => {
        log::warn!("Failed to get pause property: {error}");
        None
      }
    };
    let time_pos = match self.time_pos {
      Ok(PropertyValue::Number(position)) if position.is_finite() => Some(position),
      Ok(_) => None,
      Err(error) => {
        log::warn!("Failed to get time-pos property: {error}");
        None
      }
    };
    let duration = match self.duration {
      Ok(PropertyValue::Number(duration)) if duration.is_finite() => Some(duration),
      Ok(_) => None,
      Err(error) => {
        log::warn!("Failed to get duration property: {error}");
        None
      }
    };
    let volume = match self.volume {
      Ok(PropertyValue::Number(volume)) if volume.is_finite() && volume >= 0.0 => Some(volume),
      Ok(_) => None,
      Err(error) => {
        log::warn!("Failed to get volume property: {error}");
        None
      }
    };
    let muted = match self.muted {
      Ok(PropertyValue::Bool(muted)) => Some(muted),
      Ok(_) => None,
      Err(error) => {
        log::warn!("Failed to get mute property: {error}");
        None
      }
    };

    PlayerStateSample {
      connected,
      paused,
      muted,
      time_pos,
      duration,
      volume,
    }
  }
}

/// Collect a partial state sample directly from MPV properties.
pub async fn collect_player_state_sample(mpv: &MpvClient) -> PlayerStateSample {
  if !mpv.is_connected() {
    return PlayerStateSample::disconnected();
  }

  let (paused_res, time_pos_res, duration_res, volume_res, muted_res) = tokio::join!(
    mpv.get_property("pause"),
    mpv.get_property("time-pos"),
    mpv.get_property("duration"),
    mpv.get_property("volume"),
    mpv.get_property("mute"),
  );

  let sample = PropertySample {
    paused: paused_res,
    time_pos: time_pos_res,
    duration: duration_res,
    volume: volume_res,
    muted: muted_res,
  };
  let connected = sample.transport_is_healthy() && mpv.is_connected();
  sample.into_sample(connected)
}

/// Collect the current state directly from MPV properties.
///
/// Callers that retain transport state should prefer
/// [`collect_player_state_sample`] and merge it over their last coherent value.
pub async fn collect_player_state(mpv: &MpvClient) -> PlayerState {
  collect_player_state_sample(mpv)
    .await
    .merge(&PlayerState::default())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn transport_snapshot_projects_observations_fallbacks_reseed_and_clear() {
    let mut snapshot = TransportSnapshot::default();
    snapshot.apply_property("chapter", &serde_json::json!(3));
    assert!(!snapshot.project(None).connected);

    snapshot.mark_connected();
    assert!(snapshot.project(None).connected);
    assert_eq!(snapshot.project(None).duration, 0.0);
    assert_eq!(snapshot.project(Some(1500.0)).duration, 1500.0);

    for invalid in [
      serde_json::json!(-1.0),
      serde_json::json!(f64::NAN),
      serde_json::json!(f64::INFINITY),
      serde_json::json!(null),
    ] {
      snapshot.apply_property("duration", &invalid);
      assert_eq!(snapshot.project(Some(1500.0)).duration, 1500.0);
    }

    for (name, value) in [
      ("pause", serde_json::json!(true)),
      ("pause", serde_json::json!(null)),
      ("mute", serde_json::json!(true)),
      ("time-pos", serde_json::json!(42.5)),
      ("time-pos", serde_json::json!("later")),
      ("duration", serde_json::json!(1420.0)),
      ("volume", serde_json::json!(130.0)),
      ("volume", serde_json::json!(-5.0)),
      ("volume", serde_json::json!(f64::NAN)),
    ] {
      snapshot.apply_property(name, &value);
    }
    let player = snapshot.project(Some(60.0));
    assert!(player.connected && player.paused && player.muted);
    assert_eq!(
      (player.time_pos, player.duration, player.volume),
      (42.5, 1420.0, 130.0)
    );

    snapshot.reset_for_new_session(120.0);
    let reseeded = snapshot.project(Some(1500.0));
    assert!(reseeded.connected && !reseeded.paused && reseeded.muted);
    assert_eq!(
      (reseeded.time_pos, reseeded.duration, reseeded.volume),
      (120.0, 1500.0, 130.0)
    );
    for bad_start in [f64::NAN, -5.0] {
      snapshot.reset_for_new_session(bad_start);
      assert_eq!(snapshot.project(None).time_pos, 0.0);
    }

    snapshot.clear();
    let cleared = snapshot.project(Some(1500.0));
    assert!(!cleared.connected && !cleared.paused && !cleared.muted);
    assert_eq!(
      (cleared.time_pos, cleared.volume, cleared.duration),
      (0.0, 0.0, 1500.0)
    );
  }

  #[test]
  fn property_sample_merges_partial_observations_and_clears_when_disconnected() {
    let base = || PropertySample {
      paused: Ok(PropertyValue::Bool(false)),
      time_pos: Ok(PropertyValue::Number(42.5)),
      duration: Ok(PropertyValue::Number(1420.0)),
      volume: Ok(PropertyValue::Number(64.0)),
      muted: Ok(PropertyValue::Bool(false)),
    };
    let previous = PlayerState {
      connected: true,
      paused: true,
      muted: true,
      time_pos: 5.0,
      duration: 900.0,
      volume: 12.0,
    };

    assert!(
      base()
        .into_sample(true)
        .merge(&PlayerState::default())
        .connected
    );

    let mut partial = base();
    partial.duration = Err(MpvError::CommandFailed);
    assert!(partial.transport_is_healthy());
    let merged = partial.into_sample(true).merge(&previous);
    assert!(merged.connected && !merged.paused);
    assert_eq!(
      (merged.time_pos, merged.duration, merged.volume),
      (42.5, 900.0, 64.0)
    );

    let mut timed_out = base();
    timed_out.duration = Err(MpvError::IpcTimeout);
    assert!(!timed_out.transport_is_healthy());
    let disconnected = timed_out.into_sample(false).merge(&previous);
    assert!(!disconnected.connected);
    assert_eq!(disconnected.time_pos, 0.0);
  }
}
