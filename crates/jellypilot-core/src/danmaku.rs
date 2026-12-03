//! Validated danmaku timelines, playback-clock interpolation, and lane scheduling.
//!
//! The scheduler is display-free: callers provide shaped text widths when a
//! comment is admitted and receive geometry for the current playback position.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_COMMENTS: usize = 100_000;
const MAX_TEXT_BYTES: usize = 4_096;
const MAX_VISIBLE: usize = 256;
const MAX_LANES: usize = 256;
const CLOCK_EXTRAPOLATION: Duration = Duration::from_millis(500);
const FORWARD_RESET_SECONDS: f64 = 1.0;

static NEXT_TRACK_ID: AtomicU64 = AtomicU64::new(1);

/// The presentation behavior of a danmaku comment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// Moves from the right edge to the left edge of the viewport.
    Scroll,
    /// Remains centered in a lane anchored to the top of the viewport.
    Top,
    /// Remains centered in a lane anchored to the bottom of the viewport.
    Bottom,
}

impl Kind {
    const fn index(self) -> usize {
        match self {
            Self::Scroll => 0,
            Self::Top => 1,
            Self::Bottom => 2,
        }
    }
}

/// One timed comment. Colors use `0xRRGGBB`, without an alpha component.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub at_seconds: f64,
    pub text: String,
    pub color: u32,
    pub kind: Kind,
}

/// A rejected danmaku track.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// The input exceeded the bounded track allocation.
    TooManyComments { count: usize, max: usize },
    /// A timestamp was negative or non-finite.
    InvalidTime { index: usize },
    /// A color contained bits outside `0xRRGGBB`.
    InvalidColor { index: usize, color: u32 },
    /// Empty comments have no renderable content.
    EmptyText { index: usize },
    /// A comment exceeded the bounded text allocation.
    TextTooLong {
        index: usize,
        bytes: usize,
        max: usize,
    },
    /// The process exhausted unique track identities.
    TrackIdentityExhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyComments { count, max } => {
                write!(
                    formatter,
                    "danmaku track has {count} comments; maximum is {max}"
                )
            }
            Self::InvalidTime { index } => {
                write!(
                    formatter,
                    "danmaku comment {index} has an invalid timestamp"
                )
            }
            Self::InvalidColor { index, color } => {
                write!(
                    formatter,
                    "danmaku comment {index} has invalid color {color:#x}"
                )
            }
            Self::EmptyText { index } => {
                write!(formatter, "danmaku comment {index} has empty text")
            }
            Self::TextTooLong { index, bytes, max } => write!(
                formatter,
                "danmaku comment {index} has {bytes} text bytes; maximum is {max}"
            ),
            Self::TrackIdentityExhausted => {
                formatter.write_str("danmaku track identities are exhausted")
            }
        }
    }
}

impl std::error::Error for Error {}

/// An immutable, validated timeline sorted by ascending comment time.
///
/// Equal-time comments retain their input order. A track accepts at most
/// 100,000 comments and 4,096 UTF-8 bytes per comment. Unicode is preserved;
/// CRLF, CR, and LF are each normalized to one ASCII space so every comment is
/// a single line.
#[derive(Debug)]
pub struct Track {
    id: u64,
    comments: Vec<Comment>,
}

impl Track {
    /// Validates and sorts a timeline.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] for excessive input, invalid timestamps or colors, and
    /// empty or excessive text. No track identity is consumed on validation
    /// failure.
    pub fn new(mut comments: Vec<Comment>) -> Result<Self, Error> {
        if comments.len() > MAX_COMMENTS {
            return Err(Error::TooManyComments {
                count: comments.len(),
                max: MAX_COMMENTS,
            });
        }

        for (index, comment) in comments.iter_mut().enumerate() {
            if !comment.at_seconds.is_finite() || comment.at_seconds < 0.0 {
                return Err(Error::InvalidTime { index });
            }
            if comment.at_seconds == 0.0 {
                comment.at_seconds = 0.0;
            }
            if comment.color > 0x00ff_ffff {
                return Err(Error::InvalidColor {
                    index,
                    color: comment.color,
                });
            }
            if comment.text.is_empty() {
                return Err(Error::EmptyText { index });
            }
            if comment.text.len() > MAX_TEXT_BYTES {
                return Err(Error::TextTooLong {
                    index,
                    bytes: comment.text.len(),
                    max: MAX_TEXT_BYTES,
                });
            }
            normalize_multiline(&mut comment.text);
        }

        comments.sort_by(|left, right| left.at_seconds.total_cmp(&right.at_seconds));
        let id = NEXT_TRACK_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::TrackIdentityExhausted)?;
        Ok(Self { id, comments })
    }

    /// Returns comments in deterministic timeline order.
    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// Returns this immutable track's process-unique identity.
    pub fn id(&self) -> u64 {
        self.id
    }
}

fn normalize_multiline(text: &mut String) {
    if !text.bytes().any(|byte| matches!(byte, b'\r' | b'\n')) {
        return;
    }

    let mut normalized = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    let _ = characters.next();
                }
                normalized.push(' ');
            }
            '\n' => normalized.push(' '),
            other => normalized.push(other),
        }
    }
    *text = normalized;
}

/// A confirmed playback-clock observation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockSample {
    pub media_id: u64,
    pub position_seconds: f64,
    pub speed: f64,
    pub paused: bool,
    pub buffering: bool,
    pub seeking: bool,
}

#[derive(Clone, Copy, Debug)]
struct Observation {
    sample: ClockSample,
    observed_at: Instant,
}

/// Monotonic interpolation of confirmed playback samples.
///
/// Paused and buffering samples freeze at their confirmed position. Seeking
/// samples hide the position entirely. Playing samples extrapolate for at most
/// 500 ms and then remain frozen until another confirmed observation arrives.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    observation: Option<Observation>,
}

impl Clock {
    /// Replaces the confirmed observation, returning whether it was accepted.
    ///
    /// Negative or non-finite positions, non-positive or non-finite speeds, and
    /// observations older than the current sample are rejected without changing
    /// clock state. Equal-instant observations are accepted; a media change may
    /// reset the position to any valid value.
    pub fn observe(&mut self, sample: ClockSample, observed_at: Instant) -> bool {
        if !sample.position_seconds.is_finite()
            || sample.position_seconds < 0.0
            || !sample.speed.is_finite()
            || sample.speed <= 0.0
            || self
                .observation
                .is_some_and(|current| observed_at < current.observed_at)
        {
            return false;
        }

        self.observation = Some(Observation {
            sample,
            observed_at,
        });
        true
    }

    /// Returns the interpolated position, or `None` without a sample or while
    /// seeking. Arithmetic saturates at `f64::MAX` rather than producing an
    /// infinite position.
    pub fn position(&self, now: Instant) -> Option<f64> {
        let observation = self.observation?;
        if observation.sample.seeking {
            return None;
        }

        let elapsed = now.saturating_duration_since(observation.observed_at);
        let extrapolated = if observation.sample.paused || observation.sample.buffering {
            0.0
        } else {
            elapsed.min(CLOCK_EXTRAPOLATION).as_secs_f64()
        };
        let position =
            observation.sample.position_seconds + extrapolated * observation.sample.speed;
        Some(if position.is_finite() {
            position
        } else {
            f64::MAX
        })
    }

    /// Returns whether the position is currently advancing rather than paused,
    /// buffering, seeking, or frozen after stale extrapolation.
    pub fn advancing(&self, now: Instant) -> bool {
        let Some(observation) = self.observation else {
            return false;
        };
        !observation.sample.paused
            && !observation.sample.buffering
            && !observation.sample.seeking
            && now.saturating_duration_since(observation.observed_at) < CLOCK_EXTRAPOLATION
    }

    /// Returns when a target position will be reached within the confirmed
    /// sample's 500 ms freshness horizon.
    ///
    /// The delay uses the confirmed speed directly. Paused, buffering, seeking,
    /// stale, invalid, and out-of-horizon requests return `None`. An already
    /// reached target returns `Some(now)` only while the clock is advancing.
    pub fn deadline(&self, position_seconds: f64, now: Instant) -> Option<Instant> {
        if !position_seconds.is_finite() || position_seconds < 0.0 || !self.advancing(now) {
            return None;
        }
        let observation = self.observation?;
        let current = self.position(now)?;
        if position_seconds <= current {
            return Some(now);
        }

        let seconds = (position_seconds - current) / observation.sample.speed;
        let delay = Duration::try_from_secs_f64(seconds).ok()?;
        let deadline = now.checked_add(delay)?;
        let fresh_until = observation.observed_at.checked_add(CLOCK_EXTRAPOLATION)?;
        (deadline <= fresh_until).then_some(deadline)
    }

    /// Returns the confirmed media identity, including while seeking.
    ///
    /// This identity is not retired-request filtering: the clock can accept a
    /// later observation for any media ID. Callers must reject responses from
    /// retired request generations before offering them to [`Clock::observe`].
    pub fn media_id(&self) -> Option<u64> {
        self.observation
            .map(|observation| observation.sample.media_id)
    }
}

/// Viewport and timing inputs to the lane scheduler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
    pub top_inset: f32,
    pub bottom_inset: f32,
    pub coverage: f32,
    pub max_visible: usize,
    pub scroll_seconds: f64,
    pub fixed_seconds: f64,
    /// Enables `[Scroll, Top, Bottom]` respectively.
    pub kinds: [bool; 3],
    /// Positive values delay comments; negative values show them earlier.
    pub offset_seconds: f64,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
            line_height: 32.0,
            top_inset: 0.0,
            bottom_inset: 0.0,
            coverage: 0.5,
            max_visible: 64,
            scroll_seconds: 8.0,
            fixed_seconds: 5.0,
            kinds: [true; 3],
            offset_seconds: 0.0,
        }
    }
}

/// Current geometry for one comment in [`Track::comments`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SanitizedLayout {
    width: f32,
    height: f32,
    line_height: f32,
    top_inset: f32,
    bottom_inset: f32,
    lane_count: usize,
    max_visible: usize,
    scroll_seconds: f64,
    fixed_seconds: f64,
    kinds: [bool; 3],
    offset_seconds: f64,
}

impl SanitizedLayout {
    fn new(layout: Layout) -> Self {
        let defaults = Layout::default();
        let width = positive_f32_or(layout.width, 0.0);
        let height = positive_f32_or(layout.height, 0.0);
        let line_height = positive_f32_or(layout.line_height, defaults.line_height);
        let top_inset = nonnegative_f32_or(layout.top_inset, 0.0).min(height);
        let bottom_inset = nonnegative_f32_or(layout.bottom_inset, 0.0).min(height);
        let coverage = if layout.coverage.is_finite() {
            layout.coverage.clamp(0.0, 1.0)
        } else {
            defaults.coverage
        };
        let available = (height - top_inset - bottom_inset).max(0.0);
        let lanes = (available * coverage / line_height).floor();
        let lane_count = if lanes >= MAX_LANES as f32 {
            MAX_LANES
        } else {
            lanes as usize
        };

        Self {
            width,
            height,
            line_height,
            top_inset,
            bottom_inset,
            lane_count,
            max_visible: layout.max_visible.min(MAX_VISIBLE),
            scroll_seconds: positive_f64_or(layout.scroll_seconds, defaults.scroll_seconds),
            fixed_seconds: positive_f64_or(layout.fixed_seconds, defaults.fixed_seconds),
            kinds: layout.kinds,
            offset_seconds: if layout.offset_seconds.is_finite() {
                layout.offset_seconds
            } else {
                0.0
            },
        }
    }

    fn lane_y(self, kind: Kind, lane: usize) -> f32 {
        match kind {
            Kind::Bottom => self.height - self.bottom_inset - (lane + 1) as f32 * self.line_height,
            Kind::Scroll | Kind::Top => self.top_inset + lane as f32 * self.line_height,
        }
    }

    fn lifetime(self, kind: Kind) -> f64 {
        match kind {
            Kind::Scroll => self.scroll_seconds,
            Kind::Top | Kind::Bottom => self.fixed_seconds,
        }
    }
}

fn positive_f32_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn nonnegative_f32_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

fn positive_f64_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[derive(Clone, Copy, Debug)]
struct Active {
    index: usize,
    kind: Kind,
    y: f32,
    width: f32,
    start: f64,
    expires_at: f64,
}

impl Active {
    fn shares_lane(self, y: f32, line_height: f32) -> bool {
        self.y < y + line_height && y < self.y + line_height
    }

    fn blocks_entry(self, kind: Kind, y: f32, at: f64, layout: &SanitizedLayout) -> bool {
        if !self.shares_lane(y, layout.line_height) {
            return false;
        }
        if self.kind != Kind::Scroll || kind != Kind::Scroll {
            return true;
        }

        let existing_right = scroll_x(
            layout.width,
            self.width,
            self.start,
            layout.scroll_seconds,
            at,
        ) + f64::from(self.width);
        existing_right > f64::from(layout.width)
    }

    fn conflicts_with(self, candidate: &Self, at: f64, layout: &SanitizedLayout) -> bool {
        if self.blocks_entry(candidate.kind, candidate.y, at, layout) {
            return true;
        }
        if self.kind != Kind::Scroll
            || candidate.kind != Kind::Scroll
            || !self.shares_lane(candidate.y, layout.line_height)
        {
            return false;
        }

        // Separation is linear. After the width-independent entry check, the
        // older comment's exit determines whether a wider later comment catches it.
        let candidate_x_at_exit = scroll_x(
            layout.width,
            candidate.width,
            candidate.start,
            layout.scroll_seconds,
            self.expires_at,
        );
        candidate_x_at_exit < 0.0
    }
}

/// Deterministic, allocation-bounded danmaku lane scheduling.
///
/// Comments are admitted only at their shifted timeline time. A comment that
/// cannot immediately obtain a lane is dropped, never queued or delayed. All
/// three kinds share vertical occupancy; fixed comments reserve a complete
/// lane while active, and scrolling comments also check future catch-up
/// collisions. Text is measured only during admission or reconstruction.
///
/// Backward seeks, forward jumps over one second, and track/layout changes
/// trigger a binary-search reconstruction over at most the maximum comment
/// lifetime. Reconstruction replays due events in order and does not emit a
/// late barrage. Because reconstruction starts with an empty active set at the
/// lookback boundary, a seek may reflow marginal lane choices rather than
/// promising bit-for-bit recovery of every earlier forward-only drop.
#[derive(Debug, Default)]
pub struct Scheduler {
    track_id: Option<u64>,
    layout: Option<SanitizedLayout>,
    last_position: Option<f64>,
    next_index: usize,
    active: Vec<Active>,
    visible: Vec<Placement>,
}

impl Scheduler {
    /// Advances or reconstructs placements for a playback position.
    ///
    /// Invalid positions and zero-sized viewports produce no placements.
    /// Non-finite measured widths drop their candidate; negative widths are
    /// treated as zero. Invalid scalar layout values are replaced with defaults
    /// or clamped to safe bounds. Density is capped at 256 visible comments and
    /// 256 candidate lanes.
    pub fn update(
        &mut self,
        track: &Track,
        position_seconds: f64,
        layout: Layout,
        mut measure: impl FnMut(usize, &str) -> f32,
    ) {
        let sanitized = SanitizedLayout::new(layout);
        let mut reset = self.track_id != Some(track.id()) || self.layout != Some(sanitized);
        self.track_id = Some(track.id());
        self.layout = Some(sanitized);

        if !position_seconds.is_finite() || position_seconds < 0.0 {
            self.active.clear();
            self.visible.clear();
            self.next_index = 0;
            self.last_position = None;
            return;
        }

        reset |= match self.last_position {
            None => true,
            Some(previous) => {
                position_seconds < previous || position_seconds - previous > FORWARD_RESET_SECONDS
            }
        };

        self.last_position = Some(position_seconds);
        if reset {
            self.reconstruct(track, position_seconds, sanitized, &mut measure);
        } else {
            self.advance(track, position_seconds, sanitized, &mut measure);
        }
        self.refresh(position_seconds, sanitized);
    }

    /// Returns geometry for the active comments in deterministic admission order.
    pub fn visible(&self) -> &[Placement] {
        &self.visible
    }

    /// Clears timeline state while retaining bounded allocations for reuse.
    pub fn clear(&mut self) {
        self.track_id = None;
        self.layout = None;
        self.last_position = None;
        self.next_index = 0;
        self.active.clear();
        self.visible.clear();
    }

    fn reconstruct(
        &mut self,
        track: &Track,
        position: f64,
        layout: SanitizedLayout,
        measure: &mut impl FnMut(usize, &str) -> f32,
    ) {
        self.active.clear();
        let lookback = position - layout.scroll_seconds.max(layout.fixed_seconds);
        let first = lower_bound(track, layout.offset_seconds, lookback);
        let end = upper_bound(track, layout.offset_seconds, position);
        for index in first..end {
            let at = shifted_at(track, layout.offset_seconds, index);
            self.expire(at);
            self.admit(track, index, at, &layout, measure);
        }
        self.next_index = end;
        self.expire(position);
    }

    fn advance(
        &mut self,
        track: &Track,
        position: f64,
        layout: SanitizedLayout,
        measure: &mut impl FnMut(usize, &str) -> f32,
    ) {
        while self.next_index < track.comments.len() {
            let index = self.next_index;
            let at = shifted_at(track, layout.offset_seconds, index);
            if at > position {
                break;
            }
            self.next_index += 1;
            self.expire(at);
            self.admit(track, index, at, &layout, measure);
        }
        self.expire(position);
    }

    fn has_entry_lane(&self, kind: Kind, at: f64, layout: &SanitizedLayout) -> bool {
        (0..layout.lane_count).any(|lane| {
            let y = layout.lane_y(kind, lane);
            self.active
                .iter()
                .all(|active| !active.blocks_entry(kind, y, at, layout))
        })
    }

    fn admit(
        &mut self,
        track: &Track,
        index: usize,
        at: f64,
        layout: &SanitizedLayout,
        measure: &mut impl FnMut(usize, &str) -> f32,
    ) {
        let Some(comment) = track.comments.get(index) else {
            return;
        };
        if !layout.kinds[comment.kind.index()]
            || self.active.len() >= layout.max_visible
            || layout.lane_count == 0
            || layout.width == 0.0
        {
            return;
        }
        if !self.has_entry_lane(comment.kind, at, layout) {
            return;
        }

        let measured = measure(index, &comment.text);
        if !measured.is_finite() {
            return;
        }
        let width = measured.max(0.0);
        let expires_at = at + layout.lifetime(comment.kind);
        for lane in 0..layout.lane_count {
            let candidate = Active {
                index,
                kind: comment.kind,
                y: layout.lane_y(comment.kind, lane),
                width,
                start: at,
                expires_at,
            };
            if self
                .active
                .iter()
                .all(|active| !active.conflicts_with(&candidate, at, layout))
            {
                self.active.push(candidate);
                return;
            }
        }
    }

    fn expire(&mut self, at: f64) {
        self.active.retain(|active| active.expires_at > at);
    }

    fn refresh(&mut self, position: f64, layout: SanitizedLayout) {
        self.visible.clear();
        for active in &self.active {
            let x = match active.kind {
                Kind::Scroll => scroll_x(
                    layout.width,
                    active.width,
                    active.start,
                    layout.scroll_seconds,
                    position,
                ) as f32,
                Kind::Top | Kind::Bottom => (layout.width - active.width) / 2.0,
            };
            self.visible.push(Placement {
                index: active.index,
                x,
                y: active.y,
                width: active.width,
            });
        }
    }
}

fn scroll_x(width: f32, text_width: f32, start: f64, duration: f64, at: f64) -> f64 {
    let progress = ((at - start) / duration).clamp(0.0, 1.0);
    f64::from(width) - progress * (f64::from(width) + f64::from(text_width))
}

fn shifted_at(track: &Track, offset: f64, index: usize) -> f64 {
    track.comments[index].at_seconds + offset
}

fn lower_bound(track: &Track, offset: f64, target: f64) -> usize {
    let mut left = 0;
    let mut right = track.comments.len();
    while left < right {
        let middle = left + (right - left) / 2;
        if shifted_at(track, offset, middle) < target {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    left
}

fn upper_bound(track: &Track, offset: f64, target: f64) -> usize {
    let mut left = 0;
    let mut right = track.comments.len();
    while left < right {
        let middle = left + (right - left) / 2;
        if shifted_at(track, offset, middle) <= target {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(at_seconds: f64, kind: Kind, text: &str) -> Comment {
        Comment {
            at_seconds,
            text: text.to_owned(),
            color: 0x00ff_ffff,
            kind,
        }
    }

    fn track(comments: Vec<Comment>) -> Track {
        Track::new(comments).unwrap()
    }

    fn layout(width: f32, height: f32) -> Layout {
        Layout {
            width,
            height,
            line_height: 20.0,
            coverage: 1.0,
            max_visible: 16,
            scroll_seconds: 10.0,
            fixed_seconds: 5.0,
            ..Layout::default()
        }
    }

    fn visible_ids(scheduler: &Scheduler) -> Vec<usize> {
        scheduler.visible().iter().map(|p| p.index).collect()
    }

    fn sample(media_id: u64, position_seconds: f64) -> ClockSample {
        ClockSample {
            media_id,
            position_seconds,
            speed: 1.0,
            paused: false,
            buffering: false,
            seeking: false,
        }
    }

    #[test]
    fn track_validation_sorts_stably_normalizes_breaks_and_enforces_budgets() {
        let valid = track(vec![
            c(2.0, Kind::Top, "后"),
            c(1.0, Kind::Scroll, "你好\r\nworld\n🦀"),
            c(1.0, Kind::Bottom, "同刻"),
        ]);
        let texts: Vec<_> = valid.comments().iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["你好 world 🦀", "同刻", "后"]);

        for t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01] {
            assert!(matches!(
                Track::new(vec![c(t, Kind::Scroll, "x")]),
                Err(Error::InvalidTime { index: 0 })
            ));
        }
        let mut bad = c(0.0, Kind::Scroll, "x");
        bad.color = 0x0100_0000;
        assert_eq!(
            Track::new(vec![bad]).unwrap_err(),
            Error::InvalidColor {
                index: 0,
                color: 0x0100_0000
            }
        );
        assert!(matches!(
            Track::new(vec![c(0.0, Kind::Scroll, "x"); MAX_COMMENTS + 1]),
            Err(Error::TooManyComments { .. })
        ));
        assert!(matches!(
            Track::new(vec![c(0.0, Kind::Scroll, &"界".repeat(MAX_TEXT_BYTES))]),
            Err(Error::TextTooLong { index: 0, .. })
        ));
    }

    #[test]
    fn clock_enforces_interpolation_staleness_horizon_and_media_transitions() {
        let start = Instant::now();
        let mut clock = Clock::default();
        assert_eq!(clock.deadline(1.0, start), None);

        let fast = ClockSample {
            speed: 2.0,
            ..sample(7, 10.0)
        };
        assert!(clock.observe(fast, start));
        let quarter = start + Duration::from_millis(250);
        assert_eq!(clock.position(quarter), Some(10.5));
        assert!(clock.advancing(quarter));
        assert_eq!(clock.deadline(10.5, start), Some(quarter));

        let horizon = start + CLOCK_EXTRAPOLATION;
        let clamped = 10.0 + CLOCK_EXTRAPOLATION.as_secs_f64() * 2.0;
        assert_eq!(
            clock.position(horizon + Duration::from_secs(5)),
            Some(clamped)
        );
        assert!(!clock.advancing(horizon));
        assert_eq!(clock.deadline(10.1, horizon), None);
        assert_eq!(clock.deadline(f64::NAN, start), None);

        // Invalid or out-of-order observations are ignored; seeking hides geometry; rollover resets.
        let later = start + Duration::from_secs(2);
        assert!(!clock.observe(
            ClockSample {
                position_seconds: f64::NAN,
                ..sample(7, 0.0)
            },
            later
        ));
        assert!(!clock.observe(
            ClockSample {
                speed: 0.0,
                ..sample(7, 0.0)
            },
            later
        ));
        assert!(clock.observe(sample(7, 10.0), later));
        assert!(!clock.observe(sample(8, 0.0), start));
        assert_eq!(clock.media_id(), Some(7));

        for (paused, seeking, expected) in [(true, false, Some(20.0)), (false, true, None)] {
            let mut cl = Clock::default();
            assert!(cl.observe(
                ClockSample {
                    paused,
                    seeking,
                    ..sample(9, 20.0)
                },
                start
            ));
            assert_eq!(cl.position(start + Duration::from_secs(5)), expected);
            assert!(!cl.advancing(start + Duration::from_secs(5)));
        }
        assert!(clock.observe(sample(8, 0.0), later + Duration::from_secs(1)));
        assert_eq!(clock.media_id(), Some(8));
        assert!(clock.position(later + Duration::from_secs(2)).unwrap() < 1.0);
    }

    #[test]
    fn scheduler_enforces_non_overlap_overtake_limits_and_cadence_invariance() {
        let burst = track(vec![
            c(0.0, Kind::Scroll, "a"),
            c(0.0, Kind::Scroll, "b"),
            c(0.0, Kind::Scroll, "c"),
            c(0.1, Kind::Scroll, "late"),
        ]);
        let settings = Layout {
            scroll_seconds: 1.0,
            ..layout(400.0, 40.0)
        };
        let mut sched = Scheduler::default();
        sched.update(&burst, 0.0, settings, |_, _| 100.0);
        assert_eq!(visible_ids(&sched), [0, 1]);
        assert_ne!(sched.visible()[0].y, sched.visible()[1].y);
        sched.update(&burst, 1.2, settings, |_, _| 100.0);
        assert!(sched.visible().is_empty());

        // Wider follower cannot overtake narrower leader on the same lane.
        let overtake = track(vec![c(0.0, Kind::Scroll, "n"), c(1.0, Kind::Scroll, "w")]);
        let widths = [20.0, 300.0];
        sched.update(&overtake, 0.0, layout(400.0, 20.0), |i, _| widths[i]);
        sched.update(&overtake, 1.0, layout(400.0, 20.0), |i, _| widths[i]);
        assert_eq!(visible_ids(&sched), [0]);

        // Disabled kinds stay hidden; fixed kinds center and share lanes.
        let mixed = track(vec![
            c(0.0, Kind::Scroll, "s"),
            c(0.0, Kind::Top, "t"),
            c(0.0, Kind::Bottom, "b"),
        ]);
        let fixed_only = Layout {
            kinds: [false, true, true],
            ..layout(400.0, 40.0)
        };
        sched.update(&mixed, 0.0, fixed_only, |_, _| 100.0);
        assert_eq!(visible_ids(&sched), [1, 2]);
        assert!(sched.visible()[0].y < sched.visible()[1].y);

        // Positive offset delays admission; forward frame cadence does not alter geometry.
        let cadence = track(vec![
            c(0.0, Kind::Scroll, "0"),
            c(0.2, Kind::Scroll, "2"),
            c(0.4, Kind::Scroll, "4"),
        ]);
        let offset = Layout {
            offset_seconds: 1.0,
            ..layout(400.0, 100.0)
        };
        let (mut stepped, mut jumped) = (Scheduler::default(), Scheduler::default());
        stepped.update(&cadence, 0.9, offset, |_, _| 100.0);
        assert!(stepped.visible().is_empty());
        for pos in [1.0, 1.2, 1.4, 1.8] {
            stepped.update(&cadence, pos, offset, |_, _| 100.0);
        }
        jumped.update(&cadence, 1.0, offset, |_, _| 100.0);
        jumped.update(&cadence, 1.8, offset, |_, _| 100.0);
        assert_eq!(stepped.visible(), jumped.visible());
    }

    #[test]
    fn scheduler_seeks_resizes_and_track_changes_preserve_monotonic_geometry() {
        let items = track(vec![
            c(0.0, Kind::Scroll, "0"),
            c(1.0, Kind::Scroll, "1"),
            c(20.0, Kind::Scroll, "2"),
        ]);
        let settings = layout(400.0, 60.0);
        let mut sched = Scheduler::default();
        sched.update(&items, 0.0, settings, |_, _| 100.0);
        let x0 = sched.visible()[0].x;
        sched.update(&items, 1.5, settings, |_, _| 100.0);
        let x_mid = sched.visible()[0].x;
        assert!(x_mid < x0 && visible_ids(&sched) == [0, 1]);

        sched.update(&items, 21.0, settings, |_, _| 100.0);
        assert_eq!(visible_ids(&sched), [2]);
        sched.update(&items, 1.5, settings, |_, _| 100.0);
        assert!((sched.visible()[0].x - x_mid).abs() < 0.001);

        sched.update(&items, 1.5, layout(800.0, 60.0), |_, _| 100.0);
        assert!(sched.visible()[0].x > x_mid && sched.visible()[0].x < 800.0);
        sched.update(
            &items,
            1.5,
            Layout {
                scroll_seconds: 5.0,
                ..settings
            },
            |_, _| 100.0,
        );
        assert!(sched.visible()[0].x < x_mid);

        let replacement = track(vec![c(0.0, Kind::Scroll, "1234567890")]);
        sched.update(&replacement, 1.5, settings, |_, text| {
            text.len() as f32 * 10.0
        });
        let before_clear = sched.visible().to_vec();
        sched.clear();
        assert!(sched.visible().is_empty());
        sched.update(&replacement, 1.5, settings, |_, text| {
            text.len() as f32 * 10.0
        });
        assert_eq!(sched.visible(), before_clear.as_slice());
    }

    #[test]
    fn scheduler_handles_nan_zero_viewport_and_malformed_measurements_safely() {
        let single = track(vec![c(0.0, Kind::Scroll, "safe")]);
        let mut sched = Scheduler::default();
        sched.update(&single, 0.0, layout(0.0, 20.0), |_, _| {
            panic!("must not shape")
        });
        assert!(sched.visible().is_empty());

        let nan_layout = Layout {
            width: 400.0,
            height: 100.0,
            line_height: f32::NAN,
            coverage: f32::NAN,
            scroll_seconds: f64::NAN,
            fixed_seconds: -1.0,
            offset_seconds: f64::NAN,
            ..Layout::default()
        };
        sched.update(&single, 0.0, nan_layout, |_, _| 100.0);
        assert!(sched.visible().len() == 1 && sched.visible()[0].x.is_finite());

        let wt = track(vec![
            c(0.0, Kind::Scroll, "n"),
            c(0.0, Kind::Scroll, "i"),
            c(0.0, Kind::Scroll, "neg"),
        ]);
        let widths = [f32::NAN, f32::INFINITY, -10.0];
        sched.update(&wt, 0.0, layout(400.0, 60.0), |i, _| widths[i]);
        assert_eq!(visible_ids(&sched), [2]);
        assert_eq!(sched.visible()[0].width, 0.0);
        sched.update(&single, f64::NAN, layout(400.0, 20.0), |_, _| 100.0);
        assert!(sched.visible().is_empty());
        sched.update(&single, 1.0, layout(400.0, 20.0), |_, _| 100.0);
        assert!(visible_ids(&sched) == [0] && sched.visible()[0].x.is_finite());
    }
}
