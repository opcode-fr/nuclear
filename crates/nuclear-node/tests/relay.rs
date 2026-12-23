//! Relay (design § 6.4), end to end on one machine: `nuclear relay` as a process,
//! native nodes that reach it.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use nuclear_core::hash;
use nuclear_core::msg::Relay;
use nuclear_core::{ABI, Mode, PeerId, PhotonBody, ReactionInfo, Role};
use nuclear_exec::Runtime;
use nuclear_net::relay::{Control, Ping};
use nuclear_net::{Identity, Session};
use nuclear_web::{Action, Gluon};
use tungstenite::Message;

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

/// A relay on a free port: (process, ws:// url, PeerId).
fn relay(extra: &[&str]) -> (Proc, String, PeerId) {
    let mut args = vec!["relay", "--listen", "127.0.0.1:0"];
    args.extend_from_slice(extra);
    let (p, rx) = launch(&args);
    let l = wait(&rx, "RELAY ");
    let pid = PeerId::from_hex(l.split(' ').nth(1).unwrap()).unwrap();
    (p, format!("ws://{}", field(&l, "listen")), pid)
}

#[test]
fn source_and_gluons_through_the_relay_only() {
    let (_r, url, _) = relay(&[]);
    // Distinct photon ports: no multicast can connect source and gluons.
    let base = 45_000 + std::process::id() % 10_000;
    let (pg1, pg2) = ((base + 1).to_string(), (base + 2).to_string());
    let (mut source, src) = launch(&[
        "source",
        "--module",
        MODULE,
        "--a",
        "0",
        "--b",
        "2000",
        "--slice",
        // 40 nucleons: enough for the gluon that arrives second to contribute too.
        "50",
        "--threshold",
        "2",
        "--p-ppm",
        "200000",
        "--relay",
        &url,
        "--no-direct",
        "--photon-port",
        &base.to_string(),
    ]);
    let sid = wait(&src, "SOURCE ").split(' ').nth(1).unwrap().to_string();
    let reaction = wait(&src, "REACTION ");
    assert!(field(&reaction, "address").starts_with("relay+ws://"), "{reaction}");
    let gluons: Vec<_> = [&pg1, &pg2]
        .iter()
        .map(|p| launch(&["gluon", "--follow", &sid, "--relay", &url, "--channels", "2", "--once", "--photon-port", p]))
        .collect();

    let end = wait(&src, "END ");
    assert!(source.0.wait().unwrap().success());
    for (mut g, rx) in gluons {
        wait(&rx, "RELAY ");
        wait(&rx, "END ");
        assert!(g.0.wait().unwrap().success());
    }
    assert!(field(&end, "result").starts_with(PI_HEX), "{end}");
    assert_eq!(field(&end, "nucleons"), "40");
    assert_eq!(field(&end, "decoherences"), "0");
    assert_eq!(field(&end, "gluons").split(',').count(), 2, "both gluons contributed: {end}");
}

/// Cascade through the relay only (§ 6.2, § 6.4): the source and the coordinator
/// have no direct address, the gluons find the coordinator with "who coordinates
/// this reaction?" and reach it by circuit.
#[test]
fn cascade_through_the_relay_only() {
    let (_r, url, _) = relay(&[]);
    let base = 35_000 + std::process::id() % 10_000;
    let port = |k: u32| (base + k).to_string();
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
        "0",
        "--coordinators",
        "1",
        "--coord-threshold",
        "0",
        "--fanout",
        "2",
        "--relay",
        &url,
        "--no-direct",
        "--photon-port",
        &port(0),
    ]);
    let sid = wait(&src, "SOURCE ").split(' ').nth(1).unwrap().to_string();
    let (_c, coord) = launch(&[
        "coordinator",
        "--follow",
        &sid,
        "--threshold",
        "0",
        "--relay",
        &url,
        "--no-direct",
        "--photon-port",
        &port(1),
    ]);
    let cid = wait(&coord, "COORDINATOR ").split(' ').nth(1).unwrap().to_string();
    wait(&coord, "MANDATE ");
    // Source full (the coordinator and one gluon): the others go to the coordinator.
    let gluons: Vec<_> = (2..5)
        .map(|k| launch(&["gluon", "--follow", &sid, "--relay", &url, "--channels", "1", "--photon-port", &port(k)]))
        .collect();
    let end = wait(&src, "END ");
    assert!(source.0.wait().unwrap().success());
    assert!(field(&end, "result").starts_with(PI_HEX), "{end}");
    assert_eq!(field(&end, "nucleons"), "20");
    wait(&coord, "FUSED ");
    let by_coord = gluons
        .iter()
        .flat_map(|(_, rx)| rx.try_iter())
        .filter(|l| l.starts_with("END ") && cid.starts_with(field(l, "from")) && field(l, "pions") != "0")
        .count();
    assert!(by_coord >= 1, "at least one gluon computed for the coordinator, by circuit");
}

#[test]
fn end_to_end_circuit_and_refusals() {
    let (_r, url, rid) = relay(&[]);
    // Fixed seeds: the same identity is used on several threads.
    let (a, b) = (Identity::generate().unwrap(), Identity::from_seed([3; 32]));
    let pb = b.peer_id();

    // Peer absent: refusal by the relay.
    let e = Session::circuit(&url, rid, pb, &a).err().expect("refusal expected");
    assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused, "{e}");

    // Wrong relay PeerId: refused before any request.
    assert!(Session::circuit(&url, a.peer_id(), pb, &a).is_err());

    // b reachable: it accepts the circuit announced on its control connection.
    let mut cb = Control::connect(&url, Some(rid), &b, Ping::Auto).unwrap();
    let b2 = Identity::from_seed([7; 32]);
    assert!(!cb.nat, "same machine: no NAT, so no ping");
    let url2 = url.clone();
    let t = std::thread::spawn(move || {
        let Relay::Incoming { token, from } = cb.reader.receive().unwrap() else { panic!("Incoming expected") };
        // Anyone other than b cannot accept in its place, even with the token.
        assert!(Session::accept_circuit(&url2, rid, token, &b2).is_err());
        (Session::accept_circuit(&url2, rid, token, &Identity::from_seed([3; 32])), from, cb)
    });
    let ra = Session::circuit(&url, rid, pb, &a);
    let (rb, from, _cb) = t.join().unwrap();
    // The impostor consumed the token: the circuit fails, without ever reaching anyone
    // other than b.
    assert!(ra.is_err() && rb.is_err());
    assert_eq!(from, a.peer_id());

    // This time without an impostor: end-to-end session a ↔ b.
    let mut cb = Control::connect(&url, Some(rid), &b, Ping::Auto).unwrap();
    let url2 = url.clone();
    let t = std::thread::spawn(move || {
        let Relay::Incoming { token, .. } = cb.reader.receive().unwrap() else { panic!("Incoming expected") };
        let mut s = Session::accept_circuit(&url2, rid, token, &b).unwrap();
        let m: Vec<u8> = s.receive().unwrap();
        s.send(&m.iter().rev().copied().collect::<Vec<u8>>()).unwrap();
        s.peer()
    });
    let mut s = Session::circuit(&url, rid, pb, &a).unwrap();
    assert_eq!(s.peer(), pb, "end-to-end identity, not the relay's");
    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    s.send(&big).unwrap();
    let r: Vec<u8> = s.receive().unwrap();
    assert_eq!(r, big.iter().rev().copied().collect::<Vec<u8>>());
    assert_eq!(t.join().unwrap(), a.peer_id());
}

#[test]
fn photons_published_and_followed() {
    let (_r, url, rid) = relay(&[]);
    let (src, g) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let photon = |seq| {
        src.sign(PhotonBody {
            abi: ABI,
            emitter: src.peer_id(),
            role: Role::Source,
            mode: Mode::Public,
            addrs: vec!["ws://192.0.2.1:1".into()],
            reactions: vec![],
            seq,
            cert: None,
        })
    };
    let cs = Control::connect(&url, Some(rid), &src, Ping::Auto).unwrap();
    cs.writer.send(&Relay::Publish(photon(1))).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // The follower receives the last photon right away, then the next ones pushed.
    let mut cg = Control::connect(&url, Some(rid), &g, Ping::Auto).unwrap();
    cg.writer.send(&Relay::Follow { peer: src.peer_id() }).unwrap();
    assert_eq!(cg.reader.receive::<Relay>().unwrap(), Relay::Photon(photon(1)));
    cs.writer.send(&Relay::Publish(photon(1))).unwrap(); // replay: ignored
    cs.writer.send(&Relay::Publish(photon(2))).unwrap();
    assert_eq!(cg.reader.receive::<Relay>().unwrap(), Relay::Photon(photon(2)));

    // "Who coordinates this reaction?": the coordinator photons that announce it, the one
    // already known then the next ones; not that of another reaction.
    let co = Identity::generate().unwrap();
    let info = |id: u8| ReactionInfo { id: [id; 32], module_id: [0; 32], need: 1, room: 1 };
    let pc = |seq, r: u8| {
        co.sign(PhotonBody {
            abi: ABI,
            emitter: co.peer_id(),
            role: Role::Coordinator,
            mode: Mode::Public,
            addrs: vec!["ws://192.0.2.2:1".into()],
            reactions: vec![info(r)],
            seq,
            cert: None,
        })
    };
    let cc = Control::connect(&url, Some(rid), &co, Ping::Auto).unwrap();
    cc.writer.send(&Relay::Publish(pc(1, 7))).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    cg.writer.send(&Relay::FollowReaction { reaction: [7; 32] }).unwrap();
    assert_eq!(cg.reader.receive::<Relay>().unwrap(), Relay::Photon(pc(1, 7)));
    cc.writer.send(&Relay::Publish(pc(2, 8))).unwrap(); // another reaction: not for it
    cc.writer.send(&Relay::Publish(pc(3, 7))).unwrap();
    assert_eq!(cg.reader.receive::<Relay>().unwrap(), Relay::Photon(pc(3, 7)));

    // Publishing someone else's photon: the relay cuts the connection.
    let mut cx = Control::connect(&url, Some(rid), &g, Ping::Auto).unwrap();
    cx.writer.send(&Relay::Publish(photon(3))).unwrap();
    assert!(cx.reader.receive::<Relay>().is_err());
}

#[test]
fn per_ip_limit() {
    let (_r, url, rid) = relay(&["--max-per-ip", "2"]);
    let ids: Vec<_> = (0..3).map(|_| Identity::generate().unwrap()).collect();
    let c1 = Control::connect(&url, Some(rid), &ids[0], Ping::Auto).unwrap();
    let c2 = Control::connect(&url, Some(rid), &ids[1], Ping::Auto).unwrap();
    assert!(Control::connect(&url, Some(rid), &ids[2], Ping::Auto).is_err(), "3rd connection from the same IP");
    drop(c1);
    std::thread::sleep(Duration::from_millis(200));
    assert!(Control::connect(&url, Some(rid), &ids[2], Ping::Auto).is_ok(), "place given back");
    drop(c2);
}

/// The browser gluon (its protocol without I/O, played natively as `web/gluon.js`
/// would) joins a source that cannot be reached directly, through the relay
/// announced in the link.
#[test]
fn browser_gluon_through_the_relay() {
    let (_r, url, rid) = relay(&[]);
    let port = (50_000 + std::process::id() % 10_000).to_string();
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
        // One pion per slice of 100: the signature count below.
        "--slice-max",
        "100",
        "--threshold",
        "1000",
        "--relay",
        &url,
        "--no-direct",
        "--photon-port",
        &port,
    ]);
    let link = wait(&src, "LINK ").split(' ').nth(1).unwrap().to_string();

    let me = Identity::generate().unwrap();
    let mut g = Gluon::new(&link, me.peer_id(), 2).unwrap();
    assert_eq!(g.url(), url, "the browser goes through the relay");
    let host = g.url().strip_prefix("ws://").unwrap().to_string();
    let (mut ws, _) = tungstenite::client(g.url(), std::net::TcpStream::connect(host).unwrap()).unwrap();
    let runtime = Runtime::new().unwrap();
    let (mut module, mut calculations, mut signatures) = (None, std::collections::VecDeque::new(), 0);
    g.opened().unwrap();
    let pions = 'jeu: loop {
        while let Some(a) = g.action() {
            match a {
                Action::Send(t) => ws.send(Message::binary(t)).unwrap(),
                Action::Sign(o) => {
                    signatures += 1;
                    g.signed(me.sign_bytes(&o)).unwrap()
                }
                Action::Module(m) => module = Some(runtime.load(&hash(&m), &m).unwrap()),
                Action::Execute { tag, nucleon } => calculations.push_back((tag, nucleon)),
                Action::End { pions } => break 'jeu pions,
            }
        }
        if let Some((e, n)) = calculations.pop_front() {
            let r = runtime.execute(module.as_ref().unwrap(), &n).unwrap();
            g.done(e, r.outcome, r.output, r.fuel_used).unwrap();
            continue;
        }
        let t = loop {
            if let Message::Binary(b) = ws.read().unwrap() {
                break b;
            }
        };
        g.frame(&t).unwrap();
    };
    assert_eq!(pions, 20);
    assert_eq!(signatures, 2 + 20, "one proof for the relay, one for the source, then the pions");
    let end = wait(&src, "END ");
    assert!(source.0.wait().unwrap().success());
    assert!(field(&end, "result").starts_with(PI_HEX), "{end}");
    // Threshold 1000, a single gluon and so never trusted: the source recomputed (copy)
    // each pion, without decoherence.
    assert_eq!((field(&end, "copies"), field(&end, "source"), field(&end, "decoherences")), ("20", "20", "0"));
    let _ = rid;
}
