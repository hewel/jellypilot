use std::sync::Arc;
use std::time::{Duration, Instant};

use jellypilot_core::intro_skipper::IntroSkipMode as Mode;
use jellypilot_core::prop_test::{check_stateful, Rng};
use jellypilot_core::viewing_queue::{QueueEditError, QueuePlacement};
use jellypilot_media_server::{IntroSkipKind, IntroSkipRange, MediaItem};

use super::*;
use crate::playback::tools::{PlaybackFileToken, PlaybackToolAction};
use crate::playback::PlaybackSnapshot;
use crate::PlayerState;

use AdjacentDirection as Dir;
use ControllerAcceptance as Acc;
use ControllerCommand as Cmd;
use ControllerSettlement as Res;
use PlaybackEffect as Eff;
use PlaybackEndReason as End;
use PlaybackError as PErr;
use PlaybackEvent as Ev;
use PlaybackIntent as In;
use PlaybackRefreshState as RState;

fn media(id: &str, ep: bool) -> MediaItem {
  MediaItem {
    id: id.into(),
    name: format!("Title {id}"),
    item_type: if ep { "Episode" } else { "Movie" }.into(),
    series_id: ep.then(|| "series-1".into()),
    series_name: ep.then(|| "Series".into()),
    season_name: ep.then(|| "Season 1".into()),
    index_number: ep.then_some(2),
    parent_index_number: ep.then_some(1),
    run_time_ticks: Some(1_500 * 10_000_000),
    overview: None,
    series_primary_image_tag: None,
  }
}

fn snap(id: &str, ep: bool, pos: f64, file: Option<PlaybackFileToken>) -> PlaybackSnapshot {
  PlaybackSnapshot {
    now_playing: Some(NowPlayingItem {
      item_id: id.into(),
      title: format!("Title {id}"),
      item_type: if ep { "Episode" } else { "Movie" }.into(),
      series_id: ep.then(|| "series-1".into()),
      runtime_seconds: Some(1_500.0),
      start_position_seconds: 0.0,
      play_method: "DirectPlay".into(),
      original_language: None,
    }),
    transport: PlayerState {
      connected: true,
      paused: false,
      time_pos: pos,
      duration: 1_500.0,
      volume: 75.0,
      ..Default::default()
    },
    tools: PlaybackToolsView {
      file,
      ..Default::default()
    },
  }
}

fn out(snapshot: PlaybackSnapshot) -> PlaybackOutcome {
  PlaybackOutcome {
    snapshot,
    warnings: Vec::new(),
  }
}

fn avail(mode: Mode) -> IntroAvailability {
  IntroAvailability {
    mode,
    skipper_available: true,
  }
}

fn ctrl(effects: Vec<Eff>) -> (EffectId, Cmd) {
  let mut it = effects.into_iter().filter_map(|e| match e {
    Eff::Controller(id, cmd) => Some((id, cmd)),
    _ => None,
  });
  let first = it.next().expect("one controller effect");
  assert!(it.next().is_none(), "at most one controller effect");
  first
}

fn start_in(id: &str, ep: bool, mode: Mode) -> In {
  In::Start {
    item: Playable::Media(media(id, ep)),
    position: PlaybackStartPosition::Beginning,
    intro: avail(mode),
    selection: Box::default(),
  }
}

fn ok_start(id: &str, ep: bool, file: Option<PlaybackFileToken>) -> Res {
  Res::Started(Ok(PlaybackStartOutcome {
    playback: out(snap(id, ep, 0.0, file)),
    tracks: Ok(Vec::new()),
  }))
}

fn ok_stop() -> Res {
  Res::Stopped(Ok(PlaybackStopOutcome {
    warnings: Vec::new(),
  }))
}

fn shut_res(ok: bool) -> Res {
  let cleanup = ok
    .then_some(())
    .ok_or(PlaybackCleanupError::MpvCleanupFailed);
  Res::Shutdown(PlaybackShutdownOutcome {
    warnings: Vec::new(),
    cleanup,
  })
}

fn ref_res(
  id: &str,
  pos: f64,
  file: Option<PlaybackFileToken>,
  state: RState,
  msgs: Vec<String>,
) -> Res {
  Res::Refreshed {
    outcome: PlaybackRefreshOutcome {
      snapshot: snap(id, true, pos, file),
      state,
      warnings: vec![],
    },
    client_messages: msgs,
  }
}

struct Rig {
  s: PlaybackSession,
  now: Instant,
}

impl Rig {
  fn new() -> Self {
    Self {
      s: PlaybackSession::default(),
      now: Instant::now(),
    }
  }
  fn send(&mut self, i: In) -> PlaybackStep {
    self.s.handle(PlaybackInput::Intent(Box::new(i)), self.now)
  }
  fn evt(&mut self, e: Ev) -> PlaybackStep {
    self.s.handle(PlaybackInput::Event(Box::new(e)), self.now)
  }
  fn settle(&mut self, id: EffectId, settlement: Res) -> PlaybackStep {
    self.evt(Ev::ControllerSettled { id, settlement })
  }
  fn osd_ok(&mut self, id: EffectId) -> PlaybackStep {
    self.settle(id, Res::OsdShown(Ok(())))
  }
  fn now_id(&self) -> Option<String> {
    self.s.view().now_playing.map(|n| n.item.item_id)
  }
  fn start_ep(&mut self, id: &str, mode: Mode) -> (Vec<Eff>, PlaybackFileToken) {
    let _ = self.evt(Ev::EngineAvailability(true));
    let (eid, _) = ctrl(self.send(start_in(id, true, mode)).effects);
    let file = PlaybackFileToken::default();
    (
      self.settle(eid, ok_start(id, true, Some(file))).effects,
      file,
    )
  }
  fn refresh(&mut self, pos: f64, file: Option<PlaybackFileToken>, state: RState) -> PlaybackStep {
    let (rid, cmd) = ctrl(self.send(In::Tick).effects);
    assert!(matches!(cmd, Cmd::Refresh));
    self.settle(rid, ref_res("ep-1", pos, file, state, Vec::new()))
  }
}

// ---------------------------------------------------------------------------
// Deterministic stateful property test (public API & SessionView invariants)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Act {
  Start(u8, bool, u8, bool),
  Intent(u8),
  Tool(bool),
  Queue(u8),
  Env(u8),
  Teardown(bool),
  SettleActive(u8),
  SettleStale,
  SettleAux(usize, bool, bool),
}

#[derive(Clone, Debug)]
enum Kind {
  Start(String, bool),
  Ctrl,
  Stop,
  Refresh,
  Track,
  Tool(PlaybackFileToken),
  Osd,
  Shut,
}

#[derive(Default)]
struct Model {
  flight: Option<(EffectId, Kind, bool)>,
  stale_ctrl: Option<EffectId>,
  aux: [Option<EffectId>; 3],
  stale_aux: Option<(usize, EffectId)>,
  admitted: bool,
  suspended: bool,
  quitting: bool,
}

impl Model {
  fn retire(&mut self, slot: usize) {
    if let Some(id) = self.aux[slot].take() {
      self.stale_aux = Some((slot, id));
    }
  }

  fn record(&mut self, i: usize, effects: &[Eff]) -> Result<(), String> {
    let mut n = 0usize;
    for e in effects {
      match e {
        Eff::Controller(id, cmd) => {
          n += 1;
          if self.flight.is_some() {
            return Err(format!("step {i}: dispatched while busy"));
          }
          let kind = match cmd {
            Cmd::Start { item, .. } => Kind::Start(
              item.item_id().into(),
              matches!(item, Playable::Media(m) if m.item_type == "Episode"),
            ),
            Cmd::Stop => Kind::Stop,
            Cmd::Refresh => Kind::Refresh,
            Cmd::SelectAudioTrack(_) | Cmd::SelectSubtitleTrack(_) => Kind::Track,
            Cmd::PlaybackTool { file, .. } => Kind::Tool(*file),
            Cmd::ShowText { .. } | Cmd::IntroPrompt { .. } | Cmd::ToggleStats => Kind::Osd,
            Cmd::Shutdown => Kind::Shut,
            _ => Kind::Ctrl,
          };
          self.flight = Some((*id, kind, false));
        }
        Eff::FetchIntroRanges(id, _) => {
          self.retire(0);
          self.aux[0] = Some(*id);
        }
        Eff::LookupAdjacent(id, dir) => {
          let slot = 1 + dir.index();
          self.retire(slot);
          self.aux[slot] = Some(*id);
        }
      }
    }
    (n <= 1)
      .then_some(())
      .ok_or_else(|| format!("step {i}: >1 ctrl"))
  }

  fn make_res(kind: &Kind, v: u8, id: &str, file: Option<PlaybackFileToken>) -> Res {
    let ok = v.is_multiple_of(2);
    let err = PErr::MpvControlFailed;
    match kind {
      Kind::Start(tid, ep) => match v % 6 {
        0..=2 => ok_start(tid, *ep, Some(PlaybackFileToken::default())),
        3 => Res::Started(Err(PErr::PlaybackInfoUnavailable)),
        4 => Res::Started(Err(PErr::MpvLoadFailed)),
        _ => Res::AdmissionRejected,
      },
      Kind::Ctrl => match v % 4 {
        0..=1 => Res::Controlled(Ok(out(snap(id, true, 15.0, None)))),
        2 => Res::Controlled(Err(err)),
        _ => Res::AdmissionRejected,
      },
      Kind::Stop => {
        if ok {
          ok_stop()
        } else {
          Res::Stopped(Err(err))
        }
      }
      Kind::Refresh => {
        let st = match v % 6 {
          0..=2 => RState::Active,
          3 => RState::Ended(End::EndOfFile),
          4 => RState::Ended(End::Error),
          _ => RState::Idle,
        };
        let msgs = match v % 7 {
          1 => vec!["jellypilot-next".into()],
          2 => vec!["jellypilot-skip-intro".into()],
          _ => Vec::new(),
        };
        ref_res(id, [5.0, 15.0, 35.0][(v as usize) % 3], file, st, msgs)
      }
      Kind::Track => Res::TrackSelected(if ok {
        Ok(TrackSelectionOutcome {
          tracks: Vec::new(),
          warnings: Vec::new(),
        })
      } else {
        Err(PErr::TrackUnavailable)
      }),
      Kind::Tool(tok) => Res::ToolApplied {
        tools: PlaybackToolsView {
          file: Some(*tok),
          ..Default::default()
        },
        seeked: ok.then(|| Box::new(out(snap(id, true, 12.0, Some(*tok))))),
      },
      Kind::Osd => Res::OsdShown(ok.then_some(()).ok_or(err)),
      Kind::Shut => shut_res(!v.is_multiple_of(3)),
    }
  }

  fn step(&mut self, rig: &mut Rig, i: usize, act: &Act) -> Result<(), String> {
    let before = rig.s.view();
    let prev_gen = before.lifecycle.replacement_generation;
    let cur_id = rig.now_id().unwrap_or_else(|| "item-0".into());
    let mode_of = |v: u8| [Mode::Off, Mode::Manual, Mode::Automatic][(v as usize) % 3];
    let ignored = |st: &PlaybackStep| st.transition.controller == Acc::Ignored;
    let must = |ok: bool, m: &str| ok.then_some(()).ok_or_else(|| format!("step {i}: {m}"));

    let step = match *act {
      Act::Start(it, ep, mode, skip) => {
        let intro = IntroAvailability {
          mode: mode_of(mode),
          skipper_available: skip,
        };
        let st = rig.send(In::Start {
          item: Playable::Media(media(&format!("item-{}", it % 4), ep)),
          position: PlaybackStartPosition::Beginning,
          intro,
          selection: Box::default(),
        });
        must(self.admitted || ignored(&st), "unadmitted start")?;
        if self.admitted {
          self.suspended = false;
        }
        Some(st)
      }
      Act::Intent(k) => {
        let (intent, gate) = match k % 17 {
          0 => (In::Stop, 3),
          1 => (In::SetPaused(true), 0),
          2 => (In::SetPaused(false), 1),
          3 => (In::TogglePaused, 1),
          4 => (In::ToggleFullscreen, 0),
          5 => (In::Seek(f64::from(k)), 0),
          6 => (In::SetVolume(f64::from((k as u16 * 7) % 101)), 0),
          7 => (In::SetMuted(k.is_multiple_of(2)), 0),
          8 => (In::SkipIntro, 0),
          9 => (In::DismissIntro, 0),
          10 => (In::SelectAudioTrack(1), 2),
          11 => (In::SelectSubtitleTrack(k.is_multiple_of(2).then_some(3)), 2),
          12 => (In::PlayAdjacent(Dir::Next), 1),
          13 => (In::PlayAdjacent(Dir::Previous), 1),
          14 => (In::Suspend, 4),
          15 => (In::SetIntroMode(mode_of(k)), 5),
          _ => (In::Tick, 0),
        };
        if gate == 4 {
          self.suspended = true;
          self.retire(1);
          self.retire(2);
        } else if gate == 5 && mode_of(k) == Mode::Off {
          self.retire(0);
        }
        let st = rig.send(intent);
        match gate {
          1 => {
            must(self.admitted || ignored(&st), "unadmitted play")?;
            if self.admitted {
              self.suspended = false;
            }
          }
          2 => must((self.admitted && !self.suspended) || ignored(&st), "track")?,
          3 | 4 => must(rig.s.view().upcoming.pending.is_none(), "claim kept")?,
          _ => {}
        }
        Some(st)
      }
      Act::Tool(stale) => {
        let file = if stale {
          PlaybackFileToken::default()
        } else {
          before.tools.file.unwrap_or_default()
        };
        let st = rig.send(In::PlaybackTool {
          file,
          action: PlaybackToolAction::Refresh,
        });
        must(
          (!stale && self.admitted && !self.suspended) || ignored(&st),
          "tool",
        )?;
        Some(st)
      }
      Act::Queue(k) => {
        let rev = before.upcoming.revision;
        match k % 4 {
          0 => {
            let _ = rig.s.queue_clear(rev);
            None
          }
          1 => before.upcoming.entries.first().map(|e| {
            let stale = k >= 12;
            let st = rig.send(In::PlayQueued {
              revision: if stale { rev.wrapping_add(7) } else { rev },
              id: e.id,
              intro: avail(Mode::Off),
            });
            if !stale && self.admitted && before.upcoming.pending.is_none() {
              self.suspended = false;
            }
            st
          }),
          _ => {
            let p = if k.is_multiple_of(2) {
              QueuePlacement::Next
            } else {
              QueuePlacement::Last
            };
            let it = Playable::Media(media(&format!("item-{}", k % 4), false));
            let _ = rig
              .s
              .queue_insert(rev, it, PlaybackStartPosition::Beginning, p);
            None
          }
        }
      }
      Act::Env(k) => match k % 3 {
        0 => Some(rig.evt(Ev::EngineAvailability(k.is_multiple_of(2)))),
        1 => {
          let v = k.is_multiple_of(2);
          self.admitted = v;
          rig.s.set_playback_admitted(v);
          must(v || rig.s.view().upcoming.pending.is_none(), "revoke claim")?;
          None
        }
        _ => {
          rig.s.set_auto_next_episode(k.is_multiple_of(2));
          None
        }
      },
      Act::Teardown(quit) => {
        self.quitting |= quit;
        if let Some(f) = self.flight.as_mut() {
          f.2 = true;
        }
        for slot in 0..3 {
          self.retire(slot);
        }
        let st = rig.send(if quit { In::Quit } else { In::Disconnect });
        if !quit {
          let a = rig.s.view();
          let ok = a.now_playing.is_none()
            && a.upcoming.entries.is_empty()
            && a.intro_ranges.is_empty()
            && a.intro_prompt.is_none();
          must(ok, "Disconnect leaked")?;
        }
        Some(st)
      }
      Act::SettleActive(v) => self.flight.take().map(|(id, kind, detached)| {
        let was_refresh = matches!(kind, Kind::Refresh);
        self.stale_ctrl = Some(id);
        let st = rig.settle(id, Self::make_res(&kind, v, &cur_id, before.tools.file));
        if detached {
          assert_eq!(st.transition.controller, Acc::DetachedCleanup);
        }
        if was_refresh && (self.suspended || !self.admitted) {
          assert!(!st
            .effects
            .iter()
            .any(|e| matches!(e, Eff::Controller(_, Cmd::Start { .. }))));
        }
        st
      }),
      Act::SettleStale => {
        if let Some(id) = self.stale_ctrl {
          let st = rig.settle(id, ok_stop());
          must(
            ignored(&st) && st.effects.is_empty() && rig.s.view() == before,
            "stale ctrl",
          )?;
        }
        None
      }
      Act::SettleAux(slot, stale, ok) => {
        let picked = if stale {
          self.stale_aux
        } else {
          self.aux[slot % 3].take().map(|id| {
            self.stale_aux = Some((slot % 3, id));
            (slot % 3, id)
          })
        };
        if let Some((k, id)) = picked {
          let range = IntroSkipRange {
            kind: IntroSkipKind::Introduction,
            start_seconds: 10.0,
            end_seconds: 30.0,
          };
          let ev = if k == 0 {
            Ev::IntroRangesSettled {
              id,
              result: ok.then(|| vec![range]).ok_or(()),
            }
          } else {
            let direction = if k == 1 { Dir::Previous } else { Dir::Next };
            Ev::AdjacentSettled {
              id,
              direction,
              result: Ok(ok.then(|| media("adj", true))),
            }
          };
          let st = rig.evt(ev);
          must(
            !stale || (st.effects.is_empty() && rig.s.view() == before),
            "stale aux",
          )?;
        }
        None
      }
    };

    if let Some(st) = step {
      self.record(i, &st.effects)?;
      must(
        st.transition.replacement_accepted
          == (rig.s.view().lifecycle.replacement_generation != prev_gen),
        "repl",
      )?;
    }
    let v = rig.s.view();
    let fs = v.now_playing.is_some() && v.lifecycle.settled && !self.quitting && v.can_start_login;
    let hidden = v.lifecycle.replacing || !v.can_start_login || self.quitting;
    for (ok, msg) in [
      (v.lifecycle.settled == self.flight.is_none(), "settled"),
      (!(v.lifecycle.settled && v.lifecycle.replacing), "replacing"),
      (
        v.now_playing.is_some() || (v.intro_prompt.is_none() && v.intro_ranges.is_empty()),
        "intro",
      ),
      (!hidden || v.tools.file.is_none(), "tools"),
      (rig.s.can_toggle_fullscreen() == fs, "fullscreen"),
    ] {
      must(ok, msg)?;
    }
    Ok(())
  }
}

#[test]
fn stateful_session_invariants_hold_under_arbitrary_interleavings() {
  check_stateful(
    140,
    90,
    |rng: &mut Rng| match rng.below(24) {
      0..=2 => Act::Start(
        rng.below(4) as u8,
        rng.bool(),
        rng.below(3) as u8,
        rng.bool(),
      ),
      3..=10 => Act::Intent(rng.below(51) as u8),
      11 => Act::Tool(rng.bool()),
      12..=14 => Act::Queue(rng.below(24) as u8),
      15..=16 => Act::Env(rng.below(12) as u8),
      17 => Act::Teardown(rng.bool()),
      18 => Act::SettleStale,
      19..=20 => Act::SettleAux(rng.below(3), rng.below(3) == 0, rng.bool()),
      _ => Act::SettleActive(rng.below(24) as u8),
    },
    |actions| {
      let mut rig = Rig::new();
      let mut m = Model {
        admitted: true,
        ..Default::default()
      };
      for (i, act) in actions.iter().enumerate() {
        rig.now += Duration::from_secs(1);
        m.step(&mut rig, i, act)?;
      }
      rig.now += Duration::from_secs(10);
      if let Some(f) = m.flight.as_mut() {
        f.2 = true;
      }
      m.record(999, &rig.send(In::Quit).effects)?;
      for d in 0..3 {
        let Some((id, kind, _)) = m.flight.take() else {
          break;
        };
        rig.now += Duration::from_secs(1);
        let res = if matches!(kind, Kind::Shut) {
          shut_res(false)
        } else {
          ok_stop()
        };
        m.record(1000 + d, &rig.settle(id, res).effects)?;
      }
      let end = rig.s.view();
      (end.quit_may_proceed && end.lifecycle.settled)
        .then_some(())
        .ok_or_else(|| "Quit failed".into())
    },
  );
}

// ---------------------------------------------------------------------------
// Focused behavioral edge-case tests (public API only)
// ---------------------------------------------------------------------------

#[test]
fn start_failure_clears_snapshot_only_for_mpv_transport_failures() {
  let mut r = Rig::new();
  let _ = r.start_ep("ep-1", Mode::Off);
  let (id, _) = ctrl(r.send(start_in("ep-2", true, Mode::Off)).effects);
  let _ = r.settle(id, Res::Started(Err(PErr::PlaybackInfoUnavailable)));
  assert_eq!(r.now_id().as_deref(), Some("ep-1"));

  for err in [PErr::MpvStartFailed, PErr::MpvLoadFailed] {
    let mut r = Rig::new();
    let _ = r.start_ep("ep-1", Mode::Off);
    let (id, _) = ctrl(r.send(start_in("ep-2", true, Mode::Off)).effects);
    let _ = r.settle(id, Res::Started(Err(err)));
    assert!(r.now_id().is_none() && r.s.view().notice == Some(PlaybackNotice::Failed(err)));
  }
}

#[test]
fn disconnect_and_quit_cleanup_gate_login_retry_and_process_exit() {
  let mut r = Rig::new();
  let _ = r.start_ep("ep-1", Mode::Off);
  let (stop_id, _) = ctrl(r.send(In::Stop).effects);
  assert!(r.send(In::Disconnect).effects.is_empty() && !r.s.view().can_start_login);
  let det = r.settle(stop_id, ok_stop());
  assert_eq!(det.transition.controller, Acc::DetachedCleanup);
  let (shut_id, cmd) = ctrl(det.effects);
  assert!(matches!(cmd, Cmd::Shutdown));
  let _ = r.settle(shut_id, shut_res(false));
  assert!(!r.s.view().can_start_login);

  let (retry_id, _) = ctrl(r.send(In::Disconnect).effects);
  let _ = r.settle(retry_id, shut_res(true));
  assert!(r.s.view().can_start_login);

  let (qid, _) = ctrl(r.send(In::Quit).effects);
  assert!(!r.s.view().quit_may_proceed);
  let _ = r.settle(qid, shut_res(false));
  assert!(r.s.view().quit_may_proceed);
}

#[test]
fn viewing_queue_intake_claim_retry_and_intro_policy_fencing() {
  let mut r = Rig::new();
  let (_, file) = r.start_ep("ep-1", Mode::Off);
  let (rev, beg, last) = (
    r.s.view().upcoming.revision,
    PlaybackStartPosition::Beginning,
    QueuePlacement::Last,
  );
  let bad = Playable::Media(MediaItem {
    item_type: "Series".into(),
    ..media("s", false)
  });
  let q_item = Playable::Media(media("q-1", true));
  let invalid = Err(QueueEditError::InvalidItem);
  assert_eq!(r.s.queue_insert(rev, bad, beg, last), invalid);
  assert_eq!(
    r.s
      .queue_insert(rev, q_item.clone(), PlaybackStartPosition::At(5.0), last),
    invalid
  );

  let q1 = r.s.queue_insert(rev, q_item, beg, last).unwrap();
  let arc = Arc::clone(&r.s.view().upcoming.entries);
  let (sid, cmd) = ctrl(
    r.refresh(1_500.0, Some(file), RState::Ended(End::EndOfFile))
      .effects,
  );
  assert!(matches!(cmd, Cmd::Start { item, .. } if item.item_id() == "q-1"));
  assert_eq!(r.s.view().upcoming.pending, Some(q1));
  let man = avail(Mode::Manual);
  assert!(!r.s.set_start_intro_availability(sid, "wrong", man));
  assert!(r.s.set_start_intro_availability(sid, "q-1", man));

  let _ = r.settle(sid, Res::Started(Err(PErr::PlaybackInfoUnavailable)));
  let up = r.s.view().upcoming;
  assert!(up.entries.len() == 1 && !Arc::ptr_eq(&arc, &up.entries));

  let pq = In::PlayQueued {
    revision: up.revision,
    id: q1,
    intro: man,
  };
  let (rid, _) = ctrl(r.send(pq).effects);
  let ok = r.settle(
    rid,
    ok_start("q-1", true, Some(PlaybackFileToken::default())),
  );
  assert!(r.s.view().upcoming.entries.is_empty());
  assert!(ok
    .effects
    .iter()
    .any(|e| matches!(e, Eff::FetchIntroRanges(_, id) if id == "q-1")));
  assert!(!r
    .s
    .set_start_intro_availability(rid, "q-1", avail(Mode::Automatic)));
}

#[test]
fn manual_intro_prompt_reentry_dismissal_and_osd_ownership() {
  let mut r = Rig::new();
  let (aux, file) = r.start_ep("ep-1", Mode::Manual);
  let id = aux
    .iter()
    .find_map(|e| match e {
      Eff::FetchIntroRanges(id, _) => Some(*id),
      _ => None,
    })
    .unwrap();
  let range = IntroSkipRange {
    kind: IntroSkipKind::Introduction,
    start_seconds: 10.0,
    end_seconds: 30.0,
  };
  let _ = r.evt(Ev::IntroRangesSettled {
    id,
    result: Ok(vec![range]),
  });
  let at = |r: &mut Rig, p: f64| ctrl(r.refresh(p, Some(file), RState::Active).effects);

  let (pid, cmd) = at(&mut r, 12.0);
  assert!(matches!(cmd, Cmd::IntroPrompt { ref text, .. } if !text.is_empty()));
  let _ = r.osd_ok(pid);
  assert_eq!(
    r.s.view().intro_prompt,
    Some(IntroPromptView {
      kind: IntroSkipKind::Introduction
    })
  );

  r.now += Duration::from_secs(1);
  let (sid, _) = ctrl(r.send(In::ToggleStats).effects);
  let _ = r.osd_ok(sid);
  r.now += Duration::from_secs(20);
  let (cid, clear) = at(&mut r, 35.0);
  assert!(matches!(clear, Cmd::IntroPrompt { ref text, .. } if text.is_empty()));
  let _ = r.osd_ok(cid);

  r.now += Duration::from_secs(1);
  let (p2, _) = at(&mut r, 15.0);
  let _ = r.osd_ok(p2);
  let (c2, _) = ctrl(r.send(In::DismissIntro).effects);
  let _ = r.osd_ok(c2);
  assert!(r.s.view().intro_prompt.is_none());

  let _ = r.refresh(35.0, Some(file), RState::Active);
  let (p3, _) = at(&mut r, 16.0);
  let _ = r.send(In::SetIntroMode(Mode::Off));
  let (_, late) = ctrl(r.osd_ok(p3).effects);
  assert!(matches!(late, Cmd::IntroPrompt { ref text, .. } if text.is_empty()));
}

#[test]
fn playback_tool_fencing_and_mismatched_settlement_advance_queue() {
  let mut r = Rig::new();
  let (_, file_a) = r.start_ep("ep-1", Mode::Off);
  let act = In::PlaybackTool {
    file: file_a,
    action: PlaybackToolAction::RestartFromA,
  };
  let (tid, _) = ctrl(r.send(act).effects);
  assert!(
    r.send(start_in("ep-2", true, Mode::Off))
      .transition
      .replacement_accepted
  );
  let late = Res::ToolApplied {
    tools: PlaybackToolsView {
      file: Some(file_a),
      ..Default::default()
    },
    seeked: Some(Box::new(out(snap("ep-1", true, 99.0, Some(file_a))))),
  };
  let st = r.settle(tid, late);
  assert!(
    st.transition.controller == Acc::Ignored
      && r.s.view().now_playing.unwrap().position_seconds == 0.0
  );
  let (sid, cmd) = ctrl(st.effects);
  assert!(matches!(cmd, Cmd::Start { item, .. } if item.item_id() == "ep-2"));
  let _ = r.settle(sid, ok_start("ep-2", true, None));

  let (pid, _) = ctrl(r.send(In::SetPaused(true)).effects);
  let _ = r.send(In::Seek(55.0));
  let mis = r.settle(pid, ok_stop());
  assert!(
    mis.transition.controller == Acc::Ignored
      && matches!(ctrl(mis.effects).1, Cmd::Seek(v) if v == 55.0)
  );
}

#[test]
fn queue_coalescing_stop_flush_and_auto_next_boundaries() {
  let mut r = Rig::new();
  let (_, file) = r.start_ep("ep-1", Mode::Off);
  let (rid, _) = ctrl(r.send(In::Tick).effects);
  let _ = r.send(In::Seek(10.0));
  let _ = r.send(In::Seek(42.0));
  assert_eq!(r.send(In::Tick).transition.controller, Acc::Ignored);
  let rf = ref_res("ep-1", 1.0, Some(file), RState::Active, vec![]);
  let (sk, sk_cmd) = ctrl(r.settle(rid, rf).effects);
  assert!(matches!(sk_cmd, Cmd::Seek(v) if v == 42.0));
  let _ = r.send(In::Stop);
  let ok = Res::Controlled(Ok(out(snap("ep-1", true, 42.0, None))));
  let (stop_id, _) = ctrl(r.settle(sk, ok).effects);
  let done = Acc::Applied {
    stop: Some(StopCompletion::Succeeded),
  };
  assert_eq!(r.settle(stop_id, ok_stop()).transition.controller, done);

  let (aux, file) = r.start_ep("ep-1", Mode::Off);
  let id = aux
    .iter()
    .find_map(|e| match e {
      Eff::LookupAdjacent(id, Dir::Next) => Some(*id),
      _ => None,
    })
    .unwrap();
  let _ = r.evt(Ev::AdjacentSettled {
    id,
    direction: Dir::Next,
    result: Ok(Some(media("ep-2", true))),
  });
  r.s.set_auto_next_episode(false);
  let (nid, ncmd) = ctrl(r.send(In::PlayAdjacent(Dir::Next)).effects);
  assert!(matches!(ncmd, Cmd::Start { item, .. } if item.item_id() == "ep-2"));
  let _ = r.settle(nid, Res::Started(Err(PErr::PlaybackInfoUnavailable)));
  let eof = r.refresh(1_500.0, Some(file), RState::Ended(End::EndOfFile));
  assert!(eof.effects.is_empty() && r.now_id().is_none());
}

#[test]
fn optimistic_transport_and_detached_refresh_occupancy() {
  let mut r = Rig::new();
  let _ = r.evt(Ev::EngineAvailability(true));
  let (sid, _) = ctrl(r.send(start_in("ep-1", true, Mode::Off)).effects);
  assert!(r.s.view().lifecycle.playback_active && r.s.view().busy);
  let _ = r.settle(sid, ok_start("ep-1", true, None));

  let (pid, _) = ctrl(r.send(In::SetPaused(true)).effects);
  let _ = r.send(In::SetMuted(true));
  let np = r.s.view().now_playing.unwrap();
  assert!(np.paused && np.muted);
  let err = Res::Controlled(Err(PErr::MpvControlFailed));
  let (mid, _) = ctrl(r.settle(pid, err.clone()).effects);
  let _ = r.settle(mid, err);
  let np = r.s.view().now_playing.unwrap();
  assert!(!np.paused && !np.muted);

  let (rid, _) = ctrl(r.send(In::Tick).effects);
  let _ = r.send(In::Disconnect);
  let v = r.s.view();
  assert!(v.lifecycle.retain_presentation && !v.busy && !v.lifecycle.playback_active);
  let _ = r.settle(rid, ref_res("ep-1", 0.0, None, RState::Idle, Vec::new()));
}
