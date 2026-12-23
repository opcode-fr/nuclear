//! JavaScript binding (wasm-bindgen) of the browser node. No I/O here:
//! `demo/web/network.js` holds the links, the key, the channels and the directory.

use borsh::BorshDeserialize;
use nuclear_core::logbook::{Card, Entry, Invitation, MembershipBody, State, WorkOrder};
use nuclear_core::{InlineOrRef, Outcome, PeerId, decode, encode, hex};
use nuclear_net::Identity;
use wasm_bindgen::prelude::*;

fn ko(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn array<const N: usize>(o: &[u8]) -> Result<[u8; N], JsError> {
    o.try_into().map_err(|_| JsError::new("unexpected size"))
}

fn read<T: BorshDeserialize>(o: &[u8]) -> Result<T, JsError> {
    decode(o).map_err(ko)
}

/// Card of a node, made with the secret of the invitation link: `seed (32) ‖ invitation`.
#[wasm_bindgen]
pub fn make_card(link: &[u8], gluon: &[u8]) -> Result<Vec<u8>, JsError> {
    let (seed, inv) = link.split_at_checked(32).ok_or_else(|| JsError::new("incomplete link"))?;
    let id = Identity::from_seed(array(seed)?);
    let invitation: Invitation = read(inv)?;
    if invitation.body.invitee != id.peer_id() {
        return Err(JsError::new("damaged invitation link"));
    }
    let membership = id.sign(MembershipBody { invitee: id.peer_id(), gluon: PeerId(array(gluon)?) });
    Ok(encode(&Card { invitation, membership }))
}

/// Fallback when WebCrypto does not offer Ed25519 (see nuclear-web, key.js).
#[wasm_bindgen]
pub fn sign_with_seed(seed: &[u8], bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    Ok(Identity::from_seed(array(seed)?).sign_bytes(bytes).to_vec())
}

#[wasm_bindgen]
pub fn seed_public(seed: &[u8]) -> Result<Vec<u8>, JsError> {
    Ok(Identity::from_seed(array(seed)?).peer_id().0.to_vec())
}

#[wasm_bindgen]
pub fn hash(o: &[u8]) -> Vec<u8> {
    nuclear_core::hash(o).to_vec()
}

#[wasm_bindgen]
pub struct Node(crate::Node);

#[wasm_bindgen]
impl Node {
    #[wasm_bindgen(constructor)]
    pub fn new(
        source: &[u8],
        work_order: &[u8],
        me: &[u8],
        card: &[u8],
        channels: u16,
        fanout: usize,
        random: u64,
    ) -> Result<Node, JsError> {
        let c: WorkOrder = read(work_order)?;
        let (source, me) = (PeerId(array(source)?), PeerId(array(me)?));
        crate::Node::new(source, &c, me, read(card)?, channels, fanout, random).map(Node).map_err(ko)
    }

    pub fn module_id(&mut self) -> Vec<u8> {
        self.0.logbook().reaction().module_id.to_vec()
    }
    pub fn reaction(&mut self) -> String {
        hex(&self.0.logbook().reaction().id())
    }
    pub fn input(&mut self) -> Vec<u8> {
        self.0.logbook().reaction().input.clone()
    }

    pub fn tick(&mut self, now: f64) {
        self.0.tick(now as u64)
    }
    pub fn root(&mut self, yes: bool) {
        self.0.root(yes)
    }
    pub fn link_opened(&mut self, peer: &[u8], initiator: bool) -> Result<u32, JsError> {
        self.0.link_opened(PeerId(array(peer)?), initiator).map_err(ko)
    }
    pub fn link_closed(&mut self, link: u32) {
        self.0.link_closed(link)
    }
    pub fn frame(&mut self, link: u32, t: &[u8]) {
        self.0.frame(link, t)
    }
    pub fn signed(&mut self, sig: &[u8]) -> Result<(), JsError> {
        self.0.signed(array(sig)?).map_err(ko)
    }
    pub fn done(&mut self, grain: u32, outcome: u8, output: Vec<u8>, fuel_used: u64) {
        let o = match outcome {
            0 => Outcome::Ok,
            1 => Outcome::OutOfFuel,
            _ => Outcome::Trap,
        };
        self.0.done(grain, o, output, fuel_used)
    }
    pub fn failed(&mut self, grain: u32) {
        self.0.failed(grain)
    }
    pub fn signal(&mut self, to: &[u8], bytes: Vec<u8>) -> Result<bool, JsError> {
        Ok(self.0.signal(PeerId(array(to)?), bytes))
    }
    pub fn connect_failed(&mut self) {
        self.0.connect_failed()
    }
    pub fn check_all(&mut self) {
        self.0.check_all()
    }

    /// A deposit from the directory. Unreadable: ignored, like a wrong entry.
    pub fn load(&mut self, deposit: &[u8]) -> bool {
        read::<Vec<Entry>>(deposit).map(|p| self.0.load(p)).is_ok()
    }
    /// Next deposit for the directory, of at most `max` entries (empty: it has everything).
    pub fn deposit(&self, max: usize) -> Vec<u8> {
        let mut p = self.0.to_deposit();
        p.truncate(max);
        if p.is_empty() { Vec::new() } else { encode(&p) }
    }
    /// The directory did write this deposit.
    pub fn deposited(&mut self, deposit: &[u8]) -> Result<(), JsError> {
        self.0.deposited(&read::<Vec<Entry>>(deposit)?);
        Ok(())
    }

    /// 1 byte per grain: 0 free, 1 a single receipt, 2 confirmed, 3 disputed; +4 if I contributed to it.
    pub fn grid(&mut self) -> Vec<u8> {
        let me = self.0.me();
        let states = self.0.logbook().tally().states.clone();
        let c = self.0.logbook();
        let mine = |i: usize| u8::from(c.receipts(i).iter().any(|p| p.body.gluon == me)) * 4;
        states
            .iter()
            .enumerate()
            .map(|(i, e)| {
                mine(i)
                    + match e {
                        State::Free => 0,
                        State::Single => 1,
                        State::Confirmed => 2,
                        State::Disputed => 3,
                    }
            })
            .collect()
    }
    /// nodes, channels, coordinators, root, children, participants, banned, refused, complete, control.
    pub fn state(&mut self) -> Vec<u32> {
        let (n, c, k) = self.0.network();
        let (r, e, f) = (self.0.is_root(), self.0.children(), self.0.refused_entries());
        let b = self.0.logbook().tally();
        let (a, x) = (b.authors.len(), b.banned.len());
        vec![n, c, k, r.into(), e as u32, a as u32, x as u32, f as u32, b.complete().into(), b.control().into()]
    }
    /// The results kept, end to end (empty until everything is done).
    pub fn results(&mut self) -> Vec<u8> {
        self.0.logbook().results().map(|r| r.concat()).unwrap_or_default()
    }

    pub fn action(&mut self) -> Option<Action> {
        self.0.action().map(Action::from)
    }
}

/// A flattened action: `kind` says which fields matter.
/// 1 Send (link, bytes), 2 Sign (bytes), 3 Close (link), 4 Connect (peer),
/// 5 Signal (peer, bytes), 6 Execute (link = grain, bytes = input, a, b, …), 7 Orphan.
#[wasm_bindgen]
#[derive(Default)]
pub struct Action {
    pub kind: u8,
    pub link: u32,
    pub a: u64,
    pub b: u64,
    pub fuel_max: u64,
    pub mem_max: u32,
    bytes: Vec<u8>,
    peer: Vec<u8>,
}

#[wasm_bindgen]
impl Action {
    pub fn bytes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
    pub fn peer(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.peer)
    }
}

impl From<crate::Action> for Action {
    fn from(a: crate::Action) -> Self {
        use crate::Action as A;
        let v = Action::default();
        match a {
            A::Send { link, bytes } => Action { kind: 1, link, bytes, ..v },
            A::Sign(bytes) => Action { kind: 2, bytes, ..v },
            A::Close { link } => Action { kind: 3, link, ..v },
            A::Connect { peer } => Action { kind: 4, peer: peer.0.to_vec(), ..v },
            A::Signal { from, bytes } => Action { kind: 5, peer: from.0.to_vec(), bytes, ..v },
            A::Execute { grain, nucleon: n } => Action {
                kind: 6,
                link: grain,
                a: n.a,
                b: n.b,
                fuel_max: n.fuel_max,
                mem_max: n.mem_max,
                bytes: if let InlineOrRef::Inline(o) = n.input { o } else { Vec::new() },
                ..v
            },
            A::Orphan => Action { kind: 7, ..v },
        }
    }
}
