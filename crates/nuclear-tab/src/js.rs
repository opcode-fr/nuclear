//! JavaScript binding (wasm-bindgen) of the browser node. No I/O here:
//! `demo/web/network.js` holds the links, the key, the channels and the directory.

use borsh::BorshDeserialize;
use nuclear_core::logbook::{Card, Invitation, MembershipBody, State, WorkOrder};
use nuclear_core::{InlineOrRef, PeerId, decode, encode};
use nuclear_net::Identity;
use wasm_bindgen::prelude::*;

pub(crate) fn ko(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

pub(crate) fn array<const N: usize>(o: &[u8]) -> Result<[u8; N], JsError> {
    o.try_into().map_err(|_| JsError::new("unexpected size"))
}

pub(crate) fn read<T: BorshDeserialize>(o: &[u8]) -> Result<T, JsError> {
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

/// Prefix of a checkpoint deposit (§ 4.9). A deposit of entries starts with their count
/// (4 bytes, little end): `nucl` would be 1.8 billion of them, so the two cannot be confused.
pub(crate) const CHECKPOINT: &[u8] = b"nuclear/1 checkpoint ";

/// The methods that both nodes share: π (one reaction) and the training (a chain, § 4.9).
macro_rules! common {
    ($t:ident) => {
        #[wasm_bindgen]
        impl $t {
            pub fn reaction(&mut self) -> String {
                nuclear_core::hex(&crate::Book::reaction_id(self.0.logbook()))
            }
            pub fn tick(&mut self, now: f64) {
                self.0.tick(now as u64)
            }
            pub fn root(&mut self, yes: bool) {
                self.0.root(yes)
            }
            pub fn link_opened(&mut self, peer: &[u8], initiator: bool) -> Result<u32, JsError> {
                self.0.link_opened(nuclear_core::PeerId(crate::js::array(peer)?), initiator).map_err(crate::js::ko)
            }
            pub fn link_closed(&mut self, link: u32) {
                self.0.link_closed(link)
            }
            pub fn frame(&mut self, link: u32, t: &[u8]) {
                self.0.frame(link, t)
            }
            pub fn signed(&mut self, sig: &[u8]) -> Result<(), JsError> {
                self.0.signed(array(sig)?).map_err(crate::js::ko)
            }
            pub fn done(&mut self, grain: u32, outcome: u8, output: Vec<u8>, fuel_used: u64) {
                let o = match outcome {
                    0 => nuclear_core::Outcome::Ok,
                    1 => nuclear_core::Outcome::OutOfFuel,
                    _ => nuclear_core::Outcome::Trap,
                };
                self.0.done(grain, o, output, fuel_used)
            }
            pub fn failed(&mut self, grain: u32) {
                self.0.failed(grain)
            }
            pub fn signal(&mut self, to: &[u8], bytes: Vec<u8>) -> Result<bool, JsError> {
                Ok(self.0.signal(nuclear_core::PeerId(crate::js::array(to)?), bytes))
            }
            pub fn connect_failed(&mut self) {
                self.0.connect_failed()
            }
            pub fn check_all(&mut self) {
                self.0.check_all()
            }

            /// A deposit from the directory. Unreadable: ignored, like a wrong entry.
            pub fn load(&mut self, deposit: &[u8]) -> bool {
                if let Some(c) = deposit.strip_prefix(crate::js::CHECKPOINT) {
                    return crate::js::read::<(u32, Vec<u8>)>(c).map(|(g, w)| self.0.adopt(g, w)).is_ok();
                }
                crate::js::read::<Vec<nuclear_core::logbook::Entry>>(deposit).map(|p| self.0.load(p)).is_ok()
            }
            /// Next deposit for the directory, of at most `max` entries (empty: it has everything);
            /// the entries first, then a checkpoint (§ 4.9) that they attest.
            pub fn deposit(&self, max: usize) -> Vec<u8> {
                let mut p = self.0.to_deposit();
                p.truncate(max);
                if !p.is_empty() {
                    return nuclear_core::encode(&p);
                }
                match self.0.checkpoint_to_deposit() {
                    Some((g, w)) => {
                        let w: Vec<u8> = w.iter().map(|&x| x as u8).collect();
                        [crate::js::CHECKPOINT, &nuclear_core::encode(&(g, w))].concat()
                    }
                    None => Vec::new(),
                }
            }
            /// The directory did write this deposit.
            pub fn deposited(&mut self, deposit: &[u8]) -> Result<(), JsError> {
                if let Some(c) = deposit.strip_prefix(crate::js::CHECKPOINT) {
                    self.0.checkpoint_deposited(crate::js::read::<(u32, Vec<u8>)>(c)?.0);
                    return Ok(());
                }
                self.0.deposited(&crate::js::read::<Vec<nuclear_core::logbook::Entry>>(deposit)?);
                Ok(())
            }

            pub fn action(&mut self) -> Option<crate::js::Action> {
                self.0.action().map(crate::js::Action::from)
            }
        }
    };
}
#[cfg(feature = "learn")]
pub(crate) use common;

#[wasm_bindgen]
pub struct Node(crate::Node);

common!(Node);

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
    pub fn input(&mut self) -> Vec<u8> {
        self.0.logbook().reaction().input.clone()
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
