//! spike-sim: `spike-sim run k=v ...` (one reaction) or `spike-sim sweep <name|all>`
//! (sweeps of the report, CSV in results/). Throwaway, see docs/simulation-1.md.

mod rng;
mod sim;

use sim::{Cfg, Out, Sim};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn set(cfg: &mut Cfg, k: &str, v: &str) {
    let f = || v.parse::<f64>().unwrap_or_else(|_| panic!("invalid value {k}={v}"));
    match k {
        "n" => cfg.n = f() as usize,
        "g" => cfg.g = f() as usize,
        "fanout" => cfg.fanout = f() as usize,
        "p" => cfg.p = f(),
        "r" => cfg.r = f(),
        "audit_rate" => cfg.audit_rate = f(),
        "audit_min" => cfg.audit_min = f(),
        "esc" => cfg.esc = f(),
        "demote_after" => cfg.demote_after = f() as u32,
        "rep_trusted" => cfg.rep_trusted = f() as u32,
        "new_frac" => cfg.new_frac = f(),
        "churn" => cfg.churn = f(),
        "native_frac" => cfg.native_frac = f(),
        "flaky_frac" => cfg.flaky_frac = f(),
        "flaky_err" => cfg.flaky_err = f(),
        "lone_frac" => cfg.lone_frac = f(),
        "lone_rate" => cfg.lone_rate = f(),
        "collude_frac" => cfg.collude_frac = f(),
        "collude_rate" => cfg.collude_rate = f(),
        "cheat_new" => cfg.cheat_new = f() != 0.0,
        "coord_collude" => cfg.coord_collude = f(),
        "capture" => cfg.capture = f(),
        "reverify_vouched" => cfg.reverify_vouched = f() != 0.0,
        "quorum" => cfg.quorum = f() as usize,
        "recompute_on_ban" => cfg.recompute_on_ban = f() != 0.0,
        "seed" => cfg.seed = f() as u64,
        _ => panic!("unknown parameter: {k}"),
    }
}

/// A sweep point: label (CSV columns) + config.
struct Point {
    label: Vec<(String, String)>,
    cfg: Cfg,
}

fn point(base: &Cfg, kv: &[(&str, f64)]) -> Point {
    let mut cfg = base.clone();
    let mut label = Vec::new();
    for (k, v) in kv {
        set(&mut cfg, k, &v.to_string());
        label.push((k.to_string(), v.to_string()));
    }
    Point { label, cfg }
}

fn grid(base: &Cfg, axes: &[(&str, &[f64])]) -> Vec<Point> {
    let mut acc: Vec<Vec<(&str, f64)>> = vec![vec![]];
    for (k, vals) in axes {
        let mut next = Vec::new();
        for a in &acc {
            for &v in *vals {
                let mut b = a.clone();
                b.push((*k, v));
                next.push(b);
            }
        }
        acc = next;
    }
    acc.iter().map(|kv| point(base, kv)).collect()
}

const COLS: &str = "rounds,overhead,fresh,recompute,copy,measure,audit,truth,dispute,wasted,\
wrong_final,cheaters,cheaters_banned,honest_banned,coords,coords_colluding,demoted,depth,widened,unresolved,cheat_work";

fn row(cfg: &Cfg, o: &Out) -> String {
    format!(
        "{},{:.5},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        o.rounds,
        o.executions() as f64 / cfg.n as f64,
        o.fresh,
        o.recompute,
        o.copy,
        o.measure,
        o.audit,
        o.truth,
        o.dispute,
        o.wasted,
        o.wrong_final,
        o.cheaters,
        o.cheaters_banned,
        o.honest_banned,
        o.coords,
        o.coords_colluding,
        o.demoted,
        o.depth,
        o.widened,
        o.unresolved,
        o.cheat_work
    )
}

/// Runs each point on `seeds` seeds, in parallel, one CSV line per reaction.
fn run_points(name: &str, points: Vec<Point>, seeds: u64) {
    let jobs: Vec<(usize, u64)> =
        (0..points.len()).flat_map(|i| (1..=seeds).map(move |s| (i, s))).collect();
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(vec![String::new(); jobs.len()]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let t0 = std::time::Instant::now();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let j = next.fetch_add(1, Ordering::Relaxed);
                if j >= jobs.len() {
                    break;
                }
                let (i, seed) = jobs[j];
                let mut cfg = points[i].cfg.clone();
                cfg.seed = seed * 1_000_003 + i as u64;
                let o = Sim::new(cfg.clone()).run();
                let mut line = String::new();
                for (_, v) in &points[i].label {
                    write!(line, "{v},").unwrap();
                }
                write!(line, "{seed},{}", row(&cfg, &o)).unwrap();
                rows.lock().unwrap()[j] = line;
            });
        }
    });
    let mut csv = String::new();
    if let Some(p) = points.first() {
        for (k, _) in &p.label {
            write!(csv, "{k},").unwrap();
        }
    }
    writeln!(csv, "seed,{COLS}").unwrap();
    for l in rows.into_inner().unwrap() {
        writeln!(csv, "{l}").unwrap();
    }
    std::fs::create_dir_all("results").unwrap();
    std::fs::write(format!("results/{name}.csv"), csv).unwrap();
    eprintln!("{name}: {} reactions in {:.1} s", jobs.len(), t0.elapsed().as_secs_f64());
}

const P: &[f64] = &[0.0, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2];

fn sweep(name: &str) {
    let base = Cfg::default();
    match name {
        // Cost of verification without an attacker: entanglement of newcomers, measurements, failures.
        "overhead" => run_points(
            name,
            grid(&base, &[("p", P), ("new_frac", &[0.0, 0.1, 0.3]), ("churn", &[0.0, 0.01])]),
            3,
        ),
        // Damage law: lone cheaters (1% of the gluons, trusted), cheating rate s,
        // for two reaction sizes (m = 100 and 400 nucleons per gluon).
        "law" => run_points(
            name,
            grid(
                &Cfg { lone_frac: 0.01, ..base.clone() },
                &[
                    ("n", &[1e6, 4e6]),
                    ("p", &[0.01, 0.02, 0.05, 0.1]),
                    ("lone_rate", &[0.003, 0.01, 0.03, 0.1, 0.3, 1.0]),
                ],
            ),
            4,
        ),
        // Collusion of trusted gluons (honest coordinators).
        "collude" => run_points(
            name,
            grid(
                &base,
                &[
                    ("p", &[0.02, 0.05, 0.1]),
                    ("collude_frac", &[0.01, 0.05, 0.1, 0.3]),
                    ("collude_rate", &[0.01, 0.1, 1.0]),
                ],
            ),
            3,
        ),
        // Newcomer cheaters (Sybil): everything is entangled.
        "sybil" => run_points(
            name,
            grid(
                &Cfg { cheat_new: true, ..base.clone() },
                &[("collude_frac", &[0.05, 0.2, 0.5]), ("collude_rate", &[0.1, 1.0])],
            ),
            3,
        ),
        // Captured branches: 2% of the leaf coordinators are accomplices, with their gluons.
        "branch" => run_points(
            name,
            grid(
                &Cfg { coord_collude: 0.02, collude_frac: 0.02, capture: 1.0, ..base.clone() },
                &[
                    ("collude_rate", &[0.01, 0.1, 1.0]),
                    ("audit_min", &[0.0, 3.0, 30.0, 300.0]),
                    ("r", &[0.0, 0.005, 0.02]),
                    ("esc", &[1.0, 10.0]),
                    ("demote_after", &[0.0, 1.0]),
                ],
            ),
            3,
        ),
        // Fanout: 10^5 gluons, 10^7 nucleons, depth 1 to 4, same branch attack.
        "fanout" => run_points(
            name,
            grid(
                &Cfg {
                    n: 10_000_000,
                    g: 100_000,
                    coord_collude: 0.02,
                    collude_frac: 0.02,
                    collude_rate: 0.1,
                    r: 0.005,
                    ..base.clone()
                },
                &[("fanout", &[10.0, 30.0, 100.0, 300.0, 1000.0]), ("audit_min", &[3.0, 30.0])],
            ),
            2,
        ),
        // Hardware failures (private mode): 1% of flaky gluons.
        "flaky" => run_points(
            name,
            grid(
                &Cfg { flaky_frac: 0.01, ..base.clone() },
                &[("p", &[0.0, 0.01, 0.02, 0.05, 0.1]), ("flaky_err", &[1e-4, 1e-3, 1e-2])],
            ),
            3,
        ),
        // Trust threshold R: cost of entangling newcomers as a function of turnover.
        "rep" => run_points(
            name,
            grid(
                &Cfg { n: 4_000_000, new_frac: 0.5, ..base.clone() },
                &[("rep_trusted", &[10.0, 30.0, 100.0, 300.0]), ("churn", &[0.0, 0.003])],
            ),
            2,
        ),
        // Rules: recomputation on ban (§ 5.2) and arbitration quorum (§ 5.1).
        "rules" => run_points(
            name,
            grid(
                &Cfg { p: 0.02, ..base.clone() },
                &[
                    ("recompute_on_ban", &[1.0, 0.0]),
                    ("quorum", &[2.0, 3.0]),
                    ("collude_frac", &[0.01, 0.1, 0.3]),
                    ("collude_rate", &[0.1, 1.0]),
                ],
            ),
            3,
        ),
        // Scaling up: 10^7 nucleons, 10^5 gluons.
        "scale" => run_points(
            name,
            grid(
                &Cfg { n: 10_000_000, g: 100_000, lone_frac: 0.01, lone_rate: 0.01, ..base.clone() },
                &[("p", &[0.02])],
            ),
            1,
        ),
        "attrition" => attrition(),
        "all" => {
            for s in ["overhead", "law", "collude", "sybil", "branch", "fanout", "flaky", "rep", "rules", "attrition", "scale"] {
                sweep(s);
            }
        }
        _ => panic!("unknown sweep: {name}"),
    }
}

/// Attrition of an attacker over many reactions (Sybil + reputation, § 5.3):
/// capacity of C nucleons per reaction; a trusted identity costs R honest nucleons
/// (entangled, so no cheating possible); a trusted identity cheats on its m
/// nucleons of the reaction (s = 1); caught (proba 1-(1-p)^m) = banned, and its
/// results of the reaction recomputed (zero damage); otherwise m wrong results accepted.
/// The rest of the capacity builds new identities. Monte Carlo, 2000 reactions.
fn attrition() {
    let c = 10_000u64;
    let mut csv = String::from("R,p,m,damage_frac,bound\n");
    let mut rng = rng::Rng::new(42);
    for &r in &[30u64, 100, 300, 1000] {
        for &p in &[0.01f64, 0.02, 0.05, 0.1] {
            for &m in &[1u64, 3, 10, 30, 100, 300] {
                let (mut pool, mut building, mut damage) = (0u64, 0u64, 0u64);
                let reactions = 2000;
                for t in 0..reactions {
                    // m nucleons per identity, at most C in total.
                    let active = pool.min(c / m);
                    let mut lost = 0;
                    for _ in 0..active {
                        let mut caught = false;
                        for _ in 0..m {
                            if rng.chance(p) {
                                caught = true;
                                break;
                            }
                        }
                        if caught {
                            lost += 1;
                        } else if t >= reactions / 2 {
                            damage += m;
                        }
                    }
                    pool -= lost;
                    building += c - active * m;
                    pool += building / r;
                    building %= r;
                }
                let frac = damage as f64 / (c as f64 * (reactions / 2) as f64);
                let bound = 1.0 / (1.0 + r as f64 * p);
                writeln!(csv, "{r},{p},{m},{frac:.5},{bound:.5}").unwrap();
            }
        }
    }
    std::fs::create_dir_all("results").unwrap();
    std::fs::write("results/attrition.csv", csv).unwrap();
    eprintln!("attrition: ok");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => {
            let mut cfg = Cfg::default();
            for a in &args[1..] {
                let (k, v) = a.split_once('=').expect("k=v");
                set(&mut cfg, k, v);
            }
            let t0 = std::time::Instant::now();
            let o = Sim::new(cfg.clone()).run();
            println!("seed,{COLS}");
            println!("{},{}", cfg.seed, row(&cfg, &o));
            eprintln!("{:.2} s", t0.elapsed().as_secs_f64());
        }
        Some("sweep") => sweep(args.get(1).map_or("all", String::as_str)),
        _ => eprintln!("usage: spike-sim run k=v ... | spike-sim sweep <name|all>"),
    }
}
