//! Audits of delegations (design § 5.6), without a network.
//!
//! 1. Proofs: a two-level cascade (source → C1 → C2) commits its fusions in real Merkle
//!    trees; the proof of a nucleon climbs to the root signed by C1, and each lie names its
//!    author.
//! 2. Captured branch (simulation 1, § 4.2): a coordinator that is an accomplice of all its
//!    gluons, against the parent's real scheduler (audit `max(0.3%, 30)`, escalation ×10,
//!    ground truth 0.5%). Wrong results accepted per 10⁶ nucleons when 2% of the delegations
//!    are captured, like the table in § 4.2 of the simulation.
//!
//! `NUCLEAR_DRAWS=n` multiplies the number of branches (bench in `--release`); `--nocapture`
//! prints the table.

use std::collections::BTreeMap;

use nuclear_core::merkle::{Leaf, Tree};
use nuclear_core::scheduler::{Fault, Intake, Issue, Params, Registry, Scheduler};
use nuclear_core::{
    AuditedLeaf, Delegation, DelegationBody, FusionBody, FusionPion, InlineOrRef, Level, Nucleon, Outcome, PeerId,
    Pion, PionBody, Proof, Reaction, Signature, Verif, hash, leaf, verify_proof,
};

const SOURCE: PeerId = PeerId([0; 32]);
const C1: PeerId = PeerId([1; 32]);
const C2: PeerId = PeerId([2; 32]);
/// Reaction of `n` grains of 10; nucleons of at most 2 grains.
fn reaction(n: u64) -> Reaction {
    Reaction {
        source: SOURCE,
        module_id: [9; 32],
        input: vec![],
        a: 0,
        b: n * 10,
        slice: 10,
        slice_max: 20,
        fuel_max: 100,
        mem_max: 1,
        nonce: 0,
    }
}

fn nucleons(n: u64) -> Vec<Nucleon> {
    reaction(n).fission()
}

/// The reaction of the proof tests (16 grains).
fn rid() -> nuclear_core::Hash32 {
    reaction(16).id()
}

fn truth(n: &Nucleon) -> Vec<u8> {
    vec![(n.a / 10) as u8]
}

/// Test signature: `[0; 64]` counts as signed, any other does not.
const SIGNED: Signature = Signature([0; 64]);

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
        sig: SIGNED,
    }
}

struct V;

impl Verif for V {
    fn pion_signed(&self, p: &Pion) -> bool {
        p.sig == SIGNED
    }
    fn fusion_signed(&self, f: &FusionPion) -> bool {
        f.sig == SIGNED
    }
    fn delegation_signed(&self, d: &Delegation) -> bool {
        d.sig == SIGNED
    }
    fn fuse(&self, g: &[u8], d: &[u8]) -> Option<Vec<u8>> {
        Some([g, d].concat())
    }
}

fn concat(g: &[u8], d: &[u8]) -> Result<Vec<u8>, ()> {
    Ok([g, d].concat())
}

fn delegation(parent: PeerId, child: PeerId, number: u64, a: u64, b: u64) -> Delegation {
    Delegation {
        body: DelegationBody { reaction_id: rid(), a, b, parent, child, number, deadline_ms: 1000 },
        sig: SIGNED,
    }
}

fn fusion(coord: PeerId, number: u64, tree: &Tree, leaves: u64) -> FusionPion {
    let (a, b) = tree.range();
    let r = tree.result().to_vec();
    FusionPion {
        body: FusionBody {
            reaction_id: rid(),
            number,
            a,
            b,
            result_hash: hash(&r),
            result: InlineOrRef::Inline(r),
            merkle_root: tree.root(),
            leaves,
            gains: vec![],
            banned: vec![],
            count: Default::default(),
            coordinator: coord,
        },
        sig: SIGNED,
    }
}

/// 16 nucleons delegated to C1 (number 7); C1 keeps 8 of them and delegates the other 8 to
/// C2 (number 3). `pions`: the pions of the 16 nucleons.
struct Cascade {
    ns: Vec<Nucleon>,
    pions: Vec<Pion>,
    d2: Delegation,
    tree1: Tree,
    tree2: Tree,
    f1: FusionPion,
    f2: FusionPion,
}

fn tree_of(pions: &[Pion], ns: &[Nucleon]) -> Tree {
    let f = pions
        .iter()
        .zip(ns)
        .map(|(p, n)| {
            let InlineOrRef::Inline(r) = &p.body.result else { unreachable!() };
            Leaf { hash: leaf(p), a: n.a, b: n.b, partial: r.clone() }
        })
        .collect();
    Tree::build(f, concat).unwrap()
}

fn cascade(mut pions: Vec<Pion>, corrupt_c2: bool) -> Cascade {
    let ns = nucleons(16);
    if pions.is_empty() {
        pions = ns.iter().enumerate().map(|(i, n)| pion(PeerId([10 + i as u8; 32]), n, truth(n))).collect();
    }
    let mut tree2 = tree_of(&pions[8..], &ns[8..]);
    if corrupt_c2 {
        tree2.forge_root(vec![0xff]);
    }
    let f2 = fusion(C2, 3, &tree2, 8);
    let d2 = delegation(C1, C2, 3, 80, 160);
    let mut leaves1: Vec<Leaf> = pions[..8]
        .iter()
        .zip(&ns[..8])
        .map(|(p, n)| {
            let InlineOrRef::Inline(r) = &p.body.result else { unreachable!() };
            Leaf { hash: leaf(p), a: n.a, b: n.b, partial: r.clone() }
        })
        .collect();
    leaves1.push(Leaf { hash: leaf(&f2), a: 80, b: 160, partial: tree2.result().to_vec() });
    let tree1 = Tree::build(leaves1, concat).unwrap();
    let f1 = fusion(C1, 7, &tree1, 9);
    Cascade { ns, pions, d2, tree1, tree2, f1, f2 }
}

impl Cascade {
    /// The proof of nucleon `i`, as C1 then C2 build it.
    fn proof(&self, i: usize) -> Proof {
        let x = self.ns[i].a;
        let (k, siblings1) = self.tree1.proof(x).unwrap();
        if k < 8 {
            return Proof { levels: vec![Level { leaf: self.leaf(k), siblings: siblings1 }] };
        }
        let (k2, siblings2) = self.tree2.proof(x).unwrap();
        Proof {
            levels: vec![
                Level {
                    leaf: AuditedLeaf::Fusion { delegation: self.d2.clone(), fusion: self.f2.clone() },
                    siblings: siblings1,
                },
                Level { leaf: self.leaf(8 + k2), siblings: siblings2 },
            ],
        }
    }

    fn leaf(&self, k: usize) -> AuditedLeaf {
        AuditedLeaf::Pion { pion: self.pions[k].clone(), a: self.ns[k].a, b: self.ns[k].b }
    }

    fn check(&self, i: usize, p: &Proof) -> Result<Pion, PeerId> {
        let r = verify_proof(&V, &self.f1.body, &reaction(16), self.ns[i].a, p)?;
        assert_eq!(r.1, self.ns[i], "the reassembled nucleon is that of the leaf");
        Ok(r.0)
    }
}

#[test]
fn correct_proof_over_two_levels() {
    let c = cascade(vec![], false);
    assert_eq!(c.tree1.result(), (0..16u8).collect::<Vec<_>>());
    for i in 0..16 {
        assert_eq!(c.check(i, &c.proof(i)), Ok(c.pions[i].clone()), "nucleon {i}");
    }
}

#[test]
fn every_lie_names_its_author() {
    let c = cascade(vec![], false);
    // Proof of another nucleon: the root of C2 (or of C1) does not contain it.
    assert_eq!(c.check(11, &c.proof(12)), Err(C2));
    assert_eq!(c.check(3, &c.proof(4)), Err(C1));
    // Invalid gluon signature: C2 committed an unsigned leaf.
    let mut p = c.proof(11);
    if let AuditedLeaf::Pion { pion: x, .. } = &mut p.levels[1].leaf {
        x.sig = Signature([1; 64]);
    }
    assert_eq!(c.check(11, &p), Err(C2));
    // Leaf result changed after the commitment: the signed hash no longer matches.
    let mut p = c.proof(2);
    if let AuditedLeaf::Pion { pion: x, .. } = &mut p.levels[0].leaf {
        x.body.result = InlineOrRef::Inline(vec![0xee]);
    }
    assert_eq!(c.check(2, &p), Err(C1));
    // Mandate that does not come from C1, or range outside the nucleon: fault of C1.
    let mut p = c.proof(11);
    if let AuditedLeaf::Fusion { delegation, .. } = &mut p.levels[0].leaf {
        delegation.body.parent = SOURCE;
    }
    assert_eq!(c.check(11, &p), Err(C1));
    // Empty proof, or too many levels.
    assert_eq!(c.check(11, &Proof { levels: vec![] }), Err(C1));
}

#[test]
fn wrong_fusion_of_a_sub_coordinator_is_its_own() {
    // C2 lies about its fusion, C1 committed it as is: each audit of C2's range contradicts
    // it, and it is C2 that the proof names.
    let c = cascade(vec![], true);
    for i in 8..16 {
        assert_eq!(c.check(i, &c.proof(i)), Err(C2), "nucleon {i}");
    }
    for i in 0..8 {
        assert!(c.check(i, &c.proof(i)).is_ok(), "outside C2's range: nothing to object to");
    }
}

/// Fission by the coordinator (§ 4.4): leaves of two grains. The parent knows only its
/// grains; the proof carries the range of the leaf, which it reassembles and checks.
#[test]
fn multi_grain_leaf() {
    let r = reaction(16);
    let grains = r.fission();
    let ns: Vec<Nucleon> = grains.chunks(2).map(nuclear_core::assemble).collect();
    let pions: Vec<Pion> = ns.iter().enumerate().map(|(i, n)| pion(PeerId([10 + i as u8; 32]), n, truth(n))).collect();
    let tree = tree_of(&pions, &ns);
    let f = fusion(C1, 7, &tree, 8);
    let proof = |x: u64, a: u64, b: u64, k: usize| Proof {
        levels: vec![Level {
            leaf: AuditedLeaf::Pion { pion: pions[k].clone(), a, b },
            siblings: tree.proof(x).unwrap().1,
        }],
    };
    for (i, g) in grains.iter().enumerate() {
        let k = i / 2;
        let (p, n) = verify_proof(&V, &f.body, &r, g.a, &proof(g.a, ns[k].a, ns[k].b, k)).unwrap();
        assert_eq!((p, n), (pions[k].clone(), ns[k].clone()), "grain {i}");
    }
    // Leaf range that does not cover the audited position, that is not made of whole grains,
    // or larger than `slice_max`: fault of C1.
    assert_eq!(verify_proof(&V, &f.body, &r, 40, &proof(30, 20, 40, 1)), Err(C1));
    assert_eq!(verify_proof(&V, &f.body, &r, 25, &proof(25, 25, 40, 1)), Err(C1));
    assert_eq!(verify_proof(&V, &f.body, &r, 25, &proof(25, 20, 50, 1)), Err(C1));
    // Proof of another reaction: refused.
    let other = Reaction { nonce: 1, ..reaction(16) };
    assert_eq!(verify_proof(&V, &f.body, &other, 25, &proof(25, 20, 40, 1)), Err(C1));
}

#[test]
fn wrong_but_signed_leaf_passes_the_proof() {
    // A wrong leaf signed by its gluon: the proof holds (the coordinator did not lie), only
    // recomputation outside the branch sees it.
    let ns = nucleons(16);
    let mut pions: Vec<Pion> =
        ns.iter().enumerate().map(|(i, n)| pion(PeerId([10 + i as u8; 32]), n, truth(n))).collect();
    pions[13] = pion(PeerId([23; 32]), &ns[13], vec![0xee]);
    let c = cascade(pions, false);
    let p = c.check(13, &c.proof(13)).unwrap();
    assert_eq!(p.body.result, InlineOrRef::Inline(vec![0xee]));
}

// --- Captured branch against the parent's scheduler ---

/// A branch of `range` nucleons, `gluons` accomplices that each falsify their nucleons with
/// probability `s` (the same wrong result: they confirm each other within the branch, which
/// an accomplice coordinator does not verify). The parent audits each fusion pion; a wrong
/// leaf bans its gluon, whose nucleons are redone by the remaining accomplices, then a new
/// fusion pion is audited (×10). Returns (wrong results accepted, audit votes, rounds).
fn branch(range: u64, gluons: usize, s: f64, seed: u64) -> (u64, u64, u32) {
    let honest = [PeerId([200; 32]), PeerId([201; 32]), PeerId([202; 32])];
    let mut r = Registry::default();
    for g in honest {
        r.reputation.insert(g, 1_000);
    }
    let mut secret = [0u8; 32];
    secret[..8].copy_from_slice(&seed.to_le_bytes());
    let mut o = Scheduler::new(nucleons(range), Params { source_channels: 1, ..Params::design(secret) }, r);
    for g in honest {
        o.arrive(g, 4);
    }
    let (number, begin, end) = o.delegate(C1, range as usize).unwrap();
    let accomplice = |k: usize| PeerId(hash(&[&seed.to_le_bytes()[..], &(k as u64).to_le_bytes()].concat()));
    let mut active: Vec<PeerId> = (0..gluons).map(accomplice).collect();
    for g in &active {
        o.branch(number, *g);
    }
    // Reproducible draw of the wrong result of each (nucleon, author).
    let wrong = |n: &Nucleon, g: &PeerId| -> bool {
        if honest.contains(g) {
            return false;
        }
        let h = hash(&[&n.id()[..], &g.0, &seed.to_le_bytes()].concat());
        (u64::from_le_bytes(h[..8].try_into().unwrap()) as f64 / u64::MAX as f64) < s
    };
    // Author of each nucleon of the range: gluon `k mod gluons`.
    let mut author: BTreeMap<usize, PeerId> = (begin..end).map(|i| (i, active[(i - begin) % gluons])).collect();
    let mut rounds = 0u32;
    loop {
        rounds += 1;
        let ns: Vec<Nucleon> = (begin..end).map(|i| o.nucleon(i).clone()).collect();
        let pf = FusionPion {
            body: FusionBody {
                reaction_id: rid(),
                number,
                a: ns[0].a,
                b: ns[ns.len() - 1].b,
                result_hash: hash(&[1]),
                result: InlineOrRef::Inline(vec![1]),
                merkle_root: hash(&rounds.to_le_bytes()),
                leaves: range,
                gains: vec![],
                banned: vec![],
                count: Default::default(),
                coordinator: C1,
            },
            sig: SIGNED,
        };
        let pos = match o.fusion(number, pf, 0).unwrap() {
            Intake::Audit(p) => p,
            Intake::Accepted(_) => unreachable!("audit of at least 30"),
        };
        for &i in &pos {
            let n = o.nucleon(i).clone();
            let g = author[&i];
            let res = if wrong(&n, &g) { vec![0xee] } else { truth(&n) };
            o.leaf_proof(number, i, pion(g, &n, res), &n, 0);
        }
        // The honest ones outside the branch (and the source) recompute the drawn leaves.
        for _ in 0..1_000 {
            if let Some(resolution) = o.resolution(number) {
                match resolution {
                    Issue::Accepted(_) => {
                        let accepted = (begin..end).filter(|i| wrong(o.nucleon(*i), &author[i])).count() as u64;
                        return (accepted, o.stats().audits, rounds);
                    }
                    Issue::Fault(Fault::Gluons { gluons, .. }) => {
                        // The coordinator bans the gluons and has their nucleons redone by
                        // the remaining accomplices (honest ones if none remain).
                        active.retain(|x| !gluons.contains(x));
                        let mut k = 0;
                        for a in author.values_mut() {
                            if gluons.contains(a) {
                                *a = if active.is_empty() { honest[0] } else { active[k % active.len()] };
                                k += 1;
                            }
                        }
                        break;
                    }
                    x => panic!("unexpected issue: {x:?}"),
                }
            }
            let mut moved = false;
            while let Some((i, lease, n)) = o.source_task() {
                let r = truth(&n);
                o.source_vote(i, lease, pion(SOURCE, &n, r), 0);
                moved = true;
            }
            for g in honest {
                let f = o.lend(g, 8, 0);
                moved |= !f.nucleons.is_empty();
                for n in &f.nucleons {
                    let _ = o.give_back(g, pion(g, n, truth(n)), 0);
                }
            }
            assert!(moved, "audit stuck");
        }
    }
}

fn draws() -> u64 {
    std::env::var("NUCLEAR_DRAWS").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}

#[test]
fn captured_branch_in_simulation_order() {
    // Simulation 1, § 4.2 (audit 30, ×10, r = 0.5%, 2% of branches captured, delegations of
    // 10⁴): 193 / 1,468 / 781 wrong per 10⁶ at s = 1% / 10% / 100%. Here the whole fusion is
    // refused at the first wrong leaf: at most as many get through.
    let n = 4 * draws();
    println!(
        "| s | wrong per 10⁶ (2% captured) | simulation 1 | recomputations outside the branch per delegation of 10⁴ | fusion pions per delegation |"
    );
    println!("|---|---|---|---|---|");
    for (s, sim) in [(0.0, 0.0), (0.01, 193.0), (0.10, 1_468.0), (1.0, 781.0)] {
        let (mut wrong, mut audits, mut rounds) = (0u64, 0u64, 0u32);
        for g in 0..n {
            let (f, a, t) = branch(10_000, 100, s, g);
            wrong += f;
            audits += a;
            rounds += t;
        }
        let per_million = wrong as f64 / (n as f64 * 10_000.0) * 0.02 * 1e6;
        println!(
            "| {:.0}% | {per_million:.0} | {sim:.0} | {:.0} | {:.1} |",
            s * 100.0,
            audits as f64 / n as f64,
            rounds as f64 / n as f64
        );
        assert!(per_million <= 2.0 * sim, "s = {s}: {per_million} wrong per 10⁶, simulation {sim}");
    }
}
