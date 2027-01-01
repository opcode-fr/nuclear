//! Full browser node (design § 4.8): each tab computes, and can coordinate
//! those that attach below it. **Without I/O**: the JavaScript holds the direct
//! links (WebRTC), the key, the compute channels and the directory; this crate
//! receives events and returns [`Action`]s.
//!
//! Only one possible calculation: the **work order** signed by the source, whose key
//! the page knows. Nobody else can make this network compute. The state is
//! a [`Logbook`] of signed receipts, copied in every node.
//!
//! **Cascade**: a tree. The root is the tab that the directory designates as
//! the point of contact; it chooses the grains to compute from the logbook. A
//! node has at most `fanout` children; beyond that, it sends the newcomer to a
//! child, which becomes a coordinator. Each coordinator asks for work for
//! its whole branch, shares it out, and passes the receipts around. Unlike the
//! native cascade (§ 4.1), receipts go up one by one and not merged: the
//! logbook must keep them signed, and a grain lasts seconds, so the traffic
//! stays tiny. Everyone therefore checks every signature, without a Merkle audit.
//!
//! **Handover**: a child that loses its parent keeps its logbook, its branch and
//! its calculations in progress, and asks the directory again where to attach.
//!
//! A relayed message (introduction of two nodes) is routed through the tree;
//! identity always comes from the end-to-end Noise handshake, never from
//! what an intermediary says.

#[cfg(target_arch = "wasm32")]
mod js;
#[cfg(all(target_arch = "wasm32", feature = "learn"))]
mod js_learn;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;

use borsh::{BorshDeserialize, BorshSerialize};
use nuclear_core::learn::Chain;
use nuclear_core::logbook::{Card, Entry, Logbook, Refusal, WorkOrder, fingerprint};
use nuclear_core::{Hash32, InlineOrRef, Nucleon, Outcome, PeerId, Pion, PionBody, Signable, Signature, Signed, hash};
use nuclear_net::binding::{Binding, Channel, Handshake};

/// A grain handed out is taken back after this delay, even if the link still holds.
const LEASE_MS: u64 = 15 * 60_000;
/// Handshake, or visit of a node that we send elsewhere.
const WAIT_MS: u64 = 60_000;
const ENTRIES_PER_MESSAGE: usize = 200;
const MEMBERS_MAX: usize = 4096;
const SIGNAL_MAX: usize = 32 * 1024;
/// Generations between two checkpoints deposited in the directory (24 KB each, § 4.9).
const CHECKPOINT_EVERY: u32 = 8;

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum Message {
    /// First message from each side, after the Noise binding.
    Hello {
        reaction: Hash32,
        card: Box<Card>,
    },
    /// You are my child.
    Accept,
    /// I am full: go and see this node (I relay the introduction).
    To {
        peer: PeerId,
    },
    /// I could not reach this node: take me anyway.
    Insist,
    /// Fingerprints of the entries I have: send me the rest.
    Have(Vec<u64>),
    Entries(Vec<Entry>),
    /// Child → parent: its branch, itself included, with the channels of each.
    Members(Vec<(PeerId, u16)>),
    /// Child → parent: `n` more grains for my branch.
    Wants {
        n: u16,
    },
    Work {
        grains: Vec<u32>,
    },
    /// Introduction relayed through the tree.
    Signal {
        from: PeerId,
        to: PeerId,
        bytes: Vec<u8>,
    },
    /// Root → all: size of the network.
    Network {
        nodes: u32,
        channels: u32,
        coordinators: u32,
    },
    /// After the entries: the oldest generation kept and its weights, for a node far behind (§ 4.9).
    Checkpoint {
        g: u32,
        weights: Vec<u8>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Send {
        link: u32,
        bytes: Vec<u8>,
    },
    /// Answered by [`Node::signed`], in the order of the requests.
    Sign(Vec<u8>),
    Close {
        link: u32,
    },
    /// Open a link to this node (the introduction goes through [`Node::signal`]).
    Connect {
        peer: PeerId,
    },
    /// Introduction received for us.
    Signal {
        from: PeerId,
        bytes: Vec<u8>,
    },
    Execute {
        grain: u32,
        nucleon: Nucleon,
    },
    /// Parent lost: ask the directory where to attach.
    Orphan,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    /// Handshake or presentation in progress.
    Unknown,
    Parent,
    Child,
    /// This node is full and sends me elsewhere; it relays in the meantime.
    Guide,
    /// I send this node elsewhere; I relay in the meantime.
    Visitor,
}

enum Phase {
    Handshake(Box<Handshake>),
    /// Our signature has been requested; the peer's proof may arrive first.
    Proof(Binding, Option<Vec<u8>>),
    PeerProof(Binding),
    Open(Channel),
    Broken,
}

struct Link {
    phase: Phase,
    initiator: bool,
    expected: PeerId,
    room: Place,
    hello: bool,
    members: Vec<(PeerId, u16)>,
    wants: u32,
    deadline: u64,
}

enum Request {
    Proof(u32),
    Pion(PionBody),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Taker {
    Me,
    Link(u32),
}

/// A grain received from the parent, not yet shared out.
struct Pocketed {
    grain: usize,
    /// Receipts at the time of the loan: if others have come since, the grain may have lost its use.
    receipts: usize,
}

/// What a node keeps and judges: the logbook of one reaction (π, § 4.8), or the chain of
/// the generations of a training (§ 4.9).
pub trait Book {
    fn add(&mut self, p: Entry) -> Result<Option<usize>, Refusal>;
    fn missing(&self, known: &[u64]) -> Vec<Entry>;
    fn fingerprints(&self) -> Vec<u64>;
    fn valid_card(&self, c: &Card) -> bool;
    fn banned(&mut self) -> BTreeSet<PeerId>;
    fn is_banned(&mut self, g: &PeerId) -> bool {
        self.banned().contains(g)
    }
    /// Grain numbers below this bound may exist.
    fn grains(&self) -> usize;
    fn grain(&self, i: usize) -> Option<&Nucleon>;
    fn receipts(&self, i: usize) -> &[Pion];
    fn choose(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize>;
    /// A grain that holds this node back and that its parent may not see (§ 4.9).
    fn check(&mut self, _members: &[PeerId], _taken: &dyn Fn(usize) -> bool, _random: u64) -> Option<usize> {
        None
    }
    fn check_all(&mut self);
    /// What a node far behind can start again from (§ 4.9); none for one reaction.
    fn oldest(&self) -> Option<(u32, Vec<i8>)> {
        None
    }
    fn adopt(&mut self, _g: u32, _weights: Vec<i8>) -> bool {
        false
    }
    /// What two nodes must share to talk.
    fn reaction_id(&self) -> Hash32;
}

impl Book for Logbook {
    fn add(&mut self, p: Entry) -> Result<Option<usize>, Refusal> {
        Logbook::add(self, p)
    }
    fn missing(&self, known: &[u64]) -> Vec<Entry> {
        Logbook::missing(self, known)
    }
    fn fingerprints(&self) -> Vec<u64> {
        Logbook::fingerprints(self)
    }
    fn valid_card(&self, c: &Card) -> bool {
        Logbook::valid_card(self, c)
    }
    fn banned(&mut self) -> BTreeSet<PeerId> {
        self.tally().banned.clone()
    }
    fn is_banned(&mut self, g: &PeerId) -> bool {
        Logbook::is_banned(self, g)
    }
    fn grains(&self) -> usize {
        Logbook::grains(self)
    }
    fn grain(&self, i: usize) -> Option<&Nucleon> {
        Logbook::grain(self, i)
    }
    fn receipts(&self, i: usize) -> &[Pion] {
        Logbook::receipts(self, i)
    }
    fn choose(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        Logbook::choose(self, members, taken, random)
    }
    fn check_all(&mut self) {
        Logbook::check_all(self)
    }
    fn reaction_id(&self) -> Hash32 {
        self.reaction().id()
    }
}

impl Book for Chain {
    fn add(&mut self, p: Entry) -> Result<Option<usize>, Refusal> {
        Chain::add(self, p)
    }
    fn missing(&self, known: &[u64]) -> Vec<Entry> {
        Chain::missing(self, known)
    }
    fn fingerprints(&self) -> Vec<u64> {
        Chain::fingerprints(self)
    }
    fn valid_card(&self, c: &Card) -> bool {
        Chain::valid_card(self, c)
    }
    fn banned(&mut self) -> BTreeSet<PeerId> {
        Chain::banned(self).clone()
    }
    fn is_banned(&mut self, g: &PeerId) -> bool {
        Chain::is_banned(self, g)
    }
    fn grains(&self) -> usize {
        Chain::grains(self)
    }
    fn grain(&self, i: usize) -> Option<&Nucleon> {
        Chain::grain(self, i)
    }
    fn receipts(&self, i: usize) -> &[Pion] {
        Chain::receipts(self, i)
    }
    fn choose(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        Chain::choose(self, members, taken, random)
    }
    fn check(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        Chain::check(self, members, taken, random)
    }
    fn check_all(&mut self) {
        Chain::check_all(self)
    }
    fn oldest(&self) -> Option<(u32, Vec<i8>)> {
        let (g, w) = Chain::oldest(self);
        (g > 0).then(|| (g, w.to_vec()))
    }
    fn adopt(&mut self, g: u32, weights: Vec<i8>) -> bool {
        Chain::adopt(self, g, weights)
    }
    fn reaction_id(&self) -> Hash32 {
        self.work_order().body.reaction.id()
    }
}

pub struct Node<B: Book = Logbook> {
    me: PeerId,
    card: Card,
    logbook: B,
    reaction_id: Hash32,
    channels: u16,
    fanout: usize,
    root: bool,
    links: BTreeMap<u32, Link>,
    next_link: u32,
    requests: VecDeque<Request>,
    actions: VecDeque<Action>,
    /// Grains in progress in my branch.
    taken: BTreeMap<usize, (Taker, u64)>,
    pocket: Vec<Pocketed>,
    /// Grains requested from the parent, not yet received.
    requested: u32,
    busy: u16,
    /// Fingerprints of the entries the directory already has.
    deposited: BTreeSet<u64>,
    /// Generation of the last checkpoint deposited (§ 4.9).
    checkpoint_deposited: u32,
    network: (u32, u32, u32),
    random: u64,
    now: u64,
    refusal: u64,
}

fn err(m: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.into())
}

pub fn verify(p: &PeerId, bytes: &[u8], s: &Signature) -> bool {
    nuclear_net::verify_bytes(p, bytes, &s.0)
}

impl Node<Logbook> {
    /// `source`: the key that the page knows; any other work order is refused.
    pub fn new(
        source: PeerId,
        work_order: &WorkOrder,
        me: PeerId,
        card: Card,
        channels: u16,
        fanout: usize,
        random: u64,
    ) -> io::Result<Self> {
        let logbook = Logbook::new(work_order, source, me, verify)
            .ok_or_else(|| err("work order refused: not signed by the source"))?;
        Node::with(logbook, me, card, channels, fanout, random)
    }
}

impl Node<Chain> {
    /// A training (design § 4.9): `text` must be the one of the work order, `start` a
    /// checkpoint `(g, W_g)` read back from the directory, if any.
    #[allow(clippy::too_many_arguments)]
    pub fn learning(
        source: PeerId,
        work_order: &WorkOrder,
        me: PeerId,
        card: Card,
        text: Vec<u8>,
        start: Option<(u32, Vec<i8>)>,
        channels: u16,
        fanout: usize,
        random: u64,
    ) -> io::Result<Self> {
        let chain = Chain::new(work_order, source, me, verify, text, start)
            .ok_or_else(|| err("work order refused: not signed by the source, or another text"))?;
        Node::with(chain, me, card, channels, fanout, random)
    }
}

impl<B: Book> Node<B> {
    fn with(mut logbook: B, me: PeerId, card: Card, channels: u16, fanout: usize, random: u64) -> io::Result<Self> {
        if card.gluon() != me {
            return Err(err("card of another node"));
        }
        logbook.add(Entry::Card(card.clone())).map_err(|_| err("invitation refused"))?;
        Ok(Node {
            me,
            reaction_id: logbook.reaction_id(),
            deposited: BTreeSet::new(),
            checkpoint_deposited: 0,
            card,
            logbook,
            channels: channels.max(1),
            fanout: fanout.max(1),
            root: false,
            links: BTreeMap::new(),
            next_link: 0,
            requests: VecDeque::new(),
            actions: VecDeque::new(),
            taken: BTreeMap::new(),
            pocket: Vec::new(),
            requested: 0,
            busy: 0,
            network: (1, u32::from(channels.max(1)), 0),
            random,
            now: 0,
            refusal: 0,
        })
    }

    pub fn me(&self) -> PeerId {
        self.me
    }
    pub fn logbook(&mut self) -> &mut B {
        &mut self.logbook
    }
    pub fn action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }
    pub fn is_root(&self) -> bool {
        self.root
    }
    /// (nodes, channels, coordinators) of the network, as seen from the root.
    pub fn network(&self) -> (u32, u32, u32) {
        self.network
    }
    pub fn children(&self) -> usize {
        self.links.values().filter(|l| l.room == Place::Child).count()
    }
    pub fn parent(&self) -> Option<PeerId> {
        self.link_as(Place::Parent).map(|i| self.links[&i].expected)
    }
    pub fn refused_entries(&self) -> u64 {
        self.refusal
    }
    /// What the directory is missing; to be confirmed with [`Self::deposited`] once written.
    pub fn to_deposit(&self) -> Vec<Entry> {
        self.logbook.missing(&self.deposited.iter().copied().collect::<Vec<_>>())
    }
    pub fn deposited(&mut self, entries: &[Entry]) {
        self.deposited.extend(entries.iter().map(fingerprint));
    }

    fn link_as(&self, p: Place) -> Option<u32> {
        self.links.iter().find(|(_, l)| l.room == p).map(|(i, _)| *i)
    }

    // ---------------- events ----------------

    /// The directory designates me as the point of contact (or withdraws it).
    pub fn root(&mut self, yes: bool) {
        if yes == self.root {
            return;
        }
        self.root = yes;
        self.pocket.clear();
        self.requested = 0;
        if yes {
            for p in [Place::Parent, Place::Guide] {
                if let Some(i) = self.link_as(p) {
                    self.links.remove(&i);
                    self.actions.push_back(Action::Close { link: i });
                }
            }
        }
        self.take_census();
        self.pump();
    }

    /// A direct link is open with `expected` (checked by the handshake).
    pub fn link_opened(&mut self, expected: PeerId, initiator: bool) -> io::Result<u32> {
        self.next_link += 1;
        let i = self.next_link;
        let mut p = Box::new(Handshake::new(initiator)?);
        if initiator {
            self.actions.push_back(Action::Send { link: i, bytes: p.write()? });
        }
        self.links.insert(
            i,
            Link {
                phase: Phase::Handshake(p),
                initiator,
                expected,
                room: Place::Unknown,
                hello: false,
                members: Vec::new(),
                wants: 0,
                deadline: self.now + WAIT_MS,
            },
        );
        Ok(i)
    }

    /// The link dropped (or was closed by the peer).
    pub fn link_closed(&mut self, i: u32) {
        let Some(l) = self.links.remove(&i) else { return };
        self.taken.retain(|_, (q, _)| *q != Taker::Link(i));
        match l.room {
            Place::Parent => {
                self.pocket.clear();
                self.requested = 0;
                self.actions.push_back(Action::Orphan);
            }
            Place::Child => self.take_census(),
            Place::Guide if self.link_as(Place::Parent).is_none() => self.actions.push_back(Action::Orphan),
            _ => {}
        }
        self.pump();
    }

    fn break_link(&mut self, i: u32) {
        self.actions.push_back(Action::Close { link: i });
        self.link_closed(i);
    }

    /// Frame received on a link. An error only breaks this link.
    pub fn frame(&mut self, i: u32, t: &[u8]) {
        if self.links.contains_key(&i) && self.read(i, t).is_err() {
            self.break_link(i);
        }
        self.pump();
    }

    fn read(&mut self, i: u32, t: &[u8]) -> io::Result<()> {
        let l = self.links.get_mut(&i).expect("checked");
        match std::mem::replace(&mut l.phase, Phase::Broken) {
            Phase::Handshake(mut p) => {
                p.read(t)?;
                if !p.finished() && p.for_me() {
                    self.actions.push_back(Action::Send { link: i, bytes: p.write()? });
                }
                if p.finished() {
                    let li = p.finish()?;
                    self.actions.push_back(Action::Sign(li.to_sign()));
                    self.requests.push_back(Request::Proof(i));
                    l.phase = Phase::Proof(li, None);
                } else {
                    l.phase = Phase::Handshake(p);
                }
                Ok(())
            }
            Phase::Proof(li, None) => {
                l.phase = Phase::Proof(li, Some(t.to_vec()));
                Ok(())
            }
            Phase::PeerProof(li) => self.bind_peer(i, li, t),
            Phase::Open(mut c) => {
                let m = c.decrypt::<Message>(t)?;
                l.phase = Phase::Open(c);
                m.map_or(Ok(()), |m| self.message(i, m))
            }
            _ => Err(err("unexpected frame")),
        }
    }

    fn bind_peer(&mut self, i: u32, li: Binding, proof: &[u8]) -> io::Result<()> {
        let (channel, peer) = li.check(proof)?;
        let l = self.links.get_mut(&i).expect("checked");
        if peer != l.expected {
            return Err(err("this is not the expected node"));
        }
        l.phase = Phase::Open(channel);
        let m = Message::Hello { reaction: self.reaction_id, card: Box::new(self.card.clone()) };
        self.send(i, &m)
    }

    /// Signature for the oldest [`Action::Sign`] request.
    pub fn signed(&mut self, sig: [u8; 64]) -> io::Result<()> {
        match self.requests.pop_front().ok_or_else(|| err("signature without a request"))? {
            Request::Proof(i) => {
                let me = self.me;
                let Some(l) = self.links.get_mut(&i) else { return Ok(()) };
                let Phase::Proof(mut li, received) = std::mem::replace(&mut l.phase, Phase::Broken) else {
                    return Ok(());
                };
                self.actions.push_back(Action::Send { link: i, bytes: li.proof(&me, &sig)? });
                match received {
                    None => l.phase = Phase::PeerProof(li),
                    Some(p) => {
                        if self.bind_peer(i, li, &p).is_err() {
                            self.break_link(i);
                        }
                    }
                }
            }
            Request::Pion(body) => {
                self.receive(Entry::Receipt(Signed { body, sig: Signature(sig) }), None);
            }
        }
        self.pump();
        Ok(())
    }

    /// A channel has computed the grain.
    pub fn done(&mut self, grain: u32, outcome: Outcome, output: Vec<u8>, fuel_used: u64) {
        self.busy = self.busy.saturating_sub(1);
        if outcome == Outcome::Ok && self.logbook.grain(grain as usize).is_none() {
            // A generation set aside since (§ 4.9): the result belongs to no reaction any more.
            self.taken.remove(&(grain as usize));
        } else if let Some(n) = self.logbook.grain(grain as usize).filter(|_| outcome == Outcome::Ok) {
            let body = PionBody {
                nucleon_id: n.id(),
                result_hash: hash(&output),
                result: InlineOrRef::Inline(output),
                fuel_used,
                outcome,
                gluon: self.me,
            };
            self.actions.push_back(Action::Sign(body.signed_bytes()));
            self.requests.push_back(Request::Pion(body));
        } else {
            self.failed(grain);
        }
        self.pump();
    }

    /// The channel could not compute: this node is not fit to serve.
    pub fn failed(&mut self, grain: u32) {
        self.taken.remove(&(grain as usize));
        self.channels = 0;
        self.take_census();
    }

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        let stale: Vec<u32> = self
            .links
            .iter()
            .filter(|(_, l)| matches!(l.room, Place::Unknown | Place::Visitor) && l.deadline < now)
            .map(|(i, _)| *i)
            .collect();
        for i in stale {
            self.break_link(i);
        }
        self.taken.retain(|_, (q, e)| *q == Taker::Me || *e > now);
        self.pump();
    }

    /// A checkpoint from a link or the directory; ignored unless ahead and attested (§ 4.9).
    pub fn adopt(&mut self, g: u32, weights: Vec<u8>) -> bool {
        let ok = self.logbook.adopt(g, weights.into_iter().map(|x| x as i8).collect());
        if ok {
            self.pump();
        }
        ok
    }

    /// The checkpoint to deposit, if the directory's is `CHECKPOINT_EVERY` generations old.
    pub fn checkpoint_to_deposit(&self) -> Option<(u32, Vec<i8>)> {
        self.logbook.oldest().filter(|(g, _)| *g >= self.checkpoint_deposited + CHECKPOINT_EVERY)
    }
    pub fn checkpoint_deposited(&mut self, g: u32) {
        self.checkpoint_deposited = self.checkpoint_deposited.max(g);
    }

    /// Entries read back from the directory (resuming a calculation left by others).
    pub fn load(&mut self, entries: Vec<Entry>) {
        self.deposited(&entries);
        for p in entries {
            if self.logbook.add(p).is_err() {
                self.refusal += 1;
            }
        }
    }

    pub fn check_all(&mut self) {
        self.logbook.check_all();
        self.pump();
    }

    /// Introduction to pass through the tree; false if no link leads there.
    pub fn signal(&mut self, to: PeerId, bytes: Vec<u8>) -> bool {
        let m = Message::Signal { from: self.me, to, bytes };
        self.router(None, to, m)
    }

    /// `Connect` failed: the node that was sending us there takes us itself.
    pub fn connect_failed(&mut self) {
        match self.link_as(Place::Guide) {
            Some(g) => {
                let _ = self.send(g, &Message::Insist);
            }
            None if self.link_as(Place::Parent).is_none() => self.actions.push_back(Action::Orphan),
            None => {}
        }
    }

    // ---------------- messages ----------------

    fn send(&mut self, i: u32, m: &Message) -> io::Result<()> {
        let Some(Link { phase: Phase::Open(c), .. }) = self.links.get_mut(&i) else { return Err(err("link closed")) };
        for bytes in c.encrypt(m)? {
            self.actions.push_back(Action::Send { link: i, bytes });
        }
        Ok(())
    }

    fn router(&mut self, since: Option<u32>, to: PeerId, m: Message) -> bool {
        let leads = |l: &Link| l.expected == to || l.members.iter().any(|(p, _)| *p == to);
        let upwards = || self.link_as(Place::Parent).or_else(|| self.link_as(Place::Guide));
        let i = self.links.iter().find(|(_, l)| l.hello && leads(l)).map(|(i, _)| *i).or_else(upwards);
        i.filter(|i| Some(*i) != since).is_some_and(|i| self.send(i, &m).is_ok())
    }

    fn message(&mut self, i: u32, m: Message) -> io::Result<()> {
        let (room, hello, initiator, peer) = {
            let l = &self.links[&i];
            (l.room, l.hello, l.initiator, l.expected)
        };
        if !hello {
            let Message::Hello { reaction, card } = m else { return Err(err("Hello expected")) };
            if reaction != self.reaction_id || card.gluon() != peer || !self.logbook.valid_card(&card) {
                return Err(err("not invited, or another reaction"));
            }
            if card.invitation.body.expires * 1000 < self.now || self.logbook.is_banned(&peer) {
                return Err(err("expired invitation or banned node"));
            }
            self.links.get_mut(&i).expect("present").hello = true;
            self.receive(Entry::Card(*card), Some(i));
            if !initiator {
                self.welcome(i, self.fanout)?;
            }
            return Ok(());
        }
        match (room, m) {
            (Place::Unknown | Place::Guide, Message::Accept) if initiator => {
                for p in [Place::Parent, Place::Guide] {
                    if let Some(g) = self.link_as(p).filter(|g| *g != i) {
                        self.links.remove(&g);
                        self.actions.push_back(Action::Close { link: g });
                    }
                }
                self.links.get_mut(&i).expect("present").room = Place::Parent;
                self.root = false;
                self.pocket.clear();
                self.requested = 0;
                self.send(i, &Message::Members(self.branch()))?;
                self.send(i, &Message::Have(self.logbook.fingerprints()))
            }
            (Place::Unknown, Message::To { peer }) if initiator => {
                if let Some(g) = self.link_as(Place::Guide) {
                    self.links.remove(&g);
                    self.actions.push_back(Action::Close { link: g });
                }
                self.links.get_mut(&i).expect("present").room = Place::Guide;
                self.actions.push_back(Action::Connect { peer });
                Ok(())
            }
            (Place::Visitor, Message::Insist) => self.welcome(i, 2 * self.fanout),
            (Place::Parent | Place::Child, Message::Have(e)) => {
                for p in self.logbook.missing(&e).chunks(ENTRIES_PER_MESSAGE) {
                    self.send(i, &Message::Entries(p.to_vec()))?;
                }
                if let Some((g, w)) = self.logbook.oldest() {
                    self.send(i, &Message::Checkpoint { g, weights: w.iter().map(|&x| x as u8).collect() })?;
                }
                Ok(())
            }
            (Place::Parent | Place::Child, Message::Checkpoint { g, weights }) => {
                self.adopt(g, weights);
                Ok(())
            }
            (Place::Parent | Place::Child, Message::Entries(ps)) => {
                for p in ps {
                    self.receive(p, Some(i));
                }
                Ok(())
            }
            (Place::Child, Message::Members(m)) => {
                if m.len() > MEMBERS_MAX || m.iter().any(|(p, _)| *p == self.me) {
                    return Err(err("invalid branch (loop)"));
                }
                self.links.get_mut(&i).expect("present").members = m;
                self.take_census();
                Ok(())
            }
            (Place::Child, Message::Wants { n }) => {
                let l = self.links.get_mut(&i).expect("present");
                l.wants = (l.wants + u32::from(n)).min(1 << 12);
                Ok(())
            }
            (Place::Parent, Message::Work { grains }) => {
                self.requested = self.requested.saturating_sub(grains.len() as u32);
                for g in grains {
                    // A grain of a generation not closed here yet (§ 4.9) waits in the pocket.
                    let grain = g as usize;
                    if self.pocket.len() < MEMBERS_MAX {
                        self.pocket.push(Pocketed { grain, receipts: self.logbook.receipts(grain).len() });
                    }
                }
                Ok(())
            }
            (_, Message::Signal { from, to, bytes }) => {
                if bytes.len() > SIGNAL_MAX {
                    return Err(err("introduction too big"));
                }
                if to == self.me {
                    self.actions.push_back(Action::Signal { from, bytes });
                } else {
                    self.router(Some(i), to, Message::Signal { from, to, bytes });
                }
                Ok(())
            }
            (Place::Parent, Message::Network { nodes, channels, coordinators }) => {
                self.network = (nodes, channels, coordinators);
                self.broadcast_network();
                Ok(())
            }
            // Normal crossings: an order from a parent we left, late work.
            (Place::Guide | Place::Visitor, _) => Ok(()),
            _ => Err(err("unexpected message")),
        }
    }

    /// A newcomer: a child if there is room left, otherwise sent to the smallest branch.
    fn welcome(&mut self, i: u32, limit: usize) -> io::Result<()> {
        let peer = self.links[&i].expected;
        // The same node comes back (link dropped on one side only): the old link is worth nothing now.
        let old: Vec<u32> =
            self.links.iter().filter(|(j, l)| **j != i && l.hello && l.expected == peer).map(|(j, _)| *j).collect();
        for j in old {
            self.break_link(j);
        }
        let to =
            self.links.values().filter(|l| l.room == Place::Child).min_by_key(|l| l.members.len()).map(|l| l.expected);
        match to {
            Some(peer) if self.children() >= limit => {
                let l = self.links.get_mut(&i).expect("present");
                l.room = Place::Visitor;
                l.deadline = self.now + WAIT_MS;
                self.send(i, &Message::To { peer })
            }
            _ => {
                let l = self.links.get_mut(&i).expect("present");
                l.room = Place::Child;
                l.members = vec![(peer, 0)];
                self.send(i, &Message::Accept)?;
                self.send(i, &Message::Have(self.logbook.fingerprints()))?;
                self.take_census();
                Ok(())
            }
        }
    }

    /// An entry, from here or from a link: kept if it is new and correct, then passed on to the others.
    fn receive(&mut self, p: Entry, since: Option<u32>) {
        match self.logbook.add(p.clone()) {
            Err(_) => self.refusal += 1,
            Ok(None) => {}
            Ok(Some(g)) => {
                // My own calculation in progress stays mine: it will serve as a check.
                let mine = matches!(&p, Entry::Receipt(r) if r.body.gluon == self.me);
                if mine || !matches!(self.taken.get(&g), Some((Taker::Me, _))) {
                    self.taken.remove(&g);
                }
                let others: Vec<u32> = self
                    .links
                    .iter()
                    .filter(|(i, l)| Some(**i) != since && matches!(l.room, Place::Parent | Place::Child))
                    .map(|(i, _)| *i)
                    .collect();
                for i in others {
                    let _ = self.send(i, &Message::Entries(vec![p.clone()]));
                }
            }
        }
    }

    // ---------------- cascade ----------------

    fn branch(&self) -> Vec<(PeerId, u16)> {
        let children = self.links.values().filter(|l| l.room == Place::Child);
        std::iter::once((self.me, self.channels)).chain(children.flat_map(|l| l.members.iter().copied())).collect()
    }

    /// My branch has changed: tell my parent, or everyone if I am the root.
    fn take_census(&mut self) {
        let b = self.branch();
        if let Some(p) = self.link_as(Place::Parent) {
            let _ = self.send(p, &Message::Members(b));
        } else {
            let children = self.links.values().filter(|l| l.room == Place::Child);
            // Coordinators below the root: its children that have a branch themselves.
            let coords = children.filter(|l| l.members.len() > 1).count() as u32;
            self.network = (b.len() as u32, b.iter().map(|(_, c)| u32::from(*c)).sum(), coords);
            self.broadcast_network();
        }
    }

    fn broadcast_network(&mut self) {
        let (nodes, channels, coordinators) = self.network;
        let e: Vec<u32> = self.links.iter().filter(|(_, l)| l.room == Place::Child).map(|(i, _)| *i).collect();
        for i in e {
            let _ = self.send(i, &Message::Network { nodes, channels, coordinators });
        }
    }

    /// A grain for one of `members`: the root chooses it from the logbook,
    /// a coordinator from what its parent handed to it.
    fn take(&mut self, members: &[PeerId]) -> Option<usize> {
        // xorshift: spreads the draws, no security role; the seed comes from crypto.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        if self.root {
            let taken = &self.taken;
            return self.logbook.choose(members, &|i| taken.contains_key(&i), self.random);
        }
        let k = self.pocket.iter().position(|e| {
            if self.logbook.grain(e.grain).is_none() {
                return false;
            }
            let r = self.logbook.receipts(e.grain);
            members.iter().any(|m| r.iter().all(|p| p.body.gluon != *m))
        });
        match k {
            Some(k) => Some(self.pocket.remove(k).grain),
            None => {
                let taken = &self.taken;
                self.logbook.check(members, &|i| taken.contains_key(&i), self.random)
            }
        }
    }

    /// Shares out what can be: my channels, then my children, then asks the parent.
    fn pump(&mut self) {
        let banned: Vec<u32> = {
            let b = self.logbook.banned();
            self.links.iter().filter(|(_, l)| l.hello && b.contains(&l.expected)).map(|(i, _)| *i).collect()
        };
        for i in banned {
            self.actions.push_back(Action::Close { link: i });
            // Without going back through `link_closed`, which would call `pump` again.
            let l = self.links.remove(&i).expect("present");
            self.taken.retain(|_, (q, _)| *q != Taker::Link(i));
            if l.room == Place::Parent {
                self.actions.push_back(Action::Orphan);
            }
            self.take_census();
        }
        let logbook = &self.logbook;
        self.pocket.retain(|e| match logbook.grain(e.grain) {
            Some(_) => logbook.receipts(e.grain).len() == e.receipts,
            None => e.grain >= logbook.grains(),
        });
        let deadline = self.now + LEASE_MS;
        while self.busy < self.channels {
            let Some(g) = self.take(&[self.me]) else { break };
            let Some(nucleon) = self.logbook.grain(g).cloned() else { break };
            self.busy += 1;
            self.taken.insert(g, (Taker::Me, deadline));
            self.actions.push_back(Action::Execute { grain: g as u32, nucleon });
        }
        let children: Vec<u32> =
            self.links.iter().filter(|(_, l)| l.room == Place::Child && l.wants > 0).map(|(i, _)| *i).collect();
        for i in children {
            let members: Vec<PeerId> = self.links[&i].members.iter().filter(|(_, c)| *c > 0).map(|(p, _)| *p).collect();
            let mut grains = Vec::new();
            while self.links[&i].wants > 0 {
                let Some(g) = self.take(&members) else { break };
                self.taken.insert(g, (Taker::Link(i), deadline));
                self.links.get_mut(&i).expect("present").wants -= 1;
                grains.push(g as u32);
            }
            if !grains.is_empty() {
                let _ = self.send(i, &Message::Work { grains });
            }
        }
        self.ask();
    }

    /// Enough to keep my branch busy, plus one grain ahead per node.
    fn ask(&mut self) {
        let Some(p) = self.link_as(Place::Parent) else { return };
        let b = self.branch();
        let target: u32 = b.iter().map(|(_, c)| u32::from(*c) + u32::from(*c > 0)).sum();
        let ai = self.taken.len() as u32 + self.pocket.len() as u32 + self.requested;
        let n = target.saturating_sub(ai).min(1 << 12) as u16;
        if n > 0 && self.send(p, &Message::Wants { n }).is_ok() {
            self.requested += u32::from(n);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_learn;
