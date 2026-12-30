//! Simulated network: real nodes, real Noise binding, real signatures; only
//! the links, the directory and the calculation (a hash) are simulated.
use super::*;
use nuclear_core::logbook::{InvitationBody, MembershipBody, State, WorkOrderBody};
use nuclear_core::{ABI, Reaction};
use nuclear_net::Identity;

const GRAINS: u64 = 60;

fn source() -> Identity {
    Identity::from_seed([1; 32])
}

fn work_order(by: &Identity) -> WorkOrder {
    let reaction = Reaction {
        source: by.peer_id(),
        module_id: [7; 32],
        input: vec![],
        a: 0,
        b: GRAINS,
        slice: 1,
        slice_max: 1,
        fuel_max: 1,
        mem_max: 1,
        nonce: 0,
    };
    by.sign(WorkOrderBody { abi: ABI, reaction })
}

fn card(by: &Identity, gluon: PeerId) -> Card {
    let invitee = Identity::from_seed([2; 32]);
    let i = InvitationBody { source: by.peer_id(), invitee: invitee.peer_id(), expires: 1 << 40, name: "test".into() };
    Card { invitation: by.sign(i), membership: invitee.sign(MembershipBody { invitee: invitee.peer_id(), gluon }) }
}

/// What a simulated node keeps, and how it computes a grain (a cheater flips a bit).
pub(crate) trait Sample: Book + Sized {
    fn make(k: usize, id: &Identity) -> Node<Self>;
    fn compute(n: &mut Node<Self>, grain: u32, nucleon: &Nucleon) -> Vec<u8>;
}

impl Sample for Logbook {
    fn make(k: usize, id: &Identity) -> Node<Self> {
        let s = source();
        Node::new(s.peer_id(), &work_order(&s), id.peer_id(), card(&s, id.peer_id()), 1, FANOUT.get(), k as u64 + 1)
            .unwrap()
    }
    fn compute(_: &mut Node<Self>, _: u32, nucleon: &Nucleon) -> Vec<u8> {
        nucleon.id().to_vec()
    }
}

thread_local! {
    /// Fanout of the nodes made by [`Sample::make`].
    pub(crate) static FANOUT: std::cell::Cell<usize> = const { std::cell::Cell::new(4) };
}

pub(crate) struct Sim<B: Sample = Logbook> {
    nodes: Vec<Option<(Identity, Node<B>)>>,
    /// (node, link) ↔ (node, link)
    handles: BTreeMap<(usize, u32), (usize, u32)>,
    root: Option<usize>,
    pub(crate) cheaters: Vec<usize>,
    unreachable_peers: Vec<usize>,
    calculations: usize,
    t: u64,
}

impl Sim<Logbook> {
    fn new() -> Self {
        Self::empty()
    }

    fn correct(&mut self, k: usize) {
        let c = self.n(k).logbook();
        let ids: Vec<Hash32> = (0..c.grains()).map(|i| c.grain(i).unwrap().id()).collect();
        let r = c.results().expect("complete reaction");
        assert!(ids.iter().zip(r).all(|(i, r)| i[..] == *r), "a wrong result was kept");
    }
}

impl<B: Sample> Sim<B> {
    pub(crate) fn empty() -> Self {
        Sim {
            nodes: vec![],
            handles: BTreeMap::new(),
            root: None,
            cheaters: vec![],
            unreachable_peers: vec![],
            calculations: 0,
            t: 1000,
        }
    }

    pub(crate) fn arrives(&mut self, fanout: usize) -> usize {
        let k = self.nodes.len();
        let id = Identity::from_seed([k as u8 + 10; 32]);
        FANOUT.set(fanout);
        let mut n = B::make(k, &id);
        n.tick(self.t);
        self.nodes.push(Some((id, n)));
        self.make_contact(k);
        k
    }

    pub(crate) fn n(&mut self, k: usize) -> &mut Node<B> {
        &mut self.nodes[k].as_mut().unwrap().1
    }

    /// The directory: the first to come is the root, the others connect to it.
    fn make_contact(&mut self, k: usize) {
        match self.root {
            None => {
                self.root = Some(k);
                self.n(k).root(true);
            }
            Some(r) if r == k => {}
            Some(r) => self.connect(k, r),
        }
    }

    fn connect(&mut self, a: usize, b: usize) {
        let (pa, pb) = (self.n(a).me(), self.n(b).me());
        let there = self.n(a).link_opened(pb, true).unwrap();
        let lb = self.n(b).link_opened(pa, false).unwrap();
        self.handles.insert((a, there), (b, lb));
        self.handles.insert((b, lb), (a, there));
    }

    fn cut(&mut self, a: usize, there: u32) {
        if let Some((b, lb)) = self.handles.remove(&(a, there)) {
            self.handles.remove(&(b, lb));
            if self.nodes[b].is_some() {
                self.n(b).link_closed(lb);
            }
        }
    }

    pub(crate) fn leave(&mut self, k: usize) {
        self.nodes[k] = None;
        if self.root == Some(k) {
            self.root = None;
        }
        let his: Vec<_> = self.handles.keys().filter(|(a, _)| *a == k).copied().collect();
        for (a, there) in his {
            self.cut(a, there);
        }
    }

    fn find(&self, p: PeerId) -> Option<usize> {
        self.nodes.iter().position(|n| n.as_ref().is_some_and(|(i, _)| i.peer_id() == p))
    }

    /// Moves forward by one action per node; false when nothing moves any more.
    pub(crate) fn step(&mut self, max_calculations: usize) -> bool {
        let mut moved = false;
        for k in 0..self.nodes.len() {
            if self.nodes[k].is_none() {
                continue;
            }
            let Some(a) = self.n(k).action() else { continue };
            moved = true;
            match a {
                Action::Send { link, bytes } => {
                    if let Some(&(b, lb)) = self.handles.get(&(k, link)) {
                        self.n(b).frame(lb, &bytes);
                    }
                }
                Action::Sign(o) => {
                    let (id, n) = self.nodes[k].as_mut().unwrap();
                    let sig = id.sign_bytes(&o);
                    n.signed(sig).unwrap();
                }
                Action::Close { link } => self.cut(k, link),
                Action::Connect { peer } => {
                    // The introduction must be able to go through the tree.
                    assert!(self.n(k).signal(peer, vec![1]), "no route to the given node");
                    match self.find(peer) {
                        Some(b) if !self.unreachable_peers.contains(&b) => self.connect(k, b),
                        _ => self.n(k).connect_failed(),
                    }
                }
                Action::Signal { .. } => {}
                Action::Execute { grain, nucleon } => {
                    if self.calculations >= max_calculations {
                        continue; // calculation never returned
                    }
                    self.calculations += 1;
                    let mut s = B::compute(self.n(k), grain, &nucleon);
                    if self.cheaters.contains(&k) {
                        s[0] ^= 1;
                    }
                    self.n(k).done(grain, Outcome::Ok, s, 1);
                }
                Action::Orphan => self.make_contact(k),
            }
        }
        moved
    }

    pub(crate) fn spin(&mut self, max_calculations: usize) {
        for _ in 0..200_000 {
            if !self.step(max_calculations) {
                return;
            }
        }
        panic!("the network does not settle");
    }
}

#[test]
fn three_level_cascade_and_same_logbook_everywhere() {
    let mut s = Sim::new();
    for _ in 0..12 {
        s.arrives(2);
        s.spin(0);
    }
    assert_eq!(s.n(0).network().0, 12);
    assert!((0..12).all(|k| s.n(k).children() <= 2));
    assert!((1..12).filter(|&k| s.n(k).children() > 0).count() >= 3, "some tabs coordinate");
    assert_eq!(s.n(11).network().0, 12, "the size of the network goes down to the leaves");
}

#[test]
fn full_calculation_in_the_cascade() {
    let mut s = Sim::new();
    for _ in 0..7 {
        s.arrives(2);
    }
    s.spin(usize::MAX);
    for k in 0..7 {
        s.correct(k);
    }
    // 60 grains, and the checks due (3 per author at most): no duplicate work beyond that.
    assert!((60..=60 + 7 * 3 + 7).contains(&s.calculations), "{} calculations", s.calculations);
}

#[test]
fn handover_when_the_root_and_a_coordinator_leave() {
    let mut s = Sim::new();
    for _ in 0..7 {
        s.arrives(2);
    }
    for _ in 0..150 {
        s.step(usize::MAX);
    }
    s.leave(0);
    for _ in 0..40 {
        s.step(usize::MAX);
    }
    s.leave(1);
    if s.root.is_none() {
        s.make_contact(2);
    }
    s.spin(usize::MAX);
    s.t += LEASE_MS + 1;
    let t = s.t;
    for k in 2..7 {
        s.n(k).tick(t);
    }
    s.spin(usize::MAX);
    for k in 2..7 {
        s.correct(k);
    }
    assert_eq!(s.nodes.iter().flatten().filter(|(_, n)| n.is_root()).count(), 1);
}

#[test]
fn everyone_leaves_then_a_latecomer_resumes_the_logbook() {
    let mut s = Sim::new();
    s.arrives(4);
    s.arrives(4);
    s.cheaters = vec![1];
    // Paul (0) is honest, the other one cheats; everything stops halfway.
    for _ in 0..120 {
        s.step(25);
    }
    let deposit = s.n(0).to_deposit();
    assert!(deposit.len() > 10);
    s.leave(0);
    s.leave(1);
    let before = s.calculations;
    let k = s.arrives(4);
    s.n(k).load(deposit);
    let already = s.n(k).logbook().tally().free;
    assert!(already < GRAINS as usize);
    s.n(k).tick(2000);
    s.spin(usize::MAX);
    s.correct(k);
    assert!(s.calculations - before < GRAINS as usize + 2, "the latecomer did not redo everything");
}

#[test]
fn cheater_banned_everywhere_and_result_correct() {
    let mut s = Sim::new();
    for _ in 0..5 {
        s.arrives(2);
    }
    s.cheaters = vec![3];
    let p = s.n(3).me();
    s.spin(usize::MAX);
    for k in [0, 1, 2, 4] {
        assert!(s.n(k).logbook().is_banned(&p), "node {k}");
        s.correct(k);
    }
}

#[test]
fn unreachable_child_taken_by_its_guide() {
    let mut s = Sim::new();
    s.arrives(1);
    s.arrives(1);
    s.spin(0);
    s.unreachable_peers = vec![1];
    s.arrives(1);
    s.spin(0);
    assert_eq!(s.n(0).children(), 2);
    assert_eq!(s.n(0).network().0, 3);
}

#[test]
fn other_calculation_and_intruders_rejected() {
    let (s, intruder) = (source(), Identity::from_seed([66; 32]));
    let me = intruder.peer_id();
    let n = |c: &WorkOrder, k: Card| Node::new(s.peer_id(), c, me, k, 1, 4, 1).err().map(|e| e.to_string());
    // A work order signed by someone else, or modified after signing.
    assert!(n(&work_order(&intruder), card(&s, me)).unwrap().contains("work order refused"));
    let mut c = work_order(&s);
    c.body.reaction.input = vec![9];
    assert!(n(&c, card(&s, me)).unwrap().contains("work order refused"));
    // An invitation that does not come from the source.
    assert!(n(&work_order(&s), card(&intruder, me)).unwrap().contains("invitation refused"));
    assert!(n(&work_order(&s), card(&s, me)).is_none());
}

#[test]
fn a_single_browser_finishes_alone() {
    let mut s = Sim::new();
    s.arrives(4);
    s.spin(usize::MAX);
    s.correct(0);
    assert_eq!(s.calculations, GRAINS as usize);
    assert!(s.n(0).logbook().tally().states.iter().all(|e| *e == State::Single));
}
