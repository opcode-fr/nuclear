//! Scheduler of a source that coordinates alone (a star, no cascade):
//! the checking of design § 5.1 and the reputation of § 5.2.
//!
//! Each nucleon is first computed by a gluon (**fresh** pion), then:
//! - **newcomer** gluon (fewer than `threshold` verified nucleons): always
//!   **entangled**, that is, recomputed by a trusted gluon (a **copy**);
//! - **trusted** gluon: **measured** (recomputed by another trusted one) with
//!   probability `p`, by a draw that the gluon cannot predict (BLAKE3 keyed
//!   with the source's secret); otherwise accepted unchecked;
//! - two matching verdicts: accepted, and +1 reputation for the author;
//! - **decoherence** (different verdicts): other trusted gluons vote until
//!   `quorum` matching verdicts, `votes_max` votes at most; the losers are
//!   banned; without a majority, the nucleon starts afresh, and nobody is banned;
//! - a banned gluon loses everything it returned unchecked, which goes back in play.
//!
//! **No trusted gluon left** (gap in v0.12, § 5.1): a vote that no connected
//! trusted gluon can give, or that none came to take within one lease, is
//! computed by the source itself. Its verdict settles alone: it is the one
//! that wants the result. Newcomers receive work only within the limit of the
//! copy capacity (connected trusted gluons + channels of the source).
//!
//! A gluon never knows whether a nucleon is fresh, a copy, a measurement or an
//! arbitration: everything leaves in the same beam. Two channels of the same
//! gluon never count as two votes.
//!
//! **Grains and nucleons** (§ 4.4): the scheduler receives the range cut into
//! grains (the calibration slice), the unit of its state, of delegations and
//! of audits. A fresh nucleon takes one or more contiguous free grains,
//! depending on the requested size ([`Scheduler::lend_slices`]): the first
//! grain carries the nucleon's state, the others follow it (`Member`). Once
//! freed (expired lease, ban, no majority), the nucleon is undone into
//! grains, each of which goes back alone.
//!
//! No I/O: the time (`now`, in ms, increasing) and the secret come from the caller.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use borsh::{BorshDeserialize, BorshSerialize};

use crate::{Beam, FusionPion, Hash32, InlineOrRef, Nucleon, PeerId, Pion, Verdict, assemble, hash, leaf};

/// Scheduler settings (values of design § 5.1 in [`Params::design`]).
#[derive(Clone, Debug)]
pub struct Params {
    /// `R`: verified nucleons before a gluon becomes trusted.
    pub threshold: u32,
    /// `p`: probability of measuring a trusted gluon, in millionths.
    pub p_ppm: u32,
    /// `q`: matching verdicts that settle a decoherence.
    pub quorum: usize,
    /// Maximum votes on a disputed nucleon.
    pub votes_max: usize,
    /// Lease of a beam, in milliseconds.
    pub lease_ms: u64,
    /// Compute channels of the source for the votes it takes itself.
    pub source_channels: u32,
    /// Key of the measurement draw, known only to the source.
    pub secret: [u8; 32],
    /// Audit of a delegation by the parent (§ 5.6): share of the range, in
    /// millionths, and at least `audit_min` nucleons.
    pub audit_ppm: u32,
    pub audit_min: u32,
    /// Audit multiplier for a coordinator caught with a wrong leaf.
    pub escalation: u32,
    /// Ground truth `r` (§ 5.1, § 5.6), in millionths: the source only.
    pub truth_ppm: u32,
}

impl Params {
    /// Settings of design § 5.1 and § 5.6 (v0.13): `R` = 300, `p` = 2%, `q` = 3,
    /// 7 votes, audit `max(0.3%, 30)` with escalation ×10, `r` = 0.5%.
    pub fn design(secret: [u8; 32]) -> Self {
        Params {
            threshold: 300,
            p_ppm: 20_000,
            quorum: 3,
            votes_max: 7,
            lease_ms: 60_000,
            source_channels: 1,
            secret,
            audit_ppm: 3_000,
            audit_min: 30,
            escalation: 10,
            truth_ppm: 5_000,
        }
    }
}

/// Reputation held by the source (§ 5.2), kept from one reaction to the next.
#[derive(BorshSerialize, BorshDeserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct Registry {
    /// Verified nucleons per gluon.
    pub reputation: BTreeMap<PeerId, u32>,
    pub banned: BTreeSet<PeerId>,
    /// Coordinators caught with a wrong leaf: audited `escalation` times more (§ 5.6, 2 bis).
    pub escalated: BTreeSet<PeerId>,
}

/// Who gives a vote.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Voter {
    Source,
    Gluon(PeerId),
}

#[derive(Clone, Debug)]
struct Vote {
    voter: Voter,
    verdict: Verdict,
    /// The signed pion (the source's too: it becomes a Merkle leaf).
    pion: Pion,
}

impl Vote {
    fn result(&self) -> &[u8] {
        match &self.pion.body.result {
            InlineOrRef::Inline(r) => r,
            InlineOrRef::Ref(_) => unreachable!("rejected on entry"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Copy,
    Measurement,
    /// Off-branch recomputation of a leaf of delegation `number` (§ 5.6):
    /// `votes[0]` is the leaf's pion, proven under the coordinator's root.
    Audit(u64),
}

#[derive(Clone, Debug)]
enum State {
    Free,
    /// Fresh computation lent under lease `lease`; `fresh`: the gluon was a newcomer.
    Lent {
        gluon: PeerId,
        lease: u64,
        fresh: bool,
    },
    /// Returned, waiting for other votes: `votes[0]` is the author of the fresh computation.
    Control {
        kind: Kind,
        disputed: bool,
        votes: Vec<Vote>,
        /// Votes lent (gluon under lease, or the source), with their lease number.
        waiting: Vec<(Voter, u64)>,
        /// Votes requested, not lent yet (one entry each in `requests`).
        requested: usize,
    },
    Accept {
        author: Voter,
        /// Boxed: the state of a nucleon stays small (one per nucleon of the range).
        pion: Box<Pion>,
        verify: bool,
    },
    /// In the range of an open delegation (design § 4.1).
    Delegate {
        number: u64,
    },
    /// In the range of a returned delegation: its fusion pion counts for the
    /// whole range, carried by the first nucleon (`first`).
    Fused {
        number: u64,
        first: bool,
    },
    /// Grain of a nucleon of several grains, after the first one, which carries
    /// the nucleon's state (§ 4.4).
    Member,
}

/// A delegation (§ 3.3 bis): the nucleons `begin..end` entrusted to `coord`.
struct Deleg {
    coord: PeerId,
    begin: usize,
    end: usize,
    fusion: Option<FusionPion>,
    /// Fusion pion received, under audit before being accepted.
    audit: Option<Audit>,
    /// Gluons of the branch (those whose reputation the coordinator asked
    /// for): never drawn to recompute one of its leaves.
    branch: BTreeSet<PeerId>,
}

struct Audit {
    pf: FusionPion,
    /// Audited nucleons not settled yet.
    remaining: BTreeSet<usize>,
    /// Coordinator of the branch whose signed root is contradicted.
    culprit: Option<PeerId>,
    /// Authors of wrong leaves, or banned: their nucleons must be redone.
    at_fault: BTreeSet<PeerId>,
    /// A wrong leaf got past the coordinator: escalation.
    escalation: bool,
}

/// Who is at fault in an audited delegation (§ 5.6, point 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Signed root contradicted (missing leaf, wrong signature, fusion or
    /// range) or wrong leaf signed by itself: banned, range taken back.
    /// A sub-coordinator at fault also puts the audited coordinator in escalation.
    Coordinator(PeerId),
    /// Leaves properly signed but wrong (or from gluons banned in the meantime):
    /// these gluons are banned; the coordinator goes into escalation if it let
    /// a wrong leaf through, **without demotion**: the delegation remains its
    /// own, it redoes their unmeasured results without them (§ 5.2) and returns
    /// a new fusion pion, audited again. All the drawn nucleons are settled
    /// first: one round bans every gluon at fault that it sees.
    Gluons { gluons: Vec<PeerId>, escalation: bool },
}

/// What became of a fusion pion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// Accepted: the number of nucleons in the range.
    Accepted(usize),
    /// Rejected: range taken back (coordinator's fault), or to be redone without
    /// the gluon at fault (a gluon's fault).
    Fault(Fault),
}

/// Answer to an admissible fusion pion.
#[derive(Debug, PartialEq, Eq)]
pub enum Intake {
    /// Accepted without audit (audit at 0): the number of nucleons in the range.
    Accepted(usize),
    /// Nucleons drawn for the audit (index in the scheduler), in order:
    /// their proofs are to be requested from the coordinator.
    Audit(Vec<usize>),
}

/// A leaf of the fusion tree of a finished range, with its range `[a, b)`.
pub enum PlanLeaf<'a> {
    Pion(&'a Pion),
    Fusion { number: u64, fusion: &'a FusionPion },
}

/// Why a pion is rejected.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    Banned,
    Unknown,
    /// The nucleon is not (or no longer) lent to this gluon: expired lease, duplicate,
    /// check already settled.
    NotLent,
    /// Result by reference: not handled yet.
    Format,
    /// The signed `result_hash` does not match the result: the gluon is banned.
    Fraud,
}

/// What happened, for the source's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Decoherence {
        nucleon: usize,
    },
    /// The gluon is banned; `returned` nucleons go back in play.
    Banned {
        gluon: PeerId,
        returned: usize,
    },
    /// `votes_max` votes without `quorum` matching ones: the nucleon starts afresh.
    NoMajority {
        nucleon: usize,
    },
    /// Audit of a delegation settled.
    Audit {
        number: u64,
        coordinator: PeerId,
        resolution: Issue,
    },
}

/// Counters of the executions and checks of a reaction (or of a delegated
/// range, reported up in the fusion pion).
#[derive(BorshSerialize, BorshDeserialize, Clone, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Fresh pions returned (recomputations after a ban included).
    pub fresh: u64,
    /// Entanglement votes for a newcomer.
    pub copies: u64,
    /// Measurement votes for a trusted gluon.
    pub measurements: u64,
    /// Votes added after a decoherence.
    pub arbitrations: u64,
    /// Votes computed by the source itself (also counted above).
    pub source: u64,
    pub decoherences: u64,
    pub banned: u64,
    pub no_majority: u64,
    /// Fresh nucleons taken back when their lease ran out, without a pion (§ 4.5).
    pub expired: u64,
    /// Pions returned by an orphan child for a free nucleon (its coordinator
    /// went down): accepted as fresh pions, without recomputation.
    pub adopted: u64,
    /// Off-branch recomputation votes for the audited leaves (§ 5.6), ground truth included.
    pub audits: u64,
}

impl Stats {
    /// Total executions.
    pub fn executions(&self) -> u64 {
        self.fresh + self.copies + self.measurements + self.arbitrations + self.audits
    }

    /// Adds the counters of a delegated range.
    pub fn add(&mut self, o: &Stats) {
        self.fresh += o.fresh;
        self.copies += o.copies;
        self.measurements += o.measurements;
        self.arbitrations += o.arbitrations;
        self.source += o.source;
        self.decoherences += o.decoherences;
        self.banned += o.banned;
        self.no_majority += o.no_majority;
        self.adopted += o.adopted;
        self.expired += o.expired;
        self.audits += o.audits;
    }

    /// Compute overhead relative to `n` executions, in millionths.
    pub fn overhead_ppm(&self, n: usize) -> u64 {
        if n == 0 {
            return 0;
        }
        (self.executions().saturating_sub(n as u64)) * 1_000_000 / n as u64
    }
}

struct Request {
    index: usize,
    generation: u32,
    since: u64,
    /// The trusted gluon drawn to give this vote; only it can take it.
    for_peer: Option<PeerId>,
}

pub struct Scheduler {
    /// The grains of the range, in order (fixed).
    grains: Vec<Nucleon>,
    /// The nucleon carried by each head grain (the grain itself, or several
    /// assembled grains).
    nucleons: Vec<Nucleon>,
    /// Grains of the head nucleon `i` (1 outside an assembled nucleon).
    size: Vec<usize>,
    index: BTreeMap<Hash32, usize>,
    states: Vec<State>,
    /// Incremented on each return to `Free`: makes the queued requests and the
    /// entries of `free` stale.
    generation: Vec<u32>,
    /// Free nucleons, with their generation: an entry whose nucleon is no
    /// longer free (adopted, delegated) or has changed generation is skipped.
    free: VecDeque<(usize, u32)>,
    nb_free: usize,
    /// Leases in order of deadline (constant lease, increasing time).
    leases: VecDeque<(u64, usize, u64)>,
    requests: VecDeque<Request>,
    for_source: VecDeque<(usize, u64)>,
    accepted: usize,
    open: usize,
    fresh_lent: usize,
    registry: Registry,
    /// Connected gluons and their channels.
    active: BTreeMap<PeerId, u32>,
    params: Params,
    next_lease: u64,
    /// Counter of the voter draws (context of the randomness).
    draws: u64,
    stats: Stats,
    events: Vec<Event>,
    delegations: BTreeMap<u64, Deleg>,
    next_delegation: u64,
    /// Verified nucleons earned per gluon in this scheduler (reputation to report up).
    gains: BTreeMap<PeerId, u32>,
    /// Banned by this scheduler.
    newly_banned: BTreeSet<PeerId>,
    /// Settled audits, not read by the caller yet.
    resolutions: BTreeMap<u64, Issue>,
}

impl Scheduler {
    pub fn new(nucleons: Vec<Nucleon>, params: Params, registry: Registry) -> Self {
        let index = nucleons.iter().enumerate().map(|(i, n)| (n.id(), i)).collect();
        let n = nucleons.len();
        Scheduler {
            grains: nucleons.clone(),
            nucleons,
            size: vec![1; n],
            index,
            states: vec![State::Free; n],
            generation: vec![0; n],
            free: (0..n).map(|i| (i, 0)).collect(),
            nb_free: n,
            leases: VecDeque::new(),
            requests: VecDeque::new(),
            for_source: VecDeque::new(),
            accepted: 0,
            open: 0,
            fresh_lent: 0,
            registry,
            active: BTreeMap::new(),
            params,
            next_lease: 0,
            draws: 0,
            stats: Stats::default(),
            events: Vec::new(),
            delegations: BTreeMap::new(),
            next_delegation: 0,
            gains: BTreeMap::new(),
            newly_banned: BTreeSet::new(),
            resolutions: BTreeMap::new(),
        }
    }

    pub fn finished(&self) -> bool {
        self.accepted == self.nucleons.len()
    }

    /// Free grains, waiting for a gluon.
    pub fn need(&self) -> u64 {
        self.nb_free as u64
    }

    /// Free range units (to within one grain: the last one may be shorter).
    pub fn free_units(&self) -> u64 {
        let grain = self.grains.first().map_or(0, |g| g.b - g.a);
        self.nb_free as u64 * grain
    }

    /// Channels of the connected gluons.
    pub fn active_channels(&self) -> u64 {
        self.active.values().map(|&c| u64::from(c)).sum()
    }

    /// Grains of the range.
    pub fn nucleons(&self) -> usize {
        self.grains.len()
    }

    pub fn accepted(&self) -> usize {
        self.accepted
    }

    pub fn is_banned(&self, gluon: &PeerId) -> bool {
        self.registry.banned.contains(gluon)
    }

    pub fn reputation(&self, gluon: &PeerId) -> u32 {
        self.registry.reputation.get(gluon).copied().unwrap_or(0)
    }

    pub fn trusted(&self, gluon: &PeerId) -> bool {
        !self.is_banned(gluon) && self.reputation(gluon) >= self.params.threshold
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Events since the last call.
    pub fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// A gluon connects with `channels` channels.
    pub fn arrive(&mut self, gluon: PeerId, channels: u32) {
        *self.active.entry(gluon).or_default() += channels;
    }

    /// A gluon disconnects (its leases will expire by themselves).
    pub fn departure(&mut self, gluon: PeerId, channels: u32, now: u64) {
        if let Some(c) = self.active.get_mut(&gluon) {
            *c = c.saturating_sub(channels);
            if *c == 0 {
                self.active.remove(&gluon);
            }
        }
        self.router(now);
    }

    /// Lends up to `n` nucleons of one grain each to `gluon` (see [`Scheduler::lend_slices`]).
    pub fn lend(&mut self, gluon: PeerId, n: usize, now: u64) -> Beam {
        self.lend_slices(gluon, n, 0, now)
    }

    /// Lends up to `n` nucleons to `gluon`, under a single lease: first the
    /// votes it can give (if it is trusted), then fresh computation (for a
    /// newcomer, within the limit of the copy capacity), each fresh nucleon
    /// made of as many contiguous free grains as fit in `units` (at least
    /// one, § 4.4). An empty beam means: nothing for it for now.
    pub fn lend_slices(&mut self, gluon: PeerId, n: usize, units: u64, now: u64) -> Beam {
        self.next_lease += 1;
        let lease = self.next_lease;
        let deadline = now.saturating_add(self.params.lease_ms);
        let mut nucleons = Vec::new();
        if !self.is_banned(&gluon) {
            let trusted = self.trusted(&gluon);
            if trusted {
                let mut k = 0;
                while nucleons.len() < n && k < self.requests.len() {
                    let d = &self.requests[k];
                    let i = d.index;
                    if d.for_peer != Some(gluon) || !self.request_valid(d) || !self.can_vote(i, Voter::Gluon(gluon)) {
                        k += 1;
                        continue;
                    }
                    self.requests.remove(k);
                    if let State::Control { waiting, requested, .. } = &mut self.states[i] {
                        *requested -= 1;
                        waiting.push((Voter::Gluon(gluon), lease));
                    }
                    self.leases.push_back((deadline, i, lease));
                    nucleons.push(self.nucleons[i].clone());
                }
            }
            while nucleons.len() < n && (trusted || self.admits_newcomer()) {
                let Some(i) = self.next_free() else { break };
                let k = self.free_grains(i, units);
                self.former(i, k, State::Lent { gluon, lease, fresh: !trusted });
                self.leases.push_back((deadline, i, lease));
                nucleons.push(self.nucleons[i].clone());
            }
        }
        Beam { lease_id: lease, deadline_ms: self.params.lease_ms, nucleons }
    }

    /// Records a pion **whose signature has already been verified** and whose
    /// `pion.body.gluon == gluon` (the authenticated peer of the connection).
    pub fn give_back(&mut self, gluon: PeerId, pion: Pion, now: u64) -> Result<(), Rejection> {
        if self.is_banned(&gluon) {
            return Err(Rejection::Banned);
        }
        debug_assert_eq!(pion.body.gluon, gluon);
        let &i = self.index.get(&pion.body.nucleon_id).ok_or(Rejection::Unknown)?;
        // A grain taken into a larger nucleon (or undone since): not that nucleon.
        if self.nucleons[i].id() != pion.body.nucleon_id {
            return Err(Rejection::NotLent);
        }
        let InlineOrRef::Inline(res) = &pion.body.result else {
            return Err(Rejection::Format);
        };
        // Pion from an orphan child (its coordinator went down, § 4.1) for a
        // nucleon that is free here, or lent to another (which received it after
        // the range was taken back, and whose pion will arrive too late): adopted
        // as a fresh pion, so checked the same way (entangled if it comes from a
        // newcomer, measured with probability p otherwise). A newcomer adopts only
        // within the limit of the copy capacity.
        let orphan = match &self.states[i] {
            State::Free => true,
            State::Lent { gluon: g, .. } => *g != gluon,
            _ => false,
        };
        let adoption = orphan && (self.trusted(&gluon) || self.admits_newcomer());
        let expected = match &self.states[i] {
            State::Lent { gluon: g, .. } if *g == gluon => None,
            State::Free | State::Lent { .. } if adoption => None,
            State::Control { waiting, .. } => {
                let v = Voter::Gluon(gluon);
                Some(waiting.iter().find(|(a, _)| *a == v).ok_or(Rejection::NotLent)?.1)
            }
            _ => return Err(Rejection::NotLent),
        };
        if hash(res) != pion.body.result_hash {
            self.ban(gluon, now);
            return Err(Rejection::Fraud);
        }
        let votes = Vote { voter: Voter::Gluon(gluon), verdict: pion.body.verdict(), pion };
        if adoption {
            self.stats.adopted += 1;
        }
        match expected {
            Some(lease) => self.vote(i, lease, votes, now),
            None => self.fresh(i, votes, now),
        }
        Ok(())
    }

    /// A vote the source must compute itself: `(nucleon index, lease, nucleon)`.
    pub fn source_task(&mut self) -> Option<(usize, u64, Nucleon)> {
        while let Some((i, lease)) = self.for_source.pop_front() {
            if self.waits(i, Voter::Source, lease) {
                return Some((i, lease, self.nucleons[i].clone()));
            }
        }
        None
    }

    /// Votes are waiting for the source.
    pub fn source_work(&self) -> bool {
        !self.for_source.is_empty()
    }

    /// Pion computed (and signed) by the source for a task from [`Scheduler::source_task`],
    /// inline result.
    pub fn source_vote(&mut self, index: usize, lease: u64, pion: Pion, now: u64) {
        assert!(matches!(pion.body.result, InlineOrRef::Inline(_)));
        if self.waits(index, Voter::Source, lease) {
            let votes = Vote { voter: Voter::Source, verdict: pion.body.verdict(), pion };
            self.vote(index, lease, votes, now);
        }
    }

    /// Puts back in play whatever has an expired lease and entrusts to the source
    /// the votes that no trusted gluon can give; returns the next deadline to watch.
    pub fn expire(&mut self, now: u64) -> Option<u64> {
        while let Some(&(deadline, i, lease)) = self.leases.front() {
            if deadline > now {
                break;
            }
            self.leases.pop_front();
            match &mut self.states[i] {
                State::Lent { lease: b, .. } if *b == lease => {
                    self.stats.expired += 1;
                    self.release(i)
                }
                State::Control { waiting, requested, .. } => {
                    if let Some(k) = waiting.iter().position(|(_, b)| *b == lease) {
                        waiting.remove(k);
                        *requested += 1;
                        self.requests.push_back(Request {
                            index: i,
                            generation: self.generation[i],
                            since: now,
                            for_peer: None,
                        });
                    }
                }
                _ => {}
            }
        }
        self.router(now);
        let lease = self.leases.front().map(|b| b.0);
        let request = self.requests.front().map(|d| d.since.saturating_add(self.params.lease_ms));
        match (lease, request) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The results to fuse, in range order, once the reaction is finished:
    /// one per nucleon, or a single one for the whole range of a delegation.
    pub fn results(&self) -> Option<Vec<&[u8]>> {
        if !self.finished() {
            return None;
        }
        let mut v = Vec::new();
        for e in &self.states {
            match e {
                State::Accept { pion, .. } => v.push(inline(&pion.body.result)?),
                State::Fused { number, first: true } => {
                    v.push(inline(&self.delegations[number].fusion.as_ref()?.body.result)?)
                }
                State::Fused { first: false, .. } | State::Member => {}
                _ => return None,
            }
        }
        Some(v)
    }

    /// The leaves of the range's fusion tree (§ 5.6), in the same order as
    /// [`Scheduler::results`], with their range `[a, b)`: the accepted pion of
    /// each nucleon, or the fusion pion of a delegated range.
    pub fn leaves(&self) -> Option<Vec<(PlanLeaf<'_>, u64, u64)>> {
        if !self.finished() {
            return None;
        }
        let mut v = Vec::new();
        for (i, e) in self.states.iter().enumerate() {
            match e {
                State::Accept { pion, .. } => v.push((PlanLeaf::Pion(pion), self.nucleons[i].a, self.nucleons[i].b)),
                State::Fused { number, first: true } => {
                    let f = self.delegations[number].fusion.as_ref()?;
                    v.push((PlanLeaf::Fusion { number: *number, fusion: f }, f.body.a, f.body.b));
                }
                State::Fused { first: false, .. } | State::Member => {}
                _ => return None,
            }
        }
        Some(v)
    }

    /// Merkle leaf hash of a [`PlanLeaf`].
    pub fn leaf_hash(f: &PlanLeaf<'_>) -> Hash32 {
        match f {
            PlanLeaf::Pion(p) => leaf(*p),
            PlanLeaf::Fusion { fusion, .. } => leaf(*fusion),
        }
    }

    /// Reputation to report up to the parent: verified nucleons per gluon here, and
    /// gluons banned here, sorted.
    pub fn tally(&self) -> (Vec<(PeerId, u32)>, Vec<PeerId>) {
        (self.gains.iter().map(|(g, n)| (*g, *n)).collect(), self.newly_banned.iter().copied().collect())
    }

    /// Reputation of a gluon known to the parent (a coordinator asks for it for
    /// each child that arrives): it replaces its own, plus what the gluon has
    /// earned here in the meantime.
    pub fn set_reputation(&mut self, gluon: PeerId, reputation: u32, banned: bool, now: u64) {
        let won = self.gains.get(&gluon).copied().unwrap_or(0);
        self.registry.reputation.insert(gluon, reputation.saturating_add(won));
        if banned {
            self.ban(gluon, now);
        }
        self.router(now);
    }

    /// Applies the reputation reported up in a coordinator's fusion pion.
    pub fn credit(&mut self, gains: &[(PeerId, u32)], banned: &[PeerId], now: u64) {
        for (g, n) in gains {
            let r = self.registry.reputation.entry(*g).or_default();
            *r = r.saturating_add(*n);
            *self.gains.entry(*g).or_default() += n;
        }
        for g in banned {
            self.ban(*g, now);
        }
    }

    // --- Delegations (design § 3.3 bis, § 4.1) ---

    /// Delegates to `coord` at most `max` free and contiguous nucleons (the end of
    /// the longest free run: the beginning stays with the direct children);
    /// returns `(number, first, end)` (nucleons `first..end`).
    pub fn delegate(&mut self, coord: PeerId, max: usize) -> Option<(u64, usize, usize)> {
        let (mut best, mut begin) = ((0, 0), None);
        for i in 0..=self.states.len() {
            let free = i < self.states.len() && matches!(self.states[i], State::Free);
            match (free, begin) {
                (true, None) => begin = Some(i),
                (false, Some(d)) => {
                    if i - d > best.1 - best.0 {
                        best = (d, i);
                    }
                    begin = None;
                }
                _ => {}
            }
        }
        let (d, f) = best;
        if f == d || max == 0 {
            return None;
        }
        let d = f - max.min(f - d);
        self.next_delegation += 1;
        let number = self.next_delegation;
        for i in d..f {
            self.change(i, State::Delegate { number });
        }
        self.delegations
            .insert(number, Deleg { coord, begin: d, end: f, fusion: None, audit: None, branch: BTreeSet::new() });
        Some((number, d, f))
    }

    /// Open delegations (not returned yet).
    pub fn open_delegations(&self) -> usize {
        self.delegations.values().filter(|d| d.fusion.is_none()).count()
    }

    /// Grain `i` (for the bounds of a delegation and the positions of an audit).
    pub fn nucleon(&self, i: usize) -> &Nucleon {
        &self.grains[i]
    }

    /// The fusion pion returned for delegation `number`, **whose signature has
    /// already been verified**: admissible if it comes from the mandated
    /// coordinator and covers exactly its range. It is then put under audit
    /// (§ 5.6): the drawn nucleons (the parent's audit, plus the ground truth at
    /// the source) must be proven ([`Scheduler::leaf_proof`], [`Scheduler::fraud`]);
    /// it is accepted only once all have been recomputed as correct off-branch.
    pub fn fusion(&mut self, number: u64, pf: FusionPion, now: u64) -> Result<Intake, Rejection> {
        let d = self.delegations.get(&number).ok_or(Rejection::Unknown)?;
        let c = &pf.body;
        if d.fusion.is_some() || d.audit.is_some() || c.coordinator != d.coord {
            return Err(Rejection::NotLent);
        }
        let InlineOrRef::Inline(res) = &c.result else { return Err(Rejection::Format) };
        if c.number != number
            || c.a != self.grains[d.begin].a
            || c.b != self.grains[d.end - 1].b
            || hash(res) != c.result_hash
            || c.leaves == 0
            || c.leaves > (d.end - d.begin) as u64
        {
            return Err(Rejection::Format);
        }
        let positions = self.draw_audit(number, &c.merkle_root);
        if positions.is_empty() {
            let k = self.accept(number, pf, now);
            self.resolutions.insert(number, Issue::Accepted(k));
            return Ok(Intake::Accepted(k));
        }
        let d = self.delegations.get_mut(&number).expect("present");
        d.audit = Some(Audit {
            pf,
            remaining: positions.iter().copied().collect(),
            culprit: None,
            at_fault: BTreeSet::new(),
            escalation: false,
        });
        Ok(Intake::Audit(positions))
    }

    /// Accepts the fusion pion of delegation `number`: the range counts as
    /// accepted, the reported reputation and counters are applied.
    fn accept(&mut self, number: u64, pf: FusionPion, now: u64) -> usize {
        let d = &self.delegations[&number];
        let (begin, end) = (d.begin, d.end);
        self.undo(begin, end, number);
        self.credit(&pf.body.gains, &pf.body.banned, now);
        self.stats.add(&pf.body.count);
        self.delegations.get_mut(&number).expect("present").fusion = Some(pf);
        for i in begin..end {
            self.change(i, State::Fused { number, first: i == begin });
        }
        end - begin
    }

    /// Nucleons to audit in delegation `number`: `max(audit_ppm of the range,
    /// audit_min)`, times `escalation` for a coordinator already caught, drawn
    /// with a secret key after the commitment; plus each nucleon with
    /// probability `truth_ppm` (ground truth). Sorted.
    fn draw_audit(&mut self, number: u64, root: &Hash32) -> Vec<usize> {
        let d = &self.delegations[&number];
        let (begin, len) = (d.begin, d.end - d.begin);
        let p = &self.params;
        let base = ((len as u64 * u64::from(p.audit_ppm)).div_ceil(1_000_000)).max(u64::from(p.audit_min));
        let times = if self.registry.escalated.contains(&d.coord) { u64::from(p.escalation.max(1)) } else { 1 };
        let k = (base * times).min(len as u64) as usize;
        let mut drawn = BTreeSet::new();
        if p.audit_ppm > 0 || p.audit_min > 0 {
            let mut x = 0u64;
            while drawn.len() < k {
                x += 1;
                let mut h = blake3::Hasher::new_keyed(&p.secret);
                h.update(b"audit");
                h.update(&number.to_le_bytes());
                h.update(root);
                h.update(&x.to_le_bytes());
                let r = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap());
                drawn.insert(begin + (r % len as u64) as usize);
            }
        }
        if p.truth_ppm > 0 {
            for (i, n) in self.grains.iter().enumerate().skip(begin).take(len) {
                let mut h = blake3::Hasher::new_keyed(&p.secret);
                h.update(b"truth");
                h.update(&n.id());
                h.update(root);
                let r = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap());
                if r % 1_000_000 < u64::from(p.truth_ppm) {
                    drawn.insert(i);
                }
            }
        }
        drawn.into_iter().collect()
    }

    /// The pion of the leaf that covers the audited grain `i` of delegation
    /// `number`, and its nucleon (one or more grains: the coordinator's
    /// fission, § 4.4), **proven under the coordinator's root**
    /// (`verify_proof`): recomputed by a trusted gluon outside the branch (or
    /// by this node), arbitrated like a measurement. Two grains drawn in the
    /// same leaf give a single recomputation.
    pub fn leaf_proof(&mut self, number: u64, i: usize, pion: Pion, nucleon: &Nucleon, now: u64) {
        let Some(d) = self.delegations.get(&number) else { return };
        let Some(a) = &d.audit else { return };
        let (g0, g1) =
            (self.grains.partition_point(|x| x.a < nucleon.a), self.grains.partition_point(|x| x.a < nucleon.b));
        let leaf = g0 < g1 && (g0..g1).contains(&i) && assemble(&self.grains[g0..g1]) == *nucleon;
        if !leaf
            || !a.remaining.contains(&i)
            || !(g0..g1).all(|j| matches!(self.states[j], State::Delegate { number: n } if n == number))
        {
            return;
        }
        let g = pion.body.gluon;
        if self.is_banned(&g) {
            if g == d.coord {
                self.note_culprit(number, g);
            } else {
                self.note_gluon(number, g0..g1, g, false);
            }
            return self.conclude(number, now);
        }
        let votes = Vote { voter: Voter::Gluon(g), verdict: pion.body.verdict(), pion };
        self.former(
            g0,
            g1 - g0,
            State::Control {
                kind: Kind::Audit(number),
                disputed: false,
                votes: vec![votes],
                waiting: Vec::new(),
                requested: 0,
            },
        );
        self.ask(g0, 1, now);
    }

    /// Proven fraud by a coordinator of the branch (its signed root is
    /// contradicted by a proof) during the audit of delegation `number`.
    pub fn fraud(&mut self, number: u64, culprit: PeerId, now: u64) {
        self.note_culprit(number, culprit);
        self.conclude(number, now);
    }

    /// `gluon` is in the branch of delegation `number` (its coordinator, or a
    /// sub-coordinator, asked for its reputation).
    pub fn branch(&mut self, number: u64, gluon: PeerId) {
        if let Some(d) = self.delegations.get_mut(&number) {
            d.branch.insert(gluon);
        }
    }

    /// The outcome of the audit of delegation `number`, once settled.
    pub fn resolution(&mut self, number: u64) -> Option<Issue> {
        self.resolutions.remove(&number)
    }

    pub fn escalated(&self, coord: &PeerId) -> bool {
        self.registry.escalated.contains(coord)
    }

    /// Delegation `number` is waiting for a new fusion pion: the audit
    /// recomputations still in progress are abandoned.
    fn reopen(&mut self, number: u64) {
        let Some(d) = self.delegations.get(&number) else { return };
        for i in d.begin..d.end {
            if matches!(self.states[i], State::Control { kind: Kind::Audit(n), .. } if n == number) {
                self.dissolve(i, State::Delegate { number });
                self.generation[i] = self.generation[i].wrapping_add(1);
            }
        }
    }

    fn note_culprit(&mut self, number: u64, c: PeerId) {
        if let Some(a) = self.delegations.get_mut(&number).and_then(|d| d.audit.as_mut()) {
            a.culprit.get_or_insert(c);
        }
    }

    /// The leaf of grains `grains` (settled) is from `g`, at fault: `wrong` = it was wrong.
    fn note_gluon(&mut self, number: u64, grains: std::ops::Range<usize>, g: PeerId, wrong: bool) {
        if let Some(a) = self.delegations.get_mut(&number).and_then(|d| d.audit.as_mut()) {
            for i in grains {
                a.remaining.remove(&i);
            }
            a.at_fault.insert(g);
            a.escalation |= wrong;
        }
    }

    /// Settles the audit of delegation `number` if it can be: a fault takes the
    /// range back (and bans or puts in escalation); otherwise, once all the
    /// audited nucleons are correct, the fusion pion is accepted.
    fn conclude(&mut self, number: u64, now: u64) {
        let Some(d) = self.delegations.get_mut(&number) else { return };
        let coord = d.coord;
        let ready = d.audit.as_ref().is_some_and(|a| a.culprit.is_some() || a.remaining.is_empty());
        if !ready {
            return;
        }
        // Taken out of the audit before acting: banning may come back here.
        let a = d.audit.take().expect("checked");
        let resolution = if let Some(c) = a.culprit {
            self.ban(c, now);
            if c != coord {
                self.registry.escalated.insert(coord);
            }
            self.take_back(number, now);
            Issue::Fault(Fault::Coordinator(c))
        } else if !a.at_fault.is_empty() {
            self.reopen(number);
            for g in &a.at_fault {
                self.ban(*g, now);
            }
            if a.escalation {
                self.registry.escalated.insert(coord);
            }
            Issue::Fault(Fault::Gluons { gluons: a.at_fault.into_iter().collect(), escalation: a.escalation })
        } else {
            Issue::Accepted(self.accept(number, a.pf, now))
        };
        self.resolutions.insert(number, resolution.clone());
        self.events.push(Event::Audit { number, coordinator: coord, resolution });
    }

    /// Takes back the range of delegation `number` (coordinator down or lease
    /// expired): its nucleons become free again. Returns their number.
    pub fn take_back(&mut self, number: u64, now: u64) -> usize {
        let Some(d) = self.delegations.get(&number) else { return 0 };
        if d.fusion.is_some() {
            return 0;
        }
        let (begin, end) = (d.begin, d.end);
        self.undo(begin, end, number);
        self.delegations.remove(&number);
        // In reverse: `change` pushes to the front, the range goes back in order.
        // An audit recomputation in progress dies with it (`Free` makes its requests stale).
        for i in (begin..end).rev() {
            debug_assert!(matches!(
                self.states[i],
                State::Delegate { number: n } | State::Control { kind: Kind::Audit(n), .. } if n == number
            ));
            self.change(i, State::Free);
        }
        self.router(now);
        end - begin
    }

    /// Accepted nucleons per author (the gluon of the fresh computation, or the one
    /// that won the arbitration against it, or the source).
    pub fn authors(&self) -> BTreeMap<Voter, u64> {
        let mut m = BTreeMap::new();
        for e in &self.states {
            if let State::Accept { author, .. } = e {
                *m.entry(*author).or_default() += 1;
            }
        }
        m
    }

    // --- Transitions ---

    /// The only place that changes the state of a nucleon: keeps the counters up to date.
    /// Counters: `nb_free` and `accepted` in grains (an accepted nucleon
    /// counts all of its own), `open` and `fresh_lent` in nucleons.
    fn change(&mut self, i: usize, new: State) {
        match &self.states[i] {
            State::Free => self.nb_free -= 1,
            State::Lent { fresh: true, .. } => self.fresh_lent -= 1,
            State::Control { .. } => self.open -= 1,
            State::Accept { .. } => self.accepted -= self.size[i],
            State::Fused { .. } => self.accepted -= 1,
            _ => {}
        }
        match &new {
            State::Free => {
                self.generation[i] = self.generation[i].wrapping_add(1);
                self.free.push_front((i, self.generation[i]));
                self.nb_free += 1;
            }
            State::Lent { fresh: true, .. } => self.fresh_lent += 1,
            State::Control { .. } => self.open += 1,
            State::Accept { .. } => self.accepted += self.size[i],
            State::Fused { .. } => self.accepted += 1,
            _ => {}
        }
        self.states[i] = new;
    }

    /// Contiguous free grains to take starting from the free grain `i`: as many
    /// as fit in `units`, at least one.
    fn free_grains(&self, i: usize, units: u64) -> usize {
        let mut u = self.grains[i].b - self.grains[i].a;
        let mut k = 1;
        while let Some(g) = self.grains.get(i + k) {
            if !matches!(self.states[i + k], State::Free) || u + (g.b - g.a) > units {
                break;
            }
            u += g.b - g.a;
            k += 1;
        }
        k
    }

    /// Assembles the grains `i..i + k` (free, or from the same delegation for an
    /// audit) into one nucleon, carried by grain `i` in state `head`; the
    /// others follow it.
    fn former(&mut self, i: usize, k: usize, head: State) {
        if k > 1 {
            self.nucleons[i] = assemble(&self.grains[i..i + k]);
            self.index.insert(self.nucleons[i].id(), i);
            for j in i + 1..i + k {
                self.change(j, State::Member);
            }
        }
        self.size[i] = k;
        self.change(i, head);
    }

    /// Undoes the nucleon carried by grain `i`: each of its grains goes alone
    /// into state `state` (`Free` or `Delegate`), in range order.
    fn dissolve(&mut self, i: usize, state: State) {
        let k = self.size[i];
        // In reverse: `change` pushes the free ones to the front.
        for j in (i + 1..i + k).rev() {
            self.change(j, state.clone());
        }
        self.change(i, state);
        if k > 1 {
            self.index.remove(&self.nucleons[i].id());
            self.nucleons[i] = self.grains[i].clone();
            self.size[i] = 1;
        }
    }

    fn release(&mut self, i: usize) {
        self.dissolve(i, State::Free);
    }

    /// Undoes the assembled nucleons of grains `begin..end` of delegation `number`.
    fn undo(&mut self, begin: usize, end: usize, number: u64) {
        for i in begin..end {
            if self.size[i] > 1 {
                self.dissolve(i, State::Delegate { number });
            }
        }
    }

    /// The next free nucleon (stale entries skipped).
    fn next_free(&mut self) -> Option<usize> {
        while let Some((i, g)) = self.free.pop_front() {
            if g == self.generation[i] && matches!(self.states[i], State::Free) {
                return Some(i);
            }
        }
        None
    }

    /// A fresh pion: accepted unchecked (trusted gluon not drawn) or put under check.
    fn fresh(&mut self, i: usize, votes: Vote, now: u64) {
        self.stats.fresh += 1;
        let Voter::Gluon(g) = votes.voter else { unreachable!("fresh computation from a gluon") };
        let kind = if !self.trusted(&g) {
            Kind::Copy
        } else if self.draw(i, &g) {
            Kind::Measurement
        } else {
            self.change(i, State::Accept { author: votes.voter, pion: Box::new(votes.pion), verify: false });
            return;
        };
        self.change(i, State::Control { kind, disputed: false, votes: vec![votes], waiting: Vec::new(), requested: 0 });
        self.ask(i, 1, now);
    }

    /// Adds a vote to nucleon `i`, then settles if possible.
    fn vote(&mut self, i: usize, lease: u64, cast: Vote, now: u64) {
        let State::Control { kind, disputed, votes, waiting, .. } = &mut self.states[i] else { return };
        waiting.retain(|(_, b)| *b != lease);
        match (*disputed, *kind) {
            (true, _) => self.stats.arbitrations += 1,
            (false, Kind::Copy) => self.stats.copies += 1,
            (false, Kind::Measurement) => self.stats.measurements += 1,
            (false, Kind::Audit(_)) => self.stats.audits += 1,
        }
        if cast.voter == Voter::Source {
            self.stats.source += 1;
        }
        let source = cast.voter == Voter::Source;
        votes.push(cast);
        if source {
            // The source recomputed it itself: its verdict settles.
            let v = votes.last().unwrap().verdict;
            return self.settle(i, v, now);
        }
        let mut counts: Vec<(Verdict, usize)> = Vec::new();
        for v in votes.iter() {
            match counts.iter_mut().find(|(x, _)| *x == v.verdict) {
                Some(c) => c.1 += 1,
                None => counts.push((v.verdict, 1)),
            }
        }
        let (best, n) = *counts.iter().max_by_key(|c| c.1).unwrap();
        if counts.len() == 1 {
            if n >= 2 {
                self.settle(i, best, now);
            }
            return;
        }
        if !*disputed {
            *disputed = true;
            self.stats.decoherences += 1;
            self.events.push(Event::Decoherence { nucleon: i });
        }
        if n >= self.params.quorum {
            return self.settle(i, best, now);
        }
        let State::Control { votes, waiting, requested, .. } = &self.states[i] else { unreachable!() };
        let in_progress = waiting.len() + requested;
        let room = self.params.votes_max.saturating_sub(votes.len());
        if room == 0 {
            if in_progress == 0 {
                self.stats.no_majority += 1;
                self.events.push(Event::NoMajority { nucleon: i });
                self.release(i);
            }
            return;
        }
        let missing = (self.params.quorum - n).min(room).saturating_sub(in_progress);
        self.ask(i, missing, now);
    }

    /// Accepts verdict `v` for nucleon `i`; bans those that voted otherwise.
    fn settle(&mut self, i: usize, v: Verdict, now: u64) {
        let State::Control { votes: held, kind, .. } = &mut self.states[i] else { return };
        let kind = *kind;
        let votes = std::mem::take(held);
        if let Kind::Audit(number) = kind {
            return self.settle_audit(i, number, votes, v, now);
        }
        let honest_author = votes[0].verdict == v;
        let winner = votes.iter().find(|x| x.verdict == v).expect("one vote carries the verdict");
        let author = if honest_author { votes[0].voter } else { winner.voter };
        // The author's pion if it was correct, otherwise that of a winning voter.
        let pion = if honest_author { votes[0].pion.clone() } else { winner.pion.clone() };
        debug_assert_eq!(hash(winner.result()), v.result_hash);
        self.change(i, State::Accept { author, pion: Box::new(pion), verify: true });
        if honest_author && let Voter::Gluon(g) = author {
            *self.registry.reputation.entry(g).or_default() += 1;
            *self.gains.entry(g).or_default() += 1;
        }
        for x in &votes {
            if x.verdict != v
                && let Voter::Gluon(g) = x.voter
            {
                self.ban(g, now);
            }
        }
    }

    /// Audited leaf settled: it goes back to its delegation; author in the
    /// wrong = fault (the coordinator's if it signed the leaf itself); voters in
    /// the wrong are banned as for a measurement.
    fn settle_audit(&mut self, i: usize, number: u64, votes: Vec<Vote>, v: Verdict, now: u64) {
        let coord = self.delegations.get(&number).map(|d| d.coord);
        let grains = i..i + self.size[i];
        self.dissolve(i, State::Delegate { number });
        self.generation[i] = self.generation[i].wrapping_add(1);
        if let Some(a) = self.delegations.get_mut(&number).and_then(|d| d.audit.as_mut()) {
            for j in grains.clone() {
                a.remaining.remove(&j);
            }
        }
        if votes[0].verdict != v
            && let Voter::Gluon(g) = votes[0].voter
        {
            if Some(g) == coord {
                self.note_culprit(number, g);
            } else {
                self.note_gluon(number, grains, g, true);
            }
        }
        for x in &votes {
            if x.verdict != v
                && let Voter::Gluon(g) = x.voter
            {
                self.ban(g, now);
            }
        }
        self.conclude(number, now);
    }

    /// A voter of an audit recomputation is banned: the recomputation restarts from
    /// the leaf alone (one more vote is requested).
    fn restart_audit(&mut self, i: usize, number: u64, now: u64) {
        let State::Control { votes, .. } = &mut self.states[i] else { return };
        let leaf = votes.swap_remove(0);
        self.change(i, State::Delegate { number });
        self.generation[i] = self.generation[i].wrapping_add(1);
        self.change(
            i,
            State::Control {
                kind: Kind::Audit(number),
                disputed: false,
                votes: vec![leaf],
                waiting: Vec::new(),
                requested: 0,
            },
        );
        self.ask(i, 1, now);
    }

    /// Bans `gluon` and puts back in play what depends on it: its computations in
    /// progress, its pions accepted unchecked (§ 5.2) and the checks where it
    /// votes. Author of a leaf under audit: fault, the delegation is taken back.
    fn ban(&mut self, gluon: PeerId, now: u64) {
        if !self.registry.banned.insert(gluon) {
            return;
        }
        self.newly_banned.insert(gluon);
        self.gains.remove(&gluon);
        self.stats.banned += 1;
        let v = Voter::Gluon(gluon);
        let mut returned = 0;
        let mut to_conclude = Vec::new();
        for i in 0..self.states.len() {
            if let State::Control { kind: Kind::Audit(number), votes, waiting, .. } = &self.states[i] {
                let number = *number;
                let author = votes[0].voter == v;
                let vote = votes.iter().any(|x| x.voter == v) || waiting.iter().any(|(a, _)| *a == v);
                if author {
                    // Its nucleons will be redone: no point in finishing this recomputation.
                    let grains = i..i + self.size[i];
                    self.dissolve(i, State::Delegate { number });
                    self.generation[i] = self.generation[i].wrapping_add(1);
                    if self.delegations.get(&number).is_some_and(|d| d.coord == gluon) {
                        self.note_culprit(number, gluon);
                    } else {
                        self.note_gluon(number, grains, gluon, false);
                    }
                    to_conclude.push(number);
                } else if vote {
                    self.restart_audit(i, number, now);
                }
                continue;
            }
            let from_him = match &self.states[i] {
                State::Lent { gluon: g, .. } => *g == gluon,
                State::Control { votes, waiting, .. } => {
                    votes.iter().any(|x| x.voter == v) || waiting.iter().any(|(a, _)| *a == v)
                }
                State::Accept { author, verify: false, .. } => *author == v,
                _ => false,
            };
            if from_him {
                self.release(i);
                returned += 1;
            }
        }
        self.events.push(Event::Banned { gluon, returned });
        for number in to_conclude {
            self.conclude(number, now);
        }
        self.router(now);
    }

    fn ask(&mut self, i: usize, k: usize, now: u64) {
        if k == 0 {
            return;
        }
        if let State::Control { requested, .. } = &mut self.states[i] {
            *requested += k;
        }
        for _ in 0..k {
            self.requests.push_back(Request { index: i, generation: self.generation[i], since: now, for_peer: None });
        }
        self.router(now);
    }

    /// Draws at random, among the connected trusted gluons that have not voted
    /// yet, the one that will give each requested vote (draw with a secret key:
    /// a gluon can neither predict a check nor position itself to take it).
    /// Entrusts to the source the votes that no trusted gluon can give, or that
    /// have been waiting for a whole lease.
    fn router(&mut self, now: u64) {
        let mut k = 0;
        while k < self.requests.len() {
            let d = &self.requests[k];
            if !self.request_valid(d) {
                self.requests.remove(k);
                continue;
            }
            let i = d.index;
            let too_old = now.saturating_sub(d.since) >= self.params.lease_ms;
            if !too_old {
                // Already drawn for another vote on the same nucleon: never the same one twice.
                let drawn: Vec<PeerId> = (0..self.requests.len())
                    .filter(|&j| j != k && self.requests[j].index == i && self.request_valid(&self.requests[j]))
                    .filter_map(|j| self.requests[j].for_peer)
                    .collect();
                let eligible = |g: &PeerId| {
                    self.active.contains_key(g)
                        && self.trusted(g)
                        && self.can_vote(i, Voter::Gluon(*g))
                        && !drawn.contains(g)
                        && !self.in_branch(i, g)
                };
                if d.for_peer.as_ref().is_some_and(eligible) {
                    k += 1;
                    continue;
                }
                let candidates: Vec<PeerId> = self.active.keys().filter(|g| eligible(g)).copied().collect();
                if !candidates.is_empty() {
                    self.draws += 1;
                    let x = self.random(i, self.draws);
                    self.requests[k].for_peer = Some(candidates[(x % candidates.len() as u64) as usize]);
                    k += 1;
                    continue;
                }
            }
            self.requests.remove(k);
            self.next_lease += 1;
            let lease = self.next_lease;
            if let State::Control { waiting, requested, .. } = &mut self.states[i] {
                *requested -= 1;
                if waiting.iter().any(|(a, _)| *a == Voter::Source) {
                    continue; // the source is already computing this nucleon: one vote is enough
                }
                waiting.push((Voter::Source, lease));
            }
            self.for_source.push_back((i, lease));
        }
    }

    /// Audit recomputation: `g` is the audited coordinator or in its branch.
    fn in_branch(&self, i: usize, g: &PeerId) -> bool {
        match &self.states[i] {
            State::Control { kind: Kind::Audit(n), .. } => {
                self.delegations.get(n).is_some_and(|d| d.coord == *g || d.branch.contains(g))
            }
            _ => false,
        }
    }

    fn request_valid(&self, d: &Request) -> bool {
        d.generation == self.generation[d.index]
            && matches!(self.states[d.index], State::Control { requested, .. } if requested > 0)
    }

    /// `v` has neither voted on this nucleon nor received it yet.
    fn can_vote(&self, i: usize, v: Voter) -> bool {
        match &self.states[i] {
            State::Control { votes, waiting, .. } => {
                !votes.iter().any(|x| x.voter == v) && !waiting.iter().any(|(a, _)| *a == v)
            }
            _ => false,
        }
    }

    fn waits(&self, i: usize, v: Voter, lease: u64) -> bool {
        matches!(&self.states[i], State::Control { waiting, .. } if waiting.contains(&(v, lease)))
    }

    /// Newcomers receive fresh computation only if the copies in progress and to
    /// come fit in the copy capacity: connected trusted gluons and source.
    fn admits_newcomer(&self) -> bool {
        let trusted: u32 = self.active.iter().filter(|(g, _)| self.trusted(g)).map(|(_, c)| *c).sum();
        let capacity = 2 * (trusted as usize + self.params.source_channels as usize);
        self.open + self.fresh_lent < capacity
    }

    /// Measurement drawn for the fresh pion of `gluon` on nucleon `i`.
    fn draw(&self, i: usize, gluon: &PeerId) -> bool {
        let mut h = blake3::Hasher::new_keyed(&self.params.secret);
        h.update(b"measure");
        h.update(&self.nucleons[i].id());
        h.update(&gluon.0);
        let x = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap());
        x % 1_000_000 < u64::from(self.params.p_ppm)
    }

    /// Randomness keyed with the source's secret, specific to nucleon `i` and context `x`.
    fn random(&self, i: usize, x: u64) -> u64 {
        let mut h = blake3::Hasher::new_keyed(&self.params.secret);
        h.update(b"voter");
        h.update(&self.nucleons[i].id());
        h.update(&x.to_le_bytes());
        u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap())
    }
}

fn inline(r: &InlineOrRef) -> Option<&[u8]> {
    match r {
        InlineOrRef::Inline(o) => Some(o),
        InlineOrRef::Ref(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outcome, PionBody, Reaction, Signature};

    const G1: PeerId = PeerId([1; 32]);
    const G2: PeerId = PeerId([2; 32]);
    const G3: PeerId = PeerId([3; 32]);
    const G4: PeerId = PeerId([4; 32]);
    const G5: PeerId = PeerId([5; 32]);

    /// Test settings: no audit of delegations (dedicated tests below).
    fn params(threshold: u32, p_ppm: u32) -> Params {
        Params { threshold, p_ppm, lease_ms: 1000, audit_ppm: 0, audit_min: 0, truth_ppm: 0, ..Params::design([5; 32]) }
    }

    fn nucleons(n: u64) -> Vec<Nucleon> {
        Reaction {
            source: PeerId([0; 32]),
            module_id: [9; 32],
            input: vec![],
            a: 0,
            b: n * 10,
            slice: 10,
            slice_max: 10,
            fuel_max: 100,
            mem_max: 1,
            nonce: 0,
        }
        .fission()
    }

    /// Scheduler where `trusted` already have the threshold, all connected with 2 channels.
    fn scheduler(n: u64, threshold: u32, p_ppm: u32, trusted: &[PeerId], new: &[PeerId]) -> Scheduler {
        let mut r = Registry::default();
        for g in trusted {
            r.reputation.insert(*g, threshold);
        }
        let mut o = Scheduler::new(nucleons(n), params(threshold, p_ppm), r);
        for g in trusted.iter().chain(new) {
            o.arrive(*g, 2);
        }
        o
    }

    /// The "true" result of a nucleon, for these tests.
    fn truth(n: &Nucleon) -> Vec<u8> {
        n.a.to_le_bytes().to_vec()
    }

    fn pion(g: PeerId, n: &Nucleon, res: Vec<u8>) -> Pion {
        Pion {
            body: PionBody {
                nucleon_id: n.id(),
                result_hash: hash(&res),
                result: InlineOrRef::Inline(res),
                fuel_used: 1,
                outcome: Outcome::Ok,
                gluon: g,
            },
            sig: Signature([0; 64]),
        }
    }

    /// One round of `g`: takes up to `n` nucleons and returns them, correct or wrong.
    fn round(o: &mut Scheduler, g: PeerId, n: usize, liar: bool) -> usize {
        let f = o.lend(g, n, 0);
        for x in &f.nucleons {
            let res = if liar { vec![0xee] } else { truth(x) };
            let _ = o.give_back(g, pion(g, x, res), 0);
        }
        f.nucleons.len()
    }

    /// The source does the votes entrusted to it, correctly.
    fn source(o: &mut Scheduler) -> usize {
        let mut k = 0;
        while let Some((i, lease, n)) = o.source_task() {
            let r = truth(&n);
            o.source_vote(i, lease, pion(PeerId([0; 32]), &n, r), 0);
            k += 1;
        }
        k
    }

    #[test]
    fn honest_reaction_complete_and_ordered() {
        let mut o = scheduler(10, 2, 0, &[], &[G1, G2]);
        for _ in 0..100 {
            if o.finished() {
                break;
            }
            for g in [G1, G2] {
                round(&mut o, g, 3, false);
            }
            source(&mut o);
        }
        let r = o.results().unwrap();
        for (i, x) in r.iter().enumerate() {
            assert_eq!(*x, (i as u64 * 10).to_le_bytes());
        }
        // Threshold 2: each one is entangled until it is trusted (verified copies =
        // reputation), then p = 0: no more checks.
        assert_eq!(u64::from(o.reputation(&G1) + o.reputation(&G2)), o.stats().copies);
        assert!(o.stats().copies >= 4 && o.stats().copies < 10);
        assert!(o.trusted(&G1) && o.trusted(&G2));
    }

    #[test]
    fn newcomer_entangled_with_a_trusted_gluon_not_with_the_source() {
        let mut o = scheduler(3, 5, 0, &[G1], &[G2]);
        assert_eq!(round(&mut o, G2, 2, false), 2);
        assert!(!o.source_work(), "a trusted gluon is connected: the source does not compute");
        // G1 receives both copies before any fresh computation.
        let f = o.lend(G1, 2, 0);
        assert_eq!(f.nucleons.len(), 2);
        for x in &f.nucleons {
            o.give_back(G1, pion(G1, x, truth(x)), 0).unwrap();
        }
        assert_eq!(o.reputation(&G2), 2);
        assert_eq!(o.reputation(&G1), 5, "a copy does not count for the copier");
        assert_eq!((o.stats().copies, o.stats().source), (2, 0));
    }

    #[test]
    fn a_newcomer_does_not_copy_a_newcomer() {
        let mut o = scheduler(4, 5, 0, &[], &[G1, G2]);
        round(&mut o, G1, 2, false);
        // G2 is a newcomer: it does not receive G1's copies, which the source takes.
        let f = o.lend(G2, 4, 0);
        assert!(f.nucleons.iter().all(|n| o.states[o.index[&n.id()]].clone().is_lent_by(G2)));
        assert_eq!(source(&mut o), 2);
        assert_eq!(o.reputation(&G1), 2);
    }

    impl Scheduler {
        /// `g` is drawn for a vote on nucleon `n`.
        fn can_take(&self, g: PeerId, n: &Nucleon) -> bool {
            let i = self.index[&n.id()];
            self.requests.iter().any(|d| d.index == i && d.for_peer == Some(g) && self.request_valid(d))
        }
    }

    impl State {
        fn is_lent_by(&self, g: PeerId) -> bool {
            matches!(self, State::Lent { gluon, .. } if *gluon == g)
        }
    }

    #[test]
    fn no_trusted_gluon_left_the_source_copies() {
        let mut o = scheduler(3, 5, 0, &[G1], &[G2]);
        round(&mut o, G2, 1, false);
        assert!(!o.source_work());
        o.departure(G1, 2, 0);
        assert!(o.source_work(), "the only trusted gluon has left");
        assert_eq!(source(&mut o), 1);
        assert_eq!(o.reputation(&G2), 1);
    }

    #[test]
    fn copy_never_taken_goes_to_the_source_after_one_lease() {
        let mut o = scheduler(3, 5, 0, &[G1], &[G2]);
        round(&mut o, G2, 1, false);
        assert_eq!(o.expire(500), Some(1000));
        assert!(!o.source_work());
        o.expire(1000);
        assert!(o.source_work(), "G1 connected but silent: the source takes the copy");
    }

    #[test]
    fn newcomer_admission_bounded_by_copy_capacity() {
        // No trusted gluon, source with 1 channel: 2 nucleons at most in flight or under check.
        let mut o = scheduler(20, 5, 0, &[], &[G1, G2]);
        assert_eq!(o.lend(G1, 10, 0).nucleons.len(), 2);
        assert_eq!(o.lend(G2, 10, 0).nucleons.len(), 0);
        // A trusted gluon with 2 channels arrives: capacity 2 × (2 + 1) = 6.
        o.registry.reputation.insert(G3, 5);
        o.arrive(G3, 2);
        assert_eq!(o.lend(G2, 10, 0).nucleons.len(), 4);
        // The trusted gluon itself is never throttled.
        assert_eq!(o.lend(G3, 10, 0).nucleons.len(), 10);
    }

    #[test]
    fn measured_by_another_trusted_gluon_and_draw_follows_p() {
        let mut o = scheduler(2000, 0, 100_000, &[G1, G2], &[]); // 10%
        let f = o.lend(G1, 2000, 0);
        for x in &f.nucleons {
            o.give_back(G1, pion(G1, x, truth(x)), 0).unwrap();
        }
        let measurements = o.open;
        assert!((140..=260).contains(&measurements), "{measurements} measurements out of 2000 at 10%");
        assert!(!o.source_work(), "G2 can measure");
        assert!(o.lend(G1, 10, 0).nucleons.is_empty(), "G1 does not measure itself");
        while round(&mut o, G2, 50, false) > 0 {}
        assert!(o.finished());
        assert_eq!(o.stats().measurements as usize, measurements);
    }

    /// Runs `gluons` (the `liars` return wrong results) and the source until the
    /// end or until nothing moves any more; returns the number of rounds.
    fn play(o: &mut Scheduler, gluons: &[PeerId], liars: &[PeerId]) -> usize {
        for t in 0..1000 {
            o.expire(0);
            let mut moved = source(o) > 0;
            for g in gluons {
                moved |= round(o, *g, 4, liars.contains(g)) > 0;
            }
            if o.finished() || !moved {
                return t;
            }
        }
        panic!("endless reaction");
    }

    #[test]
    fn decoherence_settled_by_three_votes_liar_banned() {
        // p = 100%: every pion of G1 is measured.
        let mut o = scheduler(1, 0, 1_000_000, &[G1, G2, G3, G4], &[]);
        round(&mut o, G1, 1, true); // G1 lies
        play(&mut o, &[G2, G3, G4], &[]);
        assert!(o.finished());
        assert!(o.is_banned(&G1) && !o.is_banned(&G2) && !o.is_banned(&G3) && !o.is_banned(&G4));
        assert_eq!(o.results().unwrap()[0], 0u64.to_le_bytes());
        assert!(o.authors().contains_key(&Voter::Gluon(G2)) || o.authors().contains_key(&Voter::Gluon(G3)));
        // One measurement (decoherence), then 2 votes to reach q = 3 matching ones.
        let s = o.stats();
        assert_eq!((s.measurements, s.arbitrations, s.decoherences, s.banned, s.source), (1, 2, 1, 1, 0));
        assert!(o.events().contains(&Event::Decoherence { nucleon: 0 }));
    }

    #[test]
    fn the_lying_measurer_loses_the_arbitration() {
        let mut o = scheduler(1, 0, 1_000_000, &[G1, G2, G3, G4], &[]);
        round(&mut o, G1, 1, false);
        // The one the source drew to measure lies.
        let measurer = [G2, G3, G4].into_iter().find(|g| round(&mut o, *g, 1, true) > 0).unwrap();
        play(&mut o, &[G2, G3, G4], &[]);
        assert!(o.finished());
        assert!(o.is_banned(&measurer) && !o.is_banned(&G1));
        assert_eq!(o.reputation(&G1), 1);
    }

    #[test]
    fn the_measurer_is_drawn_by_the_source() {
        // Ten trusted gluons: only the drawn one receives the measurement, and the draws spread out.
        let g: Vec<PeerId> = (10..20).map(|b| PeerId([b; 32])).collect();
        let mut o = scheduler(200, 0, 1_000_000, &g, &[]);
        let mut by_measurer = BTreeMap::<PeerId, u32>::new();
        for _ in 0..200 {
            let f = o.lend(g[0], 1, 0);
            let n = &f.nucleons[0];
            o.give_back(g[0], pion(g[0], n, truth(n)), 0).unwrap();
            let mut who = Vec::new();
            for x in &g[1..] {
                if o.can_take(*x, n) {
                    who.push(*x);
                }
            }
            assert_eq!(who.len(), 1, "a single vote, a single one drawn");
            let x = who[0];
            let m = o.lend(x, 1, 0).nucleons.remove(0);
            assert_eq!(m.id(), n.id());
            o.give_back(x, pion(x, &m, truth(&m)), 0).unwrap();
            *by_measurer.entry(x).or_default() += 1;
        }
        assert!(o.finished());
        assert_eq!(by_measurer.len(), 9, "every trusted gluon was drawn: {by_measurer:?}");
    }

    #[test]
    fn no_majority_after_seven_votes_the_nucleon_restarts() {
        let g: Vec<PeerId> = (10..17).map(|b| PeerId([b; 32])).collect();
        let mut o = scheduler(1, 0, 1_000_000, &g, &[]);
        // Seven verdicts, all different.
        for _ in 0..20 {
            for (k, x) in g.iter().enumerate() {
                for n in o.lend(*x, 1, 0).nucleons {
                    o.give_back(*x, pion(*x, &n, vec![k as u8]), 0).unwrap();
                }
            }
            if o.stats().no_majority > 0 {
                break;
            }
        }
        assert_eq!(o.stats().no_majority, 1);
        assert_eq!(o.stats().measurements + o.stats().arbitrations, 6);
        assert_eq!(o.stats().banned, 0, "without a majority, nobody is banned");
    }

    #[test]
    fn the_source_settles_alone() {
        // A single trusted gluon: its measurement falls to the source, which contradicts it.
        let mut o = scheduler(2, 0, 1_000_000, &[G1], &[]);
        round(&mut o, G1, 1, true);
        assert_eq!(source(&mut o), 1);
        assert!(o.is_banned(&G1));
        assert_eq!(o.stats().decoherences, 0, "the source does not open an arbitration");
        assert_eq!(o.need(), 1);
        assert_eq!(o.authors().get(&Voter::Source), Some(&1), "the source's result is kept");
    }

    #[test]
    fn ban_returns_unchecked_accepted_nucleons() {
        // G1 trusted, p = 0: everything is accepted unchecked, then it is caught at fault.
        let mut o = scheduler(5, 0, 0, &[G1, G2], &[]);
        round(&mut o, G1, 5, false);
        assert!(o.finished());
        o.ban(G1, 0);
        assert_eq!(o.events(), vec![Event::Banned { gluon: G1, returned: 5 }]);
        assert_eq!(o.need(), 5);
        assert!(o.lend(G1, 5, 0).nucleons.is_empty());
    }

    #[test]
    fn settled_checks_stay_settled() {
        let mut o = scheduler(2, 1, 0, &[G2], &[G1]);
        round(&mut o, G1, 2, false);
        round(&mut o, G2, 2, false);
        assert!(o.finished());
        o.ban(G2, 0);
        assert!(o.finished(), "a verified copy does not go back when the copier falls");
    }

    #[test]
    fn wrong_signed_hash_is_a_fraud() {
        let mut o = scheduler(2, 0, 0, &[G1], &[]);
        let f = o.lend(G1, 2, 0);
        let mut p = pion(G1, &f.nucleons[0], truth(&f.nucleons[0]));
        p.body.result_hash = [0; 32];
        assert_eq!(o.give_back(G1, p, 0), Err(Rejection::Fraud));
        assert!(o.is_banned(&G1));
        assert_eq!(o.need(), 2);
    }

    #[test]
    fn pion_not_lent_rejected() {
        let mut o = scheduler(3, 0, 0, &[G1, G2], &[]);
        let f = o.lend(G1, 1, 0);
        let n = &f.nucleons[0];
        assert_eq!(o.give_back(G1, pion(G1, n, truth(n)), 0), Ok(()));
        assert_eq!(o.give_back(G1, pion(G1, n, truth(n)), 0), Err(Rejection::NotLent), "duplicate");
        assert_eq!(o.give_back(G2, pion(G2, n, truth(n)), 0), Err(Rejection::NotLent), "already accepted");
        // Lent to G1, returned first by G2 (orphan): adopted, G1 arrives too late.
        let n = &o.lend(G1, 1, 0).nucleons[0].clone();
        assert_eq!(o.give_back(G2, pion(G2, n, truth(n)), 0), Ok(()));
        assert_eq!(o.give_back(G1, pion(G1, n, truth(n)), 0), Err(Rejection::NotLent));
        let mut unknown = pion(G1, n, truth(n));
        unknown.body.nucleon_id = [0; 32];
        assert_eq!(o.give_back(G1, unknown, 0), Err(Rejection::Unknown));
    }

    #[test]
    fn expired_lease_puts_back_in_play() {
        let mut o = scheduler(3, 0, 0, &[G1], &[]);
        let f = o.lend(G1, 2, 100);
        assert_eq!(o.need(), 1);
        assert_eq!(o.expire(500), Some(1100));
        assert_eq!(o.expire(1100), None);
        assert_eq!(o.need(), 3);
        // Returned late: the nucleon is free, the pion is adopted rather than recomputed.
        let n = &f.nucleons[0];
        assert_eq!(o.give_back(G1, pion(G1, n, truth(n)), 1100), Ok(()));
        assert_eq!((o.need(), o.stats().adopted), (2, 1));
        assert!(o.lend(G1, 3, 1100).nucleons.iter().all(|x| x.id() != n.id()), "no longer lent twice");
    }

    #[test]
    fn expired_copy_requested_again() {
        let mut o = scheduler(1, 5, 0, &[G1, G3], &[G2]);
        round(&mut o, G2, 1, false);
        // The drawn one takes the copy, then goes silent.
        let (silent, f) =
            [G1, G3].into_iter().map(|g| (g, o.lend(g, 1, 0))).find(|(_, f)| !f.nucleons.is_empty()).unwrap();
        let other = if silent == G1 { G3 } else { G1 };
        let n = f.nucleons[0].clone();
        // Lease expired: the copy is requested again (from the same one or the other), then
        // entrusted to the source if nobody takes it for one more lease.
        let mut t = 1000;
        while !o.finished() {
            o.expire(t);
            for x in o.lend(other, 1, t).nucleons {
                o.give_back(other, pion(other, &x, truth(&x)), t).unwrap();
            }
            source(&mut o);
            t += 500;
            assert!(t < 10_000);
        }
        assert_eq!(o.give_back(silent, pion(silent, &n, truth(&n)), t), Err(Rejection::NotLent));
        assert_eq!(o.reputation(&G2), 1);
    }

    /// Fusion pion of `coord` for the delegation `(number, begin, end)` of `o`.
    fn fusion_of(o: &Scheduler, coord: PeerId, (number, begin, end): (u64, usize, usize), res: Vec<u8>) -> FusionPion {
        FusionPion {
            body: crate::FusionBody {
                reaction_id: [0; 32],
                number,
                a: o.nucleon(begin).a,
                b: o.nucleon(end - 1).b,
                result_hash: hash(&res),
                result: InlineOrRef::Inline(res),
                merkle_root: [0; 32],
                leaves: (end - begin) as u64,
                gains: vec![(G2, 7)],
                banned: vec![G3],
                count: Stats { fresh: (end - begin) as u64, copies: 3, ..Stats::default() },
                coordinator: coord,
            },
            sig: Signature([0; 64]),
        }
    }

    #[test]
    fn returned_delegation_counts_for_its_whole_range() {
        let mut o = scheduler(10, 0, 0, &[G1], &[]);
        // The first 3 go to a direct gluon: the end of the longest free run is delegated.
        let f0 = o.lend(G1, 3, 0);
        assert_eq!(f0.nucleons.len(), 3);
        let d = o.delegate(G4, 4).unwrap();
        assert_eq!((d.1, d.2), (6, 10));
        assert_eq!((o.need(), o.open_delegations()), (3, 1));
        // The direct gluon never receives a delegated nucleon.
        let f = o.lend(G1, 10, 0);
        assert!(f.nucleons.iter().all(|n| n.a < 60), "{:?}", f.nucleons.iter().map(|n| n.a).collect::<Vec<_>>());
        for n in f0.nucleons.iter().chain(&f.nucleons) {
            o.give_back(G1, pion(G1, n, truth(n)), 0).unwrap();
        }
        while round(&mut o, G1, 10, false) > 0 {}
        assert!(!o.finished() && o.results().is_none());
        // Wrong coordinator, wrong range, wrong hash: rejected.
        assert_eq!(o.fusion(d.0, fusion_of(&o, G5, d, vec![1]), 0), Err(Rejection::NotLent));
        let mut wrong = fusion_of(&o, G4, d, vec![1]);
        wrong.body.b += 1;
        assert_eq!(o.fusion(d.0, wrong, 0), Err(Rejection::Format));
        let mut wrong = fusion_of(&o, G4, d, vec![1]);
        wrong.body.result_hash = [0; 32];
        assert_eq!(o.fusion(d.0, wrong, 0), Err(Rejection::Format));
        assert_eq!(o.fusion(d.0, fusion_of(&o, G4, d, vec![0xf0]), 0), Ok(Intake::Accepted(4)));
        assert_eq!(o.fusion(d.0, fusion_of(&o, G4, d, vec![0xf0]), 0), Err(Rejection::NotLent), "duplicate");
        assert!(o.finished());
        // 6 direct results, then a single one for the delegated range; same for the leaves.
        let r = o.results().unwrap();
        assert_eq!(r.len(), 7);
        assert_eq!(r[6], [0xf0]);
        assert_eq!(o.leaves().unwrap().len(), 7);
        // Reputation and counters reported up.
        assert_eq!(o.reputation(&G2), 7);
        assert!(o.is_banned(&G3));
        assert_eq!(o.stats().fresh, 6 + 4);
        assert_eq!(o.open_delegations(), 0);
    }

    #[test]
    fn delegation_taken_back_then_orphan_pions_adopted() {
        let mut o = scheduler(6, 0, 0, &[G1, G2], &[]);
        let d = o.delegate(G4, 100).unwrap();
        assert_eq!((d.1, d.2, o.need()), (0, 6, 0));
        assert!(o.lend(G1, 4, 0).nucleons.is_empty());
        // The coordinator goes down: the range comes back, and the orphan G2 returns
        // the pions it computed for it: adopted, nothing is recomputed.
        assert_eq!(o.take_back(d.0, 0), 6);
        assert_eq!(o.need(), 6);
        let ns: Vec<Nucleon> = (0..4).map(|i| o.nucleon(i).clone()).collect();
        for n in &ns {
            o.give_back(G2, pion(G2, n, truth(n)), 0).unwrap();
        }
        assert_eq!((o.need(), o.stats().adopted), (2, 4));
        // The two that remain are lent normally, never an adopted one.
        let f = o.lend(G1, 10, 0);
        assert_eq!(f.nucleons.iter().map(|n| n.a).collect::<Vec<_>>(), [40, 50]);
        // An orphan arrives after this loan: its pion is adopted, G1's arrives too late.
        let n4 = &f.nucleons[0];
        o.give_back(G2, pion(G2, n4, truth(n4)), 0).unwrap();
        assert_eq!(o.stats().adopted, 5);
        assert_eq!(o.give_back(G1, pion(G1, n4, truth(n4)), 0), Err(Rejection::NotLent));
        let n5 = &f.nucleons[1];
        o.give_back(G1, pion(G1, n5, truth(n5)), 0).unwrap();
        assert!(o.finished());
        assert_eq!(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0), Err(Rejection::Unknown), "delegation taken back");
        let r = o.results().unwrap();
        assert!(r.iter().enumerate().all(|(i, x)| *x == (i as u64 * 10).to_le_bytes()));
    }

    #[test]
    fn orphan_newcomer_adopted_within_copy_capacity() {
        // No trusted gluon, source with 1 channel: copy capacity 2.
        let mut o = scheduler(6, 5, 0, &[], &[G1]);
        let ns: Vec<Nucleon> = (0..6).map(|i| o.nucleon(i).clone()).collect();
        let accepted = ns.iter().filter(|n| o.give_back(G1, pion(G1, n, truth(n)), 0).is_ok()).count();
        assert_eq!(accepted, 2, "a pion from an orphan newcomer must be copied: bounded like a loan");
        assert_eq!(o.stats().adopted, 2);
    }

    #[test]
    fn reputation_set_by_the_parent_and_tally() {
        let mut o = scheduler(4, 3, 0, &[], &[G1]);
        assert!(!o.trusted(&G1));
        o.set_reputation(G1, 3, false, 0);
        assert!(o.trusted(&G1), "reputation from the cascade, not only local");
        round(&mut o, G1, 4, false);
        assert!(o.finished());
        assert_eq!(o.tally(), (vec![], vec![]), "p = 0: nothing verified, nothing to report up");
        let mut o = scheduler(2, 5, 0, &[G2], &[G1]);
        round(&mut o, G1, 2, false);
        round(&mut o, G2, 2, false);
        o.set_reputation(G3, 0, true, 0);
        assert_eq!(o.tally(), (vec![(G1, 2)], vec![G3]));
        // The parent's answer arrives after local gains: they add up.
        o.set_reputation(G1, 10, false, 0);
        assert_eq!(o.reputation(&G1), 12);
    }

    #[test]
    fn registry_round_trip() {
        let mut r = Registry::default();
        r.reputation.insert(G1, 300);
        r.banned.insert(G5);
        let o = crate::encode(&r);
        assert_eq!(crate::decode::<Registry>(&o).unwrap(), r);
        let o = Scheduler::new(nucleons(1), params(300, 0), r);
        assert!(o.trusted(&G1) && o.is_banned(&G5) && !o.trusted(&G5));
    }

    // --- Audits of delegations (§ 5.6) ---

    const G6: PeerId = PeerId([6; 32]);

    /// 100 nucleons all delegated to G4; G1, G2, G3 trusted and off-branch;
    /// G5 (in G4's branch) trusted and connected, never drawn for the audit.
    fn scheduler_audit(audit_min: u32, truth_ppm: u32) -> (Scheduler, (u64, usize, usize)) {
        let mut r = Registry::default();
        for g in [G1, G2, G3, G5] {
            r.reputation.insert(g, 1);
        }
        let p = Params { audit_min, audit_ppm: 3_000, truth_ppm, ..params(1, 0) };
        let mut o = Scheduler::new(nucleons(100), p, r);
        for g in [G1, G2, G3, G5] {
            o.arrive(g, 2);
        }
        let d = o.delegate(G4, 100).unwrap();
        o.branch(d.0, G5);
        (o, d)
    }

    fn positions(r: Result<Intake, Rejection>) -> Vec<usize> {
        match r {
            Ok(Intake::Audit(v)) => v,
            x => panic!("audit expected: {x:?}"),
        }
    }

    /// The off-branch trusted gluons (and the source) recompute everything drawn
    /// for them; `wrong`: those that return wrong results.
    fn recompute(o: &mut Scheduler, wrong: &[PeerId]) {
        for _ in 0..50 {
            if !o.resolutions.is_empty() {
                return;
            }
            let mut moved = source(o) > 0;
            for g in [G1, G2, G3, G5] {
                moved |= round(o, g, 20, wrong.contains(&g)) > 0;
            }
            if !moved {
                return;
            }
        }
    }

    #[test]
    fn honest_audit_accepts_the_fusion() {
        let (mut o, d) = scheduler_audit(5, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        assert_eq!(pos.len(), 5, "max(0.3% of 100, 5)");
        assert!(!o.finished() && o.resolution(d.0).is_none());
        for &i in &pos {
            let n = o.nucleon(i).clone();
            o.leaf_proof(d.0, i, pion(G6, &n, truth(&n)), &n, 0);
        }
        // G5 is trusted and connected, but in the branch: never drawn.
        assert!(o.lend(G5, 20, 0).nucleons.is_empty());
        recompute(&mut o, &[]);
        assert_eq!(o.resolution(d.0), Some(Issue::Accepted(100)));
        assert!(o.finished());
        assert_eq!((o.stats().audits, o.stats().decoherences), (5, 0));
        assert!(!o.escalated(&G4));
    }

    #[test]
    fn wrong_leaf_gluon_banned_coordinator_escalated() {
        let (mut o, d) = scheduler_audit(5, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        for (k, &i) in pos.iter().enumerate() {
            let n = o.nucleon(i).clone();
            // The 3rd leaf is wrong, properly signed by its gluon G6.
            let r = if k == 2 { vec![0xee] } else { truth(&n) };
            o.leaf_proof(d.0, i, pion(G6, &n, r), &n, 0);
        }
        recompute(&mut o, &[]);
        assert_eq!(o.resolution(d.0), Some(Issue::Fault(Fault::Gluons { gluons: vec![G6], escalation: true })));
        assert!(o.is_banned(&G6) && !o.is_banned(&G4), "without demotion");
        assert!(o.escalated(&G4));
        // Nothing of the wrong fusion is kept; the delegation stays with G4, which returns another, audited ×10.
        assert_eq!(o.open_delegations(), 1);
        assert_eq!(positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0)).len(), 50);
        assert!(!o.finished());
    }

    #[test]
    fn wrong_leaf_signed_by_the_coordinator_is_its_fault() {
        let (mut o, d) = scheduler_audit(3, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        let n = o.nucleon(pos[0]).clone();
        o.leaf_proof(d.0, pos[0], pion(G4, &n, vec![0xee]), &n, 0);
        recompute(&mut o, &[]);
        assert_eq!(o.resolution(d.0), Some(Issue::Fault(Fault::Coordinator(G4))));
        assert!(o.is_banned(&G4));
        assert_eq!(o.open_delegations(), 0);
        assert!(o.need() > 0);
    }

    #[test]
    fn lying_recomputation_loses_the_arbitration() {
        // The off-branch trusted gluon that recomputes lies: arbitration, and it is the one banned.
        let (mut o, d) = scheduler_audit(1, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        let n = o.nucleon(pos[0]).clone();
        o.leaf_proof(d.0, pos[0], pion(G6, &n, truth(&n)), &n, 0);
        let liar = [G1, G2, G3].into_iter().find(|g| round(&mut o, *g, 1, true) > 0).unwrap();
        recompute(&mut o, &[]);
        assert_eq!(o.resolution(d.0), Some(Issue::Accepted(100)));
        assert!(o.is_banned(&liar) && !o.is_banned(&G6));
        assert_eq!(o.stats().decoherences, 1);
    }

    #[test]
    fn proven_fraud_bans_and_takes_back() {
        let (mut o, d) = scheduler_audit(5, 0);
        positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        o.fraud(d.0, G4, 0);
        assert_eq!(o.resolution(d.0), Some(Issue::Fault(Fault::Coordinator(G4))));
        assert!(o.is_banned(&G4));
        assert_eq!(o.need(), 100);
        // Fraud by a sub-coordinator: it is banned, the audited coordinator goes into escalation.
        let d = o.delegate(G6, 100).unwrap();
        positions(o.fusion(d.0, fusion_of(&o, G6, d, vec![1]), 0));
        o.fraud(d.0, G3, 0);
        assert!(o.is_banned(&G3) && !o.is_banned(&G6) && o.escalated(&G6));
    }

    #[test]
    fn leaf_of_a_banned_gluon_redone_without_escalation() {
        let (mut o, d) = scheduler_audit(2, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        o.credit(&[], &[G6], 0);
        for &i in &pos {
            let n = o.nucleon(i).clone();
            o.leaf_proof(d.0, i, pion(G6, &n, truth(&n)), &n, 0);
        }
        assert_eq!(o.resolution(d.0), Some(Issue::Fault(Fault::Gluons { gluons: vec![G6], escalation: false })));
        assert!(!o.escalated(&G4) && !o.is_banned(&G4));
        assert_eq!(o.open_delegations(), 1, "to be redone by G4");
        assert_eq!(positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0)).len(), 2);
    }

    // --- Nucleons of several grains (§ 4.4) ---

    /// The grains `[a, b)` of an assembled nucleon, one by one (the "truth" of a nucleon of several grains).
    fn truth_assembled(n: &Nucleon) -> Vec<u8> {
        [n.a.to_le_bytes(), n.b.to_le_bytes()].concat()
    }

    #[test]
    fn multi_grain_slices() {
        let mut o = scheduler(10, 0, 0, &[G1], &[]);
        // 35 units: 3 grains of 10 per nucleon.
        let f = o.lend_slices(G1, 2, 35, 0);
        let ranges: Vec<_> = f.nucleons.iter().map(|n| (n.a, n.b, n.fuel_max)).collect();
        assert_eq!(ranges, [(0, 30, 300), (30, 60, 300)], "range joined, fuel added up");
        assert_eq!(o.need(), 4);
        // A pion for a grain taken into a larger nucleon is worth nothing.
        let g0 = o.grains[0].clone();
        assert_eq!(o.give_back(G1, pion(G1, &g0, truth(&g0)), 0), Err(Rejection::NotLent));
        for n in &f.nucleons {
            o.give_back(G1, pion(G1, n, truth_assembled(n)), 0).unwrap();
        }
        assert_eq!(o.accepted(), 6, "an accepted nucleon counts all its grains");
        // The rest as nucleons of one grain, then the results in range order.
        round(&mut o, G1, 10, false);
        assert!(o.finished());
        let r = o.results().unwrap();
        assert_eq!(r.len(), 2 + 4);
        assert_eq!(r[0], truth_assembled(&f.nucleons[0]));
        assert_eq!(r[2], 60u64.to_le_bytes());
        let ranges: Vec<_> = o.leaves().unwrap().iter().map(|(_, a, b)| (*a, *b)).collect();
        assert_eq!(ranges, [(0, 30), (30, 60), (60, 70), (70, 80), (80, 90), (90, 100)]);
    }

    #[test]
    fn an_expired_nucleon_restarts_as_grains() {
        let mut o = scheduler(6, 0, 0, &[G1, G2], &[]);
        let f = o.lend_slices(G1, 1, 60, 0);
        assert_eq!((f.nucleons[0].a, f.nucleons[0].b), (0, 60));
        assert_eq!(o.need(), 0);
        assert!(o.lend(G2, 2, 10).nucleons.is_empty());
        // Lease expired: the 6 grains become free again, in order.
        o.expire(1_000);
        assert_eq!(o.need(), 6);
        let f2 = o.lend_slices(G2, 2, 20, 1_000);
        let ranges: Vec<_> = f2.nucleons.iter().map(|n| (n.a, n.b)).collect();
        assert_eq!(ranges, [(0, 20), (20, 40)]);
        // The late pion of the undone nucleon is unknown.
        assert_eq!(
            o.give_back(G1, pion(G1, &f.nucleons[0], truth_assembled(&f.nucleons[0])), 1_000),
            Err(Rejection::Unknown)
        );
    }

    #[test]
    fn a_measured_and_banned_nucleon_restarts_as_grains() {
        // p = 100%: each nucleon of a trusted gluon is measured by another trusted one.
        let mut o = scheduler(4, 1, 1_000_000, &[G1, G2], &[]);
        let f = o.lend_slices(G1, 1, 40, 0);
        let n = f.nucleons[0].clone();
        o.give_back(G1, pion(G1, &n, vec![0xee]), 0).unwrap();
        // The measurement covers the same nucleon of 4 grains; G1 lied.
        let m = o.lend_slices(G2, 2, 0, 0);
        assert_eq!(m.nucleons, vec![n.clone()]);
        o.give_back(G2, pion(G2, &n, truth_assembled(&n)), 0).unwrap();
        // Decoherence: the source settles with G2 (q = 3, no other trusted gluon free).
        source(&mut o);
        assert!(o.is_banned(&G1));
        assert_eq!(o.accepted(), 4);
        assert!(o.finished());
    }

    #[test]
    fn audit_of_a_multi_grain_leaf() {
        let (mut o, d) = scheduler_audit(100, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        assert_eq!(pos.len(), 100, "the whole range drawn");
        // The coordinator fissioned by 4 grains: 25 leaves, each one
        // proven for each of its 4 drawn grains.
        for &i in &pos {
            let begin = d.1 + (i - d.1) / 4 * 4;
            let n = assemble(&o.grains[begin..begin + 4]);
            o.leaf_proof(d.0, i, pion(G6, &n, truth_assembled(&n)), &n, 0);
        }
        let open = o.states.iter().filter(|e| matches!(e, State::Control { .. })).count();
        assert_eq!(open, 25, "one recomputation per leaf, not per drawn grain");
        let mut completed = 0;
        for _ in 0..50 {
            if o.resolution(d.0).is_some_and(|i| i == Issue::Accepted(100)) {
                completed = 1;
                break;
            }
            for g in [G1, G2, G3] {
                let f = o.lend(g, 20, 0);
                for x in &f.nucleons {
                    assert_eq!(x.b - x.a, 40, "the recomputation covers the whole leaf");
                    o.give_back(g, pion(g, x, truth_assembled(x)), 0).unwrap();
                }
            }
            source(&mut o);
        }
        assert_eq!(completed, 1);
        assert_eq!(o.stats().audits, 25);
        assert!(o.finished());
    }

    #[test]
    fn wrong_multi_grain_leaf_undone_on_take_back() {
        let (mut o, d) = scheduler_audit(2, 0);
        let pos = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0));
        let begin = d.1 + (pos[0] - d.1) / 2 * 2;
        let n = assemble(&o.grains[begin..begin + 2]);
        // Wrong leaf signed by the coordinator itself: the range is taken back, grain by grain.
        o.leaf_proof(d.0, pos[0], pion(G4, &n, vec![0xee]), &n, 0);
        recompute(&mut o, &[]);
        assert_eq!(o.resolution(d.0), Some(Issue::Fault(Fault::Coordinator(G4))));
        // Take-back: no assembled nucleon left from the audited leaf, its grains go back alone.
        assert!(o.size.iter().all(|&k| k == 1));
        assert_eq!(o.need() + o.states.iter().filter(|e| !matches!(e, State::Free)).count() as u64, 100);
    }

    #[test]
    fn ground_truth_drawn_over_the_whole_range() {
        // r = 100%: each nucleon of the range is drawn, on top of the audit.
        let (mut o, d) = scheduler_audit(5, 1_000_000);
        assert_eq!(positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0)).len(), 100);
        // r = 0.5% over 100,000 nucleons: ~500 drawn on top of the audit's 300.
        let mut o = Scheduler::new(
            nucleons(100_000),
            Params { audit_ppm: 3_000, audit_min: 30, truth_ppm: 5_000, ..params(1, 0) },
            Registry::default(),
        );
        let d = o.delegate(G4, 100_000).unwrap();
        let k = positions(o.fusion(d.0, fusion_of(&o, G4, d, vec![1]), 0)).len();
        assert!((700..=900).contains(&k), "{k}");
    }
}
