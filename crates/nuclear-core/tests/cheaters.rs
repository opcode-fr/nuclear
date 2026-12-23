//! Cheating gluons injected against the source's scheduler (design § 5.1, § 5.2), without a
//! network: a network simulated in rounds calls `lend`, `give_back`, `source_task` and
//! `source_vote` as `nuclear source` does.
//!
//! Criteria (simulation 1, `docs/simulation-1.md`):
//! - a trusted cheater gets at most `min(m·s, 1/(e·p))` wrong results accepted per reaction;
//! - newcomer cheaters (Sybil) get no wrong result accepted;
//! - without cheaters, the compute overhead is `p`;
//! - without any trusted gluon, the reaction finishes (the source makes copies).
//!
//! `NUCLEAR_DRAWS=n` multiplies the number of reactions (bench in `--release`);
//! `--nocapture` prints the tables.

use nuclear_core::scheduler::{Params, Registry, Scheduler};
use nuclear_core::{InlineOrRef, Nucleon, Outcome, PeerId, Pion, PionBody, Reaction, Signature, hash};

const P: f64 = 0.02;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gluon {
    Honest,
    /// Falsifies the nucleons drawn by its own key, with probability `s` (ppm). It cannot
    /// tell a new computation from a check: the rule applies to everything.
    Single(u32),
    /// Same rule and same wrong result for all accomplices: they confirm each other.
    Accomplice(u32),
}

fn truth(n: &Nucleon) -> Vec<u8> {
    n.a.to_le_bytes().to_vec()
}

fn drawn(key: &[u8], n: &Nucleon, s_ppm: u32) -> bool {
    let mut h = blake3::Hasher::new();
    h.update(key);
    h.update(&n.id());
    u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap()) % 1_000_000 < u64::from(s_ppm)
}

fn calculation(kind: Gluon, id: PeerId, n: &Nucleon) -> Vec<u8> {
    let mut r = truth(n);
    match kind {
        Gluon::Single(s) if drawn(&id.0, n, s) => r[7] ^= id.0[0] | 1,
        Gluon::Accomplice(s) if drawn(b"accomplices", n, s) => r[7] ^= 0x80,
        _ => {}
    }
    r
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

#[derive(Default)]
struct Tally {
    wrong: u64,
    overhead_ppm: u64,
    cheaters_banned: u64,
    honest_banned: u64,
    source: u64,
}

/// A reaction of `n` nucleons served by `gluons` (1 channel each); those for which
/// `trusted(k)` holds already have the threshold `R` = 300 (reputation kept).
fn reaction(n: u64, gluons: &[Gluon], trusted: impl Fn(usize) -> bool, seed: u64) -> Tally {
    let nucleons = Reaction {
        source: PeerId([0; 32]),
        module_id: [9; 32],
        input: vec![],
        a: 0,
        b: n,
        slice: 1,
        slice_max: 1,
        fuel_max: 1,
        mem_max: 1,
        nonce: seed,
    }
    .fission();
    let ids: Vec<PeerId> = (0..gluons.len())
        .map(|k| {
            let mut b = [0u8; 32];
            b[..8].copy_from_slice(&(k as u64 + 1).to_le_bytes());
            b[8..16].copy_from_slice(&seed.to_le_bytes());
            PeerId(b)
        })
        .collect();
    let mut secret = [0u8; 32];
    secret[..8].copy_from_slice(&seed.to_le_bytes());
    let params = Params::design(secret);
    let mut registry = Registry::default();
    for (k, g) in ids.iter().enumerate() {
        if trusted(k) {
            registry.reputation.insert(*g, params.threshold);
        }
    }
    let mut o = Scheduler::new(nucleons, params, registry);
    for g in &ids {
        o.arrive(*g, 1);
    }
    let mut t = 0u64;
    while !o.finished() {
        t += 1;
        assert!(t < 200_000, "reaction stuck");
        // The order of turns rotates: nobody always serves first.
        for j in 0..ids.len() {
            let k = (j + t as usize) % ids.len();
            let g = ids[k];
            if o.is_banned(&g) {
                continue;
            }
            for x in o.lend(g, 1, t).nucleons {
                let _ = o.give_back(g, pion(g, &x, calculation(gluons[k], g, &x)), t);
            }
        }
        // The source has one channel: at most one vote per round.
        if let Some((i, lease, x)) = o.source_task() {
            let r = truth(&x);
            o.source_vote(i, lease, pion(PeerId([0; 32]), &x, r), t);
        }
    }
    let results = o.results().unwrap();
    let wrong = results.iter().enumerate().filter(|(i, r)| **r != (*i as u64).to_le_bytes()).count() as u64;
    let mut b =
        Tally { wrong, overhead_ppm: o.stats().overhead_ppm(n as usize), source: o.stats().source, ..Tally::default() };
    for (k, g) in ids.iter().enumerate() {
        if o.is_banned(g) {
            if gluons[k] == Gluon::Honest { b.honest_banned += 1 } else { b.cheaters_banned += 1 }
        }
    }
    b
}

fn draws(base: u64) -> u64 {
    base * std::env::var("NUCLEAR_DRAWS").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}

/// 100 trusted gluons including 10 lone cheaters, `m` = 100 nucleons each.
#[test]
fn trusted_cheater_under_the_bound_1_over_e_p() {
    let bound_ep = 1.0 / (std::f64::consts::E * P);
    let (g, cheaters, m) = (100usize, 10usize, 100u64);
    println!("\n| s | wrong per cheater | bound min(m·s, 1/(e·p)) | cheaters banned | honest banned | overhead |");
    println!("|---|---|---|---|---|---|");
    for s_ppm in [10_000u32, 100_000, 300_000, 500_000, 1_000_000] {
        let mut gluons = vec![Gluon::Honest; g];
        gluons[..cheaters].fill(Gluon::Single(s_ppm));
        let n = draws(8);
        let mut t = Tally::default();
        for seed in 0..n {
            let b = reaction(g as u64 * m, &gluons, |_| true, seed);
            t.wrong += b.wrong;
            t.cheaters_banned += b.cheaters_banned;
            t.honest_banned += b.honest_banned;
            t.overhead_ppm += b.overhead_ppm;
        }
        let sample = (n * cheaters as u64) as f64;
        let by_cheater = t.wrong as f64 / sample;
        let s = f64::from(s_ppm) / 1e6;
        let bound = (m as f64 * s).min(bound_ep);
        println!(
            "| {s} | {by_cheater:.2} | {bound:.2} | {:.0}% | {} | +{:.2}% |",
            100.0 * t.cheaters_banned as f64 / sample,
            t.honest_banned,
            t.overhead_ppm as f64 / n as f64 / 1e4
        );
        // Noise margin: 80 cheaters sampled per point (many more in the bench).
        assert!(by_cheater <= bound * 1.15, "s = {s}: {by_cheater:.2} wrong per cheater > {bound:.2}");
        assert_eq!(t.honest_banned, 0, "lone cheaters get no honest gluon banned (q = 3)");
    }
}

/// Trusted accomplices (same wrong result): the bound becomes `f·G·min(m·s, 1/(e·p·(1−f)))`
/// (simulation 1, § 3.2), a few honest ones may lose an arbitration.
#[test]
fn trusted_accomplices_under_the_bound() {
    let (g, m, f) = (100usize, 100u64, 0.1);
    println!("\n| s | wrong (10 accomplices) | bound | accomplices banned | honest banned |");
    println!("|---|---|---|---|---|");
    for s_ppm in [100_000u32, 1_000_000] {
        let mut gluons = vec![Gluon::Honest; g];
        gluons[..10].fill(Gluon::Accomplice(s_ppm));
        let n = draws(4);
        let mut t = Tally::default();
        for seed in 0..n {
            let b = reaction(g as u64 * m, &gluons, |_| true, 1000 + seed);
            t.wrong += b.wrong;
            t.cheaters_banned += b.cheaters_banned;
            t.honest_banned += b.honest_banned;
        }
        let wrong = t.wrong as f64 / n as f64;
        let s = f64::from(s_ppm) / 1e6;
        let bound = f * g as f64 * (m as f64 * s).min(1.0 / (std::f64::consts::E * P * (1.0 - f)));
        println!("| {s} | {wrong:.1} | {bound:.1} | {} | {} |", t.cheaters_banned, t.honest_banned);
        assert!(wrong <= bound * 1.15, "s = {s}: {wrong:.1} wrong > {bound:.1}");
    }
}

/// 30% newcomer cheaters that falsify everything: entangled, all banned, no wrong result.
#[test]
fn new_cheaters_get_nothing_through() {
    let mut gluons = vec![Gluon::Honest; 21];
    gluons.extend([Gluon::Single(1_000_000); 9]);
    for seed in 0..draws(3) {
        let b = reaction(3000, &gluons, |k| k < 21, 2000 + seed);
        assert_eq!((b.wrong, b.cheaters_banned, b.honest_banned), (0, 9, 0));
        assert_eq!(b.source, 0, "trusted gluons are connected: the source computes nothing");
    }
}

/// Without cheaters, all trusted: the overhead is `p` (2%).
#[test]
fn overhead_without_cheater_equals_p() {
    let gluons = vec![Gluon::Honest; 50];
    let n = draws(2);
    let mut sc = 0;
    for seed in 0..n {
        let b = reaction(10_000, &gluons, |_| true, 3000 + seed);
        assert_eq!(b.wrong, 0);
        sc += b.overhead_ppm;
    }
    let sc = sc as f64 / n as f64 / 1e6;
    println!("\noverhead without cheaters: +{:.2}% (p = {:.0}%)", sc * 100.0, P * 100.0);
    assert!((sc - P).abs() < 0.004, "overhead {sc}");
}

/// No trusted gluon (first reaction, `R` = 300 out of reach) and one newcomer cheater: the
/// source makes all the copies, the reaction finishes correctly.
#[test]
fn no_trusted_gluon_left_the_reaction_advances() {
    let mut gluons = vec![Gluon::Honest; 4];
    gluons.push(Gluon::Single(1_000_000));
    let b = reaction(200, &gluons, |_| false, 4000);
    assert_eq!((b.wrong, b.cheaters_banned, b.honest_banned), (0, 1, 0));
    assert!(b.source >= 200, "the source copied each nucleon: {}", b.source);
}
