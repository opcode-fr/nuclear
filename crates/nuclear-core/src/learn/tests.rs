use super::*;
use crate::logbook::{InvitationBody, MembershipBody, WorkOrderBody};
use crate::{ABI, Outcome, PionBody, Reaction, Signature, Signed};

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

/// A short French-looking text, repeated: enough for the model to learn something.
fn text() -> Vec<u8> {
    encode_text(&"le capitaine nemo regarde la mer. la mer est calme, dit le capitaine. ".repeat(40))
}

fn work_order(generations: u32) -> WorkOrder {
    let s = Settings { batch: 32, sigma: 3, step: 39_322, seed: 1, generations, text: hash(&text()) };
    sign(WorkOrderBody {
        abi: ABI,
        reaction: Reaction {
            source: SOURCE,
            module_id: [1; 32],
            input: encode(&s),
            a: 0,
            b: 16,
            slice: 4,
            slice_max: 4,
            fuel_max: 1,
            mem_max: 1,
            nonce: 0,
        },
    })
}

fn chain(me: u8, generations: u32) -> Chain {
    let mut c = Chain::new(&work_order(generations), SOURCE, g(me), verif, text(), None).unwrap();
    for i in 1..=5 {
        c.add(card(g(i))).unwrap();
    }
    c
}

/// The receipt of `gluon` for `grain`; a cheater adds 1000 to every score.
fn compute(c: &Chain, grain: usize, gluon: u8, cheat: bool) -> Entry {
    let n = c.grain(grain).unwrap().clone();
    let (_, round, base) = c.task(grain).unwrap();
    let mut s = scores(base, c.text(), c.settings(), round, n.a as u32, n.b as u32);
    if cheat {
        s.iter_mut().for_each(|x| *x += 1000);
    }
    let out = to_bytes(&s);
    Entry::Receipt(sign(PionBody {
        nucleon_id: n.id(),
        result_hash: hash(&out),
        result: InlineOrRef::Inline(out),
        fuel_used: 1,
        outcome: Outcome::Ok,
        gluon: g(gluon),
    }))
}

/// Runs a chain to the end with the gluons given, each taking the grain the chain chooses.
fn run(c: &mut Chain, gluons: &[(u8, bool)], log: &mut Vec<Entry>) {
    let mut turn = 0u64;
    while !c.finished() {
        let (who, cheat) = gluons[(turn % gluons.len() as u64) as usize];
        turn += 1;
        assert!(turn < 10_000, "stuck at generation {}", c.current().g);
        let Some(grain) = c.choose(&[g(who)], &|_| false, turn * 7919) else { continue };
        let e = compute(c, grain, who, cheat);
        log.push(e.clone());
        c.add(e).unwrap();
    }
}

#[test]
fn update_is_deterministic_and_learns() {
    let t = text();
    let s = Settings { batch: 64, sigma: 3, step: 39_322, seed: 1, generations: 0, text: hash(&t) };
    let mut w = init(1);
    let before = bits(&w, &t, 2000);
    for one in 0..30 {
        let round = round_of(&s, one);
        let sc = scores(&w, &t, &s, round, 0, 32);
        let mut again = w.clone();
        update(&mut again, &sc, round, s.step);
        update(&mut w, &sc, round, s.step);
        assert_eq!(w, again);
    }
    let after = bits(&w, &t, 2000);
    assert!(after < before - 0.5, "{before} -> {after}");
}

#[test]
fn alone_it_moves_forward() {
    let mut c = chain(1, 5);
    run(&mut c, &[(1, false)], &mut Vec::new());
    assert_eq!(c.current().g, 5);
    assert_eq!(c.reopened, 0);
}

#[test]
fn same_receipts_same_weights_in_any_order() {
    let mut a = chain(1, 6);
    let mut log = Vec::new();
    run(&mut a, &[(1, false), (2, false), (3, false)], &mut log);
    for order in [0, 1] {
        let mut b = chain(4, 6);
        let mut entries = log.clone();
        if order == 1 {
            entries.reverse(); // the receipts of later generations wait aside
        }
        for e in entries {
            b.add(e).unwrap();
        }
        assert_eq!(b.current().g, 6, "order {order}");
        assert_eq!(b.current().weights, a.current().weights);
    }
}

#[test]
fn a_cheater_is_banned_and_the_weights_are_those_of_the_honest() {
    let mut honest = chain(1, 6);
    run(&mut honest, &[(1, false), (2, false)], &mut Vec::new());
    // Paul (3) cheats on everything; Julie (1) and Marie (2) check him before closing.
    let mut c = chain(1, 6);
    run(&mut c, &[(3, true), (1, false), (2, false)], &mut Vec::new());
    assert!(c.is_banned(&g(3)));
    assert_eq!(c.current().weights, honest.current().weights);
}

#[test]
fn a_cheater_found_late_reopens_a_generation() {
    // Paul (3) is honest long enough to be trusted, then cheats once, in generation 4.
    let mut c = chain(2, 8);
    let mut turn = 0u64;
    while c.current().g < 4 {
        turn += 1;
        let who = [1, 3][(turn % 2) as usize];
        if let Some(grain) = c.choose(&[g(who)], &|_| false, turn * 7919) {
            let e = compute(&c, grain, who, false);
            c.add(e).unwrap();
        }
    }
    let grain = c.choose(&[g(3)], &|_| false, 1).unwrap();
    let lie = compute(&c, grain, 3, true);
    c.add(lie).unwrap();
    // The others carry on; the false grain is checked later, maybe after the generation closed.
    let mut turn = 0u64;
    while !c.finished() {
        turn += 1;
        assert!(turn < 10_000);
        c.check_all();
        let who = [1, 2][(turn % 2) as usize];
        if let Some(grain) = c.choose(&[g(who)], &|_| false, turn * 104_729) {
            let e = compute(&c, grain, who, false);
            c.add(e).unwrap();
        }
    }
    assert!(c.is_banned(&g(3)));
    assert!(c.reopened > 0, "the lie was caught before closing: the test proves nothing");
    let mut honest = chain(1, 8);
    run(&mut honest, &[(1, false)], &mut Vec::new());
    assert_eq!(c.current().weights, honest.current().weights);
}

#[test]
fn resumes_from_a_checkpoint() {
    let mut a = chain(1, 6);
    let mut log = Vec::new();
    run(&mut a, &[(1, false), (2, false)], &mut log);
    let (one, w) = {
        let x = &a.generations()[a.generations().len() - 3];
        (x.g, x.weights.clone())
    };
    let mut b = Chain::new(&work_order(6), SOURCE, g(4), verif, text(), Some((one, w))).unwrap();
    for i in 1..=5 {
        b.add(card(g(i))).unwrap();
    }
    for e in log {
        let _ = b.add(e);
    }
    // Julie (1) was alone to judge her own receipts: the newcomer checks some before closing.
    assert!(b.current().g < 6);
    run(&mut b, &[(4, false)], &mut Vec::new());
    assert_eq!(b.current().weights, a.current().weights);
}

#[test]
fn a_node_far_behind_adopts_an_attested_checkpoint() {
    let mut a = chain(1, 12);
    let mut log = Vec::new();
    run(&mut a, &[(1, false), (2, false)], &mut log);
    let (one, w) = (a.oldest().0, a.oldest().1.to_vec());
    assert!(one > 0, "nothing was dropped: the test proves nothing");
    let mut b = chain(4, 12);
    for i in 1..=5 {
        b.add(card(g(i))).unwrap();
    }
    // What a link hands over: the receipts of the generations it keeps, then the checkpoint.
    let kept: Vec<Entry> = log.into_iter().filter(|e| a.missing(&[]).iter().any(|k| k == e)).collect();
    for e in kept {
        let _ = b.add(e);
    }
    assert_eq!(b.current().g, 0, "without the checkpoint, the receipts are of no use");
    let mut false_w = w.clone();
    false_w[0] = false_w[0].wrapping_add(1);
    assert!(!b.adopt(one, false_w), "weights that no receipt was computed on");
    assert!(b.adopt(one, w));
    assert!(!b.adopt(one, a.oldest().1.to_vec()), "not ahead any more");
    run(&mut b, &[(4, false)], &mut Vec::new());
    assert_eq!(b.current().weights, a.current().weights);
}

#[test]
fn refuses_another_text() {
    let mut t = text();
    t[3] = 0;
    assert!(Chain::new(&work_order(1), SOURCE, g(1), verif, t, None).is_none());
}
