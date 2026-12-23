//! Browser gluon of Nuclear (design § 6.1, § 9).
//!
//! This crate is the **I/O-free protocol** of the gluon: [`Gluon`] receives
//! events (WebSocket open, frame received, signature done, nucleon computed) and
//! returns [`Action`]s (frame to send, bytes to sign, module to load, nucleon to
//! compute). The I/O lives in JavaScript (`web/`): the browser's WebSocket in a
//! dedicated worker, the Ed25519 key in WebCrypto (non extractable, IndexedDB as
//! fallback, Q5), one Web Worker per channel.
//! The handshake and the identity binding are those of the native side
//! ([`nuclear_net::binding`]): same code, same bytes.
//!
//! Same loop as the native gluon (`nuclear-node`, `gluon.rs`): `Hello`,
//! `Welcome`, then `Return`s (signed pions + nucleons wanted, `2c` at most in
//! progress) until `End`. A WebCrypto signature is asynchronous: a computed pion
//! waits for its signature before leaving.
//!
//! Through a relay (`relay+wss://…` address of the photon, design § 6.4): a first
//! Noise handshake with the relay (whose `PeerId` is in the signed photon), the
//! `Circuit` request, then, after `Open`, the end-to-end handshake with the source
//! in the same WebSocket.

#[cfg(target_arch = "wasm32")]
mod js;

use std::collections::{BTreeMap, VecDeque};
use std::io;

use nuclear_core::msg::{Msg, Relay};
use nuclear_core::{
    ABI, Hash32, INLINE_MAX, InlineOrRef, Nucleon, Outcome, PeerId, PhotonBody, Pion, PionBody, ReactionInfo, Role,
    Signature, Signed, hash,
};
use nuclear_net::binding::{Binding, Channel, Handshake};

/// Memory pages at most that a gluon agrees to give to a nucleon (64 MiB), as in native.
pub const MEM_MAX: u32 = 1024;
pub const CHANNELS_MAX: u16 = 256;

/// What the JavaScript must do, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Binary WebSocket frame to send.
    Send(Vec<u8>),
    /// Bytes to sign with the gluon's key; reply: [`Gluon::signed`],
    /// in the order of the requests.
    Sign(Vec<u8>),
    /// Verified module (hash = `module_id` of the photon): to load into the channels.
    Module(Vec<u8>),
    /// Nucleon to compute; reply: [`Gluon::done`] or [`Gluon::failed`].
    Execute { tag: u32, nucleon: Nucleon },
    /// Reaction finished: close the connection and the channels.
    End { pions: u64 },
}

enum State {
    /// Waiting for the WebSocket to open.
    Connecting,
    Handshake(Box<Handshake>),
    /// The signature of our identity proof is requested.
    Proof(Binding),
    /// Our proof is sent, we wait for the peer's (relay or source).
    PeerProof(Binding),
    /// `Circuit` requested from the relay, we wait for `Open`.
    Circuit(Channel),
    /// `Hello` sent, we wait for `Welcome`.
    Hello(Channel),
    Loop(Loop),
    Finished,
    /// Error: nothing is accepted any more.
    Broken,
}

struct Loop {
    channel: Channel,
    /// Nucleons entrusted to the channels, by tag.
    in_progress: BTreeMap<u32, Hash32>,
    /// Computed pions waiting for their signature, in the order of the requests.
    to_sign: VecDeque<PionBody>,
    signed: Vec<Pion>,
    /// A `Return` is sent: we wait for the reply before sending another one.
    waiting: Option<u16>,
    sent: u64,
    tag: u32,
}

/// A browser gluon that serves the reaction of a `nuclear:` link.
pub struct Gluon {
    source: PeerId,
    reaction: ReactionInfo,
    url: String,
    /// Relay to go through; `None` once the circuit is open, or when direct.
    relay: Option<PeerId>,
    me: PeerId,
    channels: u16,
    state: State,
    actions: VecDeque<Action>,
}

fn err(m: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.into())
}

/// Decodes and verifies a `nuclear:` link: a photon from a source, signed, with
/// an open reaction and an address reachable by a browser. Also returns the
/// relay to go through, if there is one.
///
/// Preference: `relay+wss://` (Internet, page in `https://`), then
/// `relay+ws://` and `ws://` (trials on the local network, page in `http://`).
pub fn read_link(link: &str) -> io::Result<(PhotonBody, ReactionInfo, String, Option<PeerId>)> {
    let p = nuclear_core::from_link(link).ok_or_else(|| err("unreadable nuclear: link"))?;
    if !nuclear_net::check(&p) {
        return Err(err("link: badly signed photon"));
    }
    if p.body.abi != ABI || p.body.role != Role::Source {
        return Err(err("link: photon from a /nuclear/1 source expected"));
    }
    let r = p.body.reactions.iter().find(|r| r.need > 0).ok_or_else(|| err("link: no open reaction"))?;
    let via_relay = |schema: &str| {
        p.body.addrs.iter().find_map(|a| {
            nuclear_core::parse_relay_address(a)
                .filter(|(u, _)| u.starts_with(schema))
                .map(|(u, rid)| (u.to_string(), Some(rid)))
        })
    };
    let direct = || p.body.addrs.iter().find(|a| a.starts_with("ws://")).map(|a| (a.clone(), None));
    let (url, relay) = via_relay("wss://")
        .or_else(|| via_relay("ws://"))
        .or_else(direct)
        .ok_or_else(|| err("link: no address reachable by a browser"))?;
    Ok((p.body.clone(), r.clone(), url, relay))
}

impl Gluon {
    /// `me`: Ed25519 public key of the gluon (its `PeerId`).
    pub fn new(link: &str, me: PeerId, channels: u16) -> io::Result<Self> {
        let (photon, reaction, url, relay) = read_link(link)?;
        Ok(Gluon {
            source: photon.emitter,
            reaction,
            url,
            relay,
            me,
            channels: channels.clamp(1, CHANNELS_MAX),
            state: State::Connecting,
            actions: VecDeque::new(),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn source(&self) -> PeerId {
        self.source
    }

    pub fn reaction(&self) -> &ReactionInfo {
        &self.reaction
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Next action to do, if there is one.
    pub fn action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    pub fn finished(&self) -> bool {
        matches!(self.state, State::Finished)
    }

    /// The WebSocket is open: the handshake starts (we initiate).
    pub fn opened(&mut self) -> io::Result<()> {
        self.guard(|g| {
            let State::Connecting = g.state else { return Err(err("unexpected opening")) };
            let mut p = Box::new(Handshake::new(true)?);
            g.actions.push_back(Action::Send(p.write()?));
            g.state = State::Handshake(p);
            Ok(())
        })
    }

    /// A binary WebSocket frame has arrived.
    pub fn frame(&mut self, t: &[u8]) -> io::Result<()> {
        self.guard(|g| match std::mem::replace(&mut g.state, State::Broken) {
            State::Handshake(mut p) => {
                p.read(t)?;
                if !p.finished() && p.for_me() {
                    g.actions.push_back(Action::Send(p.write()?));
                }
                if p.finished() {
                    // Our identity proof: signed by the gluon's key (WebCrypto).
                    let l = p.finish()?;
                    g.actions.push_back(Action::Sign(l.to_sign()));
                    g.state = State::Proof(l);
                } else {
                    g.state = State::Handshake(p);
                }
                Ok(())
            }
            State::PeerProof(l) if g.relay.is_some() => {
                let (mut channel, peer) = l.check(t)?;
                if Some(peer) != g.relay {
                    return Err(err("the relay does not have the PeerId of the link"));
                }
                g.send(&mut channel, &Relay::Circuit { to: g.source })?;
                g.state = State::Circuit(channel);
                Ok(())
            }
            State::Circuit(mut channel) => {
                match channel.decrypt::<Relay>(t)? {
                    None => g.state = State::Circuit(channel),
                    Some(Relay::Open) => {
                        // The circuit is open: end-to-end handshake with the source.
                        g.relay = None;
                        let mut p = Box::new(Handshake::new(true)?);
                        g.actions.push_back(Action::Send(p.write()?));
                        g.state = State::Handshake(p);
                    }
                    Some(Relay::Refusal { reason }) => return Err(err(format!("relay: {reason}"))),
                    Some(_) => return Err(err("unexpected reply from the relay")),
                }
                Ok(())
            }
            State::PeerProof(l) => {
                let (mut channel, peer) = l.check(t)?;
                // The photon only says where to knock: the identity comes from the handshake.
                if peer != g.source {
                    return Err(err("the peer is not the source of the link"));
                }
                let hello = Msg::Hello { abi: ABI, reaction_id: g.reaction.id, channels: g.channels };
                g.send(&mut channel, &hello)?;
                g.state = State::Hello(channel);
                Ok(())
            }
            State::Hello(mut channel) => {
                let Some(m) = channel.decrypt::<Msg>(t)? else {
                    g.state = State::Hello(channel);
                    return Ok(());
                };
                match m {
                    Msg::Welcome { module } => {
                        if hash(&module) != g.reaction.module_id {
                            return Err(err("wrong module hash"));
                        }
                        g.actions.push_back(Action::Module(module));
                        let b = Loop {
                            channel,
                            in_progress: BTreeMap::new(),
                            to_sign: VecDeque::new(),
                            signed: Vec::new(),
                            waiting: None,
                            sent: 0,
                            tag: 0,
                        };
                        g.state = State::Loop(b);
                        g.give_back()
                    }
                    Msg::End => {
                        g.actions.push_back(Action::End { pions: 0 });
                        g.state = State::Finished;
                        Ok(())
                    }
                    Msg::Refusal { reason } => Err(err(format!("refused: {reason}"))),
                    _ => Err(err("unexpected reply to Hello")),
                }
            }
            State::Loop(mut b) => {
                let Some(m) = b.channel.decrypt::<Msg>(t)? else {
                    g.state = State::Loop(b);
                    return Ok(());
                };
                let wants = b.waiting.take().ok_or_else(|| err("message without a request"))?;
                match m {
                    Msg::Beam(f) => {
                        if f.nucleons.len() > wants as usize {
                            return Err(err("beam bigger than requested"));
                        }
                        for n in f.nucleons {
                            if n.module_id != g.reaction.module_id || n.abi != ABI || n.mem_max > MEM_MAX {
                                return Err(err("nucleon outside the reaction or out of bounds"));
                            }
                            // Input by reference (not handled yet, § 10, Q3) or too big: no
                            // pion, the lease will expire (as in native).
                            if !matches!(&n.input, InlineOrRef::Inline(i) if i.len() <= INLINE_MAX) {
                                continue;
                            }
                            b.tag = b.tag.wrapping_add(1);
                            b.in_progress.insert(b.tag, n.id());
                            g.actions.push_back(Action::Execute { tag: b.tag, nucleon: n });
                        }
                        g.state = State::Loop(b);
                        g.give_back()
                    }
                    Msg::End => {
                        // The channels in progress are abandoned: their results would be thrown away.
                        g.actions.push_back(Action::End { pions: b.sent });
                        g.state = State::Finished;
                        Ok(())
                    }
                    _ => Err(err("unexpected reply to Return")),
                }
            }
            State::Finished => {
                g.state = State::Finished;
                Ok(())
            }
            _ => Err(err("unexpected frame")),
        })
    }

    /// Signature of the bytes of the oldest [`Action::Sign`] request.
    pub fn signed(&mut self, sig: [u8; 64]) -> io::Result<()> {
        self.guard(|g| match std::mem::replace(&mut g.state, State::Broken) {
            State::Proof(mut l) => {
                g.actions.push_back(Action::Send(l.proof(&g.me, &sig)?));
                g.state = State::PeerProof(l);
                Ok(())
            }
            State::Loop(mut b) => {
                let body = b.to_sign.pop_front().ok_or_else(|| err("signature without a request"))?;
                b.signed.push(Signed { body, sig: Signature(sig) });
                g.state = State::Loop(b);
                g.give_back()
            }
            State::Finished => {
                g.state = State::Finished;
                Ok(())
            }
            _ => Err(err("unexpected signature")),
        })
    }

    /// A channel has computed the nucleon `tag`.
    pub fn done(&mut self, tag: u32, outcome: Outcome, output: Vec<u8>, fuel_used: u64) -> io::Result<()> {
        self.guard(|g| {
            let me = g.me;
            let Some(b) = g.work_loop() else { return Ok(()) };
            let nucleon_id = b.in_progress.remove(&tag).ok_or_else(|| err("unknown tag"))?;
            let body = PionBody {
                nucleon_id,
                result_hash: hash(&output),
                result: InlineOrRef::Inline(output),
                fuel_used,
                outcome,
                gluon: me,
            };
            g.actions.push_back(Action::Sign(nuclear_core::Signable::signed_bytes(&body)));
            g.work_loop().expect("loop").to_sign.push_back(body);
            Ok(())
        })
    }

    /// A channel could not compute the nucleon `tag` (input or memory out of
    /// bounds): no pion, the lease will expire (as in native).
    pub fn failed(&mut self, tag: u32) -> io::Result<()> {
        self.guard(|g| {
            let Some(b) = g.work_loop() else { return Ok(()) };
            b.in_progress.remove(&tag).ok_or_else(|| err("unknown tag"))?;
            g.give_back()
        })
    }

    fn work_loop(&mut self) -> Option<&mut Loop> {
        match &mut self.state {
            State::Loop(b) => Some(b),
            _ => None,
        }
    }

    /// Sends a `Return` as soon as possible: no reply awaited, no signature in
    /// flight, and pions ready or nothing left in progress.
    fn give_back(&mut self) -> io::Result<()> {
        let two_c = 2 * self.channels;
        let State::Loop(b) = &mut self.state else { return Ok(()) };
        if b.waiting.is_some() || !b.to_sign.is_empty() || (b.signed.is_empty() && !b.in_progress.is_empty()) {
            return Ok(());
        }
        let wants = two_c - b.in_progress.len() as u16;
        let pions = std::mem::take(&mut b.signed);
        b.sent += pions.len() as u64;
        let m = Msg::Return { pions, wants, wait: b.in_progress.is_empty() };
        for t in b.channel.encrypt(&m)? {
            self.actions.push_back(Action::Send(t));
        }
        b.waiting = Some(wants);
        Ok(())
    }

    fn send<T: borsh::BorshSerialize>(&mut self, channel: &mut Channel, m: &T) -> io::Result<()> {
        for t in channel.encrypt(m)? {
            self.actions.push_back(Action::Send(t));
        }
        Ok(())
    }

    /// An error breaks the gluon: no action comes out of it any more.
    fn guard(&mut self, f: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<()> {
        if matches!(self.state, State::Broken) {
            return Err(err("gluon broken by a previous error"));
        }
        let r = f(self);
        if r.is_err() {
            self.state = State::Broken;
            self.actions.clear();
        }
        r
    }
}
