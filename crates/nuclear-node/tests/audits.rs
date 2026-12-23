//! Audits of the coordinators and promotion (design § 5.6, § 4.1), in separate
//! processes on one machine, found by multicast (feature `cheater`):
//!
//! - a **lying** coordinator falsifies its fusion: the source audits it, the
//!   Merkle proof contradicts it, it is banned and its range taken back;
//! - an **accomplice branch** (a coordinator that verifies nothing, gluons that
//!   all falsify in the same way): the leaves recomputed outside the branch are
//!   wrong, the gluons are banned, the coordinator goes into escalation and redoes
//!   its range; nothing false reaches the result;
//! - **promotion**: a source with a fanout of 2 promotes candidate gluons, which
//!   promote others (three levels); the audits go down to the leaves of the third
//!   level, then everything folds back.
//!
//! In all three cases the result is that of the star: exact π.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const NUCLEAR: &str = env!("CARGO_BIN_EXE_nuclear");
const MODULE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pi-spike1.wasm");
const PI_HEX: &str = "243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89";

struct Proc(Child);

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(args: &[&str]) -> (Proc, mpsc::Receiver<String>) {
    let mut c = Command::new(NUCLEAR).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let output = c.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(output).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    (Proc(c), rx)
}

fn wait(rx: &mpsc::Receiver<String>, prefix: &str, seen: &mut Vec<String>) -> String {
    let limit = Instant::now() + Duration::from_secs(300);
    loop {
        let rest = limit.saturating_duration_since(Instant::now());
        let l = rx.recv_timeout(rest).unwrap_or_else(|_| panic!("no line {prefix}; read: {seen:#?}"));
        seen.push(l.clone());
        if l.starts_with(prefix) {
            return l;
        }
    }
}

fn field<'a>(l: &'a str, k: &str) -> &'a str {
    l.split(' ').find_map(|x| x.strip_prefix(k).and_then(|x| x.strip_prefix('='))).unwrap()
}

fn port() -> String {
    // Port specific to the test (and to the process): no crossed photons.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    (20_000 + (std::process::id() * 7 + k * 1_009) % 25_000).to_string()
}

/// A source of 120 nucleons of π, verification of the design (audit 30, ×10,
/// ground truth 0.5%); threshold 0: all the gluons are trusted from the start.
fn source(port: &str, coordinators: &str, fanout: &str) -> (Proc, mpsc::Receiver<String>, String) {
    let (p, rx) = launch(&[
        "source",
        "--module",
        MODULE,
        "--a",
        "0",
        "--b",
        "1200",
        "--slice",
        "10",
        "--threshold",
        "0",
        "--coordinators",
        coordinators,
        "--coord-threshold",
        "0",
        "--fanout",
        fanout,
        "--delegation-lease-ms",
        "3000",
        "--announce",
        "127.0.0.1",
        "--photon-port",
        port,
    ]);
    let sid = wait(&rx, "SOURCE ", &mut Vec::new()).split(' ').nth(1).unwrap().to_string();
    (p, rx, sid)
}

fn coordinator(sid: &str, port: &str, extra: &[&str]) -> (Proc, mpsc::Receiver<String>, String) {
    let mut args =
        vec!["coordinator", "--follow", sid, "--announce", "127.0.0.1", "--photon-port", port, "--threshold", "0"];
    args.extend_from_slice(extra);
    let (p, rx) = launch(&args);
    let cid = wait(&rx, "COORDINATOR ", &mut Vec::new()).split(' ').nth(1).unwrap().to_string();
    (p, rx, cid)
}

fn gluon(sid: &str, port: &str, extra: &[&str]) -> (Proc, mpsc::Receiver<String>) {
    let mut args = vec!["gluon", "--follow", sid, "--channels", "1", "--photon-port", port];
    args.extend_from_slice(extra);
    launch(&args)
}

fn check_pi(end: &str) {
    let res = field(end, "result");
    assert_eq!(res.len(), 2 * (600 + 16));
    assert!(res.starts_with(PI_HEX), "{}", &res[..64]);
    assert_eq!(field(end, "nucleons"), "120", "no nucleon lost: {end}");
}

fn count(lines: &[String], prefix: &str) -> usize {
    lines.iter().filter(|l| l.starts_with(prefix)).count()
}

#[test]
fn lying_coordinator_proven_and_banned() {
    let port = port();
    let (mut src, rx, sid) = source(&port, "1", "10");
    let (_c, crx, cid) = coordinator(&sid, &port, &["--lie"]);
    let mut log_c = Vec::new();
    wait(&crx, "MANDATE ", &mut log_c);
    let _branch: Vec<_> = (0..2).map(|_| gluon(&sid, &port, &["--via", &cid])).collect();
    let _directs: Vec<_> = (0..2).map(|_| gluon(&sid, &port, &[])).collect();
    let mut lines = Vec::new();
    let end = wait(&rx, "END ", &mut lines);
    assert!(src.0.wait().unwrap().success());
    eprintln!("{}", &end[..end.find("result=").unwrap() + 80]);
    check_pi(&end);
    let fraud = lines.iter().find(|l| l.starts_with("FRAUD ")).unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(fraud.starts_with(&format!("FRAUD {cid}")), "{fraud}");
    assert!(lines.iter().any(|l| l.starts_with(&format!("WRONG-PROOF {cid}"))), "fraud proven by a proof");
    assert!(lines.iter().any(|l| l.starts_with(&format!("BANNED {cid}"))));
    assert_eq!(count(&lines, "AUDIT-OK "), 0, "the false fusion is never accepted");
}

#[test]
fn accomplice_branch_detected_without_false_positive() {
    let port = port();
    let (mut src, rx, sid) = source(&port, "1", "10");
    // Accomplice coordinator: it verifies nothing (everyone trusted, no measurement).
    let (_c, crx, cid) = coordinator(&sid, &port, &["--p-ppm", "0"]);
    wait(&crx, "MANDATE ", &mut Vec::new());
    let accomplices: Vec<_> = (0..3).map(|_| gluon(&sid, &port, &["--via", &cid, "--cheat", "1000000"])).collect();
    // One honest gluon in the branch (it remains when the accomplices are banned), two
    // outside the branch for the recomputations of the source.
    let _honest = gluon(&sid, &port, &["--via", &cid]);
    let _directs: Vec<_> = (0..2).map(|_| gluon(&sid, &port, &[])).collect();
    let mut lines = Vec::new();
    let end = wait(&rx, "END ", &mut lines);
    assert!(src.0.wait().unwrap().success());
    eprintln!("{}", &end[..end.find("result=").unwrap() + 80]);
    check_pi(&end);
    let false_ones: Vec<&String> = lines.iter().filter(|l| l.starts_with("WRONG-LEAF ")).collect();
    eprintln!("{false_ones:#?}");
    assert!(!false_ones.is_empty() && false_ones.iter().all(|l| l.contains(&cid) && l.contains("escalation=true")));
    let ids: Vec<String> = accomplices
        .iter()
        .map(|(_, rx)| wait(rx, "GLUON ", &mut Vec::new()).split(' ').nth(1).unwrap().to_string())
        .collect();
    for g in &ids {
        assert!(lines.iter().any(|l| l.starts_with(&format!("BANNED {g}"))), "accomplice {g} banned: {lines:#?}");
    }
    assert!(
        !lines.iter().any(|l| l.starts_with(&format!("BANNED {cid}"))),
        "without removing the coordinator from office"
    );
    assert_eq!(count(&lines, "AUDIT-OK "), 1, "{lines:#?}");
}

#[test]
fn promotion_over_three_levels_then_fold_back() {
    let port = port();
    let (mut src, rx, sid) = source(&port, "2", "2");
    // Candidate gluons, which promote in turn (one sub-coordinator, fanout 2).
    let gluons: Vec<_> = (0..12)
        .map(|_| {
            gluon(
                &sid,
                &port,
                &[
                    "--coordinate",
                    "--announce",
                    "127.0.0.1",
                    "--coordinators",
                    "1",
                    "--coord-threshold",
                    "0",
                    "--fanout",
                    "2",
                    "--threshold",
                    "0",
                ],
            )
        })
        .collect();
    let mut lines = Vec::new();
    let end = wait(&rx, "END ", &mut lines);
    assert!(src.0.wait().unwrap().success());
    eprintln!("{}", &end[..end.find("result=").unwrap() + 80]);
    check_pi(&end);
    std::thread::sleep(Duration::from_millis(500));
    drop(src);
    let outputs: Vec<String> = gluons.iter().flat_map(|(_, rx)| rx.try_iter()).collect();
    let promoted = count(&lines, "PROMOTION ");
    let levels: Vec<usize> =
        outputs.iter().filter(|l| l.starts_with("MANDATE ")).map(|l| field(l, "levels").parse().unwrap()).collect();
    eprintln!(
        "promotions by the source={promoted} mandates={levels:?} audits-ok={} proofs={} folds={}",
        count(&lines, "AUDIT-OK "),
        count(&outputs, "PROOFS "),
        count(&outputs, "FOLD-BACK ")
    );
    assert!(promoted >= 1, "{lines:#?}");
    assert!(levels.contains(&2), "a third level: {outputs:#?}");
    assert!(count(&lines, "AUDIT-OK ") >= 1);
    assert!(count(&outputs, "PROMOTION ") >= 1, "a promoted coordinator promotes in turn");
    assert_eq!(count(&lines, "FRAUD ") + count(&lines, "WRONG-LEAF "), 0);
}
