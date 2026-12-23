//! End to end, verification by the source (design § 5.1, § 5.2) with injected
//! cheating gluons (feature `cheater`): a newcomer cheater is entangled and
//! banned, a cheater that has become trusted is measured and banned, the banned
//! one is refused in the next reaction (reputation kept in a file), and the result
//! stays exact.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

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
    let mut c = Command::new(NUCLEAR).args(args).stdout(Stdio::piped()).spawn().unwrap();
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

/// Lines up to the one that starts with `prefix` (included).
fn until(rx: &mpsc::Receiver<String>, prefix: &str) -> Vec<String> {
    let mut v = Vec::new();
    loop {
        let l = rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| panic!("no line {prefix}: {v:?}"));
        let end = l.starts_with(prefix);
        v.push(l);
        if end {
            return v;
        }
    }
}

fn field<'a>(l: &'a str, k: &str) -> &'a str {
    l.split(' ').find_map(|x| x.strip_prefix(k).and_then(|x| x.strip_prefix('='))).unwrap()
}

fn number(l: &str, k: &str) -> u64 {
    field(l, k).parse().unwrap()
}

/// Directory specific to the test (keys, reputation), erased at the end.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("nuclear-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }

    fn f(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A reaction: the source and its gluons `(key, cheat in ppm)`; returns all the
/// lines of the source up to END.
fn reaction(d: &TempDir, port: &str, p_ppm: &str, gluons: &[(&str, u32)]) -> Vec<String> {
    let rep = d.f("reputation");
    let (mut source, src) = launch(&[
        "source",
        "--module",
        MODULE,
        "--a",
        "0",
        "--b",
        "3000",
        "--slice",
        // 60 nucleons: each honest gluon passes the threshold in the first reaction, even
        // if it arrived late (otherwise the second one still sees copies).
        "50",
        "--threshold",
        "3",
        "--p-ppm",
        p_ppm,
        "--reputation",
        &rep,
        "--announce",
        "127.0.0.1",
        "--photon-port",
        port,
    ]);
    let mut lines = until(&src, "SOURCE ");
    let sid = lines[0].split(' ').nth(1).unwrap().to_string();
    let _gluons: Vec<_> = gluons
        .iter()
        .map(|(key, cheat)| {
            let (key, cheat) = (d.f(key), cheat.to_string());
            #[rustfmt::skip]
            let a = ["gluon", "--follow", &sid, "--channels", "2", "--key", &key, "--cheat", &cheat, "--photon-port", port];
            launch(&a)
        })
        .collect();
    lines.extend(until(&src, "END "));
    assert!(source.0.wait().unwrap().success());
    lines
}

fn peer(d: &TempDir, key: &str) -> String {
    // The key is created by the first launch; the PeerId is the public key.
    let seed: [u8; 32] = std::fs::read(d.f(key)).unwrap().try_into().unwrap();
    nuclear_net::Identity::from_seed(seed).peer_id().hex()
}

#[test]
fn cheaters_new_then_trusted_banned_exact_result() {
    let d = TempDir::new("verif");
    let port = (40_000 + std::process::id() % 5_000).to_string();

    // 1. Nobody is trusted: the source copies everything, then the honest ones copy. The
    // newcomer cheater falsifies everything: its first copy gets it banned. "spy" is
    // honest here, to become trusted.
    let l = reaction(&d, &port, "20000", &[("h1", 0), ("h2", 0), ("spy", 0), ("t", 1_000_000)]);
    let end = l.last().unwrap();
    eprintln!("1: {}", &end[..end.find(" hash=").unwrap()]);
    assert!(field(end, "result").starts_with(PI_HEX), "{end}");
    assert_eq!(number(end, "nucleons"), 60);
    assert!(number(end, "copies") >= 9, "three honest gluons entangled up to threshold 3: {end}");
    assert!(number(end, "source") >= 1, "at the start, none trusted: the source copies: {end}");
    let t = peer(&d, "t");
    assert!(l.iter().any(|x| x.starts_with(&format!("BANNED {t}"))), "newcomer cheater banned: {l:?}");
    assert_eq!(number(end, "banned"), 1, "no honest gluon banned: {end}");

    // 2. Reputation read back: h1, h2 and spy are trusted. The spy now cheats;
    // p = 100% so that the measurement is certain. The cheater already banned is refused
    // at its Hello.
    let l = reaction(&d, &port, "1000000", &[("h1", 0), ("h2", 0), ("spy", 1_000_000), ("t", 1_000_000)]);
    let end = l.last().unwrap();
    eprintln!("2: {}", &end[..end.find(" hash=").unwrap()]);
    assert!(field(end, "result").starts_with(PI_HEX), "{end}");
    assert_eq!(number(end, "copies"), 0, "no newcomers left: {end}");
    assert!(number(end, "measurements") >= 1);
    let spy = peer(&d, "spy");
    assert!(l.iter().any(|x| x.starts_with(&format!("BANNED {spy}"))), "trusted cheater banned: {l:?}");
    assert!(!l.iter().any(|x| x.starts_with(&format!("GLUON {t}"))), "the banned one is refused: {l:?}");
    assert_eq!(number(end, "banned"), 1, "only the spy is banned in this reaction: {end}");
    // An honest gluon that arrived late, or was delegated by the cascade, may be missing
    // here: we check who signed, not how many.
    let honest = [peer(&d, "h1"), peer(&d, "h2")];
    for g in field(end, "gluons").split(',') {
        let author = g.split(':').next().unwrap();
        assert!(
            author.len() == 16 && honest.iter().any(|h| h.starts_with(author)),
            "only h1 and h2 remain authors: {end}"
        );
    }
}
