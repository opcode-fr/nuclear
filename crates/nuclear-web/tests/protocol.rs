//! The protocol of the browser gluon, played in native against a minimal source
//! built on the native `Session`: same handshake, same identity binding, same
//! messages. The JavaScript (WebSocket, key, channels) is replaced by
//! tungstenite, `Identity` and `nuclear-exec`.

use std::collections::VecDeque;
use std::net::{TcpListener, TcpStream};

use nuclear_core::msg::Msg;
use nuclear_core::{
    ABI, InlineOrRef, Mode, PeerId, Photon, PhotonBody, Reaction, ReactionInfo, Role, Signable, hash, link,
};
use nuclear_exec::Runtime;
use nuclear_net::{Identity, Session, check};
use nuclear_web::{Action, Gluon};
use tungstenite::{Message, WebSocket};

const MODULE: &[u8] = include_bytes!("../../../fixtures/pi-spike1.wasm");

fn reaction(source: PeerId) -> Reaction {
    Reaction {
        source,
        module_id: hash(MODULE),
        input: Vec::new(),
        a: 0,
        b: 400,
        slice: 100,
        slice_max: 100,
        fuel_max: 1_000_000_000_000,
        mem_max: 64,
        nonce: 0,
    }
}

fn photon(id: &Identity, addr: &str, r: &Reaction) -> Photon {
    id.sign(PhotonBody {
        abi: ABI,
        emitter: id.peer_id(),
        role: Role::Source,
        mode: Mode::Public,
        addrs: vec![addr.to_string()],
        reactions: vec![ReactionInfo { id: r.id(), module_id: r.module_id, need: 4, room: 100 }],
        seq: 1,
        cert: None,
    })
}

/// Minimal source: gives the nucleons of the reaction, verifies each pion
/// (signature and verdict recomputed in native), then `End`. Returns the pions.
fn source(l: TcpListener, id: Identity, r: Reaction) -> Vec<nuclear_core::Pion> {
    let mut s = Session::accept(l.accept().unwrap().0, &id).unwrap();
    let gluon = s.peer();
    let Msg::Hello { abi: ABI, reaction_id, channels } = s.receive().unwrap() else { panic!("Hello expected") };
    assert_eq!(reaction_id, r.id());
    assert_eq!(channels, 2);
    s.send(&Msg::Welcome { module: MODULE.to_vec() }).unwrap();
    let runtime = Runtime::new().unwrap();
    let module = runtime.load(&r.module_id, MODULE).unwrap();
    let mut free: VecDeque<_> = r.fission().into();
    let mut receipts = Vec::new();
    let mut lease = 0;
    loop {
        let Msg::Return { pions, wants, wait } = s.receive().unwrap() else { panic!("Return expected") };
        assert!(wants <= 2 * channels);
        for p in pions {
            assert_eq!(p.body.gluon, gluon);
            assert!(check(&p), "badly signed pion");
            let n = r.fission().into_iter().find(|n| n.id() == p.body.nucleon_id).expect("known nucleon");
            let local = runtime.execute(&module, &n).unwrap();
            assert_eq!(p.body.verdict(), local.verdict(), "same pion as in native");
            receipts.push(p);
        }
        if receipts.len() == 4 {
            s.send(&Msg::End).unwrap();
            s.close();
            return receipts;
        }
        let n = (wants as usize).min(free.len());
        assert!(n > 0 || !wait, "the gluon waits and the source has nothing left: deadlock");
        lease += 1;
        let f = nuclear_core::Beam { lease_id: lease, deadline_ms: 60_000, nucleons: free.drain(..n).collect() };
        s.send(&Msg::Beam(f)).unwrap();
    }
}

/// Runs the gluon: the role of the JavaScript of `web/gluon.js`.
fn play(mut g: Gluon, id: &Identity) -> u64 {
    let host = g.url().strip_prefix("ws://").unwrap().to_string();
    let (mut ws, _) = tungstenite::client(g.url(), TcpStream::connect(host).unwrap()).unwrap();
    let runtime = Runtime::new().unwrap();
    let mut module = None;
    let mut calculations = VecDeque::new();
    g.opened().unwrap();
    loop {
        while let Some(a) = g.action() {
            match a {
                Action::Send(t) => ws.send(Message::binary(t)).unwrap(),
                Action::Sign(o) => g.signed(id.sign_bytes(&o)).unwrap(),
                Action::Module(m) => module = Some(runtime.load(&hash(&m), &m).unwrap()),
                Action::Execute { tag, nucleon } => calculations.push_back((tag, nucleon)),
                Action::End { pions } => return pions,
            }
        }
        // A channel finishes (only one at a time: the Returns then carry 1 or 2 pions).
        if let Some((e, n)) = calculations.pop_front() {
            let r = runtime.execute(module.as_ref().unwrap(), &n).unwrap();
            g.done(e, r.outcome, r.output, r.fuel_used).unwrap();
            continue;
        }
        g.frame(&read(&mut ws)).unwrap();
    }
}

fn read(ws: &mut WebSocket<TcpStream>) -> Vec<u8> {
    loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            return b.to_vec();
        }
    }
}

fn listener() -> (TcpListener, String) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("ws://{}", l.local_addr().unwrap());
    (l, addr)
}

#[test]
fn gluon_against_native_source() {
    let (l, addr) = listener();
    let src = Identity::generate().unwrap();
    let r = reaction(src.peer_id());
    let link = link(&photon(&src, &addr, &r));
    let t = std::thread::spawn(move || source(l, src, r));

    let me = Identity::generate().unwrap();
    let g = Gluon::new(&link, me.peer_id(), 2).unwrap();
    assert_eq!(play(g, &me), 4);
    let pions = t.join().unwrap();
    assert!(pions.iter().all(|p| p.body.gluon == me.peer_id()));
    // First slice: the first hexadecimal digits of π (BBP, spike 1).
    let first = reaction(PeerId([0; 32])).fission()[0].id();
    let p = pions.iter().find(|p| p.body.nucleon_id == first).unwrap();
    let InlineOrRef::Inline(output) = &p.body.result else { panic!("inline result expected") };
    assert!(nuclear_core::hex(output).starts_with("243f6a8885a308d3"), "{}", nuclear_core::hex(output));
}

#[test]
fn badly_signed_link_rejected() {
    let src = Identity::generate().unwrap();
    let r = reaction(src.peer_id());
    let mut p = photon(&src, "ws://127.0.0.1:1", &r);
    p.body.seq = 2;
    assert!(Gluon::new(&link(&p), PeerId([1; 32]), 2).is_err());
    assert!(Gluon::new("nuclear:zz", PeerId([1; 32]), 2).is_err());
    // Without an open reaction, there is nothing to serve.
    let mut q = p.body.clone();
    q.seq = 3;
    q.reactions[0].need = 0;
    assert!(Gluon::new(&link(&src.sign(q)), PeerId([1; 32]), 2).is_err());
}

#[test]
fn peer_that_is_not_the_source_rejected() {
    // The photon announces a source, but another key answers at the address.
    let (l, addr) = listener();
    let announced = Identity::generate().unwrap();
    let impostor = Identity::generate().unwrap();
    let link = link(&photon(&announced, &addr, &reaction(announced.peer_id())));
    let t = std::thread::spawn(move || Session::accept(l.accept().unwrap().0, &impostor).map(|_| ()));

    let me = Identity::generate().unwrap();
    let mut g = Gluon::new(&link, me.peer_id(), 1).unwrap();
    let host = g.url().strip_prefix("ws://").unwrap().to_string();
    let (mut ws, _) = tungstenite::client(g.url(), TcpStream::connect(host).unwrap()).unwrap();
    g.opened().unwrap();
    let error = loop {
        while let Some(a) = g.action() {
            match a {
                Action::Send(t) => ws.send(Message::binary(t)).unwrap(),
                Action::Sign(o) => g.signed(me.sign_bytes(&o)).unwrap(),
                a => panic!("unexpected action {a:?}"),
            }
        }
        if let Err(e) = g.frame(&read(&mut ws)) {
            break e;
        }
    };
    assert!(error.to_string().contains("not the source"), "{error}");
    // Broken: nothing is accepted any more.
    assert!(g.frame(&[0]).is_err());
    assert!(g.action().is_none());
    drop(ws);
    let _ = t.join();
}

#[test]
fn pion_signed_as_in_native() {
    // The bytes that the JavaScript has signed for a pion are those of the native side.
    let id = Identity::generate().unwrap();
    let body = nuclear_core::PionBody {
        nucleon_id: [1; 32],
        result_hash: hash(&[2]),
        result: InlineOrRef::Inline(vec![2]),
        fuel_used: 3,
        outcome: nuclear_core::Outcome::Ok,
        gluon: id.peer_id(),
    };
    let sig = id.sign_bytes(&body.signed_bytes());
    assert_eq!(id.sign(body).sig.0, sig);
}
