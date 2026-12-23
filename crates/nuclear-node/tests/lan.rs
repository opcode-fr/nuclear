//! End to end on one machine: a source and two native gluons find each other by
//! multicast, compute π with the spike 1 module, and the source fuses signed and
//! verified pions.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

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

fn wait(rx: &mpsc::Receiver<String>, prefix: &str) -> String {
    loop {
        let l = rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| panic!("no line {prefix}"));
        if l.starts_with(prefix) {
            return l;
        }
    }
}

fn field<'a>(l: &'a str, k: &str) -> &'a str {
    l.split(' ').find_map(|x| x.strip_prefix(k).and_then(|x| x.strip_prefix('='))).unwrap()
}

#[test]
fn source_and_two_gluons() {
    // Port specific to the test: no photons crossed with another node of the machine.
    let port = (45_000 + std::process::id() % 15_000).to_string();
    let (mut source, src) = launch(&[
        "source",
        "--module",
        MODULE,
        "--a",
        "0",
        "--b",
        "2000",
        "--slice",
        "100",
        "--threshold",
        "2",
        "--p-ppm",
        "200000",
        "--announce",
        "127.0.0.1",
        "--photon-port",
        &port,
    ]);
    let sid = wait(&src, "SOURCE ").split(' ').nth(1).unwrap().to_string();
    let gluons: Vec<_> = (0..2)
        .map(|_| launch(&["gluon", "--follow", &sid, "--channels", "2", "--once", "--photon-port", &port]))
        .collect();

    let end = wait(&src, "END ");
    eprintln!("{}", &end[..end.find("result=").unwrap() + 80]);
    assert!(source.0.wait().unwrap().success());
    for (mut g, rx) in gluons {
        wait(&rx, "END ");
        assert!(g.0.wait().unwrap().success());
    }

    // 2000 hexadecimal digits (1000 bytes) then 16 bytes of digests.
    let res = field(&end, "result");
    assert_eq!(res.len(), 2 * (1000 + 16));
    assert!(res.starts_with(PI_HEX), "{}", &res[..64]);
    assert_eq!(field(&end, "nucleons"), "20");
    assert_eq!(field(&end, "decoherences"), "0");
    // Threshold 2: each gluon, a newcomer, is entangled at least twice.
    assert!(field(&end, "copies").parse::<u32>().unwrap() >= 4, "{end}");
    let parts: Vec<&str> = field(&end, "gluons").split(',').collect();
    assert_eq!(parts.len(), 2, "both gluons contributed: {end}");
}
