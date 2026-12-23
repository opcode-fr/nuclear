//! Cascade on one machine (design § 3.3 bis, § 4.1): a source, three coordinators
//! and thirty native gluons, in separate processes, found by multicast. The source
//! delegates ranges; the coordinators serve them to their gluons, fuse and return
//! a fusion pion with the Merkle root of their range. One coordinator is killed
//! along the way: its range goes back to the source, its orphan gluons return
//! their pions there, and the result is that of the star, with no nucleon lost.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const NUCLEAR: &str = env!("CARGO_BIN_EXE_nuclear");
const MODULE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pi-spike1.wasm");
const PI_HEX: &str = "243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89";

/// Kills the process if the test fails before the end.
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

/// Waits for a line that starts with `prefix`; keeps all the lines read in `seen`.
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

/// Launches a source (`coordinators` delegations at most); returns its process,
/// its lines and its PeerId.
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
        "--p-ppm",
        "200000",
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

// Threshold 0: all the gluons are trusted from the start (measured with p = 20%). With
// newcomers, a coordinator lends only up to its copy capacity (§ 5.1): its gluons would
// wait, and the killed coordinator would have left almost nothing to adopt. Entanglement
// is covered by `lan.rs` and `verification.rs`.
#[test]
fn cascade_three_coordinators_one_killed() {
    // Port specific to the test: no photons crossed with another node of the machine.
    let port = (30_000 + std::process::id() % 15_000).to_string();
    let (mut src, rx, sid) = source(&port, "3", "10");
    let mut coords: Vec<_> = (0..3)
        .map(|_| {
            launch(&[
                "coordinator",
                "--follow",
                &sid,
                "--fanout",
                "20",
                "--threshold",
                "0",
                "--p-ppm",
                "200000",
                "--announce",
                "127.0.0.1",
                "--photon-port",
                &port,
            ])
        })
        .collect();
    // The coordinators first: once their delegations are open, the gluons arrive.
    let mut log = Vec::new();
    for (_, rx) in &coords {
        wait(rx, "MANDATE ", &mut log);
    }
    let gluons: Vec<_> =
        (0..30).map(|_| launch(&["gluon", "--follow", &sid, "--channels", "1", "--photon-port", &port])).collect();
    // The first coordinator serves its gluons up to a few accepted nucleons (pions that
    // its children will keep), then it is killed.
    let mut seen0 = Vec::new();
    while field(&wait(&coords[0].1, "PROGRESS ", &mut seen0), "accepted").parse::<u32>().unwrap() < 3 {}
    coords[0].0.0.kill().unwrap();
    let killed = coords.remove(0);
    drop(killed);

    let mut lines = Vec::new();
    let end = wait(&rx, "END ", &mut lines);
    eprintln!("{}", &end[..end.find("result=").unwrap() + 80]);
    assert!(src.0.wait().unwrap().success());
    let taken_back = lines.iter().filter(|l| l.starts_with("TAKEN-BACK ")).count();
    let fusions = lines.iter().filter(|l| l.starts_with("AUDIT-OK ")).count();
    eprintln!(
        "delegations={} taken_back={taken_back} fusions={fusions}",
        lines.iter().filter(|l| l.starts_with("DELEGATION ")).count()
    );
    let orphans: Vec<String> =
        gluons.iter().flat_map(|(_, rx)| rx.try_iter()).filter(|l| l.starts_with("ORPHAN ")).collect();
    eprintln!("orphans: {orphans:?}");
    drop(gluons);
    drop(coords);

    // 1200 hexadecimal digits (600 bytes) then 16 bytes of digests.
    let res = field(&end, "result");
    assert_eq!(res.len(), 2 * (600 + 16));
    assert!(res.starts_with(PI_HEX), "{}", &res[..64]);
    assert_eq!(field(&end, "nucleons"), "120", "no nucleon lost: {end}");
    assert_eq!(field(&end, "decoherences"), "0");
    assert!(taken_back >= 1, "the killed coordinator's range went back to the source: {lines:#?}");
    assert!(fusions >= 1, "at least one fusion pion audited and accepted: {lines:#?}");

    // Same reaction as a star: same result, byte for byte.
    let (mut src, rx, sid) = source(&port, "0", "100");
    let gluons: Vec<_> =
        (0..4).map(|_| launch(&["gluon", "--follow", &sid, "--channels", "2", "--photon-port", &port])).collect();
    let star = wait(&rx, "END ", &mut Vec::new());
    assert!(src.0.wait().unwrap().success());
    drop(gluons);
    assert_eq!(field(&star, "result"), res, "cascade and star give the same result");
}
