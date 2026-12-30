//! Logbook of receipts: the state of a reaction kept by its participants when no source
//! stays online (design § 4.8, Decision).
//!
//! - The **work order** is a reaction signed by its source: the only computation that the
//!   nodes of this network accept. The source no longer has to be present.
//! - A **card** proves that a gluon is invited: the source signs an invitation key, which
//!   signs the gluon's key.
//! - A **receipt** is a signed pion (§ 3.4), with an inline result.
//!
//! The logbook is a set of entries (cards and receipts) that only grows: two logbooks merge
//! in any order. **Everything else is deduced from it** ([`Logbook::tally`]): what is done,
//! confirmed, disputed, and who is banned. Nothing to take on trust, nothing to overwrite.
//!
//! Judgment of a grain, on the receipts of the gluons that are not banned:
//! - if this node computed it itself, its verdict settles it;
//! - otherwise, a verdict held by at least two gluons and by more than any other.
//!
//! Whoever contradicts a settled grain is banned: all its receipts are ignored.
//!
//! No I/O; the Ed25519 verification comes from the caller.

use std::collections::{BTreeMap, BTreeSet};

use borsh::{BorshDeserialize, BorshSerialize};

use crate::{ABI, Hash32, InlineOrRef, Nucleon, Outcome, PeerId, Pion, Reaction, Signable, Signature, Signed, Verdict};
use crate::{encode, hash};

/// Maximum result size of a receipt: the logbook is kept and copied whole.
pub const RESULT_MAX: usize = 1024;
/// Maximum receipts kept per grain.
const RECEIPTS_PER_GRAIN: usize = 8;
/// Maximum grains of a reaction with a logbook.
pub const GRAINS_MAX: u64 = 1 << 17;
/// Checks due per author: at least 3 confirmed receipts, then 5% of its own.
const CHECKS_MIN: u32 = 3;
const CHECKS_PPM: u64 = 50_000;

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct WorkOrderBody {
    pub abi: u16,
    pub reaction: Reaction,
}

impl Signable for WorkOrderBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 consigne";
    fn signer(&self) -> PeerId {
        self.reaction.source
    }
}

/// The source invites a key (whose secret is in the shared link).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct InvitationBody {
    pub source: PeerId,
    pub invitee: PeerId,
    /// End of validity for connecting, in Unix seconds (the receipts remain valid).
    pub expires: u64,
    pub name: String,
}

impl Signable for InvitationBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 invitation";
    fn signer(&self) -> PeerId {
        self.source
    }
}

/// The invitation key adopts a gluon's key.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct MembershipBody {
    pub invitee: PeerId,
    pub gluon: PeerId,
}

impl Signable for MembershipBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 adhesion";
    fn signer(&self) -> PeerId {
        self.invitee
    }
}

pub type WorkOrder = Signed<WorkOrderBody>;
pub type Invitation = Signed<InvitationBody>;

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Card {
    pub invitation: Invitation,
    pub membership: Signed<MembershipBody>,
}

impl Card {
    pub fn gluon(&self) -> PeerId {
        self.membership.body.gluon
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum Entry {
    Card(Card),
    Receipt(Pion),
}

/// Ed25519 verification of signed bytes.
pub type VerifySig = fn(&PeerId, &[u8], &Signature) -> bool;

fn signed<T: Signable>(v: VerifySig, s: &Signed<T>) -> bool {
    v(&s.body.signer(), &s.body.signed_bytes(), &s.sig)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Wrong signature.
    Signature,
    /// Card from another source, or membership of another invitation.
    Card,
    /// Receipt from a gluon without a card.
    Unknown,
    /// Not a grain of the reaction.
    NotInReaction,
    /// Result missing, too large, failed, or not matching its hash.
    RunResult,
    /// The grain already has enough receipts.
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Free,
    /// Only one gluon has returned it.
    Single,
    Confirmed,
    /// Different verdicts, without a majority: one more vote is needed.
    Disputed,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Author {
    pub returned: u32,
    pub confirmed: u32,
}

impl Author {
    /// Checks still due on its receipts.
    fn due(&self) -> u32 {
        let target = CHECKS_MIN.max((u64::from(self.returned) * CHECKS_PPM / 1_000_000) as u32);
        target.min(self.returned).saturating_sub(self.confirmed)
    }
}

/// What is deduced from the entries.
#[derive(Clone, Default, Debug)]
pub struct Tally {
    pub states: Vec<State>,
    /// Receipt kept per grain (index in its receipts).
    kept: Vec<Option<usize>>,
    pub banned: BTreeSet<PeerId>,
    pub authors: BTreeMap<PeerId, Author>,
    pub free: usize,
    pub single: usize,
    pub confirmed: usize,
    pub disputed: usize,
}

impl Tally {
    /// Each grain has a result, and none is disputed.
    pub fn complete(&self) -> bool {
        self.free == 0 && self.disputed == 0
    }

    /// The checks due are done for all authors.
    pub fn control(&self) -> bool {
        self.authors.values().all(|a| a.due() == 0)
    }
}

pub struct Logbook {
    reaction: Reaction,
    grains: Vec<Nucleon>,
    index: BTreeMap<Hash32, usize>,
    me: PeerId,
    verify: VerifySig,
    cards: BTreeMap<PeerId, Card>,
    receipts: Vec<Vec<Pion>>,
    /// Short fingerprints of the entries, to compare two logbooks.
    fingerprints: BTreeSet<u64>,
    tally: Option<Tally>,
    /// Check all the grains, not a sample (wrong final result).
    all: bool,
    /// Gluons banned elsewhere (another reaction of the same chain, design § 4.9).
    excluded: BTreeSet<PeerId>,
}

/// Short fingerprint of an entry: used to avoid sending back what the other already has.
pub fn fingerprint(p: &Entry) -> u64 {
    u64::from_le_bytes(hash(&encode(p))[..8].try_into().expect("8 bytes"))
}

impl Logbook {
    /// `None` if the work order is not signed by `source` or exceeds the bounds.
    pub fn new(c: &WorkOrder, source: PeerId, me: PeerId, verify: VerifySig) -> Option<Self> {
        Self::derived(c, source, me, verify, &[])
    }

    /// The reaction of the work order whose input is followed by `suffix` (a generation of a
    /// chain, design § 4.9): every node derives it, the source signs only the work order.
    pub fn derived(c: &WorkOrder, source: PeerId, me: PeerId, verify: VerifySig, suffix: &[u8]) -> Option<Self> {
        let mut r = c.body.reaction.clone();
        r.input.extend_from_slice(suffix);
        let r = &r;
        let bounds = r.slice > 0 && r.a < r.b && (r.b - r.a).div_ceil(r.slice) <= GRAINS_MAX;
        if c.body.abi != ABI || r.source != source || !bounds || !signed(verify, c) {
            return None;
        }
        let grains = r.fission();
        Some(Logbook {
            index: grains.iter().enumerate().map(|(i, n)| (n.id(), i)).collect(),
            receipts: vec![Vec::new(); grains.len()],
            grains,
            reaction: r.clone(),
            me,
            verify,
            cards: BTreeMap::new(),
            fingerprints: BTreeSet::new(),
            tally: None,
            all: false,
            excluded: BTreeSet::new(),
        })
    }

    /// Gluons to treat as banned, whatever their receipts here.
    pub fn exclude(&mut self, banned: &BTreeSet<PeerId>) {
        if *banned != self.excluded {
            self.excluded = banned.clone();
            self.tally = None;
        }
    }

    pub fn reaction(&self) -> &Reaction {
        &self.reaction
    }

    pub fn grain(&self, i: usize) -> Option<&Nucleon> {
        self.grains.get(i)
    }

    pub fn grains(&self) -> usize {
        self.grains.len()
    }

    /// Grain of a nucleon of this reaction.
    pub fn grain_of(&self, nucleon_id: &Hash32) -> Option<usize> {
        self.index.get(nucleon_id).copied()
    }

    pub fn receipts(&self, i: usize) -> &[Pion] {
        &self.receipts[i]
    }

    pub fn card(&self, g: &PeerId) -> Option<&Card> {
        self.cards.get(g)
    }

    pub fn fingerprints(&self) -> Vec<u64> {
        self.fingerprints.iter().copied().collect()
    }

    pub fn check_all(&mut self) {
        self.all = true;
    }

    /// A card valid for this reaction (without looking at its expiration).
    pub fn valid_card(&self, c: &Card) -> bool {
        c.invitation.body.source == self.reaction.source
            && c.membership.body.invitee == c.invitation.body.invitee
            && signed(self.verify, &c.invitation)
            && signed(self.verify, &c.membership)
    }

    /// Adds an entry after verifying it. `Ok(None)`: already there; `Ok(Some(i))`: new
    /// receipt for grain `i`; `Ok(Some(usize::MAX))`: new card.
    pub fn add(&mut self, p: Entry) -> Result<Option<usize>, Refusal> {
        let e = fingerprint(&p);
        if self.fingerprints.contains(&e) {
            return Ok(None);
        }
        let i = match p {
            Entry::Card(c) => {
                if self.cards.contains_key(&c.gluon()) {
                    return Ok(None); // another invitation of the same gluon: the first one is enough
                }
                if !self.valid_card(&c) {
                    return Err(Refusal::Card);
                }
                self.cards.insert(c.gluon(), c);
                usize::MAX
            }
            Entry::Receipt(p) => {
                let g = p.body.gluon;
                if !self.cards.contains_key(&g) {
                    return Err(Refusal::Unknown);
                }
                let &i = self.index.get(&p.body.nucleon_id).ok_or(Refusal::NotInReaction)?;
                match &p.body.result {
                    InlineOrRef::Inline(r)
                        if p.body.outcome == Outcome::Ok && r.len() <= RESULT_MAX && hash(r) == p.body.result_hash => {}
                    _ => return Err(Refusal::RunResult),
                }
                if self.receipts[i].iter().any(|q| q.body.gluon == g) {
                    return Ok(None); // a gluon has only one vote per grain
                }
                if self.receipts[i].len() >= RECEIPTS_PER_GRAIN && g != self.me {
                    return Err(Refusal::Full);
                }
                if !signed(self.verify, &p) {
                    return Err(Refusal::Signature);
                }
                self.receipts[i].push(p);
                self.tally = None;
                i
            }
        };
        self.fingerprints.insert(e);
        Ok(Some(i))
    }

    /// The entries absent from `known`, cards first.
    pub fn missing(&self, known: &[u64]) -> Vec<Entry> {
        let c: BTreeSet<u64> = known.iter().copied().collect();
        let cards = self.cards.values().cloned().map(Entry::Card);
        let receipts = self.receipts.iter().flatten().cloned().map(Entry::Receipt);
        cards.chain(receipts).filter(|p| !c.contains(&fingerprint(p))).collect()
    }

    pub fn tally(&mut self) -> &Tally {
        if self.tally.is_none() {
            self.tally = Some(self.judge());
        }
        self.tally.as_ref().expect("computed")
    }

    pub fn is_banned(&mut self, g: &PeerId) -> bool {
        self.tally().banned.contains(g)
    }

    /// Rejudges everything from the entries: the result does not depend on their order of
    /// arrival.
    fn judge(&self) -> Tally {
        let mut banned = self.excluded.clone();
        loop {
            let mut b = Tally { banned, ..Tally::default() };
            let mut new = BTreeSet::new();
            for receipts in &self.receipts {
                let votes: Vec<(usize, &Pion)> =
                    receipts.iter().enumerate().filter(|(_, p)| !b.banned.contains(&p.body.gluon)).collect();
                let winner = self.winner(&votes);
                let state = match (votes.len(), winner) {
                    (0, _) => State::Free,
                    (1, _) => State::Single,
                    (_, Some(_)) => State::Confirmed,
                    (_, None) => State::Disputed,
                };
                let mut kept = None;
                for (k, p) in &votes {
                    let a = b.authors.entry(p.body.gluon).or_default();
                    a.returned += 1;
                    match winner {
                        Some(v) if v != p.body.verdict() => {
                            new.insert(p.body.gluon);
                        }
                        Some(_) => {
                            a.confirmed += u32::from(state == State::Confirmed);
                            kept = kept.or(Some(*k));
                        }
                        None => kept = kept.or((state == State::Single).then_some(*k)),
                    }
                }
                match state {
                    State::Free => b.free += 1,
                    State::Single => b.single += 1,
                    State::Confirmed => b.confirmed += 1,
                    State::Disputed => b.disputed += 1,
                }
                b.states.push(state);
                b.kept.push(kept);
            }
            if new.is_empty() {
                return b;
            }
            banned = b.banned;
            banned.extend(new);
        }
    }

    fn winner(&self, votes: &[(usize, &Pion)]) -> Option<Verdict> {
        if let Some((_, p)) = votes.iter().find(|(_, p)| p.body.gluon == self.me) {
            return Some(p.body.verdict());
        }
        let count = |v: Verdict| votes.iter().filter(|(_, p)| p.body.verdict() == v).count();
        let best = votes.iter().map(|(_, p)| p.body.verdict()).max_by_key(|&v| count(v))?;
        let n = count(best);
        let other = votes.iter().map(|(_, p)| p.body.verdict()).filter(|&v| v != best).map(count).max();
        (n >= 2 && n > other.unwrap_or(0)).then_some(best)
    }

    /// A grain worth computing by one of `members`: first a disputed grain, then a check
    /// that is due (the least checked author first: what nobody has verified when resuming),
    /// then a free grain. `taken`: to avoid. `random` chooses among equivalents: a cheater
    /// cannot predict its checks.
    pub fn choose(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        let all = self.all;
        self.tally();
        let b = self.tally.as_ref().expect("computed");
        let n = self.grains.len();
        let departure = (random % n as u64) as usize;
        let possible = |i: usize| {
            !taken(i)
                && self.receipts[i].len() < RECEIPTS_PER_GRAIN
                && members.iter().any(|m| !b.banned.contains(m) && self.receipts[i].iter().all(|p| p.body.gluon != *m))
        };
        let mut control: Option<(u64, usize)> = None;
        let mut free = None;
        for k in 0..n {
            let i = (departure + k) % n;
            match b.states[i] {
                State::Disputed if possible(i) => return Some(i),
                State::Free if free.is_none() && possible(i) => free = Some(i),
                State::Single => {
                    let author = &self.receipts[i][b.kept[i].expect("receipt kept")].body.gluon;
                    let a = &b.authors[author];
                    let share = u64::from(a.confirmed) * 1_000_000 / u64::from(a.returned.max(1));
                    if (all || a.due() > 0) && control.is_none_or(|(p, _)| share < p) && possible(i) {
                        control = Some((share, i));
                    }
                }
                _ => {}
            }
        }
        control.map(|(_, i)| i).or(free)
    }

    /// The results kept, in range order, once the reaction is complete.
    pub fn results(&mut self) -> Option<Vec<&[u8]>> {
        if !self.tally().complete() {
            return None;
        }
        let b = self.tally.as_ref().expect("computed");
        self.receipts
            .iter()
            .zip(&b.kept)
            .map(|(r, k)| match &r[(*k)?].body.result {
                InlineOrRef::Inline(o) => Some(o.as_slice()),
                InlineOrRef::Ref(_) => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PionBody;

    const SOURCE: PeerId = PeerId([9; 32]);
    const INVITE: PeerId = PeerId([8; 32]);

    /// Fake signature for the tests: the signer repeated twice.
    fn verif(p: &PeerId, _: &[u8], s: &Signature) -> bool {
        s.0[..32] == p.0 && s.0[32..] == p.0
    }

    fn sign<T: Signable>(body: T) -> Signed<T> {
        let mut s = [0; 64];
        s[..32].copy_from_slice(&body.signer().0);
        s[32..].copy_from_slice(&body.signer().0);
        Signed { body, sig: Signature(s) }
    }

    fn g(n: u8) -> PeerId {
        PeerId([n; 32])
    }

    fn card(gluon: PeerId) -> Entry {
        Entry::Card(Card {
            invitation: sign(InvitationBody { source: SOURCE, invitee: INVITE, expires: 0, name: "t".into() }),
            membership: sign(MembershipBody { invitee: INVITE, gluon }),
        })
    }

    fn work_order(n: u64) -> WorkOrder {
        sign(WorkOrderBody {
            abi: ABI,
            reaction: Reaction {
                source: SOURCE,
                module_id: [1; 32],
                input: vec![],
                a: 0,
                b: n,
                slice: 1,
                slice_max: 1,
                fuel_max: 1,
                mem_max: 1,
                nonce: 0,
            },
        })
    }

    fn logbook(n: u64, me: u8) -> Logbook {
        let mut c = Logbook::new(&work_order(n), SOURCE, g(me), verif).unwrap();
        for i in 1..=5 {
            c.add(card(g(i))).unwrap();
        }
        c
    }

    fn received(c: &Logbook, i: usize, gluon: u8, value: u8) -> Entry {
        Entry::Receipt(sign(PionBody {
            nucleon_id: c.grains[i].id(),
            result_hash: hash(&[value]),
            result: InlineOrRef::Inline(vec![value]),
            fuel_used: 1,
            outcome: Outcome::Ok,
            gluon: g(gluon),
        }))
    }

    #[test]
    fn work_order_from_another_source_rejected() {
        assert!(Logbook::new(&work_order(3), g(1), g(1), verif).is_none());
        let mut c = work_order(3);
        c.body.reaction.b = 4; // modified body: the real Ed25519 verification is tested in nuclear-tab
        c.sig = Signature([0; 64]);
        assert!(Logbook::new(&c, SOURCE, g(1), verif).is_none());
    }

    #[test]
    fn refused_entries() {
        let mut c = logbook(3, 1);
        assert_eq!(c.add(received(&c, 0, 6, 0)), Err(Refusal::Unknown));
        let Entry::Receipt(mut p) = received(&c, 0, 2, 0) else { unreachable!() };
        p.sig = Signature([0; 64]);
        assert_eq!(c.add(Entry::Receipt(p.clone())), Err(Refusal::Signature));
        p.body.result_hash = [0; 32];
        assert_eq!(c.add(Entry::Receipt(p)), Err(Refusal::RunResult));
        let other = logbook(4, 1).grains[3].id();
        let Entry::Receipt(mut p) = received(&c, 0, 2, 0) else { unreachable!() };
        p.body.nucleon_id = other;
        assert_eq!(c.add(Entry::Receipt(p)), Err(Refusal::NotInReaction));
        assert_eq!(c.tally().free, 3);
    }

    #[test]
    fn my_calculation_exposes_the_cheater_and_frees_its_grains() {
        // Julie (1) alone takes up the logbook of Paul (2, cheater) and Marie (3).
        let mut c = logbook(6, 1);
        for i in 0..3 {
            c.add(received(&c, i, 2, 66)).unwrap();
        }
        c.add(received(&c, 3, 3, 3)).unwrap();
        assert_eq!((c.tally().single, c.tally().free), (4, 2));
        // She checks before moving forward.
        let i = c.choose(&[g(1)], &|_| false, 0).unwrap();
        assert!(i < 4);
        c.add(received(&c, 0, 1, 0)).unwrap();
        assert!(c.is_banned(&g(2)));
        let b = c.tally();
        assert_eq!((b.single, b.free), (2, 4)); // her grain and Marie's; the wrong ones go back out
    }

    #[test]
    fn two_votes_against_one_in_any_order() {
        for order in [[2u8, 3, 4], [4, 3, 2], [3, 2, 4]] {
            let mut c = logbook(2, 1);
            c.add(received(&c, 1, 2, 7)).unwrap();
            for x in order {
                c.add(received(&c, 0, x, if x == 2 { 66 } else { 0 })).unwrap();
            }
            let b = c.tally();
            assert_eq!(b.banned.iter().copied().collect::<Vec<_>>(), [g(2)]);
            assert_eq!((b.confirmed, b.free), (1, 1));
        }
    }

    #[test]
    fn disputed_grain_asks_for_a_third_vote() {
        let mut c = logbook(1, 1);
        c.add(received(&c, 0, 2, 0)).unwrap();
        c.add(received(&c, 0, 3, 1)).unwrap();
        assert_eq!(c.tally().disputed, 1);
        assert!(c.results().is_none());
        assert_eq!(c.choose(&[g(2), g(3)], &|_| false, 0), None);
        assert_eq!(c.choose(&[g(4)], &|_| false, 0), Some(0));
        c.add(received(&c, 0, 4, 1)).unwrap();
        assert_eq!(c.results().unwrap(), [&[1u8][..]]);
    }

    #[test]
    fn two_logbooks_complete_each_other() {
        let (mut a, mut b) = (logbook(4, 1), logbook(4, 2));
        a.add(received(&a, 0, 1, 0)).unwrap();
        b.add(received(&b, 1, 2, 1)).unwrap();
        b.add(received(&b, 2, 2, 2)).unwrap();
        let (ea, eb) = (a.fingerprints(), b.fingerprints());
        let (pa, pb) = (a.missing(&eb), b.missing(&ea));
        assert_eq!((pa.len(), pb.len()), (1, 2));
        for p in pb {
            a.add(p).unwrap();
        }
        for p in pa {
            b.add(p).unwrap();
        }
        assert_eq!(a.fingerprints(), b.fingerprints());
        assert_eq!(a.choose(&[g(1)], &|i| i == 1 || i == 2, 0), Some(3));
    }

    #[test]
    fn sample_then_everything() {
        let mut c = logbook(100, 1);
        for i in 0..100 {
            c.add(received(&c, i, 2, 0)).unwrap();
        }
        assert!(c.tally().complete() && !c.tally().control());
        let mut n = 0;
        while let Some(i) = c.choose(&[g(1)], &|_| false, n * 7919) {
            c.add(received(&c, i, 1, 0)).unwrap();
            n += 1;
        }
        assert_eq!(n, 5); // 5% of 100
        assert!(c.tally().control());
        c.check_all();
        while let Some(i) = c.choose(&[g(1)], &|_| false, 0) {
            c.add(received(&c, i, 1, 0)).unwrap();
        }
        assert_eq!(c.tally().confirmed, 100);
    }
}
