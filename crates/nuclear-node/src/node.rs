//! What the source and a coordinator have in common (design § 4.1): a scheduler
//! over a range, children to serve (gluons, and for the source coordinators),
//! photons, and the votes that nobody else can give. The source serves the whole
//! reaction; a coordinator, the range of its delegation, and it presents to its
//! gluons the delegation chain up to the source.
//!
//! One thread per connected child, plus `channels` compute threads; the state is
//! under a lock, never held during I/O or a computation. Photons at a growing
//! interval (1 s, 2 s, 4 s… up to 60 s) as long as the range has work, none after;
//! a range taken back resets the interval to 1 s.
//!
//! Audits (§ 5.6): a coordinator's fusion pion is accepted only after the audit of
//! its range (Merkle proofs, recomputation outside the branch). After the `End`,
//! the parent keeps the connection open until its own fold-back: the coordinator
//! still answers there the audits that come down from above. Promotion (§ 4.1): a
//! node that refuses gluons for lack of room promotes a sufficiently trusted
//! candidate, which comes back to ask for a delegation.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use nuclear_core::fission::{self, Rate};
use nuclear_core::merkle::{Leaf, Tree};
use nuclear_core::msg::Msg;
use nuclear_core::scheduler::{Event, Intake, Issue, PlanLeaf, Rejection, Scheduler};
use nuclear_core::{
    ABI, AuditedLeaf, Delegation, DelegationBody, FusionPion, Hash32, InlineOrRef, Level, Mode, Nucleon, Outcome,
    PeerId, PhotonBody, Pion, PionBody, Proof, Reaction, ReactionInfo, Role, Verif, verify_proof,
};
use nuclear_exec::Runtime;
use nuclear_net::member::{Admitted, Member, unix_now};
use nuclear_net::photon::Emitter;
use nuclear_net::{Identity, Session, Writer, check};
use wasmtime::Module;

use crate::Error;
use crate::cli;
use crate::control::RelayLink;

/// Connections served at most (denial of service, design § 8); the fanout
/// separately bounds the admitted children.
const CONNECTIONS_MAX: usize = 128;
const CHANNELS_MAX: u16 = 256;
/// Orphan pions accepted per message from a coordinator.
const ORPHANS_MAX: usize = 4096;
/// Nucleons audited at most per `Audit` message (a range of 2·10⁷ at ×10).
pub const AUDIT_MAX: usize = 1 << 16;

/// Private mode: the revocation file is read again at this interval, during a reaction
/// only.
const REVOCATIONS_EVERY: Duration = Duration::from_secs(2);

/// Target fanout: direct children at most (Decision, v0.13, § 4.1).
pub const FANOUT: usize = 100;

/// Delegations the source agrees to make (§ 4.1).
pub struct Cascade {
    /// Open delegations at most; their share is `1/(coordinators + 1)` of the
    /// reaction.
    pub coordinators: usize,
    /// Minimum reputation of a coordinator (`R_coord`).
    pub threshold: u32,
}

pub struct State {
    pub scheduler: Scheduler,
    /// Admitted children (gluons and coordinators), bounded by the fanout.
    pub children: usize,
    /// Nothing left to do: the children receive `End` (source: reaction finished;
    /// coordinator: fusion pion accepted by its parent).
    pub clos: bool,
    /// Coordinator that has lost its parent: its children are dropped without
    /// `End` and become orphans (they keep their pions for the parent).
    pub abort: bool,
    /// Coordinators one of whose delegations was taken back: their orphan children
    /// are admitted beyond the fanout.
    pub dropped: BTreeSet<PeerId>,
    /// The need has just gone back up (range taken back) or a place was freed in a
    /// full node: photon right away.
    pub restart: bool,
    /// Sub-delegations open or returned, kept until the fold-back: what is needed
    /// to ask the sub-coordinator for a proof (§ 5.6).
    pub sub: BTreeMap<u64, Sub>,
    /// No more audits will come from above: the sub-coordinators' connections
    /// close (fold-back of the branches, § 4.1).
    pub folded: bool,
    /// Gluons volunteering to coordinate, connected here.
    pub candidates: BTreeSet<PeerId>,
    /// Gluons refused for lack of room since the last promotion.
    pub refuses: usize,
    /// Reputations asked of the parent for sub-coordinators: to relay to them.
    pub relay_on: BTreeMap<PeerId, BTreeSet<u64>>,
    /// Private mode: the open connections of the members, to cut those whose
    /// certificate ends (revoked, expired) during the reaction.
    links: BTreeMap<u64, Link>,
    next_link: u64,
}

struct Link {
    peer: PeerId,
    until: u64,
    tcp: TcpStream,
}

/// A sub-delegation: the signed mandate and the sub-coordinator's connection.
pub struct Sub {
    pub delegation: Delegation,
    pub writer: Writer,
    /// One entry per `Audit` sent, in order: who is waiting for its `Proofs`.
    pub waiting: VecDeque<Waiting>,
}

pub enum Waiting {
    /// The audit of this node itself.
    Me,
    /// An audit that came from above, relayed.
    For(mpsc::Sender<Vec<Proof>>),
}

impl State {
    pub fn finished(&self) -> bool {
        self.scheduler.finished()
    }
}

/// `nuclear run`: the node talks to a person on stderr instead of printing lines for scripts.
pub struct Human {
    /// The gluon of this very machine.
    pub local: PeerId,
    /// Why the computation stopped before its end.
    pub failure: Mutex<Option<String>>,
}

pub struct Node {
    pub id: Arc<Identity>,
    pub role: Role,
    pub reaction: Reaction,
    pub reaction_id: Hash32,
    pub bytes: Vec<u8>,
    pub runtime: Arc<Runtime>,
    pub module: Module,
    /// Delegation chain down to this node (empty for the source).
    pub chain: Vec<Delegation>,
    pub fanout: usize,
    pub cascade: Option<Cascade>,
    /// Lease of a granted delegation (and of each beam).
    pub lease_ms: u64,
    /// Coordinator: the connection to its parent (reputation of its children).
    pub parent: Option<Writer>,
    /// Private mode (§ 5.5): only the members of this network are served.
    pub member: Option<Arc<Member>>,
    pub state: Mutex<State>,
    pub cv: Condvar,
    pub begin: Instant,
    pub connections: AtomicUsize,
    pub human: Option<Human>,
}

impl Node {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: Arc<Identity>,
        role: Role,
        reaction: Reaction,
        bytes: Vec<u8>,
        runtime: Arc<Runtime>,
        module: Module,
        chain: Vec<Delegation>,
        scheduler: Scheduler,
        fanout: usize,
        cascade: Option<Cascade>,
        lease_ms: u64,
        parent: Option<Writer>,
        member: Option<Arc<Member>>,
    ) -> Self {
        Node {
            id,
            role,
            reaction_id: reaction.id(),
            reaction,
            bytes,
            runtime,
            module,
            chain,
            fanout,
            cascade,
            lease_ms,
            parent,
            member,
            state: Mutex::new(State {
                scheduler,
                children: 0,
                clos: false,
                abort: false,
                dropped: BTreeSet::new(),
                restart: false,
                sub: BTreeMap::new(),
                folded: false,
                candidates: BTreeSet::new(),
                refuses: 0,
                relay_on: BTreeMap::new(),
                links: BTreeMap::new(),
                next_link: 0,
            }),
            cv: Condvar::new(),
            begin: Instant::now(),
            connections: AtomicUsize::new(0),
            human: None,
        }
    }

    /// Stops a `nuclear run`: the first reason is kept.
    pub fn fail(&self, why: String) {
        if let Some(h) = &self.human {
            h.failure.lock().unwrap().get_or_insert(why);
        }
        self.state.lock().unwrap().abort = true;
        self.cv.notify_all();
    }

    pub fn now(&self) -> u64 {
        self.begin.elapsed().as_millis() as u64
    }

    /// Log of the decoherences, bans and audits.
    pub fn log(&self, e: &mut State) {
        for ev in e.scheduler.events() {
            if let Some(h) = &self.human {
                match ev {
                    Event::Banned { gluon, .. } if gluon != h.local => {
                        cli::say("A machine returned a wrong result: it is excluded and its work is done again.")
                    }
                    _ => {}
                }
                continue;
            }
            match ev {
                Event::Decoherence { nucleon } => println!("DECOHERENCE nucleon={nucleon}"),
                Event::Banned { gluon, returned } => println!("BANNED {} returned={returned}", gluon.hex()),
                Event::NoMajority { nucleon } => println!("NO-MAJORITY nucleon={nucleon}"),
                Event::Audit { number, coordinator, resolution } => {
                    let c = coordinator.hex();
                    match resolution {
                        Issue::Accepted(k) => println!("AUDIT-OK {c} number={number} nucleons={k}"),
                        Issue::Fault(nuclear_core::scheduler::Fault::Coordinator(x)) => {
                            println!("FRAUD {} number={number} sub={c}", x.hex())
                        }
                        Issue::Fault(nuclear_core::scheduler::Fault::Gluons { gluons, escalation }) => println!(
                            "WRONG-LEAF {c} number={number} gluons={} escalation={escalation}",
                            gluons.iter().map(|g| g.hex()[..16].to_string()).collect::<Vec<_>>().join(",")
                        ),
                    }
                }
            }
        }
    }

    /// Fusion of two partial results by the module.
    pub fn fusion(&self, g: &[u8], d: &[u8]) -> Result<Vec<u8>, Error> {
        let r = &self.reaction;
        let f = self.runtime.fuse(&self.module, g, d, r.fuel_max, r.mem_max)?;
        if f.outcome != Outcome::Ok {
            return Err(format!("fusion: {:?}", f.outcome).into());
        }
        Ok(f.output)
    }

    /// The fusion tree of the range (§ 5.6) and what is needed to prove each of
    /// its leaves (`None` as long as the range is not finished).
    pub fn archiver(&self) -> Result<Option<Archive>, Error> {
        let e = self.state.lock().unwrap();
        let Some(f) = e.scheduler.leaves() else { return Ok(None) };
        let mut leaves = Vec::with_capacity(f.len());
        let mut what = Vec::with_capacity(f.len());
        for (x, a, b) in &f {
            let (partial, q) = match x {
                PlanLeaf::Pion(p) => (result(&p.body.result)?, AuditedLeaf::Pion { pion: (*p).clone(), a: *a, b: *b }),
                PlanLeaf::Fusion { number, fusion } => {
                    let d = e.sub.get(number).ok_or("unknown sub-delegation")?.delegation.clone();
                    (result(&fusion.body.result)?, AuditedLeaf::Fusion { delegation: d, fusion: (*fusion).clone() })
                }
            };
            leaves.push(Leaf { hash: Scheduler::leaf_hash(x), a: *a, b: *b, partial });
            what.push(q);
        }
        drop(e);
        let tree = Tree::build(leaves, |g, d| self.fusion(g, d))?;
        Ok(Some(Archive { tree, what }))
    }

    /// The proofs of the nucleons that start at `positions` (§ 5.6): the leaf and
    /// its path, and for a sub-delegation the rest of the proof, asked of the
    /// sub-coordinator.
    pub fn prove(&self, arch: &Archive, positions: &[u64]) -> Result<Vec<Proof>, Error> {
        let mut proofs: Vec<Option<Proof>> = vec![None; positions.len()];
        let mut by_sub: BTreeMap<u64, Vec<(usize, Level)>> = BTreeMap::new();
        for (k, &x) in positions.iter().enumerate() {
            let (i, siblings) = arch.tree.proof(x).ok_or("nucleon outside the range")?;
            let level = Level { leaf: arch.what[i].clone(), siblings };
            match &arch.what[i] {
                AuditedLeaf::Pion { .. } => proofs[k] = Some(Proof { levels: vec![level] }),
                AuditedLeaf::Fusion { delegation, .. } => {
                    by_sub.entry(delegation.body.number).or_default().push((k, level))
                }
            }
        }
        for (number, levels) in by_sub {
            let (tx, rx) = mpsc::channel();
            {
                let mut e = self.state.lock().unwrap();
                let s = e.sub.get_mut(&number).ok_or("sub-coordinator gone")?;
                s.waiting.push_back(Waiting::For(tx));
                let a = levels.iter().map(|(k, _)| positions[*k]).collect();
                s.writer.send(&Msg::Audit { a })?;
            }
            let rest = rx.recv_timeout(Duration::from_millis(self.lease_ms.max(1_000)))?;
            if rest.len() != levels.len() {
                return Err("sub-coordinator: wrong number of proofs".into());
            }
            for ((k, level), p) in levels.into_iter().zip(rest) {
                let mut v = vec![level];
                v.extend(p.levels);
                proofs[k] = Some(Proof { levels: v });
            }
        }
        Ok(proofs.into_iter().map(|p| p.expect("each position proven")).collect())
    }
}

/// The fusion tree of a finished range, kept to answer the audits.
pub struct Archive {
    pub tree: Tree,
    /// What each leaf proves, in the order of the range.
    pub what: Vec<AuditedLeaf>,
}

fn result(r: &InlineOrRef) -> Result<Vec<u8>, Error> {
    match r {
        InlineOrRef::Inline(r) => Ok(r.clone()),
        InlineOrRef::Ref(_) => Err("result by reference: not supported yet".into()),
    }
}

/// Verification of a proof by this node: Ed25519 and fusion by the module.
struct NodeVerif<'a>(&'a Node);

impl Verif for NodeVerif<'_> {
    fn pion_signed(&self, p: &Pion) -> bool {
        check(p)
    }
    fn fusion_signed(&self, f: &FusionPion) -> bool {
        check(f)
    }
    fn delegation_signed(&self, d: &Delegation) -> bool {
        check(d)
    }
    fn fuse(&self, g: &[u8], d: &[u8]) -> Option<Vec<u8>> {
        self.0.fusion(g, d).ok()
    }
}

/// Accepts the connections of `listener` and serves them on the current node of
/// `target` (none: the connection is closed).
pub fn accept(target: Arc<Mutex<Option<Arc<Node>>>>, listener: TcpListener) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let n = target.lock().unwrap().clone();
        if let Some(n) = n {
            serve(&n, move |n| Session::accept(stream, &n.id));
        }
    }
}

/// Serves a child on its own thread, within the connection limit.
pub fn serve(n: &Arc<Node>, open: impl FnOnce(&Node) -> io::Result<Session> + Send + 'static) {
    if n.connections.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS_MAX {
        n.connections.fetch_sub(1, Ordering::SeqCst);
        return; // the connection closes when leaving the scope
    }
    let n = n.clone();
    std::thread::spawn(move || {
        if let Err(e) = open(&n).map_err(Error::from).and_then(|s| connection(&n, s)) {
            // A machine that leaves is no error for a person: the progress line counts them.
            if n.human.is_none() {
                eprintln!("{}: {e}", name(&n));
            }
        }
        n.connections.fetch_sub(1, Ordering::SeqCst);
    });
}

fn name(n: &Node) -> &'static str {
    match n.role {
        Role::Source => "source",
        _ => "coordinator",
    }
}

/// Private mode: a member's connection, known to the guard as long as it lives.
struct Linked<'a> {
    n: &'a Node,
    member: &'a Member,
    number: u64,
    /// Number of the last revocation list the child received.
    seq: u64,
}

impl<'a> Linked<'a> {
    fn open(n: &'a Node, member: &'a Member, s: &Session, a: Admitted) -> Result<Self, Error> {
        let (peer, tcp) = (s.peer(), s.tcp().try_clone()?);
        let mut e = n.state.lock().unwrap();
        let number = e.next_link;
        e.next_link += 1;
        e.links.insert(number, Link { peer, until: a.until, tcp });
        drop(e);
        let l = Linked { n, member, number, seq: a.seq };
        // Revoked since its admission: the guard may have gone by before the insertion.
        if member.is_revoked(&peer) {
            return Err(format!("{} not admitted: certificate revoked", peer.hex()).into());
        }
        // Its list may be newer than ours: the guard applies it.
        n.cv.notify_all();
        Ok(l)
    }

    /// The list to send to the child, if it has changed since the last time.
    fn news(&mut self) -> Option<Msg> {
        let l = self.member.list().filter(|l| l.body.seq > self.seq)?;
        self.seq = l.body.seq;
        Some(Msg::Revocations(Box::new(l)))
    }
}

impl Drop for Linked<'_> {
    fn drop(&mut self) {
        self.n.state.lock().unwrap().links.remove(&self.number);
    }
}

/// Private mode: watches over the members served by `n` until the end of its range.
/// A newer revocation list (dropped in our file, sent by the parent, shown by a child)
/// cuts the revoked, redoes what they returned unverified, and goes down to the
/// sub-coordinators; an expired certificate only cuts. No thread in public mode.
pub fn guard(n: &Arc<Node>) {
    let Some(m) = n.member.clone() else { return };
    let n = n.clone();
    let revoked = |m: &Member| -> (u64, BTreeSet<PeerId>) {
        m.list().map_or_else(Default::default, |l| (l.body.seq, l.body.revoked.iter().map(|(g, _)| *g).collect()))
    };
    let (mut seq, mut known) = revoked(&m);
    std::thread::spawn(move || {
        let mut pending: BTreeSet<PeerId> = BTreeSet::new();
        let mut read = Instant::now();
        loop {
            {
                let e = n.state.lock().unwrap();
                if e.clos || e.abort {
                    return;
                }
                drop(n.cv.wait_timeout(e, REVOCATIONS_EVERY.saturating_sub(read.elapsed())).unwrap());
            }
            if read.elapsed() >= REVOCATIONS_EVERY {
                read = Instant::now();
                if let Err(e) = m.reload() {
                    eprintln!("{}: revocations: {e}", name(&n));
                }
            }
            let mut news = None;
            if m.seq() > seq {
                let (s, now) = revoked(&m);
                println!("REVOCATIONS seq={s} nodes={}", now.len());
                pending.extend(now.difference(&known));
                (seq, known) = (s, now);
                news = m.list();
            }
            let time = unix_now();
            let mut e = n.state.lock().unwrap();
            let before = e.links.len();
            e.links.retain(|_, l| {
                let why = if known.contains(&l.peer) {
                    "REVOKED"
                } else if l.until <= time {
                    "EXPIRED"
                } else {
                    return true;
                };
                println!("{why} {}", l.peer.hex());
                let _ = l.tcp.shutdown(Shutdown::Both);
                false
            });
            let mut changed = e.links.len() < before;
            // A finished range is already fused: redone only if the parent asks for it.
            if !pending.is_empty() && !e.finished() {
                let t = n.now();
                for g in std::mem::take(&mut pending) {
                    e.scheduler.set_reputation(g, 0, true, t);
                }
                n.log(&mut e);
                e.restart = true;
                changed = true;
            }
            let subs: Vec<Writer> = match news {
                Some(_) => e.sub.values().map(|s| s.writer.clone()).collect(),
                None => Vec::new(),
            };
            drop(e);
            if changed {
                n.cv.notify_all();
            }
            if let Some(l) = news {
                for w in subs {
                    let _ = w.send(&Msg::Revocations(Box::new(l.clone())));
                }
            }
        }
    });
}

fn connection(n: &Arc<Node>, mut s: Session) -> Result<(), Error> {
    let link = match n.member.as_deref() {
        Some(m) => {
            let a = s.admit(m, false)?;
            Some(Linked::open(n, m, &s, a)?)
        }
        None => None,
    };
    match s.receive()? {
        Msg::Hello { abi: ABI, reaction_id, channels }
            if reaction_id == n.reaction_id && (1..=CHANNELS_MAX).contains(&channels) =>
        {
            child(n, s, channels, false, link)
        }
        Msg::OrphanHello { abi: ABI, reaction_id, channels, from }
            if reaction_id == n.reaction_id && (1..=CHANNELS_MAX).contains(&channels) =>
        {
            // Admitted only once the range of `from` is taken back: its pions arrive with
            // the first `Return`. Before that, the gluon will retry at the photon that the
            // take-back triggers.
            if !n.state.lock().unwrap().dropped.contains(&from) {
                s.send(&Msg::Refusal { reason: "coordinator not taken back yet".into() })?;
                return Ok(());
            }
            child(n, s, channels, true, link)
        }
        Msg::Mandate { abi: ABI, reaction_id } if reaction_id == n.reaction_id && n.cascade.is_some() => {
            mandate(n, s, link)
        }
        _ => {
            s.send(&Msg::Refusal { reason: "invalid message or unknown reaction".into() })?;
            Ok(())
        }
    }
}

/// Place of a child in the fanout, given back at the end of its connection.
struct Place<'a>(&'a Node);

impl<'a> Place<'a> {
    /// A place in the fanout; `orphan`: within twice the fanout.
    fn take(n: &'a Node, orphan: bool) -> Option<Self> {
        let mut e = n.state.lock().unwrap();
        if e.children >= if orphan { 2 * n.fanout } else { n.fanout } {
            return None;
        }
        e.children += 1;
        Some(Place(n))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut e = self.0.state.lock().unwrap();
        // A place is freed in a full node: photon right away, for the refused children
        // that are waiting.
        if e.children == self.0.fanout {
            e.restart = true;
            self.0.cv.notify_all();
        }
        e.children -= 1;
    }
}

/// A gluon: `Hello` received, then `Return`s until `End` (pull model, § 4.2).
fn child(n: &Node, mut s: Session, channels: u16, orphan: bool, mut link: Option<Linked>) -> Result<(), Error> {
    let gluon = s.peer();
    {
        let e = n.state.lock().unwrap();
        let refusal = if e.scheduler.is_banned(&gluon) {
            Some(Msg::Refusal { reason: "banned".into() })
        } else if e.clos {
            Some(Msg::End)
        } else {
            None
        };
        drop(e);
        if let Some(m) = refusal {
            s.send(&m)?;
            return Ok(());
        }
    }
    let Some(_room) = Place::take(n, orphan) else {
        // Enough refusals: a candidate will be promoted at its next `Return` (§ 4.1).
        n.state.lock().unwrap().refuses += 1;
        s.send(&Msg::Refusal { reason: "full".into() })?;
        return Ok(());
    };
    match &n.human {
        None => println!("GLUON {} channels={channels}", gluon.hex()),
        Some(h) if h.local != gluon => cli::say(&format!("A machine joined, {channels} core(s).")),
        Some(_) => {}
    }
    let module = n.bytes.clone();
    s.send(&if n.chain.is_empty() {
        Msg::Welcome { module }
    } else {
        Msg::DelegatedWelcome { chain: n.chain.clone(), module }
    })?;
    // Present for the scheduler (copy capacity, draw of the voters) as long as the
    // connection lives, however it ends.
    n.state.lock().unwrap().scheduler.arrive(gluon, u32::from(channels));
    let _present = Present { n, gluon, channels: u32::from(channels) };
    if let Some(p) = &n.parent {
        // Reputation held by the source for the whole cascade (§ 5.2).
        let _ = p.send(&Msg::Reputation { gluon });
    }
    let mut promoted = false;
    // Rate measured by this node (§ 4.4): units of the returned nucleons, while the gluon
    // has work in progress (`ready` not empty).
    let mut rate = Rate::default();
    let mut max_returned = 0u64;
    let mut ready: HashMap<Hash32, (u64, u64)> = HashMap::new();
    let mut since = Instant::now();
    loop {
        let (pions, wants, wait) = match s.receive()? {
            Msg::Return { pions, wants, wait } => (pions, wants, wait),
            Msg::Candidate => {
                n.state.lock().unwrap().candidates.insert(gluon);
                continue;
            }
            _ => return Err("unexpected message".into()),
        };
        let mut out_of_range = Vec::new();
        // Our own gluon says the module fails: no need to wait for the rest.
        if n.human.as_ref().is_some_and(|h| h.local == gluon)
            && let Some(p) = pions.iter().find(|p| p.body.outcome != Outcome::Ok)
        {
            let (a, b) = ready.get(&p.body.nucleon_id).copied().unwrap_or((n.reaction.a, n.reaction.b));
            n.fail(cli::failed(a, b, p.body.outcome));
            s.send(&Msg::End)?;
            s.close();
            return Ok(());
        }
        let units: Vec<u64> =
            pions.iter().filter_map(|p| ready.remove(&p.body.nucleon_id)).map(|(a, b)| b - a).collect();
        max_returned = units.iter().copied().fold(max_returned, u64::max);
        let returned: u64 = units.iter().sum();
        if returned > 0 {
            rate.note(returned, since.elapsed().as_micros() as u64);
            since = Instant::now();
        }
        for pion in pions {
            if pion.body.gluon != gluon || !check(&pion) {
                return Err(format!("badly signed pion from {}", gluon.hex()).into());
            }
            let mut e = n.state.lock().unwrap();
            let t = n.now();
            let returned = e.scheduler.give_back(gluon, pion.clone(), t);
            n.log(&mut e);
            n.cv.notify_all();
            match returned {
                Err(Rejection::Banned | Rejection::Fraud) => return Ok(()),
                // Outside our range: an orphan's, perhaps for the parent.
                Err(Rejection::Unknown) if n.parent.is_some() => out_of_range.push(pion),
                Ok(()) | Err(Rejection::Unknown | Rejection::NotLent | Rejection::Format) => {}
            }
        }
        if let (Some(p), false) = (&n.parent, out_of_range.is_empty()) {
            let _ = p.send(&Msg::Orphans(out_of_range));
        }
        let wants = if promoted { 0 } else { usize::from(wants.min(2 * channels)) };
        let reply = {
            let mut e = n.state.lock().unwrap();
            loop {
                if e.abort {
                    return Err("parent lost: child dropped without End".into());
                }
                if link.as_ref().is_some_and(|l| !e.links.contains_key(&l.number)) {
                    return Ok(()); // revoked or expired
                }
                // Promoted: it returns what it has in progress, then leaves to coordinate.
                if e.clos || (promoted && wait) {
                    break Msg::End;
                }
                if e.scheduler.is_banned(&gluon) {
                    return Ok(());
                }
                if !promoted && promote(n, &mut e, gluon) {
                    promoted = true;
                    break Msg::Promotion;
                }
                let t = n.now();
                let next = e.scheduler.expire(t);
                let r = &n.reaction;
                let units = fission::size(
                    rate.per_second().map(|v| v / u64::from(channels.max(1))),
                    max_returned,
                    e.scheduler.free_units(),
                    e.scheduler.active_channels(),
                    r.slice,
                    r.slice_max,
                );
                let f = e.scheduler.lend_slices(gluon, wants, units, t);
                if e.scheduler.source_work() {
                    n.cv.notify_all();
                }
                if !f.nucleons.is_empty() || !wait {
                    break Msg::Beam(f);
                }
                // Everything left is delegated: this gluon is released to go and serve a
                // lower branch (its photons), instead of waiting here for the fusions. A
                // range taken back will call it again (photon).
                if e.scheduler.need() == 0 && e.scheduler.open_delegations() > 0 && next.is_none() {
                    break Msg::End;
                }
                // Nothing for it and the gluon has nothing in progress: the reply is held
                // until a change, a lease expiry or the end.
                e = match next {
                    Some(p) => n.cv.wait_timeout(e, Duration::from_millis(p.saturating_sub(t).max(1))).unwrap().0,
                    None => n.cv.wait(e).unwrap(),
                };
            }
        };
        if let Msg::Beam(f) = &reply {
            if ready.is_empty() {
                since = Instant::now();
            }
            // The votes (copies, measurements) count too: they are returned computation.
            ready.extend(f.nucleons.iter().map(|x| (x.id(), (x.a, x.b))));
            // Expired leases, never returned: the table stays bounded (the measurement
            // restarts from zero, nothing more).
            if ready.len() > 4 * usize::from(CHANNELS_MAX) {
                ready.clear();
            }
        }
        if let Some(m) = link.as_mut().and_then(Linked::news) {
            s.send(&m)?;
        }
        let end = reply == Msg::End;
        s.send(&reply)?;
        if end {
            s.close();
            return Ok(());
        }
    }
}

/// Promotion (§ 4.1): this node has refused gluons for lack of room, `gluon` is a
/// candidate, trusted enough (`R_coord`), and there is enough left to delegate.
fn promote(n: &Node, e: &mut State, gluon: PeerId) -> bool {
    let Some(c) = &n.cascade else { return false };
    let ok = e.refuses > 0
        && e.candidates.contains(&gluon)
        && e.scheduler.reputation(&gluon) >= c.threshold
        && e.scheduler.open_delegations() < c.coordinators
        && e.scheduler.need() >= 2 * n.fanout as u64;
    if ok {
        e.refuses = 0;
        e.candidates.remove(&gluon);
        println!("PROMOTION {}", gluon.hex());
    }
    ok
}

/// Removes the gluon from those present at the end of its connection.
struct Present<'a> {
    n: &'a Node,
    gluon: PeerId,
    channels: u32,
}

impl Drop for Present<'_> {
    fn drop(&mut self) {
        let mut e = self.n.state.lock().unwrap();
        let t = self.n.now();
        e.scheduler.departure(self.gluon, self.channels, t);
        e.candidates.remove(&self.gluon);
        self.n.cv.notify_all();
    }
}

/// Delegation open at the parent: taken back if the connection ends without an
/// accepted fusion pion.
struct Opened<'a> {
    n: &'a Node,
    coord: PeerId,
    number: u64,
    returned: Arc<AtomicBool>,
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        let mut e = self.n.state.lock().unwrap();
        // Returned: its mandate stays, it is a leaf of this node's tree.
        if self.returned.load(Ordering::SeqCst) {
            return;
        }
        e.sub.remove(&self.number);
        let t = self.n.now();
        let k = e.scheduler.take_back(self.number, t);
        e.dropped.insert(self.coord);
        e.restart = true;
        println!("TAKEN-BACK {} number={} nucleons={k}", self.coord.hex(), self.number);
        self.n.cv.notify_all();
    }
}

/// A coordinator asks for a delegation (§ 3.3 bis): the parent entrusts it with a
/// range, answers its reputation questions, renews the lease at each of its
/// messages, then audits its fusion pion (§ 5.6) before accepting it. Without news
/// during a lease, or if the connection drops before the acceptance, the range is
/// taken back. After the `End`, the connection stays open until the fold-back of
/// this node: it is used for the audits that come from above.
fn mandate(n: &Arc<Node>, mut s: Session, mut link: Option<Linked>) -> Result<(), Error> {
    let coord = s.peer();
    let cascade = n.cascade.as_ref().expect("checked by the caller");
    // A promoted coordinator comes back where it was a gluon: place within twice the
    // fanout.
    let room = Place::take(n, true);
    let opened = {
        let mut e = n.state.lock().unwrap();
        let refusal = if room.is_none() {
            Some("full")
        } else if e.clos || e.scheduler.is_banned(&coord) {
            Some("nothing to delegate")
        } else if e.scheduler.reputation(&coord) < cascade.threshold {
            Some("insufficient reputation to coordinate")
        } else if e.scheduler.open_delegations() >= cascade.coordinators {
            Some("enough coordinators")
        } else {
            None
        };
        let share = e.scheduler.nucleons().div_ceil(cascade.coordinators + 1);
        match refusal.map(Err).unwrap_or_else(|| e.scheduler.delegate(coord, share).ok_or("nothing to delegate")) {
            Ok((number, begin, end)) => {
                let (a, b) = (e.scheduler.nucleon(begin).a, e.scheduler.nucleon(end - 1).b);
                let returned = Arc::new(AtomicBool::new(false));
                Ok((Opened { n, coord, number, returned }, a, b, end - begin))
            }
            Err(reason) => Err(reason),
        }
    };
    let (opened, a, b, k) = match opened {
        Ok(o) => o,
        Err(reason) => {
            s.send(&Msg::Refusal { reason: reason.into() })?;
            return Ok(());
        }
    };
    let number = opened.number;
    let d = n.id.sign(DelegationBody {
        reaction_id: n.reaction_id,
        a,
        b,
        parent: n.id.peer_id(),
        child: coord,
        number,
        deadline_ms: n.lease_ms,
    });
    let mut chain = n.chain.clone();
    chain.push(d.clone());
    println!("DELEGATION {} number={number} a={a} b={b} nucleons={k}", coord.hex());
    s.send(&Msg::Delegation { chain, reaction: n.reaction.clone(), module: n.bytes.clone() })?;
    // Lease: one message at the latest every `lease_ms`, otherwise the range is taken
    // back.
    s.tcp().set_read_timeout(Some(Duration::from_millis(n.lease_ms.max(1))))?;
    let (mut reader, writer) = s.split()?;
    n.state.lock().unwrap().sub.insert(number, Sub { delegation: d, writer: writer.clone(), waiting: VecDeque::new() });
    // A list that arrived since the admission, before this connection was known to the guard.
    if let Some(m) = link.as_mut().and_then(Linked::news) {
        writer.send(&m)?;
    }
    // The fusion pion under audit and the drawn nucleons.
    let mut in_audit: Option<(FusionPion, Vec<usize>)> = None;
    loop {
        let m = match reader.receive::<Msg>() {
            Ok(m) => m,
            // Delegation returned: no more lease, the connection waits for the fold-back.
            Err(e)
                if opened.returned.load(Ordering::SeqCst)
                    && matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
            {
                reader.ping(None)?;
                continue;
            }
            Err(_) if opened.returned.load(Ordering::SeqCst) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        match m {
            Msg::Progress { .. } => {}
            Msg::Reputation { gluon } => {
                let mut e = n.state.lock().unwrap();
                // This gluon is in the branch: never drawn to recompute its leaves.
                e.scheduler.branch(number, gluon);
                let (reputation, banned) = (e.scheduler.reputation(&gluon), e.scheduler.is_banned(&gluon));
                if let Some(p) = &n.parent {
                    // Higher up too: the source holds the reputation (§ 5.2) and the
                    // branch.
                    e.relay_on.entry(gluon).or_default().insert(number);
                    let _ = p.send(&Msg::Reputation { gluon });
                }
                drop(e);
                writer.send(&Msg::ReputationReply { gluon, reputation, banned })?;
            }
            Msg::Orphans(pions) => {
                // Signed by their gluons: the coordinator only carries them.
                let mut e = n.state.lock().unwrap();
                for pion in pions.into_iter().take(ORPHANS_MAX) {
                    let revoked = n.member.as_ref().is_some_and(|m| m.is_revoked(&pion.body.gluon));
                    if !revoked && check(&pion) {
                        let t = n.now();
                        let _ = e.scheduler.give_back(pion.body.gluon, pion, t);
                    }
                }
                n.log(&mut e);
                n.cv.notify_all();
            }
            Msg::Fusion(pf) => {
                if pf.body.coordinator != coord || pf.body.reaction_id != n.reaction_id || !check(&pf) {
                    return Err(format!("invalid fusion pion from {}", coord.hex()).into());
                }
                let mut e = n.state.lock().unwrap();
                let t = n.now();
                let r = e.scheduler.fusion(number, (*pf).clone(), t);
                n.log(&mut e);
                n.cv.notify_all();
                match r.map_err(|r| format!("fusion pion refused: {r:?}"))? {
                    Intake::Accepted(_) => {
                        drop(e);
                        wait_resolution(n.clone(), number, opened.returned.clone(), writer.clone());
                    }
                    Intake::Audit(pos) => {
                        let a: Vec<u64> = pos.iter().map(|&i| e.scheduler.nucleon(i).a).collect();
                        println!("AUDIT {} number={number} nucleons={}", coord.hex(), a.len());
                        e.sub.get_mut(&number).expect("present").waiting.push_back(Waiting::Me);
                        drop(e);
                        in_audit = Some((*pf, pos));
                        writer.send(&Msg::Audit { a })?;
                    }
                }
            }
            Msg::Proofs(proofs) => {
                let who = n.state.lock().unwrap().sub.get_mut(&number).and_then(|s| s.waiting.pop_front());
                match who {
                    Some(Waiting::For(tx)) => {
                        let _ = tx.send(proofs);
                    }
                    Some(Waiting::Me) => {
                        let (pf, pos) = in_audit.take().ok_or("proofs without an audit")?;
                        audit(n, number, coord, &pf, &pos, proofs);
                        wait_resolution(n.clone(), number, opened.returned.clone(), writer.clone());
                    }
                    None => return Err("proofs not requested".into()),
                }
            }
            _ => return Err("unexpected message from a coordinator".into()),
        }
    }
}

/// Verifies the proofs of an audit (§ 5.6): each proven leaf goes to recomputation
/// outside the branch; a contradicted root is a proven fraud.
fn audit(n: &Node, number: u64, coord: PeerId, pf: &FusionPion, pos: &[usize], proofs: Vec<Proof>) {
    let v = NodeVerif(n);
    // Nucleons copied first: the verification (fusions) is done outside the lock.
    let ns: Vec<_> = {
        let e = n.state.lock().unwrap();
        pos.iter().map(|&i| e.scheduler.nucleon(i).clone()).collect()
    };
    let verdicts: Vec<Result<(Pion, Nucleon), PeerId>> = if proofs.len() != pos.len() {
        vec![Err(coord)]
    } else {
        ns.iter().zip(&proofs).map(|(x, p)| verify_proof(&v, &pf.body, &n.reaction, x.a, p)).collect()
    };
    let mut e = n.state.lock().unwrap();
    let t = n.now();
    for (k, r) in verdicts.into_iter().enumerate() {
        match r {
            Ok((pion, leaf)) => {
                // Its author belongs to the branch, even if the coordinator did not
                // declare it.
                e.scheduler.branch(number, pion.body.gluon);
                e.scheduler.leaf_proof(number, pos[k], pion, &leaf, t)
            }
            Err(c) => {
                println!("WRONG-PROOF {} number={number} nucleon={}", c.hex(), ns.get(k).map_or(0, |x| x.a));
                e.scheduler.fraud(number, c, t);
                break;
            }
        }
    }
    n.log(&mut e);
    n.cv.notify_all();
}

/// Waits for the outcome of the audit of delegation `number` and tells it to the
/// coordinator: `End` (then the connection stays until the fold-back), `Redo`, or
/// the connection cut (fraud: the range is already taken back).
fn wait_resolution(n: Arc<Node>, number: u64, returned: Arc<AtomicBool>, w: Writer) {
    std::thread::spawn(move || {
        let mut e = n.state.lock().unwrap();
        let resolution = loop {
            if let Some(i) = e.scheduler.resolution(number) {
                break i;
            }
            if e.folded {
                w.cut();
                return;
            }
            e = n.cv.wait_timeout(e, Duration::from_secs(1)).unwrap().0;
        };
        match resolution {
            Issue::Accepted(_) => {
                returned.store(true, Ordering::SeqCst);
                drop(e);
                if w.send(&Msg::End).is_err() {
                    return;
                }
                // Fold-back: the connection is still used for the audits from above.
                let mut e = n.state.lock().unwrap();
                while !e.folded {
                    e = n.cv.wait(e).unwrap();
                }
                drop(e);
                w.cut();
            }
            Issue::Fault(nuclear_core::scheduler::Fault::Gluons { gluons, .. }) => {
                drop(e);
                if w.send(&Msg::Redo { gluons }).is_err() {
                    w.cut();
                }
            }
            Issue::Fault(nuclear_core::scheduler::Fault::Coordinator(_)) => {
                e.restart = true;
                n.cv.notify_all();
                drop(e);
                w.cut();
            }
        }
    });
}

/// A compute channel of the node: the votes that no trusted gluon can give. The
/// node signs its pion like a gluon: it becomes a Merkle leaf.
pub fn compute(n: &Node) -> Result<(), String> {
    let mut e = n.state.lock().unwrap();
    loop {
        if e.finished() || e.abort {
            return Ok(());
        }
        let Some((i, lease, nucleon)) = e.scheduler.source_task() else {
            e = n.cv.wait(e).unwrap();
            continue;
        };
        drop(e);
        let r = n.runtime.execute(&n.module, &nucleon).map_err(|err| format!("node computation: {err}"))?;
        let pion = n.id.sign(PionBody {
            nucleon_id: nucleon.id(),
            result_hash: nuclear_core::hash(&r.output),
            result: InlineOrRef::Inline(r.output),
            fuel_used: r.fuel_used,
            outcome: r.outcome,
            gluon: n.id.peer_id(),
        });
        e = n.state.lock().unwrap();
        let t = n.now();
        e.scheduler.source_vote(i, lease, pion, t);
        n.log(&mut e);
        n.cv.notify_all();
    }
}

/// Photons at a growing interval until the end of the range (or its abandonment).
pub fn announce(n: &Node, addrs: &[String], port: u16, relay: Option<&RelayLink>) -> Result<(), Error> {
    let emitter = Emitter::new(port)?;
    let mut interval = Duration::from_secs(1);
    let mut seq = 0u64;
    let mut e = n.state.lock().unwrap();
    while !(e.finished() || e.abort) {
        e.restart = false;
        let info = ReactionInfo {
            id: n.reaction_id,
            module_id: n.reaction.module_id,
            need: e.scheduler.need(),
            room: n.fanout.saturating_sub(e.children) as u32,
        };
        drop(e);
        seq += 1;
        let photon = n.id.sign(PhotonBody {
            abi: ABI,
            emitter: n.id.peer_id(),
            role: n.role,
            mode: if n.member.is_some() { Mode::Private } else { Mode::Public },
            addrs: addrs.to_vec(),
            reactions: vec![info],
            seq,
            cert: n.member.as_ref().map(|m| m.cert().clone()),
        });
        if seq == 1 && n.role == Role::Source {
            // Entry point of a browser gluon, which does not pick up multicast (§ 6.2).
            match n.human {
                None => println!("LINK {}", nuclear_core::link(&photon)),
                Some(_) => cli::invite(&photon),
            }
        }
        // `nuclear run` is joined by its link only, never announced to the network.
        if n.human.is_none() {
            emitter.emit(&photon)?;
        }
        if let Some(r) = relay {
            r.publish(photon);
        }
        let (g, _) =
            n.cv.wait_timeout_while(n.state.lock().unwrap(), interval, |e| !(e.finished() || e.abort || e.restart))
                .unwrap();
        e = g;
        interval = if e.restart { Duration::from_secs(1) } else { (interval * 2).min(Duration::from_secs(60)) };
    }
    Ok(())
}
