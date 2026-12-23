//! Relay role (design § 6.4), behind the `relay` feature: absent from the ordinary
//! gluon binary.
//!
//! - Each node opens a Noise session with the relay. A **control** connection
//!   (`Hello`) makes the node reachable by its `PeerId`, and is used to publish
//!   and follow photons (bounded table: one photon per connected node, removed
//!   when it disconnects).
//! - A **circuit** (`Circuit { to }`): the relay notifies `to` on its control
//!   connection, `to` opens an `Accept` connection, then the relay copies the
//!   binary frames from one end to the other. The two nodes do their Noise
//!   handshake inside: the relay reads and forges nothing, it can only delay or
//!   cut.
//! - Limits: connections in total and per IP, circuits per `PeerId` (outgoing and
//!   incoming), duration and volume per circuit, peers followed per connection.
//! - No ping, no timer: when idle, the relay sleeps on its sockets. Behind a TLS
//!   proxy (Caddy, `wss://`), the client's IP comes from `X-Forwarded-For`,
//!   believed only if the TCP peer is a declared proxy.
//!
//! One thread per connection (two per circuit), with a reduced stack: the design
//! (§ 6.1) asks to measure before adding an event loop.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nuclear_core::msg::Relay as M;
use nuclear_core::{ABI, Hash32, PHOTON_MAX, PeerId, Photon, Role, encode};
use nuclear_net::{HANDSHAKE_TIMEOUT, Identity, Raw, Session, Writer, check};

use crate::{Args, Error};

/// Stack of a connection thread: no recursion and no large buffer on the stack.
const STACK: usize = 256 * 1024;

#[derive(Clone, Copy, Debug)]
struct Limits {
    connections: usize,
    per_ip: usize,
    circuits_to: usize,
    circuits_from: usize,
    duration: Duration,
    volume: u64,
    followed: usize,
}

struct State {
    connections: usize,
    per_ip: HashMap<IpAddr, usize>,
    /// Control connection of each reachable node: (connection number, writer).
    controls: BTreeMap<PeerId, (u64, Writer)>,
    photons: BTreeMap<PeerId, Photon>,
    /// Followed peer → connections that follow it.
    followers: BTreeMap<PeerId, Vec<(u64, Writer)>>,
    /// Followed reaction → connections that follow its coordinators (§ 6.2).
    reaction_followers: BTreeMap<Hash32, Vec<(u64, Writer)>>,
    /// Circuits announced by `Incoming`, waiting for their `Accept`.
    waiting: BTreeMap<Hash32, (PeerId, SyncSender<(Session, Guard)>)>,
    circuits_to: BTreeMap<PeerId, usize>,
    circuits_from: BTreeMap<PeerId, usize>,
    next: u64,
}

struct Relay {
    id: Identity,
    lim: Limits,
    proxies: Vec<IpAddr>,
    state: Mutex<State>,
}

/// Place of a connection (total and per IP), given back when it closes.
struct Guard {
    r: Arc<Relay>,
    ip: Option<IpAddr>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut e = self.r.state.lock().unwrap();
        e.connections -= 1;
        if let Some(ip) = self.ip
            && let Some(n) = e.per_ip.get_mut(&ip)
        {
            *n -= 1;
            if *n == 0 {
                e.per_ip.remove(&ip);
            }
        }
    }
}

fn decrement(m: &mut BTreeMap<PeerId, usize>, k: &PeerId) {
    if let Some(n) = m.get_mut(k) {
        *n -= 1;
        if *n == 0 {
            m.remove(k);
        }
    }
}

pub fn launch(a: &Args) -> Result<(), Error> {
    let id = a.identity()?;
    let lim = Limits {
        connections: a.number("max-connections", 1024)?,
        per_ip: a.number("max-per-ip", 32)?,
        circuits_to: a.number("max-circuits-to", 64)?,
        circuits_from: a.number("max-circuits-from", 16)?,
        duration: Duration::from_secs(a.number("circuit-s", 4 * 3600)?),
        volume: a.number::<u64>("circuit-mb", 1024)? << 20,
        followed: 16,
    };
    let mut proxies = vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    if let Some(p) = a.text("proxy").filter(|v| !v.is_empty()) {
        for x in p.split(',') {
            proxies.push(x.trim().parse()?);
        }
    }
    let listener = TcpListener::bind(a.text("listen").filter(|v| !v.is_empty()).unwrap_or("0.0.0.0:7341"))?;
    let r = Arc::new(Relay {
        id,
        lim,
        proxies,
        state: Mutex::new(State {
            connections: 0,
            per_ip: HashMap::new(),
            controls: BTreeMap::new(),
            photons: BTreeMap::new(),
            followers: BTreeMap::new(),
            reaction_followers: BTreeMap::new(),
            waiting: BTreeMap::new(),
            circuits_to: BTreeMap::new(),
            circuits_from: BTreeMap::new(),
            next: 0,
        }),
    });
    println!("RELAY {} listen={}", r.id.peer_id().hex(), listener.local_addr()?);
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let guard = {
            let mut e = r.state.lock().unwrap();
            if e.connections >= r.lim.connections {
                continue; // closed when leaving the scope
            }
            e.connections += 1;
            Guard { r: r.clone(), ip: None }
        };
        let r2 = r.clone();
        let launched = std::thread::Builder::new().stack_size(STACK).spawn(move || {
            if let Err(e) = connection(&r2, stream, guard)
                && !disconnection(&*e)
            {
                eprintln!("relay: {e}");
            }
        });
        if let Err(e) = launched {
            eprintln!("relay: thread: {e}");
        }
    }
    Ok(())
}

/// Normal end of a connection (peer gone, limit reached): no log.
fn disconnection(e: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(e) = e.downcast_ref::<io::Error>()
        && matches!(
            e.kind(),
            io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::NotConnected
        )
    {
        return true;
    }
    // HTTP requests that are not WebSocket: the bots of the Internet (seen on the bench).
    let m = e.to_string();
    m.contains("without closing handshake") || m.contains("429") || m.contains("WebSocket protocol error")
}

/// The client's IP: that of the TCP peer, or `X-Forwarded-For` (last value, the
/// one our proxy adds) if the TCP peer is a declared proxy.
fn ip_client(r: &Relay, tcp_peer: IpAddr, xff: Option<&str>) -> IpAddr {
    if r.proxies.contains(&tcp_peer)
        && let Some(ip) = xff.and_then(|x| x.rsplit(',').next()).and_then(|x| x.trim().parse().ok())
    {
        return ip;
    }
    tcp_peer
}

fn connection(r: &Arc<Relay>, stream: TcpStream, mut guard: Guard) -> Result<(), Error> {
    let tcp_peer = stream.peer_addr()?.ip();
    let mut ip = tcp_peer;
    let mut s = Session::accept_if(stream, &r.id, |xff| {
        ip = ip_client(r, tcp_peer, xff);
        let mut e = r.state.lock().unwrap();
        let n = e.per_ip.entry(ip).or_default();
        if *n >= r.lim.per_ip {
            return false;
        }
        *n += 1;
        guard.ip = Some(ip);
        true
    })?;
    s.tcp().set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let first: M = s.receive()?;
    s.tcp().set_read_timeout(None)?;
    match first {
        M::Hello => control(r, s, ip, guard),
        M::Circuit { to } => circuit(r, s, to, guard),
        M::Accept { token } => {
            let expected = r.state.lock().unwrap().waiting.remove(&token);
            match expected {
                // Only `to` itself can accept a circuit to it.
                Some((to, tx)) if to == s.peer() => {
                    let _ = tx.try_send((s, guard));
                }
                _ => s.send(&M::Refusal { reason: "unknown token".into() })?,
            }
            Ok(())
        }
        _ => Err("unexpected first message".into()),
    }
}

fn control(r: &Arc<Relay>, mut s: Session, ip: IpAddr, _guard: Guard) -> Result<(), Error> {
    let peer = s.peer();
    s.send(&M::Welcome { seen_ip: ip.to_string() })?;
    let (mut reader, writer) = s.split()?;
    let n = {
        let mut e = r.state.lock().unwrap();
        e.next += 1;
        let n = e.next;
        // A new control connection replaces the old one (node back after a cut).
        if let Some((_, old)) = e.controls.insert(peer, (n, writer.clone())) {
            old.cut();
        }
        n
    };
    let mut followed: Vec<PeerId> = Vec::new();
    let mut reactions: Vec<Hash32> = Vec::new();
    let r_loop = (|| -> Result<(), Error> {
        loop {
            match reader.receive::<M>()? {
                M::Publish(p) => publish(r, peer, p)?,
                M::Follow { peer: x } => {
                    if followed.len() >= r.lim.followed || followed.contains(&x) {
                        continue;
                    }
                    followed.push(x);
                    let last = {
                        let mut e = r.state.lock().unwrap();
                        e.followers.entry(x).or_default().push((n, writer.clone()));
                        e.photons.get(&x).cloned()
                    };
                    if let Some(p) = last {
                        writer.send(&M::Photon(p))?;
                    }
                }
                M::FollowReaction { reaction } => {
                    // Same cap as the followed peers: one subscription each.
                    if followed.len() + reactions.len() >= r.lim.followed || reactions.contains(&reaction) {
                        continue;
                    }
                    reactions.push(reaction);
                    let known: Vec<Photon> = {
                        let mut e = r.state.lock().unwrap();
                        e.reaction_followers.entry(reaction).or_default().push((n, writer.clone()));
                        e.photons.values().filter(|p| coordinates(p, &reaction)).cloned().collect()
                    };
                    for p in known {
                        writer.send(&M::Photon(p))?;
                    }
                }
                _ => return Err("unexpected message on a control connection".into()),
            }
        }
    })();
    let mut e = r.state.lock().unwrap();
    if e.controls.get(&peer).is_some_and(|(m, _)| *m == n) {
        e.controls.remove(&peer);
        e.photons.remove(&peer);
    }
    for x in followed {
        if let Some(v) = e.followers.get_mut(&x) {
            v.retain(|(m, _)| *m != n);
            if v.is_empty() {
                e.followers.remove(&x);
            }
        }
    }
    for x in reactions {
        if let Some(v) = e.reaction_followers.get_mut(&x) {
            v.retain(|(m, _)| *m != n);
            if v.is_empty() {
                e.reaction_followers.remove(&x);
            }
        }
    }
    r_loop
}

/// The photon is that of a coordinator of `reaction`.
fn coordinates(p: &Photon, reaction: &Hash32) -> bool {
    p.body.role == Role::Coordinator && p.body.reactions.iter().any(|r| r.id == *reaction)
}

/// Keeps `peer`'s photon and pushes it to those that follow it (the peer, or a
/// reaction it coordinates).
fn publish(r: &Relay, peer: PeerId, p: Photon) -> Result<(), Error> {
    if p.body.emitter != peer || p.body.abi != ABI || encode(&p).len() > PHOTON_MAX || !check(&p) {
        return Err("photon refused".into());
    }
    let followers = {
        let mut e = r.state.lock().unwrap();
        if e.photons.get(&peer).is_some_and(|q| q.body.seq >= p.body.seq) {
            return Ok(());
        }
        e.photons.insert(peer, p.clone());
        let mut v = e.followers.get(&peer).cloned().unwrap_or_default();
        if p.body.role == Role::Coordinator {
            for x in p.body.reactions.iter().map(|x| x.id).collect::<BTreeSet<_>>() {
                for s in e.reaction_followers.get(&x).into_iter().flatten() {
                    // A connection that follows several of its reactions receives it once.
                    if !v.iter().any(|(m, _)| *m == s.0) {
                        v.push(s.clone());
                    }
                }
            }
        }
        v
    };
    for (_, ec) in followers {
        // A broken follower does not stop the others; its connection will remove it.
        if ec.send(&M::Photon(p.clone())).is_err() {
            ec.cut();
        }
    }
    Ok(())
}

fn circuit(r: &Arc<Relay>, mut s: Session, to: PeerId, guard: Guard) -> Result<(), Error> {
    let from = s.peer();
    let mut token = [0u8; 32];
    getrandom::fill(&mut token).map_err(|e| e.to_string())?;
    let (tx, rx) = sync_channel(1);
    let target = {
        let mut e = r.state.lock().unwrap();
        let refusal = if e.circuits_from.get(&from).copied().unwrap_or(0) >= r.lim.circuits_from {
            Some("too many circuits opened by this peer")
        } else if e.circuits_to.get(&to).copied().unwrap_or(0) >= r.lim.circuits_to {
            Some("too many circuits to this peer")
        } else if !e.controls.contains_key(&to) {
            Some("peer absent from the relay")
        } else {
            None
        };
        if let Some(reason) = refusal {
            drop(e);
            s.send(&M::Refusal { reason: reason.into() })?;
            return Ok(());
        }
        *e.circuits_from.entry(from).or_default() += 1;
        *e.circuits_to.entry(to).or_default() += 1;
        e.waiting.insert(token, (to, tx));
        e.controls[&to].1.clone()
    };
    let give_back = || {
        let mut e = r.state.lock().unwrap();
        e.waiting.remove(&token);
        decrement(&mut e.circuits_from, &from);
        decrement(&mut e.circuits_to, &to);
    };
    if target.send(&M::Incoming { token, from }).is_err() {
        give_back();
        target.cut();
        s.send(&M::Refusal { reason: "peer unreachable".into() })?;
        return Ok(());
    }
    let Ok((mut other, other_guard)) = rx.recv_timeout(HANDSHAKE_TIMEOUT) else {
        give_back();
        s.send(&M::Refusal { reason: "the peer did not answer".into() })?;
        return Ok(());
    };
    let r_open = s.send(&M::Open).and_then(|_| other.send(&M::Open));
    let r_splice = r_open.map_err(Error::from).and_then(|_| splice(s, other, r.lim));
    give_back();
    drop((guard, other_guard));
    r_splice
}

/// Copies the binary frames from one end to the other until one side closes, or
/// the allowed duration or volume runs out.
fn splice(a: Session, b: Session, lim: Limits) -> Result<(), Error> {
    let (a_rd, a_wr) = a.into_raw()?;
    let (b_rd, b_wr) = b.into_raw()?;
    let end = Instant::now() + lim.duration;
    let volume = Arc::new(AtomicU64::new(0));
    let v2 = volume.clone();
    let back = std::thread::Builder::new().stack_size(STACK).spawn(move || copy(b_rd, a_wr, end, &v2, lim.volume))?;
    copy(a_rd, b_wr, end, &volume, lim.volume);
    let _ = back.join();
    Ok(())
}

fn copy(mut read: Raw, mut ec: Raw, end: Instant, volume: &AtomicU64, max: u64) {
    let _ = (|| -> io::Result<()> {
        loop {
            let rest = end.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return Ok(());
            }
            read.tcp().set_read_timeout(Some(rest))?;
            let Some(t) = read.read()? else { return Ok(()) };
            if volume.fetch_add(t.len() as u64, Ordering::Relaxed) + t.len() as u64 > max {
                return Ok(());
            }
            ec.write(t)?;
        }
    })();
    // One direction finished: the whole circuit closes, the other thread leaves its read.
    let _ = read.tcp().shutdown(Shutdown::Both);
    let _ = ec.tcp().shutdown(Shutdown::Both);
}
