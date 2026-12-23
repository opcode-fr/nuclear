//! Simulation of a reaction: gluons that are honest, failing, flaky or cheating
//! (including collusion), cascade of coordinators, entanglement (§ 5 of design v0.12).
//!
//! Round-based model: in each round, each channel of a gluon executes one task
//! (fresh nucleon, entangled copy, measurement, audit, ground truth, arbitration).
//! Time is only an ordering; what matters: who computes what, how many
//! times, and what remains wrong in the final result.
//!
//! A result is a "class": 0 = correct, 1 = the wrong result shared by the
//! accomplices, any other value = an isolated wrong result (lone cheater, hardware failure).

use crate::rng::Rng;
use std::collections::{HashMap, VecDeque};

const NONE: u32 = u32::MAX;
const CLASS_COLLUDE: u64 = 1;
const LONE_BASE: u64 = 1 << 40;
const FLAKY_BASE: u64 = 1 << 50;
/// Arbitration: at most KMAX votes (the quorum q is in Cfg).
const KMAX: usize = 7;

#[derive(Clone, Debug)]
pub struct Cfg {
    pub n: usize,
    pub g: usize,
    pub fanout: usize,
    /// Measurement rate of a trusted gluon (Q7).
    pub p: f64,
    /// Ground truth: fraction recomputed by the source outside the top branch.
    pub r: f64,
    /// Audit of a delegation by its parent: rate per nucleon ...
    pub audit_rate: f64,
    /// ... and at least `audit_min` nucleons per delegation (rate = max(rate, min / range)).
    pub audit_min: f64,
    /// After a wrong leaf found by audit or ground truth: audit rate × esc.
    pub esc: f64,
    /// Coordinator demoted after this many wrong leaves (0 = never): its branch
    /// is recomputed (except what has already been verified outside the branch).
    pub demote_after: u32,
    /// Verified nucleons needed to become trusted (before that: always entangled).
    pub rep_trusted: u32,
    /// Share of honest gluons that are newcomers at the start of the reaction.
    pub new_frac: f64,
    /// Probability per round that a gluon leaves without warning (failure, tab closed);
    /// it is replaced by a newcomer gluon (new identity).
    pub churn: f64,
    pub native_frac: f64,
    /// Flaky gluons (hardware failure): isolated wrong result with probability `flaky_err`.
    pub flaky_frac: f64,
    pub flaky_err: f64,
    /// Lone cheaters: isolated wrong result on a fraction `lone_rate` of their nucleons.
    pub lone_frac: f64,
    pub lone_rate: f64,
    /// Accomplices: same shared wrong result on `collude_rate` of their nucleons, and they
    /// confirm it when they measure it.
    pub collude_frac: f64,
    pub collude_rate: f64,
    /// Cheaters arrive as newcomers (Sybil) instead of trusted (sleepers).
    pub cheat_new: bool,
    /// Share of leaf coordinators that are accomplices, and share of their branch made of accomplices.
    pub coord_collude: f64,
    pub capture: f64,
    /// On a ban, also recompute what the key confirmed as a measurer.
    pub reverify_vouched: bool,
    /// Matching votes needed to settle a decoherence (§ 5.1, q).
    pub quorum: usize,
    /// On a ban, recompute the key's unmeasured results (§ 5.2).
    pub recompute_on_ban: bool,
    pub seed: u64,
    pub max_rounds: u32,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg {
            n: 1_000_000,
            g: 10_000,
            fanout: 100,
            p: 0.02,
            r: 0.0,
            audit_rate: 0.0,
            audit_min: 0.0,
            esc: 1.0,
            demote_after: 0,
            rep_trusted: 100,
            new_frac: 0.0,
            churn: 0.0,
            native_frac: 0.2,
            flaky_frac: 0.0,
            flaky_err: 0.0,
            lone_frac: 0.0,
            lone_rate: 0.0,
            collude_frac: 0.0,
            collude_rate: 0.0,
            cheat_new: false,
            coord_collude: 0.0,
            capture: 1.0,
            reverify_vouched: false,
            quorum: 2,
            recompute_on_ban: true,
            seed: 1,
            max_rounds: 100_000,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Honest,
    Flaky,
    Lone,
    Colluder,
}

struct Ident {
    kind: Kind,
    rep: u32,
    banned: bool,
    owned: Vec<(u32, u32)>,   // (nucleon, generation)
    vouched: Vec<(u32, u32)>, // nucleons confirmed as a measurer
}

struct Slot {
    ident: u32,
    chans: u32,
    leaf: u32,
}

struct Coord {
    lo: u32,
    hi: u32,
    leaf_lo: u32,
    leaf_hi: u32,
    parent: u32,
    colluding: bool,
    mult: f64,
    bad: u32,
    range: f64,
    demoted: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum St {
    Queued,
    Running,
    AwaitCopy,
    Provisional,
    Verified,
    Disputing,
}

#[derive(Clone, Copy)]
struct Nuc {
    st: St,
    owner: u32,
    class: u64,
    leaf: u32,
    gen: u32,
    recompute: bool,
    ext_verified: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scope {
    Leaf(u32),
    OutOf(u32),
    All,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ck {
    Copy,
    Measure,
    Audit(u32),
    Truth,
}

#[derive(Clone, Copy)]
enum TaskKind {
    Fresh,
    Check { ck: Ck, scope: Scope, dispute: bool },
}

#[derive(Clone, Copy)]
struct Task {
    n: u32,
    gen: u32,
    kind: TaskKind,
    deferred: u32,
}

struct Dispute {
    votes: Vec<(u32, u64)>,
    scope: Scope,
    origin: Ck,
}

#[derive(Default, Clone, Debug)]
pub struct Out {
    pub rounds: u32,
    pub fresh: u64,
    pub recompute: u64,
    pub copy: u64,
    pub measure: u64,
    pub audit: u64,
    pub truth: u64,
    pub dispute: u64,
    pub wasted: u64,
    pub wrong_final: u64,
    pub cheaters: u64,
    pub cheaters_banned: u64,
    pub honest_banned: u64,
    pub coords: u64,
    pub coords_colluding: u64,
    pub demoted: u64,
    pub depth: u32,
    pub widened: u64,
    pub unresolved: u64,
    /// Nucleons freshly computed by the cheaters (for m, nucleons per cheater).
    pub cheat_work: u64,
}

impl Out {
    pub fn executions(&self) -> u64 {
        self.fresh
            + self.recompute
            + self.copy
            + self.measure
            + self.audit
            + self.truth
            + self.dispute
            + self.wasted
    }
}

pub struct Sim {
    cfg: Cfg,
    rng: Rng,
    ids: Vec<Ident>,
    slots: Vec<Slot>,
    coords: Vec<Coord>,
    nleaf: u32,
    nucs: Vec<Nuc>,
    fresh: VecDeque<u32>,
    checks: Vec<Task>,
    disputes: HashMap<u32, Dispute>,
    flaky_ctr: u64,
    out: Out,
}

impl Sim {
    pub fn new(cfg: Cfg) -> Self {
        let mut rng = Rng::new(cfg.seed);
        let g = cfg.g;
        let f = cfg.fanout;
        assert!(g > f, "there must be more gluons than the fanout");

        // Cascade: leaves = groups of F consecutive gluons, then we group
        // by F until there are at most F nodes under the source.
        let mut coords: Vec<Coord> = Vec::new();
        let mut level: Vec<u32> = Vec::new();
        let mut lo = 0;
        while lo < g {
            let hi = (lo + f).min(g);
            let id = coords.len() as u32;
            coords.push(Coord {
                lo: lo as u32,
                hi: hi as u32,
                leaf_lo: id,
                leaf_hi: id + 1,
                parent: NONE,
                colluding: false,
                mult: 1.0,
                bad: 0,
                range: 0.0,
                demoted: false,
            });
            level.push(id);
            lo = hi;
        }
        let nleaf = coords.len() as u32;
        let mut depth = 1;
        while level.len() > f {
            let mut up = Vec::new();
            for chunk in level.chunks(f) {
                let id = coords.len() as u32;
                let first = &coords[chunk[0] as usize];
                let last = &coords[*chunk.last().unwrap() as usize];
                let c = Coord {
                    lo: first.lo,
                    hi: last.hi,
                    leaf_lo: first.leaf_lo,
                    leaf_hi: last.leaf_hi,
                    parent: NONE,
                    colluding: false,
                    mult: 1.0,
                    bad: 0,
                    range: 0.0,
                    demoted: false,
                };
                coords.push(c);
                for &ch in chunk {
                    coords[ch as usize].parent = id;
                }
                up.push(id);
            }
            level = up;
            depth += 1;
        }
        assert!(level.len() >= 2, "the source must have at least two children");

        // Accomplice leaf coordinators, and placement of the accomplices.
        let n_cc = (cfg.coord_collude * nleaf as f64).round() as usize;
        let mut leaves: Vec<u32> = (0..nleaf).collect();
        shuffle(&mut rng, &mut leaves);
        for &l in &leaves[..n_cc] {
            coords[l as usize].colluding = true;
        }
        let mut kinds: Vec<Option<Kind>> = vec![None; g];
        let mut colluders_left = (cfg.collude_frac * g as f64).round() as usize;
        for &l in &leaves[..n_cc] {
            let c = &coords[l as usize];
            let want = (cfg.capture * (c.hi - c.lo) as f64).round() as usize;
            for s in c.lo..c.lo + want.min(colluders_left) as u32 {
                kinds[s as usize] = Some(Kind::Colluder);
            }
            colluders_left -= want.min(colluders_left);
        }
        let mut free: Vec<usize> = (0..g).filter(|&s| kinds[s].is_none()).collect();
        shuffle(&mut rng, &mut free);
        let mut it = free.into_iter();
        for _ in 0..colluders_left {
            if let Some(s) = it.next() {
                kinds[s] = Some(Kind::Colluder);
            }
        }
        let n_lone = (cfg.lone_frac * g as f64).round() as usize;
        let n_flaky = (cfg.flaky_frac * g as f64).round() as usize;
        for _ in 0..n_lone {
            if let Some(s) = it.next() {
                kinds[s] = Some(Kind::Lone);
            }
        }
        for _ in 0..n_flaky {
            if let Some(s) = it.next() {
                kinds[s] = Some(Kind::Flaky);
            }
        }

        let mut ids = Vec::with_capacity(g * 2);
        let mut slots = Vec::with_capacity(g);
        let mut leaf_of = vec![0u32; g];
        for l in 0..nleaf {
            let c = &coords[l as usize];
            for s in c.lo..c.hi {
                leaf_of[s as usize] = l;
            }
        }
        let mut out = Out::default();
        for s in 0..g {
            let kind = kinds[s].unwrap_or(Kind::Honest);
            let cheater = matches!(kind, Kind::Lone | Kind::Colluder);
            if cheater {
                out.cheaters += 1;
            }
            let newbie = if cheater { cfg.cheat_new } else { rng.chance(cfg.new_frac) };
            ids.push(Ident {
                kind,
                rep: if newbie { 0 } else { cfg.rep_trusted },
                banned: false,
                owned: Vec::new(),
                vouched: Vec::new(),
            });
            let chans = if rng.chance(cfg.native_frac) { 8 } else { 3 };
            slots.push(Slot { ident: s as u32, chans, leaf: leaf_of[s] });
        }
        // Expected range of each delegation: in proportion to the channels.
        let total: f64 = slots.iter().map(|s| s.chans as f64).sum();
        let mut prefix = vec![0.0; g + 1];
        for s in 0..g {
            prefix[s + 1] = prefix[s] + slots[s].chans as f64;
        }
        for c in coords.iter_mut() {
            c.range = cfg.n as f64 * (prefix[c.hi as usize] - prefix[c.lo as usize]) / total;
        }
        out.coords = coords.len() as u64;
        out.coords_colluding = n_cc as u64;
        out.depth = depth;

        let nucs = vec![
            Nuc {
                st: St::Queued,
                owner: NONE,
                class: 0,
                leaf: 0,
                gen: 0,
                recompute: false,
                ext_verified: false,
            };
            cfg.n
        ];
        let fresh = (0..cfg.n as u32).collect();
        Sim {
            cfg,
            rng,
            ids,
            slots,
            coords,
            nleaf,
            nucs,
            fresh,
            checks: Vec::new(),
            disputes: HashMap::new(),
            flaky_ctr: 0,
            out,
        }
    }

    fn trusted(&self, id: u32) -> bool {
        self.ids[id as usize].rep >= self.cfg.rep_trusted
    }

    fn top_of(&self, leaf: u32) -> u32 {
        let mut c = leaf;
        while self.coords[c as usize].parent != NONE {
            c = self.coords[c as usize].parent;
        }
        c
    }

    /// A trusted, free executor, outside the exclusions, within the scope.
    fn pick(&mut self, scope: Scope, excl: &[u32], free: &[u32]) -> Option<usize> {
        let g = self.cfg.g as u32;
        let (lo, hi, xlo, xhi) = match scope {
            Scope::Leaf(l) => {
                let c = &self.coords[l as usize];
                (c.lo, c.hi, 0, 0)
            }
            Scope::OutOf(x) => {
                let c = &self.coords[x as usize];
                let (plo, phi) = if c.parent == NONE {
                    (0, g)
                } else {
                    let p = &self.coords[c.parent as usize];
                    (p.lo, p.hi)
                };
                (plo, phi, c.lo, c.hi)
            }
            Scope::All => (0, g, 0, 0),
        };
        let total = (hi - lo) - (xhi - xlo);
        if total == 0 {
            return None;
        }
        for _ in 0..64 {
            let mut s = lo + self.rng.below(total as u64) as u32;
            if xhi > xlo && s >= xlo {
                s += xhi - xlo;
            }
            let s = s as usize;
            if free[s] == 0 {
                continue;
            }
            let id = self.slots[s].ident;
            if self.ids[id as usize].banned || !self.trusted(id) || excl.contains(&id) {
                continue;
            }
            return Some(s);
        }
        None
    }

    fn exec(&mut self, id: u32, n: u32, fresh: bool) -> u64 {
        let kind = self.ids[id as usize].kind;
        match kind {
            Kind::Honest => 0,
            Kind::Flaky => {
                if self.rng.chance(self.cfg.flaky_err) {
                    self.flaky_ctr += 1;
                    FLAKY_BASE + self.flaky_ctr
                } else {
                    0
                }
            }
            Kind::Lone => {
                if fresh && self.rng.chance(self.cfg.lone_rate) {
                    LONE_BASE + id as u64
                } else {
                    0
                }
            }
            Kind::Colluder => {
                if fresh {
                    if self.rng.chance(self.cfg.collude_rate) {
                        CLASS_COLLUDE
                    } else {
                        0
                    }
                } else {
                    let nu = &self.nucs[n as usize];
                    let in_dispute = self
                        .disputes
                        .get(&n)
                        .map_or(false, |d| d.votes.iter().any(|v| v.1 == CLASS_COLLUDE));
                    if nu.class == CLASS_COLLUDE || in_dispute {
                        CLASS_COLLUDE
                    } else {
                        0
                    }
                }
            }
        }
    }

    fn push_check(&mut self, n: u32, ck: Ck, scope: Scope, dispute: bool) {
        let gen = self.nucs[n as usize].gen;
        self.checks.push(Task { n, gen, kind: TaskKind::Check { ck, scope, dispute }, deferred: 0 });
    }

    fn requeue(&mut self, n: u32) {
        let nu = &mut self.nucs[n as usize];
        if nu.st == St::Disputing || nu.st == St::Queued || nu.st == St::Running {
            return;
        }
        nu.st = St::Queued;
        nu.gen += 1;
        nu.recompute = true;
        nu.ext_verified = false;
        self.fresh.push_back(n);
    }

    /// Checks drawn when a result is accepted: audits of the ancestor
    /// delegations by their parent, ground truth by the source.
    fn draw_upper(&mut self, n: u32) {
        let leaf = self.nucs[n as usize].leaf;
        let mut x = leaf;
        loop {
            let c = &self.coords[x as usize];
            let parent = c.parent;
            let parent_colludes = parent != NONE && self.coords[parent as usize].colluding;
            if !(c.colluding && parent_colludes) {
                let base = if c.range > 0.0 { self.cfg.audit_min / c.range } else { 0.0 };
                let prob = (self.cfg.audit_rate.max(base) * c.mult).min(1.0);
                if self.rng.chance(prob) {
                    self.push_check(n, Ck::Audit(x), Scope::OutOf(x), false);
                }
            }
            if parent == NONE {
                break;
            }
            x = parent;
        }
        if self.rng.chance(self.cfg.r) {
            let top = self.top_of(leaf);
            self.push_check(n, Ck::Truth, Scope::OutOf(top), false);
        }
    }

    fn on_fresh(&mut self, id: u32, slot: usize, n: u32, class: u64) {
        let leaf = self.slots[slot].leaf;
        let gen = self.nucs[n as usize].gen;
        {
            let nu = &mut self.nucs[n as usize];
            nu.owner = id;
            nu.class = class;
            nu.leaf = leaf;
            nu.ext_verified = false;
        }
        self.ids[id as usize].owned.push((n, gen));
        let covered = self.coords[leaf as usize].colluding
            && self.ids[id as usize].kind == Kind::Colluder;
        if !self.trusted(id) {
            if covered {
                // The accomplice coordinator "entangles" with an accomplice: accepted.
                self.nucs[n as usize].st = St::Verified;
                self.ids[id as usize].rep += 1;
                self.draw_upper(n);
            } else {
                self.nucs[n as usize].st = St::AwaitCopy;
                self.push_check(n, Ck::Copy, Scope::Leaf(leaf), false);
            }
        } else {
            self.nucs[n as usize].st = St::Provisional;
            if !covered && self.rng.chance(self.cfg.p) {
                self.push_check(n, Ck::Measure, Scope::Leaf(leaf), false);
            }
            self.draw_upper(n);
        }
    }

    fn on_check(&mut self, id: u32, n: u32, ck: Ck, scope: Scope, class: u64) {
        let st = self.nucs[n as usize].st;
        if st == St::Disputing {
            self.disputes.get_mut(&n).unwrap().votes.push((id, class));
            self.try_resolve(n);
            return;
        }
        let nu = self.nucs[n as usize];
        if class == nu.class {
            let gen = nu.gen;
            let was_copy = st == St::AwaitCopy;
            let nu = &mut self.nucs[n as usize];
            if nu.st == St::AwaitCopy || nu.st == St::Provisional {
                nu.st = St::Verified;
            }
            if !matches!(scope, Scope::Leaf(_)) {
                nu.ext_verified = true;
            }
            let owner = nu.owner;
            self.ids[owner as usize].rep += 1;
            self.ids[id as usize].vouched.push((n, gen));
            if was_copy {
                self.draw_upper(n);
            }
        } else {
            self.nucs[n as usize].st = St::Disputing;
            self.disputes.insert(
                n,
                Dispute { votes: vec![(nu.owner, nu.class), (id, class)], scope, origin: ck },
            );
            self.push_check(n, ck, scope, true);
        }
    }

    fn try_resolve(&mut self, n: u32) {
        let d = self.disputes.get(&n).unwrap();
        let mut major = None;
        for &(_, c) in &d.votes {
            if d.votes.iter().filter(|v| v.1 == c).count() >= self.cfg.quorum {
                major = Some(c);
                break;
            }
        }
        let Some(m) = major else {
            if d.votes.len() >= KMAX {
                // No majority: we recompute the nucleon from scratch.
                self.disputes.remove(&n);
                self.out.unresolved += 1;
                self.nucs[n as usize].st = St::Provisional;
                self.requeue(n);
            } else {
                let (scope, origin) = (d.scope, d.origin);
                self.push_check(n, origin, scope, true);
            }
            return;
        };
        let d = self.disputes.remove(&n).unwrap();
        let owner = self.nucs[n as usize].owner;
        let owner_wrong = d.votes.iter().any(|v| v.0 == owner && v.1 != m);
        {
            let nu = &mut self.nucs[n as usize];
            nu.class = m;
            nu.st = St::Verified;
            if !matches!(d.scope, Scope::Leaf(_)) {
                nu.ext_verified = true;
            }
            if owner_wrong {
                nu.owner = d.votes.iter().find(|v| v.1 == m).unwrap().0;
            }
        }
        // Wrong leaf found outside the branch: the leaf coordinator let it
        // through (§ 5.6, point 3). Only that one is audited more, or even demoted; the
        // levels above keep their base rate.
        if owner_wrong && matches!(d.origin, Ck::Audit(_) | Ck::Truth) {
            let leaf = self.nucs[n as usize].leaf;
            self.escalate(leaf);
        }
        for (v, c) in d.votes {
            if c != m {
                self.ban(v);
            }
        }
    }

    fn escalate(&mut self, x: u32) {
        let esc = self.cfg.esc;
        let c = &mut self.coords[x as usize];
        c.bad += 1;
        c.mult = esc; // a single step, no compounding
        if self.cfg.demote_after > 0 && c.bad >= self.cfg.demote_after && !c.demoted {
            c.demoted = true;
            c.colluding = false;
            self.out.demoted += 1;
            let (llo, lhi) = (c.leaf_lo, c.leaf_hi);
            for n in 0..self.nucs.len() {
                let nu = self.nucs[n];
                if nu.leaf >= llo
                    && nu.leaf < lhi
                    && !nu.ext_verified
                    && matches!(nu.st, St::Provisional | St::Verified | St::AwaitCopy)
                {
                    self.requeue(n as u32);
                }
            }
        }
    }

    fn ban(&mut self, id: u32) {
        if self.ids[id as usize].banned {
            return;
        }
        self.ids[id as usize].banned = true;
        match self.ids[id as usize].kind {
            Kind::Lone | Kind::Colluder => self.out.cheaters_banned += 1,
            Kind::Honest => self.out.honest_banned += 1,
            Kind::Flaky => {}
        }
        let owned = std::mem::take(&mut self.ids[id as usize].owned);
        if !self.cfg.recompute_on_ban {
            return;
        }
        for (n, gen) in owned {
            let nu = self.nucs[n as usize];
            if nu.gen == gen && nu.owner == id && matches!(nu.st, St::Provisional | St::AwaitCopy) {
                self.requeue(n);
            }
        }
        if self.cfg.reverify_vouched {
            let vouched = std::mem::take(&mut self.ids[id as usize].vouched);
            for (n, gen) in vouched {
                let nu = self.nucs[n as usize];
                if nu.gen == gen && nu.st == St::Verified {
                    self.requeue(n);
                }
            }
        }
    }

    pub fn run(mut self) -> Out {
        let g = self.cfg.g;
        let mut free = vec![0u32; g];
        let mut departed = vec![false; g];
        let mut round = 0;
        loop {
            if self.fresh.is_empty() && self.checks.is_empty() {
                break;
            }
            round += 1;
            if round > self.cfg.max_rounds {
                eprintln!("max_rounds reached: {:?}", self.cfg);
                break;
            }
            for s in 0..g {
                let id = self.slots[s].ident;
                free[s] = if self.ids[id as usize].banned { 0 } else { self.slots[s].chans };
            }
            let mut running: Vec<(usize, Task)> = Vec::new();
            // 1. Checks first (they unblock acceptance).
            let pending = std::mem::take(&mut self.checks);
            for mut t in pending {
                if self.nucs[t.n as usize].gen != t.gen {
                    continue; // nucleon requeued in the meantime
                }
                let TaskKind::Check { ck, mut scope, dispute } = t.kind else { unreachable!() };
                if t.deferred >= 20 && scope != Scope::All {
                    scope = Scope::All;
                    self.out.widened += 1;
                    t.kind = TaskKind::Check { ck, scope, dispute };
                }
                let mut excl: Vec<u32> = vec![self.nucs[t.n as usize].owner];
                if let Some(d) = self.disputes.get(&t.n) {
                    excl.extend(d.votes.iter().map(|v| v.0));
                }
                match self.pick(scope, &excl, &free) {
                    Some(s) => {
                        free[s] -= 1;
                        running.push((s, t));
                    }
                    None => {
                        t.deferred += 1;
                        self.checks.push(t);
                    }
                }
            }
            // 2. Fresh nucleons in the remaining channels (pull).
            let start = self.rng.below(g as u64) as usize;
            'fill: for i in 0..g {
                let s = (start + i) % g;
                while free[s] > 0 {
                    let Some(n) = self.fresh.pop_front() else { break 'fill };
                    free[s] -= 1;
                    let gen = self.nucs[n as usize].gen;
                    self.nucs[n as usize].st = St::Running;
                    running.push((s, Task { n, gen, kind: TaskKind::Fresh, deferred: 0 }));
                }
            }
            // 3. Failures: the gluon leaves during the round, its work is lost.
            for s in 0..g {
                departed[s] = self.rng.chance(self.cfg.churn);
            }
            // 4. Results, in random order.
            shuffle(&mut self.rng, &mut running);
            for (s, t) in running {
                let id = self.slots[s].ident;
                let lost = departed[s] || self.ids[id as usize].banned;
                let stale = self.nucs[t.n as usize].gen != t.gen;
                match t.kind {
                    TaskKind::Fresh => {
                        if lost {
                            self.out.wasted += 1;
                            self.nucs[t.n as usize].st = St::Queued;
                            self.fresh.push_back(t.n);
                            continue;
                        }
                        if self.nucs[t.n as usize].recompute {
                            self.out.recompute += 1;
                        } else {
                            self.out.fresh += 1;
                        }
                        if matches!(self.ids[id as usize].kind, Kind::Lone | Kind::Colluder) {
                            self.out.cheat_work += 1;
                        }
                        let class = self.exec(id, t.n, true);
                        self.on_fresh(id, s, t.n, class);
                    }
                    TaskKind::Check { ck, scope, dispute } => {
                        if stale {
                            self.out.wasted += 1;
                            continue;
                        }
                        if lost {
                            self.out.wasted += 1;
                            self.checks.push(t);
                            continue;
                        }
                        if dispute {
                            self.out.dispute += 1;
                        } else {
                            match ck {
                                Ck::Copy => self.out.copy += 1,
                                Ck::Measure => self.out.measure += 1,
                                Ck::Audit(_) => self.out.audit += 1,
                                Ck::Truth => self.out.truth += 1,
                            }
                        }
                        let class = self.exec(id, t.n, false);
                        self.on_check(id, t.n, ck, scope, class);
                    }
                }
            }
            // 5. Those that left are replaced by honest newcomer gluons.
            for s in 0..g {
                if departed[s] {
                    let id = self.ids.len() as u32;
                    self.ids.push(Ident {
                        kind: Kind::Honest,
                        rep: 0,
                        banned: false,
                        owned: Vec::new(),
                        vouched: Vec::new(),
                    });
                    self.slots[s].ident = id;
                }
            }
        }
        self.out.rounds = round;
        self.out.wrong_final = self.nucs.iter().filter(|n| n.class != 0).count() as u64;
        debug_assert!(self.nucs.iter().all(|n| matches!(n.st, St::Provisional | St::Verified)));
        let _ = self.nleaf;
        self.out
    }
}

fn shuffle<T>(rng: &mut Rng, v: &mut [T]) {
    for i in (1..v.len()).rev() {
        let j = rng.below(i as u64 + 1) as usize;
        v.swap(i, j);
    }
}
