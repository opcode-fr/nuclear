//! Gluon role: listens to the photons, serves the followed source (directly or
//! through one of its coordinators), sends back signed pions.
//!
//! Cascade (§ 3.3 bis): the gluon learns its source's reactions from its photons,
//! then also accepts the photons of the coordinators that announce them; it
//! computes for a coordinator only after verifying the delegation chain up to the
//! source, and only nucleons of the delegated range. Coordinator lost along the
//! way: the gluon finishes what it has, keeps its pions and returns them first to
//! that coordinator's parent (orphan child, § 4.1), otherwise to the first node
//! that takes it in.
//!
//! When idle (no open reaction), the gluon sleeps on its multicast socket and its
//! channels on their queue: no wakeup. During a reaction, it keeps a beam of at
//! most `2c` nucleons (one in progress and one ahead per channel) and sends back
//! its pions as soon as a channel finishes (design § 4.3).
//!
//! With `--relay`, the photons of the followed source come from the relay (pushed
//! on the control connection, no polling) instead of multicast; when idle, the
//! only wakeup is the 25 s ping, and only through a NAT (§ 6.6). The gluon reaches
//! the source directly if a `ws://` address of the photon answers, otherwise by a
//! circuit on the announced relay (`relay+ws://…`).
//!
//! With `--coordinate` (native and reachable, no relay), the gluon declares itself
//! a candidate to each node; once promoted (§ 4.1), it returns what it has in
//! progress, coordinates for that node as long as it receives delegations from it,
//! then folds back and becomes a gluon again.

use std::collections::{BTreeMap, BTreeSet};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nuclear_core::msg::{Msg, Relay};
use nuclear_core::{
    ABI, Hash32, InlineOrRef, PeerId, Photon, Pion, PionBody, ReactionInfo, Role, hash, parse_relay_address,
    verify_chain,
};
use nuclear_exec::{Channels, Done, Runtime, Work};
use nuclear_net::member::{Member, concerns};
use nuclear_net::photon::{Filter, PORT, PhotonReceiver};
use nuclear_net::relay::{Control, Ping};
use nuclear_net::{Identity, Session, check};

use crate::node::{self, Node};
use crate::{Args, Error, coordinator};

/// Memory pages at most that a gluon agrees to give to a nucleon (64 MiB).
const MEM_MAX: u32 = 1024;
pub const CHANNELS_MAX: usize = 256;
/// Nodes (source and coordinators) whose last photon the gluon keeps.
const SEEN_MAX: usize = 64;
/// Reactions of the followed source that the gluon remembers.
const REACTIONS_MAX: usize = 16;
/// Pions returned to a coordinator that the gluon keeps, to return them again to
/// the parent if the coordinator goes down before its fusion (its range is taken
/// back).
const KEPT_MAX: usize = 4096;

/// How the service of a node ended.
pub enum Issue {
    /// `End` received: the number of pions sent, and the orphan's pions that could
    /// not leave (to be returned elsewhere).
    End(u64, Vec<Pion>),
    /// Refused at the welcome (full, banned…): try another node.
    Refusal,
    /// Connection lost after the welcome: the pions finished since, and the parent
    /// of the lost node (to whom to return them first).
    Orphan { pions: Vec<Pion>, parent: Option<PeerId> },
    /// Promoted to coordinator by this node (§ 4.1), after returning its pions.
    Promoted,
}

/// What a `--coordinate` gluon needs to coordinate once promoted.
struct Candidacy {
    id: Arc<Identity>,
    addrs: Vec<String>,
    target: Arc<Mutex<Option<Arc<Node>>>>,
}

pub fn launch(a: &Args) -> Result<(), Error> {
    let followed = PeerId::from_hex(a.required("follow")?).ok_or("--follow: hexadecimal PeerId expected")?;
    let by_default = std::thread::available_parallelism().map_or(1, |n| n.get());
    let c: usize = a.number("channels", by_default)?.clamp(1, CHANNELS_MAX);
    let once = a.flag("once");
    let cheat = Cheat::read(a)?;
    let id = Arc::new(a.identity()?);
    let member = a.member(&id)?;
    // The engine is loaded at startup (the "full gluon" budget of § 1.1).
    let runtime = Arc::new(Runtime::new()?);
    let channels = Channels::start(runtime.clone(), c);
    let mut photons = match a.relay()? {
        Some((url, ping)) => Photons::Relay(Box::new(RelayPhotons::new(url, ping, followed))),
        None => Photons::Multicast(PhotonReceiver::new(a.number("photon-port", PORT)?)?),
    };
    println!("GLUON {} channels={c}", id.peer_id().hex());
    let candidacy = if a.flag("coordinate") {
        if a.relay()?.is_some() {
            return Err("--coordinate: a coordinator must be reachable directly (no --relay)".into());
        }
        let listener = TcpListener::bind(a.text("listen").filter(|v| !v.is_empty()).unwrap_or("0.0.0.0:0"))?;
        let addrs = vec![coordinator::address(a, &listener, a.number("photon-port", PORT)?)?];
        let target: Arc<Mutex<Option<Arc<Node>>>> = Arc::new(Mutex::new(None));
        let c = target.clone();
        std::thread::spawn(move || node::accept(c, listener));
        Some(Candidacy { id: id.clone(), addrs, target })
    } else {
        None
    };

    let mut seen: BTreeMap<PeerId, Photon> = BTreeMap::new();
    // Nodes tried since their last photon or the last change.
    let mut tried: BTreeSet<PeerId> = BTreeSet::new();
    let mut reactions: BTreeSet<Hash32> = BTreeSet::new();
    let mut orphans: Vec<Pion> = Vec::new();
    let mut preferred: Option<PeerId> = None;
    let mut dropped: Option<PeerId> = None;
    loop {
        let p = photons.receive(&id)?;
        if !concerns(member.as_deref(), &p) {
            continue;
        }
        let e = p.body.emitter;
        if e == followed && p.body.role == Role::Source {
            for r in &p.body.reactions {
                if reactions.len() < REACTIONS_MAX && reactions.insert(r.id) {
                    // The photons of the coordinators of this reaction (§ 6.2).
                    photons.follow_reaction(r.id);
                }
            }
        } else if p.body.role != Role::Coordinator || !p.body.reactions.iter().any(|r| reactions.contains(&r.id)) {
            continue;
        }
        if seen.len() >= SEEN_MAX && !seen.contains_key(&e) {
            continue;
        }
        seen.insert(e, p);
        tried.remove(&e);
        // Tries the known nodes, a lost coordinator's parent first, then the source, then
        // the coordinators that have the most room; each one once until its next photon or
        // the end of a service (a place may have been freed elsewhere in the meantime).
        while let Some(target) = choose(&seen, &tried, &reactions, preferred, followed, cheat.via) {
            tried.insert(target);
            let p = &seen[&target];
            let Some(r) = p.body.reactions.iter().find(|r| reactions.contains(&r.id)).cloned() else { continue };
            let addrs = p.body.addrs.clone();
            // At the parent of a coordinator that went down: admitted as an orphan.
            let from = if preferred == Some(target) { dropped } else { None };
            for addr in &addrs {
                let pions = std::mem::take(&mut orphans);
                let candidate = candidacy.is_some();
                match serve(
                    addr,
                    &r,
                    followed,
                    target,
                    from,
                    pions.clone(),
                    &id,
                    member.as_deref(),
                    &runtime,
                    &channels,
                    c,
                    cheat,
                    candidate,
                ) {
                    Ok(Issue::End(n, remaining)) => {
                        println!("END reaction={} pions={n} from={}", nuclear_core::hex(&r.id), &target.hex()[..16]);
                        orphans = remaining;
                        if once && target == followed {
                            return Ok(());
                        }
                        // This node has finished: its photon is no longer valid until the
                        // next one.
                        seen.remove(&target);
                        preferred = None;
                        tried.clear();
                    }
                    Ok(Issue::Refusal) => orphans = pions,
                    Ok(Issue::Promoted) => {
                        println!("PROMOTED by={}", &target.hex()[..16]);
                        let k = candidacy.as_ref().expect("candidate");
                        if let Err(e) = coordinator::promoted(
                            a,
                            &k.id,
                            member.clone(),
                            followed,
                            target,
                            addr,
                            r.id,
                            &runtime,
                            &k.addrs,
                            &k.target,
                        ) {
                            eprintln!("gluon: promoted: {e}");
                        }
                        seen.remove(&target);
                        preferred = None;
                        tried.clear();
                    }
                    Ok(Issue::Orphan { pions, parent }) => {
                        println!("ORPHAN from={} pions={}", &target.hex()[..16], pions.len());
                        seen.remove(&target);
                        orphans = pions;
                        preferred = parent;
                        dropped = Some(target);
                        tried.clear();
                    }
                    Err(err) => {
                        orphans = pions;
                        eprintln!("gluon: {addr}: {err}");
                        continue;
                    }
                }
                break;
            }
        }
    }
}

/// The next node to try among the photons seen: work and room.
fn choose(
    seen: &BTreeMap<PeerId, Photon>,
    tried: &BTreeSet<PeerId>,
    reactions: &BTreeSet<Hash32>,
    preferred: Option<PeerId>,
    followed: PeerId,
    via: Option<PeerId>,
) -> Option<PeerId> {
    let opened = |k: &PeerId, p: &Photon| {
        via.is_none_or(|v| v == *k)
            && !tried.contains(k)
            && p.body.reactions.iter().any(|r| reactions.contains(&r.id) && r.need > 0 && r.room > 0)
    };
    let room = |p: &Photon| p.body.reactions.iter().map(|r| r.room).max().unwrap_or(0);
    // The parent of a coordinator that went down admits its orphans even when full.
    let parent = preferred.filter(|k| via.is_none() && !tried.contains(k) && seen.contains_key(k));
    parent
        .or_else(|| Some(followed).filter(|k| seen.get(k).is_some_and(|p| opened(k, p))))
        .or_else(|| seen.iter().filter(|(k, p)| opened(k, p)).max_by_key(|(_, p)| room(p)).map(|(k, _)| *k))
}

/// Where the photons come from: the multicast of the local network, or a relay.
enum Photons {
    Multicast(PhotonReceiver),
    Relay(Box<RelayPhotons>),
}

impl Photons {
    fn receive(&mut self, id: &Identity) -> std::io::Result<Photon> {
        match self {
            Photons::Multicast(r) => r.receive(),
            Photons::Relay(r) => Ok(r.receive(id)),
        }
    }

    /// On a relay, also asks for the photons of the coordinators of the reaction
    /// (in multicast, they arrive by themselves).
    fn follow_reaction(&mut self, reaction: Hash32) {
        if let Photons::Relay(r) = self {
            r.reactions.push(reaction);
            if let Some(c) = &r.control
                && c.writer.send(&Relay::FollowReaction { reaction }).is_err()
            {
                c.writer.cut();
            }
        }
    }
}

/// Photons of the followed source, pushed by the relay on the control connection;
/// reconnection after a cut (doubled wait, 60 s at most).
struct RelayPhotons {
    url: String,
    ping: Ping,
    followed: PeerId,
    relay: Option<PeerId>,
    control: Option<Control>,
    filter: Filter,
    /// Followed reactions, asked for again after a reconnection.
    reactions: Vec<Hash32>,
}

impl RelayPhotons {
    fn new(url: String, ping: Ping, followed: PeerId) -> Self {
        RelayPhotons {
            url,
            ping,
            followed,
            relay: None,
            control: None,
            filter: Filter::default(),
            reactions: Vec::new(),
        }
    }

    fn receive(&mut self, id: &Identity) -> Photon {
        let mut waiting = Duration::from_secs(1);
        loop {
            if self.control.is_none() {
                match Control::connect(&self.url, self.relay, id, self.ping).and_then(|c| {
                    c.writer.send(&Relay::Follow { peer: self.followed })?;
                    for &reaction in &self.reactions {
                        c.writer.send(&Relay::FollowReaction { reaction })?;
                    }
                    Ok(c)
                }) {
                    Ok(c) => {
                        println!("RELAY {} nat={}", c.relay.hex(), c.nat);
                        self.relay = Some(c.relay);
                        self.control = Some(c);
                        waiting = Duration::from_secs(1);
                    }
                    Err(e) => {
                        eprintln!("gluon: relay {}: {e}", self.url);
                        std::thread::sleep(waiting);
                        waiting = (waiting * 2).min(Duration::from_secs(60));
                        continue;
                    }
                }
            }
            let c = self.control.as_mut().expect("connected");
            match c.reader.receive::<Relay>() {
                Ok(Relay::Photon(p)) => {
                    if let Some(p) = self.filter.filter(p) {
                        return p;
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("gluon: relay {}: {e}", self.url);
                    self.control = None;
                }
            }
        }
    }
}

/// Opens the session to the source: directly (`ws://`) or by a circuit
/// (`relay+ws://`). A native gluon does not speak TLS: `wss://` is for browsers.
pub fn reach(addr: &str, followed: PeerId, id: &Identity) -> Result<Session, Error> {
    if let Some((url, relay)) = parse_relay_address(addr) {
        if url.starts_with("wss://") {
            return Err("wss://: address for browsers".into());
        }
        return Ok(Session::circuit(url, relay, followed, id)?);
    }
    Ok(Session::connect(addr, id)?)
}

/// Serves a reaction at `node` (the source or a coordinator) until `End`; `pions`:
/// those of an orphan child, returned first.
#[allow(clippy::too_many_arguments)]
pub fn serve(
    addr: &str,
    r: &ReactionInfo,
    followed: PeerId,
    node: PeerId,
    orphan_of: Option<PeerId>,
    mut pions: Vec<Pion>,
    id: &Identity,
    member: Option<&Member>,
    runtime: &Runtime,
    channels: &Channels,
    c: usize,
    cheat: Cheat,
    candidate: bool,
) -> Result<Issue, Error> {
    let mut s = reach(addr, node, id)?;
    // The photon only says where to knock: the identity comes from the handshake.
    if s.peer() != node {
        return Err("the peer is not the announced node".into());
    }
    if let Some(m) = member {
        s.admit(m, true)?;
    }
    let nb = c as u16;
    s.send(&match orphan_of {
        Some(from) => Msg::OrphanHello { abi: ABI, reaction_id: r.id, channels: nb, from },
        None => Msg::Hello { abi: ABI, reaction_id: r.id, channels: nb },
    })?;
    let (module, range, parent) = match s.receive()? {
        Msg::Welcome { module } if node == followed => (module, (0, u64::MAX), None),
        Msg::DelegatedWelcome { chain, module } => {
            // Compute for a coordinator only if its chain goes back to the followed
            // source.
            let range = verify_chain(&chain, &followed, &r.id, &node, check).ok_or("invalid delegation chain")?;
            (module, range, chain.last().map(|d| d.body.parent))
        }
        // Node that has finished: the orphan's pions stay for another one.
        Msg::End => return Ok(Issue::End(0, pions)),
        Msg::Refusal { reason } => {
            eprintln!("gluon: refused: {reason}");
            return Ok(Issue::Refusal);
        }
        _ => return Err("unexpected reply to Hello".into()),
    };
    let module = runtime.load(&r.module_id, &module)?;
    if candidate {
        s.send(&Msg::Candidate)?;
    }
    let mut promoted = false;
    let (mut in_progress, mut sent) = (0usize, 0u64);
    let mut kept: Vec<Pion> = Vec::new();
    // The orphan's pions leave right away at the lost node's parent (it has taken the
    // range back: it admits us only afterwards); elsewhere, at the second `Return`, to
    // give the lost node's parent time to take the range back (otherwise they are refused
    // as still delegated).
    let mut pending = if orphan_of.is_some() { Vec::new() } else { std::mem::take(&mut pions) };
    let mut first = true;
    let resolution = loop {
        if !first {
            pions.append(&mut pending);
        }
        first = false;
        let wants = if promoted { 0 } else { (2 * c - in_progress) as u16 };
        let m = Msg::Return { pions: std::mem::take(&mut pions), wants, wait: in_progress == 0 };
        if let Err(e) = s.send(&m) {
            eprintln!("gluon: {e}");
            let Msg::Return { pions: p, .. } = m else { unreachable!() };
            pions = p;
            break None;
        }
        if let Msg::Return { pions: p, .. } = m {
            sent += p.len() as u64;
            if parent.is_some() {
                kept.extend(p.into_iter().take(KEPT_MAX.saturating_sub(kept.len())));
            }
        }
        let mut reply = s.receive();
        // Private mode: a revocation list may come before the reply. If it revokes this very
        // node, it is lost for us.
        while let (Ok(Msg::Revocations(l)), Some(m)) = (&reply, member) {
            m.take(l)?;
            reply = if m.is_revoked(&node) { Err(std::io::ErrorKind::PermissionDenied.into()) } else { s.receive() };
        }
        match reply {
            Ok(Msg::Beam(f)) => {
                if f.nucleons.len() > wants as usize {
                    return Err("beam larger than requested".into());
                }
                for n in f.nucleons {
                    if n.module_id != r.module_id
                        || n.abi != ABI
                        || n.mem_max > MEM_MAX
                        || n.a < range.0
                        || n.b > range.1
                    {
                        return Err("nucleon outside the reaction or out of bounds".into());
                    }
                    channels.submit(Work { tag: 0, module: module.clone(), nucleon: n });
                    in_progress += 1;
                }
            }
            Ok(Msg::Promotion) => promoted = true,
            Ok(Msg::End) => break Some(sent),
            Ok(_) => return Err("unexpected reply to Return".into()),
            Err(e) => {
                eprintln!("gluon: {e}");
                break None;
            }
        }
        if in_progress == 0 {
            continue;
        }
        // Waits for a free channel, then collects everything that is already finished.
        let mut completed = vec![channels.completed.recv()?];
        completed.extend(channels.completed.try_iter());
        for f in completed {
            in_progress -= 1;
            if let Some(p) = pion(id, f, cheat) {
                pions.push(p);
            }
        }
    };
    // The channels finish what they have.
    let mut remaining = Vec::new();
    for _ in 0..in_progress {
        remaining.push(channels.completed.recv()?);
    }
    Ok(match resolution {
        Some(_) if promoted => {
            s.close();
            Issue::Promoted
        }
        Some(n) => {
            // End: the results in progress are thrown away.
            s.close();
            Issue::End(n, pending)
        }
        None => {
            // Node lost: its pions, returned or not, leave with the orphan.
            kept.extend(pions);
            kept.extend(pending);
            kept.extend(remaining.into_iter().filter_map(|f| pion(id, f, cheat)));
            let pions = kept;
            Issue::Orphan { pions, parent }
        }
    })
}

fn pion(id: &Identity, f: Done, cheat: Cheat) -> Option<Pion> {
    // An execution error (input out of bounds) makes no pion: the lease will expire.
    let mut r = f.result.map_err(|e| eprintln!("gluon: {e}")).ok()?;
    cheat.apply(&f.nucleon, &mut r.output);
    Some(id.sign(PionBody {
        nucleon_id: f.nucleon.id(),
        result_hash: hash(&r.output),
        result: InlineOrRef::Inline(r.output),
        fuel_used: r.fuel_used,
        outcome: r.outcome,
        gluon: id.peer_id(),
    }))
}

/// Cheating gluon, for the verification tests (feature `cheater`, absent from the
/// shipped binary): `--cheat S` falsifies one byte of the result of the nucleons
/// drawn with probability `S` (millionths), then signs correctly. The draw depends
/// only on the nucleon: all the cheaters falsify the same nucleons in the same
/// way, so they confirm each other (accomplices). `--via <PeerId>`: serves only
/// this coordinator (accomplice branch).
#[derive(Clone, Copy)]
pub struct Cheat {
    #[cfg_attr(not(feature = "cheater"), allow(dead_code))]
    s: u32,
    via: Option<PeerId>,
}

impl Cheat {
    pub const NONE: Cheat = Cheat { s: 0, via: None };

    #[cfg(feature = "cheater")]
    fn read(a: &Args) -> Result<Self, Error> {
        let via = match a.text("via").filter(|v| !v.is_empty()) {
            Some(v) => Some(PeerId::from_hex(v).ok_or("--via: hexadecimal PeerId expected")?),
            None => None,
        };
        Ok(Cheat { s: a.number::<u32>("cheat", 0)?.min(1_000_000), via })
    }

    #[cfg(not(feature = "cheater"))]
    fn read(_: &Args) -> Result<Self, Error> {
        Ok(Cheat::NONE)
    }

    #[cfg(feature = "cheater")]
    fn apply(self, n: &nuclear_core::Nucleon, output: &mut [u8]) {
        let h = hash(&n.id());
        let x = u64::from_le_bytes(h[..8].try_into().unwrap());
        if x % 1_000_000 < u64::from(self.s)
            && let Some(o) = output.first_mut()
        {
            *o ^= 1;
        }
    }

    #[cfg(not(feature = "cheater"))]
    fn apply(self, _: &nuclear_core::Nucleon, _: &mut [u8]) {}
}
