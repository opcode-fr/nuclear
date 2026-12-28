//! Does a small text model really learn, trained only by trying variants (evolution strategies)?
//! Throwaway code. Report: docs/spike-4.md.
//!
//! Each generation: the base weights, N variants = base +/- sigma x noise (pairs), each scored on the same batch
//! of positions of the training text. The scores are integers: the same on every machine, so a cheater is caught
//! by replaying one variant. The coordinator then moves the base toward the better variants of each pair.
//!
//! cargo run --release -- [cpu|gpu] [variants] [generations] [seed]   (data: python3 corpus.py first)
mod gpu;
mod model;

use model::*;
use std::time::Instant;

const BATCH: u32 = 1024;
/// Size of the trial steps and of the update, in weight units (env SIGMA and LR override them).
fn sigma() -> i32 {
    std::env::var("SIGMA").ok().and_then(|v| v.parse().ok()).unwrap_or(3)
}
fn lr() -> f64 {
    std::env::var("LR").ok().and_then(|v| v.parse().ok()).unwrap_or(0.6)
}
/// Held-out positions measured at each checkpoint (the whole test text at the end).
const PEEK: usize = 20_000;

fn load(name: &str) -> Vec<u8> {
    let path = format!("{}/data/{name}.bin", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|_| panic!("{path} missing: run python3 corpus.py"))
}

/// Initial weights: uniform, scaled so that each layer keeps its values in range.
fn init(seed: u32) -> Vec<i8> {
    let span = |j: usize| match j {
        j if j < W1 => 31,
        j if j < B1 => 19,
        j if j < W2 => 0,
        j if j < B2 => 7,
        _ => 0,
    };
    (0..NP)
        .map(|j| {
            let s = span(j);
            if s == 0 { 0 } else { (word(j as u32, seed ^ 0x1A17) % (2 * s + 1)) as i32 - s as i32 }
        })
        .map(|x| x as i8)
        .collect()
}

/// Moves the base: each pair votes with its centered rank, each weight follows the noise of the winners.
/// Rounding is random but seeded, so that small steps still move int8 weights on average.
fn update(base: &mut [i8], scores: &[i32], round: u32) {
    let pairs = scores.len() / 2;
    // Positive when the "+" variant did better (lower loss).
    let diff: Vec<i64> = (0..pairs).map(|p| scores[2 * p + 1] as i64 - scores[2 * p] as i64).collect();
    let mut order: Vec<usize> = (0..pairs).collect();
    order.sort_by_key(|&p| (diff[p], p));
    let mut rank = vec![0f64; pairs];
    for (r, &p) in order.iter().enumerate() {
        rank[p] = r as f64 / (pairs - 1).max(1) as f64 - 0.5;
    }
    let norm = rank.iter().map(|r| r * r).sum::<f64>().sqrt().max(1e-9);
    let gs: Vec<f64> = (0..base.len())
        .map(|j| (0..pairs).map(|p| rank[p] * noise(round, p as u32, j as u32) as f64).sum::<f64>() / norm)
        .collect();
    for (j, (w, g)) in base.iter_mut().zip(gs).enumerate() {
        let step = lr() * g;
        let dither = word(j as u32, round ^ 0xD17E) as f64 / 4_294_967_296.0;
        *w = (*w as i32 + (step + dither).floor() as i32).clamp(-127, 127) as i8;
    }
}

/// Samples `n` symbols after `prompt`, always the most likely one but with seeded randomness among the close ones.
fn sample(w: &[i8], prompt: &str, n: usize, seed: u32) -> String {
    let mut s = encode(prompt);
    let mut z = [0; V];
    for i in 0..n {
        logits(w, &s[s.len() - K..], &mut z);
        let m = *z.iter().max().unwrap();
        let weights: Vec<f64> = z.iter().map(|&v| (((v - m) as f64) / 16.0).exp()).collect();
        let total: f64 = weights.iter().sum();
        let mut r = word(i as u32, seed) as f64 / 4_294_967_296.0 * total;
        let mut pick = 0;
        for (k, &x) in weights.iter().enumerate() {
            pick = k;
            if r < x {
                break;
            }
            r -= x;
        }
        s.push(pick as u8);
    }
    decode(&s)
}

/// Entropy of single symbols and of pairs (bigram model fitted on the train text, measured on `on`): the bars to beat.
fn baselines(train: &[u8], on: &[u8]) -> (f64, f64) {
    let mut one = vec![1f64; V];
    let mut two = vec![vec![1f64; V]; V];
    for w in train.windows(2) {
        one[w[1] as usize] += 1.0;
        two[w[0] as usize][w[1] as usize] += 1.0;
    }
    let t1: f64 = one.iter().sum();
    let (mut b1, mut b2) = (0.0, 0.0);
    for w in on.windows(2) {
        b1 -= (one[w[1] as usize] / t1).log2();
        let row: f64 = two[w[0] as usize].iter().sum();
        b2 -= (two[w[0] as usize][w[1] as usize] / row).log2();
    }
    let n = (on.len() - 1) as f64;
    (b1 / n, b2 / n)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let on_gpu = args.get(1).is_none_or(|a| a == "gpu");
    let variants: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(512);
    let generations: u32 = args.get(3).and_then(|a| a.parse().ok()).unwrap_or(1000);
    let seed: u32 = args.get(4).and_then(|a| a.parse().ok()).unwrap_or(1);
    assert!(variants >= 2 && variants % 2 == 0, "variants: an even number");
    let (train, test, other) = (load("train"), load("test"), load("other"));
    let tables = Tables::new();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let gpu = if on_gpu {
        Some(gpu::Gpu::new(&train, &tables, variants, std::env::var("ADAPTER").ok().as_deref()).expect("no GPU"))
    } else {
        None
    };
    let (u1, u2) = baselines(&train, &test);
    println!("# {} | {variants} variants | {generations} generations | seed {seed} | {NP} weights", gpu.as_ref().map_or(format!("cpu {threads} threads"), |g| g.name.clone()));
    println!("# bars on the held-out text: letter frequencies {u1:.3} bits, pairs of letters {u2:.3} bits");
    println!("round | train batch bits | held-out bits | s/round");

    let mut base = init(seed);
    let started = Instant::now();
    let mut gen_time = 0.0;
    for g in 0..=generations {
        let round = word(g, seed);
        if g % 50 == 0 || g == generations {
            let mean = score(&base, &train, round ^ 0xC0FFEE, BATCH, &tables) as f64 / BATCH as f64 / LOSS_PER_NAT / std::f64::consts::LN_2;
            let held = bits(&base, &test, PEEK, &tables);
            println!("{g} | {mean:.3} | {held:.3} | {gen_time:.3}");
        }
        if g == generations {
            break;
        }
        let t = Instant::now();
        let mut variant = vec![0i8; NP];
        let scores: Vec<i32> = match &gpu {
            Some(gpu) => gpu.scores(&pack(&base), round, variants, sigma(), BATCH),
            None => {
                let mut out = vec![0; variants];
                let slots = std::sync::Mutex::new(out.iter_mut().enumerate());
                std::thread::scope(|s| {
                    let slots = &slots;
                    let (base, train, tables) = (&base, &train, &tables);
                    for _ in 0..threads {
                        s.spawn(move || {
                            let mut w = vec![0i8; NP];
                            loop {
                                let Some((v, slot)) = slots.lock().unwrap().next() else { break };
                                perturb(base, round, v as u32, sigma(), &mut w);
                                *slot = score(&w, train, round, BATCH, tables);
                            }
                        });
                    }
                });
                drop(slots);
                out
            }
        };
        // A coordinator replays two variants on the CPU: a different score would mean a cheater or a broken card.
        if gpu.is_some() && g % 50 == 0 {
            for v in [0, variants as u32 - 1] {
                perturb(&base, round, v, sigma(), &mut variant);
                assert_eq!(scores[v as usize], score(&variant, &train, round, BATCH, &tables), "GPU and CPU disagree on variant {v}");
            }
        }
        update(&mut base, &scores, round);
        gen_time = t.elapsed().as_secs_f64();
    }
    let total = started.elapsed().as_secs_f64();
    let held = bits(&base, &test, usize::MAX, &tables);
    let far = bits(&base, &other, usize::MAX, &tables);
    println!("# total {total:.0} s | whole held-out text {held:.3} bits | other book {far:.3} bits");
    for (i, prompt) in ["le capitaine nemo ", "la mer était ", "\n-- monsieur, dit "].iter().enumerate() {
        println!("SAMPLE {i}: {:?}", sample(&base, &format!("{}{prompt}", " ".repeat(K)), 240, seed + i as u32));
    }
    let out = format!("{}/runs/weights-{variants}-{generations}-{seed}.bin", env!("CARGO_MANIFEST_DIR"));
    std::fs::create_dir_all(format!("{}/runs", env!("CARGO_MANIFEST_DIR"))).ok();
    std::fs::write(&out, base.iter().map(|&x| x as u8).collect::<Vec<_>>()).ok();
}
