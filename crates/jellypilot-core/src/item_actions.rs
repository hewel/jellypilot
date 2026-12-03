//! Single-owner admission and settlement for per-item write actions.
//!
//! Server writes (Favorite, Played) and device-local Watchlist writes share one
//! admission map: at most one pending write per item across every entry point,
//! while different items stay independently admissible. There is no queue,
//! retry, or optimistic state — a write is either in flight or it is not.
//!
//! The coordinator owns admission and confirmation policy, not side effects.
//! Callers execute HTTP or local-store work and report through [`Coordinator::settle`];
//! a server result is confirmed only when it matches the requested item and flag.

use std::collections::HashMap;

use jellypilot_media_server::VideoUserDataUpdate;

use crate::request_gate::SessionToken;
use crate::watchlist::{ProfileScope, WatchlistRecord};

/// Write action admitted for one item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    /// Server write: set or clear the item's favorite flag.
    Favorite(bool),
    /// Server write: mark the item played or unplayed.
    Played(bool),
    /// Local write: add the item to or remove it from the device Watchlist.
    Watchlist(bool),
}

/// Identity of one admitted write, handed back through [`Coordinator::settle`].
#[derive(Clone, Debug)]
pub struct Receipt {
    session: SessionToken,
    scope: ProfileScope,
    item_id: String,
    action: Action,
    sequence: u64,
}

impl Receipt {
    /// Session that admitted the write.
    #[must_use]
    pub const fn session(&self) -> SessionToken {
        self.session
    }

    /// Profile scope the write was admitted under.
    #[must_use]
    pub const fn scope(&self) -> &ProfileScope {
        &self.scope
    }

    #[must_use]
    pub fn item_id(&self) -> &str {
        &self.item_id
    }

    /// Action the write was admitted for.
    #[must_use]
    pub const fn action(&self) -> Action {
        self.action
    }
}

/// Completed write result reported by the caller.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// Server-confirmed user data for a Favorite or Played write.
    Server(VideoUserDataUpdate),
    /// Full local Watchlist snapshot after an add or remove.
    Watchlist {
        revision: u64,
        records: Vec<WatchlistRecord>,
    },
}

/// Why a settled write is not confirmed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Failure {
    /// The underlying HTTP or local-store operation failed.
    Request(String),
    /// The operation completed but did not confirm the requested value:
    /// wrong response kind, wrong item, or a server flag that disagrees.
    NotConfirmed,
}

/// One in-flight write; the item id lives in the map key.
#[derive(Clone, Copy, Debug)]
struct Operation {
    action: Action,
    sequence: u64,
}

/// Admission owner for per-item writes.
///
/// `set_scope` binds the coordinator to a session/profile pair; pending writes
/// survive only while that pair stays unchanged. Operation sequences never
/// reset, so a receipt replayed after a scope round trip can never match — let
/// alone clear — a newer pending write for the same item.
///
/// `settled` records the sequence of the newest settled write per item so
/// [`Coordinator::acknowledge`] can gate result delivery: a queued completion
/// is delivered at most once and only while it is still the newest settled
/// write for its item, which keeps an older completion from overwriting a
/// newer write's accepted state when deliveries are reordered. Entries are
/// dropped with the binding that produced them.
#[derive(Debug, Default)]
pub struct Coordinator {
    session: Option<SessionToken>,
    scope: Option<ProfileScope>,
    sequence: u64,
    pending: HashMap<String, Operation>,
    settled: HashMap<String, Operation>,
}

impl Coordinator {
    /// Binds the coordinator to a session/profile pair. Pending writes are
    /// dropped when the pair changes; passing `None` rejects new starts.
    pub fn set_scope(&mut self, session: SessionToken, scope: Option<ProfileScope>) {
        if self.session == Some(session) && self.scope == scope {
            return;
        }
        self.session = Some(session);
        self.scope = scope;
        self.pending.clear();
        self.settled.clear();
    }

    /// Admits a write for a trimmed, nonempty item id. Returns `None` when
    /// unscoped, already pending, or operation identities are exhausted.
    pub fn begin(&mut self, item_id: &str, action: Action) -> Option<Receipt> {
        let item_id = item_id.trim();
        let session = self.session?;
        let scope = self.scope.as_ref()?;
        if item_id.is_empty() || self.pending.contains_key(item_id) {
            return None;
        }
        self.sequence = self.sequence.checked_add(1)?;
        let scope = scope.clone();
        let operation = Operation {
            action,
            sequence: self.sequence,
        };
        self.pending.insert(item_id.to_owned(), operation);
        Some(Receipt {
            session,
            scope,
            item_id: item_id.to_owned(),
            action,
            sequence: operation.sequence,
        })
    }

    /// Action currently pending for `item_id`, if any.
    #[must_use]
    pub fn pending(&self, item_id: &str) -> Option<Action> {
        self.pending
            .get(item_id.trim())
            .map(|operation| operation.action)
    }

    /// Settled action whose result has not yet been acknowledged.
    #[must_use]
    pub fn awaiting_delivery(&self, item_id: &str) -> Option<Action> {
        self.settled
            .get(item_id.trim())
            .map(|operation| operation.action)
    }

    /// Whether `receipt` was minted under the binding currently in force.
    ///
    /// This checks only session and scope identity, not the pending map, so a
    /// caller can reject a queued result for a write that already settled.
    #[must_use]
    pub fn is_current(&self, receipt: &Receipt) -> bool {
        self.session == Some(receipt.session) && self.scope.as_ref() == Some(&receipt.scope)
    }

    /// Releases the admission a receipt identifies without reporting a result.
    ///
    /// Returns `true` when the receipt still owned a pending write. Use this
    /// when the underlying work was abandoned before it could produce a
    /// reportable outcome; a stale, foreign, or already-settled receipt
    /// changes nothing.
    pub fn release(&mut self, receipt: &Receipt) -> bool {
        if !self.is_current(receipt) {
            return false;
        }
        let Some(operation) = self.pending.get(receipt.item_id()) else {
            return false;
        };
        if operation.sequence != receipt.sequence || operation.action != receipt.action {
            return false;
        }
        self.pending.remove(receipt.item_id());
        true
    }

    /// Acknowledges delivery of a settled write's result.
    ///
    /// Returns `true` exactly once per settled write, and only while the
    /// receipt still names the newest settled write for its item under the
    /// current binding. A queued completion that arrives after a newer write
    /// settled — or a replayed one — is rejected, so consumers applying
    /// results out of order cannot overwrite newer accepted state.
    pub fn acknowledge(&mut self, receipt: &Receipt) -> bool {
        if !self.is_current(receipt)
            || self
                .settled
                .get(receipt.item_id())
                .map(|operation| operation.sequence)
                != Some(receipt.sequence)
        {
            return false;
        }
        self.settled.remove(receipt.item_id());
        true
    }

    /// Settles the write a receipt identifies.
    ///
    /// `None` means the receipt is stale, foreign, or already settled; the
    /// current pending write — if any — is untouched. A matching receipt always
    /// releases admission: request failures surface as [`Failure::Request`],
    /// and a result that does not confirm the requested value surfaces as
    /// [`Failure::NotConfirmed`] without adopting any reported flag.
    pub fn settle(
        &mut self,
        receipt: &Receipt,
        result: Result<Outcome, String>,
    ) -> Option<Result<Outcome, Failure>> {
        if self.session != Some(receipt.session) || self.scope.as_ref() != Some(&receipt.scope) {
            return None;
        }
        let operation = self.pending.get(receipt.item_id())?;
        if operation.sequence != receipt.sequence || operation.action != receipt.action {
            return None;
        }
        self.pending.remove(receipt.item_id());
        self.settled.insert(
            receipt.item_id().to_owned(),
            Operation {
                action: receipt.action,
                sequence: receipt.sequence,
            },
        );

        let result = result.map_err(Failure::Request);
        let confirmed = match (receipt.action, &result) {
            (Action::Favorite(requested), Ok(Outcome::Server(update))) => {
                update.item_id == receipt.item_id && update.favorite == requested
            }
            (Action::Played(requested), Ok(Outcome::Server(update))) => {
                update.item_id == receipt.item_id && update.played == requested
            }
            (Action::Watchlist(_), Ok(Outcome::Watchlist { .. })) => true,
            (_, Ok(_)) => false,
            (_, Err(_)) => true,
        };
        Some(if confirmed {
            result
        } else {
            Err(Failure::NotConfirmed)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use jellypilot_media_server::MediaServerProvider;

    use super::*;
    use crate::prop_test::{check_stateful, Rng};
    use crate::request_gate::RequestGate;

    fn scope(user: &str) -> ProfileScope {
        ProfileScope::new(
            MediaServerProvider::Jellyfin,
            "https://server.example",
            user,
        )
        .unwrap()
    }

    fn server(id: &str, played: bool, favorite: bool) -> Outcome {
        Outcome::Server(VideoUserDataUpdate {
            item_id: id.to_owned(),
            played,
            favorite,
        })
    }

    #[test]
    fn stateful_property_preserves_exclusivity_receipts_and_scope_fencing() {
        #[derive(Clone, Debug)]
        enum Wire {
            Confirm,
            WrongFlag,
            WrongItem,
            WrongKind,
            Error,
        }
        #[derive(Clone, Debug)]
        enum Step {
            SetScope(usize, Option<usize>),
            Begin(usize, Action),
            Settle(usize, Wire),
            Release(usize),
            Ack(usize),
        }

        const ITEMS: [&str; 3] = ["item-1", "item-2", "item-3"];
        const USERS: [&str; 2] = ["user-1", "user-2"];
        const ACTIONS: [Action; 6] = [
            Action::Favorite(true),
            Action::Favorite(false),
            Action::Played(true),
            Action::Played(false),
            Action::Watchlist(true),
            Action::Watchlist(false),
        ];
        const WIRES: [Wire; 5] = [
            Wire::Confirm,
            Wire::WrongFlag,
            Wire::WrongItem,
            Wire::WrongKind,
            Wire::Error,
        ];

        let mut gate = RequestGate::default();
        let sessions = [gate.begin_login(), gate.begin_login()];

        check_stateful(
            200,
            80,
            |rng: &mut Rng| match rng.below(10) {
                0 => Step::SetScope(rng.below(2), [None, Some(0), Some(1)][rng.below(3)]),
                1..=3 => Step::Begin(rng.below(3), *rng.choose(&ACTIONS)),
                4..=6 => Step::Settle(rng.below(8), rng.choose(&WIRES).clone()),
                7 => Step::Release(rng.below(8)),
                _ => Step::Ack(rng.below(8)),
            },
            |steps| {
                let mut coord = Coordinator::default();
                let (mut cur_sess, mut cur_scope): (Option<SessionToken>, Option<ProfileScope>) =
                    (None, None);
                let mut pending: BTreeMap<&str, (u64, Action)> = BTreeMap::new();
                let mut settled: BTreeMap<&str, (u64, Action)> = BTreeMap::new();
                let mut receipts: Vec<Receipt> = Vec::new();

                for (idx, step) in steps.iter().enumerate() {
                    match step {
                        Step::SetScope(s, u) => {
                            let next = (Some(sessions[*s]), u.map(|i| scope(USERS[i])));
                            coord.set_scope(sessions[*s], next.1.clone());
                            if (cur_sess, cur_scope.as_ref()) != (next.0, next.1.as_ref()) {
                                (cur_sess, cur_scope) = next;
                                pending.clear();
                                settled.clear();
                            }
                        }
                        Step::Begin(i, action) => {
                            let item = ITEMS[*i];
                            let ok = cur_scope.is_some() && !pending.contains_key(item);
                            let got = coord.begin(item, *action);
                            if got.is_some() != ok {
                                return Err(format!("step {idx}: begin mismatch"));
                            }
                            if let Some(r) = got {
                                pending.insert(item, (r.sequence, *action));
                                receipts.push(r);
                            }
                        }
                        Step::Settle(pick, wire_kind) if !receipts.is_empty() => {
                            let r = receipts[*pick % receipts.len()].clone();
                            let item = *ITEMS.iter().find(|i| **i == r.item_id()).unwrap();
                            let current =
                                cur_sess == Some(r.session) && cur_scope.as_ref() == Some(&r.scope);
                            if coord.is_current(&r) != current {
                                return Err(format!("step {idx}: is_current mismatch"));
                            }
                            let active =
                                current && pending.get(item) == Some(&(r.sequence, r.action));
                            let wl = Outcome::Watchlist {
                                revision: 1,
                                records: Vec::new(),
                            };
                            let wire = match (r.action, wire_kind) {
                                (_, Wire::Error) => Err("offline".to_owned()),
                                (Action::Favorite(v), Wire::Confirm) => Ok(server(item, false, v)),
                                (Action::Favorite(v), Wire::WrongFlag) => {
                                    Ok(server(item, false, !v))
                                }
                                (Action::Played(v), Wire::Confirm) => Ok(server(item, v, false)),
                                (Action::Played(v), Wire::WrongFlag) => Ok(server(item, !v, false)),
                                (Action::Watchlist(_), Wire::Confirm) => Ok(wl),
                                (_, Wire::WrongItem) => Ok(server("other", true, true)),
                                (Action::Watchlist(_), _) => Ok(server(item, true, true)),
                                (_, Wire::WrongKind) => Ok(wl),
                            };
                            let got = coord.settle(&r, wire);
                            if active {
                                pending.remove(item);
                                settled.insert(item, (r.sequence, r.action));
                                let ok = match wire_kind {
                                    Wire::Confirm => matches!(got, Some(Ok(_))),
                                    Wire::Error => matches!(got, Some(Err(Failure::Request(_)))),
                                    _ => matches!(got, Some(Err(Failure::NotConfirmed))),
                                };
                                if !ok {
                                    return Err(format!("step {idx}: bad settle {got:?}"));
                                }
                            } else if got.is_some() {
                                return Err(format!("step {idx}: stale settle accepted"));
                            }
                        }
                        Step::Release(pick) if !receipts.is_empty() => {
                            let r = &receipts[*pick % receipts.len()];
                            let item = *ITEMS.iter().find(|i| **i == r.item_id()).unwrap();
                            let exp = cur_sess == Some(r.session)
                                && cur_scope.as_ref() == Some(&r.scope)
                                && pending.get(item) == Some(&(r.sequence, r.action));
                            if coord.release(r) != exp {
                                return Err(format!("step {idx}: release mismatch"));
                            }
                            if exp {
                                pending.remove(item);
                            }
                        }
                        Step::Ack(pick) if !receipts.is_empty() => {
                            let r = &receipts[*pick % receipts.len()];
                            let item = *ITEMS.iter().find(|i| **i == r.item_id()).unwrap();
                            let exp = cur_sess == Some(r.session)
                                && cur_scope.as_ref() == Some(&r.scope)
                                && settled.get(item).map(|(seq, _)| *seq) == Some(r.sequence);
                            if coord.acknowledge(r) != exp {
                                return Err(format!("step {idx}: ack mismatch"));
                            }
                            if exp {
                                settled.remove(item);
                            }
                        }
                        _ => {}
                    }
                    for item in ITEMS {
                        if coord.pending(item) != pending.get(item).map(|(_, a)| *a)
                            || coord.awaiting_delivery(item) != settled.get(item).map(|(_, a)| *a)
                        {
                            return Err(format!("step {idx}: projection diverged for {item}"));
                        }
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn foreign_session_or_profile_with_matching_sequence_is_rejected() {
        let mut gate = RequestGate::default();
        let (prev, curr) = (gate.begin_login(), gate.begin_login());
        let mut coord = Coordinator::default();
        coord.set_scope(curr, Some(scope("current")));
        let receipt = coord.begin("item-1", Action::Favorite(true)).unwrap();
        for (sess, prof) in [(prev, scope("current")), (curr, scope("other"))] {
            let mut foreign = Coordinator::default();
            foreign.set_scope(sess, Some(prof));
            let fr = foreign.begin("item-1", Action::Favorite(true)).unwrap();
            assert!(coord
                .settle(&fr, Ok(server("item-1", false, true)))
                .is_none());
            assert!(!coord.release(&fr) && !coord.acknowledge(&fr));
        }
        assert!(matches!(
            coord.settle(&receipt, Ok(server("item-1", false, true))),
            Some(Ok(Outcome::Server(ref u))) if u.item_id == "item-1" && u.favorite
        ));
    }
}
