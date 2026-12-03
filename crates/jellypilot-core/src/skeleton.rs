//! Display-free skeleton shimmer phase math shared by the frontend shells.

use std::time::Duration;

/// Breathing pulse phase in [0, 1): one full pulse per 1600ms, matching
/// `tokens.durations.ms1600` in jellypilot-ui.
#[must_use]
pub fn skeleton_phase_at(elapsed: Duration) -> f32 {
    (elapsed.as_secs_f32() / Duration::from_millis(1600).as_secs_f32()).fract()
}
