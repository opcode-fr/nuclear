//! Training together (design § 4.9) on the simulated network of `tests.rs`: real nodes,
//! Noise and signatures; the scores are the real integer scores of the model.
use super::tests::{FANOUT, Sample, Sim};
use super::*;
use nuclear_core::learn::{self, Settings};
use nuclear_core::logbook::{InvitationBody, MembershipBody, WorkOrderBody};
use nuclear_core::{ABI, Reaction, encode};
use nuclear_net::Identity;

const GENERATIONS: u32 = 12;

fn source() -> Identity {
    Identity::from_seed([3; 32])
}

fn text() -> Vec<u8> {
    learn::encode_text(&"le capitaine nemo regarde la mer. la mer est calme, dit le capitaine. ".repeat(40))
}

fn work_order(by: &Identity) -> WorkOrder {
    let s = Settings { batch: 32, sigma: 3, step: 39_322, seed: 1, generations: GENERATIONS, text: hash(&text()) };
    let reaction = Reaction {
        source: by.peer_id(),
        module_id: [5; 32],
        input: encode(&s),
        a: 0,
        b: 16,
        slice: 4,
        slice_max: 4,
        fuel_max: 1,
        mem_max: 1,
        nonce: 0,
    };
    by.sign(WorkOrderBody { abi: ABI, reaction })
}

fn card(by: &Identity, gluon: PeerId) -> Card {
    let invitee = Identity::from_seed([4; 32]);
    let i = InvitationBody { source: by.peer_id(), invitee: invitee.peer_id(), expires: 1 << 40, name: "test".into() };
    Card { invitation: by.sign(i), membership: invitee.sign(MembershipBody { invitee: invitee.peer_id(), gluon }) }
}

/// A checkpoint `(g, W_g)` and the entries deposited with it.
type Deposit = ((u32, Vec<i8>), Vec<Entry>);

thread_local! {
    /// What was left in the directory, for the next node made.
    static DIRECTORY: std::cell::RefCell<Option<Deposit>> = const { std::cell::RefCell::new(None) };
}

impl Sample for Chain {
    fn make(k: usize, id: &Identity) -> Node<Self> {
        let s = source();
        let left = DIRECTORY.take();
        let start = left.as_ref().map(|(c, _)| c.clone());
        let mut n = Node::learning(
            s.peer_id(),
            &work_order(&s),
            id.peer_id(),
            card(&s, id.peer_id()),
            text(),
            start,
            1,
            FANOUT.get(),
            k as u64 + 1,
        )
        .unwrap();
        if let Some((_, entries)) = left {
            n.load(entries);
        }
        n
    }
    fn compute(n: &mut Node<Self>, grain: u32, nucleon: &Nucleon) -> Vec<u8> {
        let c = n.logbook();
        let (_, round, base) = c.task(grain as usize).expect("a grain of a kept generation");
        learn::to_bytes(&learn::scores(base, c.text(), c.settings(), round, nucleon.a as u32, nucleon.b as u32))
    }
}

/// The weights of an honest training done alone, without any network.
fn alone() -> Vec<i8> {
    let s = source();
    let id = Identity::from_seed([99; 32]);
    let mut c = Chain::new(&work_order(&s), s.peer_id(), id.peer_id(), verify, text(), None).unwrap();
    c.add(Entry::Card(card(&s, id.peer_id()))).unwrap();
    while !c.finished() {
        let grain = c.choose(&[id.peer_id()], &|_| false, 1).unwrap();
        let n = c.grain(grain).unwrap().clone();
        let (_, round, base) = c.task(grain).unwrap();
        let out = learn::to_bytes(&learn::scores(base, c.text(), c.settings(), round, n.a as u32, n.b as u32));
        let body = PionBody {
            nucleon_id: n.id(),
            result_hash: hash(&out),
            result: InlineOrRef::Inline(out),
            fuel_used: 1,
            outcome: Outcome::Ok,
            gluon: id.peer_id(),
        };
        let sig = id.sign_bytes(&body.signed_bytes());
        c.add(Entry::Receipt(Signed { body, sig: Signature(sig) })).unwrap();
    }
    c.current().weights.clone()
}

fn finished_with(s: &mut Sim<Chain>, k: usize, w: &[i8]) {
    let c = s.n(k).logbook();
    assert!(c.finished(), "node {k} stopped at generation {}", c.current().g);
    assert_eq!(c.current().weights, w, "node {k}");
}

#[test]
fn three_tabs_train_together_and_hold_the_same_weights() {
    let mut s = Sim::<Chain>::empty();
    for _ in 0..3 {
        s.arrives(2);
    }
    s.spin(usize::MAX);
    let w = alone();
    for k in 0..3 {
        finished_with(&mut s, k, &w);
    }
}

#[test]
fn a_cheating_tab_is_banned_and_the_training_is_that_of_the_honest() {
    let mut s = Sim::<Chain>::empty();
    for _ in 0..4 {
        s.arrives(4);
    }
    s.cheaters.push(2);
    s.spin(usize::MAX);
    let w = alone();
    let p = s.n(2).me();
    for k in [0, 1, 3] {
        assert!(s.n(k).logbook().is_banned(&p), "node {k}");
        finished_with(&mut s, k, &w);
    }
}

#[test]
fn the_root_leaves_and_the_others_carry_on() {
    let mut s = Sim::<Chain>::empty();
    for _ in 0..3 {
        s.arrives(4);
    }
    while s.n(1).logbook().current().g < 2 {
        assert!(s.step(usize::MAX), "the network stopped before generation 2");
    }
    s.leave(0);
    s.spin(usize::MAX);
    let w = alone();
    for k in [1, 2] {
        finished_with(&mut s, k, &w);
    }
}

#[test]
fn everyone_leaves_then_a_newcomer_resumes_from_the_checkpoint() {
    let mut s = Sim::<Chain>::empty();
    for _ in 0..2 {
        s.arrives(4);
    }
    s.spin(14);
    let started = {
        let c = s.n(0).logbook();
        let (g, w) = c.checkpoint();
        assert!(g > 0 && g < GENERATIONS, "generation {g}");
        (g, w.to_vec())
    };
    let entries = s.n(0).to_deposit();
    DIRECTORY.set(Some((started.clone(), entries)));
    s.leave(0);
    s.leave(1);
    let k = s.arrives(4);
    assert!(s.n(k).logbook().current().g >= started.0);
    s.spin(usize::MAX);
    finished_with(&mut s, k, &alone());
}

#[test]
fn a_newcomer_far_behind_starts_from_the_checkpoint_of_its_parent() {
    let mut s = Sim::<Chain>::empty();
    for _ in 0..2 {
        s.arrives(4);
    }
    while s.n(0).logbook().oldest().0 == 0 {
        assert!(s.step(usize::MAX), "the network stopped before dropping a generation");
    }
    assert!(!s.n(0).logbook().finished());
    let k = s.arrives(4);
    s.spin(usize::MAX);
    finished_with(&mut s, k, &alone());
}
