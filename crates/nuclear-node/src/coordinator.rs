//! Coordinator role (design § 3.3 bis, § 4.1): it follows a parent (the source, or
//! the node that promoted it), asks it for a delegation, verifies the chain it
//! signs for it up to the source, fissions its range again, serves it to its own
//! gluons as the source would (same verification, same service: `node.rs`), fuses
//! as a tree and returns a fusion pion that commits to the root of this tree
//! (§ 5.6). The parent audits it: the coordinator proves the drawn nucleons, redoes
//! its range without the gluons caught at fault (`Redo`), and moves on to the next
//! delegation only at the `End`. It then keeps the tree and the connection for the
//! audits that come from above, until the parent closes it (fold-back of the
//! branches, § 4.1).
//!
//! Lease: a `Progress` to the parent every third of a lease; without news, the
//! parent takes the range back. Parent lost: the coordinator drops its children
//! without `End`; they return their pions to the parent (orphan children, § 4.1).
//! The reputation of each child is asked of the parent, which holds it for the
//! whole cascade (§ 5.2). With `--coordinators N`, a coordinator also accepts
//! sub-coordinators (promoted among its candidate gluons).
//!
//! A promoted `--coordinate` gluon (§ 4.1) becomes a coordinator of its node
//! through [`promoted`]: it asks for delegations again as long as it receives
//! some, then folds back and becomes a gluon again.

use std::net::{IpAddr, TcpListener};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nuclear_core::msg::{Msg, Relay};
use nuclear_core::scheduler::{Registry, Scheduler};
use nuclear_core::{ABI, FusionBody, Hash32, InlineOrRef, PeerId, Photon, Role, hash, hex, verify_chain};
use nuclear_exec::Runtime;
use nuclear_net::member::{Member, concerns};
use nuclear_net::photon::{Filter, PORT, PhotonReceiver};
use nuclear_net::{Identity, check};

use crate::control::RelayLink;
use crate::gluon::reach;
use crate::node::{self, AUDIT_MAX, Archive, Cascade, FANOUT, Node};
use crate::source::local_ip;
use crate::{Args, Error};

pub fn launch(a: &Args) -> Result<(), Error> {
    let followed = PeerId::from_hex(a.required("follow")?).ok_or("--follow: hexadecimal PeerId expected")?;
    let once = a.flag("once");
    let id = Arc::new(a.identity()?);
    let member = a.member(&id)?;
    let runtime = Arc::new(Runtime::new()?);
    let listener = TcpListener::bind(a.text("listen").filter(|v| !v.is_empty()).unwrap_or("0.0.0.0:0"))?;
    let photon_port = a.number("photon-port", PORT)?;
    let mut addrs = Vec::new();
    if !a.flag("no-direct") {
        addrs.push(address(a, &listener, photon_port)?);
    }
    // Photons of the source: multicast, or pushed by the relay.
    let (tx, photons) = mpsc::channel::<Photon>();
    let relay = match a.relay()? {
        Some((url, ping)) => {
            let r = RelayLink::launch(&url, ping, id.clone(), Some(tx))?;
            r.subscribe(Relay::Follow { peer: followed });
            addrs.push(r.address());
            Some(r)
        }
        None => {
            let mut rec = PhotonReceiver::new(photon_port)?;
            std::thread::spawn(move || {
                while let Ok(p) = rec.receive() {
                    if tx.send(p).is_err() {
                        return;
                    }
                }
            });
            None
        }
    };
    if addrs.is_empty() {
        return Err("no address to announce (--no-direct without --relay)".into());
    }
    let target: Arc<Mutex<Option<Arc<Node>>>> = Arc::new(Mutex::new(None));
    let c = target.clone();
    std::thread::spawn(move || node::accept(c, listener));
    println!("COORDINATOR {}", id.peer_id().hex());
    let d = Delegate::new(a, &id, member.clone(), followed, followed, &runtime, &addrs, photon_port)?;
    let mut filter = Filter::default();
    loop {
        let p = photons.recv().map_err(|_| "no more photons")?;
        let Some(p) = (if relay.is_some() { Some(p) } else { filter.filter(p) }) else { continue };
        if p.body.emitter != followed || p.body.role != Role::Source || !concerns(member.as_deref(), &p) {
            continue;
        }
        let Some(r) = p.body.reactions.iter().find(|r| r.need > 0 && r.room > 0) else { continue };
        for addr in &p.body.addrs {
            match d.serve(addr, r.id, &target, relay.as_deref()) {
                Ok(Some(k)) => {
                    println!("FUSED reaction={} nucleons={k}", hex(&r.id));
                    if once {
                        return Ok(());
                    }
                    break;
                }
                Ok(None) => break,
                Err(e) => eprintln!("coordinator: {addr}: {e}"),
            }
        }
    }
}

/// The `ws://` address announced for `listener`.
pub fn address(a: &Args, listener: &TcpListener, photon_port: u16) -> Result<String, Error> {
    let ip = match a.text("announce").filter(|v| !v.is_empty()) {
        Some(ip) => ip.parse::<IpAddr>()?,
        None => local_ip(photon_port),
    };
    Ok(format!("ws://{ip}:{}", listener.local_addr()?.port()))
}

/// Gluon promoted by the node `parent` (reached at `addr`): coordinates for it as
/// long as it delegates, then folds back (§ 4.1). `target`: the node served on the
/// gluon's listener.
#[allow(clippy::too_many_arguments)]
pub fn promoted(
    a: &Args,
    id: &Arc<Identity>,
    member: Option<Arc<Member>>,
    source: PeerId,
    parent: PeerId,
    addr: &str,
    reaction_id: Hash32,
    runtime: &Arc<Runtime>,
    addrs: &[String],
    target: &Arc<Mutex<Option<Arc<Node>>>>,
) -> Result<(), Error> {
    let d = Delegate::new(a, id, member, source, parent, runtime, addrs, a.number("photon-port", PORT)?)?;
    let mut total = 0;
    while let Some(k) = d.serve(addr, reaction_id, target, None)? {
        total += k;
    }
    println!("FOLD-BACK from={} nucleons={total}", &parent.hex()[..16]);
    Ok(())
}

struct Delegate<'a> {
    id: &'a Arc<Identity>,
    member: Option<Arc<Member>>,
    /// The source of the reaction (the chain must start from it).
    source: PeerId,
    /// The node asked for the delegation.
    parent: PeerId,
    runtime: &'a Arc<Runtime>,
    a: &'a Args,
    fanout: usize,
    cascade: Option<(usize, u32)>,
    addrs: &'a [String],
    photon_port: u16,
    /// Bench of the lying coordinator (feature `cheater`): falsifies its fusion.
    lie: bool,
}

impl<'a> Delegate<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        a: &'a Args,
        id: &'a Arc<Identity>,
        member: Option<Arc<Member>>,
        source: PeerId,
        parent: PeerId,
        runtime: &'a Arc<Runtime>,
        addrs: &'a [String],
        photon_port: u16,
    ) -> Result<Self, Error> {
        let cascade = match a.number::<usize>("coordinators", 0)? {
            0 => None,
            c => Some((c, a.coord_threshold()?)),
        };
        Ok(Delegate {
            id,
            member,
            source,
            parent,
            runtime,
            a,
            fanout: a.number("fanout", FANOUT)?.max(1),
            cascade,
            addrs,
            photon_port,
            lie: cfg!(feature = "cheater") && a.flag("lie"),
        })
    }

    /// One delegation, from the request to the accepted fusion pion; returns the
    /// number of fused nucleons (`None`: refused).
    fn serve(
        &self,
        addr: &str,
        reaction_id: Hash32,
        target: &Mutex<Option<Arc<Node>>>,
        relay: Option<&RelayLink>,
    ) -> Result<Option<usize>, Error> {
        let mut s = reach(addr, self.parent, self.id)?;
        if s.peer() != self.parent {
            return Err("the peer is not the expected parent".into());
        }
        if let Some(m) = &self.member {
            s.admit(m, true)?;
        }
        s.send(&Msg::Mandate { abi: ABI, reaction_id })?;
        let (chain, reaction, module) = match s.receive()? {
            Msg::Delegation { chain, reaction, module } => (chain, reaction, module),
            Msg::Refusal { reason } => {
                println!("REFUSED {reason}");
                return Ok(None);
            }
            Msg::End => return Ok(None),
            _ => return Err("unexpected reply to Mandate".into()),
        };
        // The chain must start from the source and end on us, mandated by the parent.
        let me = self.id.peer_id();
        let (a, b) = verify_chain(&chain, &self.source, &reaction_id, &me, check)
            .filter(|_| reaction.id() == reaction_id && reaction.source == self.source)
            .filter(|_| chain.last().is_some_and(|d| d.body.parent == self.parent))
            .ok_or("invalid delegation chain")?;
        let nucleons = reaction.fission_of(a, b).ok_or("range outside the slices")?;
        if hash(&module) != reaction.module_id {
            return Err("module different from that of the reaction".into());
        }
        let delegation = chain.last().expect("verified").body.clone();
        let k = nucleons.len();
        println!("MANDATE reaction={} a={a} b={b} nucleons={k} levels={}", hex(&reaction_id), chain.len());
        // The lease is already running: a sign of life before compiling the module.
        s.send(&Msg::Progress { accepted: 0 })?;
        let wasm = self.runtime.load(&reaction.module_id, &module)?;
        let (mut reader, parent) = s.split()?;
        let mut params = self.a.params()?;
        // Ground truth is the business of the source alone (§ 5.6).
        params.truth_ppm = 0;
        let n = Arc::new(Node::new(
            self.id.clone(),
            Role::Coordinator,
            reaction.clone(),
            module,
            self.runtime.clone(),
            wasm,
            chain,
            Scheduler::new(nucleons, params, Registry::default()),
            self.fanout,
            self.cascade.map(|(coordinators, threshold)| Cascade { coordinators, threshold }),
            delegation.deadline_ms,
            Some(parent.clone()),
            self.member.clone(),
        ));
        node::guard(&n);
        *target.lock().unwrap() = Some(n.clone());
        if let Some(r) = relay {
            *r.target.lock().unwrap() = Some(n.clone());
            r.subscribe(Relay::FollowReaction { reaction: reaction_id });
        }
        // What the parent says: reputations (handled here), the rest to the main thread.
        let (from_parent, received) = mpsc::channel::<Msg>();
        let nl = n.clone();
        std::thread::spawn(move || {
            loop {
                match reader.receive::<Msg>() {
                    Ok(Msg::ReputationReply { gluon, reputation, banned }) => {
                        let mut e = nl.state.lock().unwrap();
                        let t = nl.now();
                        e.scheduler.set_reputation(gluon, reputation, banned, t);
                        // Relayed to the sub-coordinators that asked for it.
                        for number in e.relay_on.remove(&gluon).unwrap_or_default() {
                            if let Some(s) = e.sub.get(&number) {
                                let _ = s.writer.send(&Msg::ReputationReply { gluon, reputation, banned });
                            }
                        }
                        nl.log(&mut e);
                        nl.cv.notify_all();
                    }
                    Ok(Msg::Revocations(l)) => {
                        // Applied, and sent further down, by this node's guard.
                        if nl.member.as_ref().is_none_or(|m| m.take(&l).is_err()) {
                            break;
                        }
                        nl.cv.notify_all();
                    }
                    Ok(m @ (Msg::End | Msg::Audit { .. } | Msg::Redo { .. })) => {
                        if m == Msg::End {
                            // Closed here: the parent may cut right after its `End`, this
                            // is not an abandonment.
                            nl.state.lock().unwrap().clos = true;
                        }
                        if from_parent.send(m).is_err() {
                            break;
                        }
                    }
                    Ok(_) | Err(_) => break,
                }
            }
            // Connection to the parent ended: abandonment if the delegation was not
            // closed, fold-back otherwise (no more audits will come from above).
            let mut e = nl.state.lock().unwrap();
            if e.clos {
                e.folded = true;
            } else {
                e.abort = true;
                println!("PARENT-LOST");
            }
            nl.cv.notify_all();
        });
        // Lease: a sign of life every third of a lease as long as the range is not
        // returned.
        let nb = n.clone();
        let pb = parent.clone();
        std::thread::spawn(move || {
            let tiers = Duration::from_millis((nb.lease_ms / 3).max(1));
            let mut e = nb.state.lock().unwrap();
            while !(e.clos || e.abort) {
                e = nb.cv.wait_timeout(e, tiers).unwrap().0;
                if e.clos || e.abort {
                    break;
                }
                let accepted = e.scheduler.accepted() as u64;
                drop(e);
                println!("PROGRESS accepted={accepted}");
                if pb.send(&Msg::Progress { accepted }).is_err() {
                    pb.cut();
                }
                e = nb.state.lock().unwrap();
            }
        });
        let result = self.return_until_end(&n, &delegation, &parent, &received, relay);
        let finished = result.is_ok();
        // End (or abandonment) for the children, then no more connections to this node.
        n.state.lock().unwrap().clos = finished;
        n.cv.notify_all();
        let limit = Instant::now() + Duration::from_secs(2);
        while n.state.lock().unwrap().children > 0 && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        *target.lock().unwrap() = None;
        if let Some(r) = relay {
            *r.target.lock().unwrap() = None;
        }
        match result {
            Ok(archive) => {
                // The tree stays for the audits from above, until the fold-back.
                let na = n.clone();
                std::thread::spawn(move || archiver(&na, archive, &parent, &received));
                Ok(Some(k))
            }
            Err(e) => {
                parent.cut();
                Err(e)
            }
        }
    }

    /// Computes the range, returns the fusion pion, answers the audits and redoes
    /// the range as long as the parent asks for it; returns the tree at the `End`.
    fn return_until_end(
        &self,
        n: &Arc<Node>,
        d: &nuclear_core::DelegationBody,
        parent: &nuclear_net::Writer,
        received: &mpsc::Receiver<Msg>,
        relay: Option<&RelayLink>,
    ) -> Result<Archive, Error> {
        loop {
            let channels = n.state.lock().unwrap().scheduler.params().source_channels;
            let calculations: Vec<_> = (0..channels)
                .map(|_| {
                    let n = n.clone();
                    std::thread::spawn(move || node::compute(&n))
                })
                .collect();
            node::announce(n, self.addrs, self.photon_port, relay)?;
            for c in calculations {
                c.join().map_err(|_| "coordinator computation: panic")??;
            }
            if n.state.lock().unwrap().abort {
                return Err("parent lost: delegation abandoned".into());
            }
            let mut archive = n.archiver()?.ok_or("incomplete range")?;
            if self.lie {
                let mut wrong = archive.tree.result().to_vec();
                if let Some(o) = wrong.first_mut() {
                    *o ^= 1;
                }
                archive.tree.forge_root(wrong);
            }
            let output = archive.tree.result().to_vec();
            let e = n.state.lock().unwrap();
            let (gains, banned) = e.scheduler.tally();
            let body = FusionBody {
                reaction_id: d.reaction_id,
                number: d.number,
                a: d.a,
                b: d.b,
                result_hash: hash(&output),
                result: InlineOrRef::Inline(output),
                merkle_root: archive.tree.root(),
                leaves: archive.what.len() as u64,
                gains,
                banned,
                count: e.scheduler.stats().clone(),
                coordinator: self.id.peer_id(),
            };
            drop(e);
            println!("FUSION a={} b={} root={} hash={}", d.a, d.b, hex(&body.merkle_root), hex(&body.result_hash));
            parent.send(&Msg::Fusion(Box::new(self.id.sign(body))))?;
            loop {
                match received.recv_timeout(Duration::from_millis(n.lease_ms.max(1_000) * 10)) {
                    Ok(Msg::End) => return Ok(archive),
                    Ok(Msg::Audit { a }) => respond(n, &archive, &a, parent)?,
                    Ok(Msg::Redo { gluons }) => {
                        // Without demotion (§ 5.6, point 3): banned, their
                        // unmeasured results redone, new fusion pion.
                        let mut e = n.state.lock().unwrap();
                        let t = n.now();
                        for g in &gluons {
                            e.scheduler.set_reputation(*g, 0, true, t);
                        }
                        println!("REDO gluons={} need={}", gluons.len(), e.scheduler.need());
                        n.log(&mut e);
                        e.restart = true;
                        n.cv.notify_all();
                        break;
                    }
                    Ok(_) => return Err("unexpected message from the parent".into()),
                    Err(_) => return Err("fusion pion without a reply from the parent".into()),
                }
            }
        }
    }
}

/// Answers an audit from the parent: the proofs of the requested nucleons.
fn respond(n: &Node, archive: &Archive, a: &[u64], parent: &nuclear_net::Writer) -> Result<(), Error> {
    if a.len() > AUDIT_MAX {
        return Err("audit too large".into());
    }
    let proofs = n.prove(archive, a)?;
    println!("PROOFS nucleons={}", proofs.len());
    parent.send(&Msg::Proofs(proofs))?;
    Ok(())
}

/// After the `End`: the tree answers the audits that come down from above, until
/// the parent closes the connection (fold-back, § 4.1).
fn archiver(n: &Arc<Node>, archive: Archive, parent: &nuclear_net::Writer, received: &mpsc::Receiver<Msg>) {
    while let Ok(m) = received.recv() {
        let r = match m {
            Msg::Audit { a } => respond(n, &archive, &a, parent),
            _ => Err("unexpected message after End".into()),
        };
        if let Err(e) = r {
            eprintln!("coordinator: archive: {e}");
            break;
        }
    }
    parent.cut();
    let mut e = n.state.lock().unwrap();
    e.folded = true;
    n.cv.notify_all();
}
