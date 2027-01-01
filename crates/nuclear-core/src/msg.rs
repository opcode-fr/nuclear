//! Messages of the `/nuclear/1` protocol between a gluon and its source (or its
//! coordinator), in borsh, after the Noise handshake.
//!
//! The gluon speaks, the source answers (*pull* model, design § 4.2): `Hello` → `Welcome` |
//! `Refusal`, then `Return`s → `Beam` | `End`. No periodic message: without work, the source
//! holds its answer (`wait`) instead of letting the gluon poll.

use borsh::{BorshDeserialize, BorshSerialize};

use crate::{Beam, Credentials, Delegation, FusionPion, Hash32, PeerId, Photon, Pion, Proof, Reaction, Revocations};

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum Msg {
    /// Gluon → source: the reaction it wants to serve and its channels.
    Hello {
        abi: u16,
        reaction_id: Hash32,
        channels: u16,
    },
    /// Source → gluon: the module of the reaction (the gluon checks its hash).
    Welcome {
        module: Vec<u8>,
    },
    Refusal {
        reason: String,
    },
    /// Gluon → source: pions returned and number of nucleons wanted. `wait`: the gluon has
    /// nothing left in progress, the source may hold its answer until there is work (no
    /// polling).
    Return {
        pions: Vec<Pion>,
        wants: u16,
        wait: bool,
    },
    /// Source → gluon: may be empty if `wait` is false.
    Beam(Beam),
    /// Source → gluon: reaction finished, the connection closes.
    /// Parent → coordinator: fusion pion accepted, the delegation is closed.
    End,
    // --- Cascade (design § 3.3 bis, § 4.1). Variants added after the first ones: their
    // borsh numbers do not change (browser gluon).
    /// Coordinator → parent, first message: it asks for a delegation.
    Mandate {
        abi: u16,
        reaction_id: Hash32,
    },
    /// Parent → coordinator: the chain of delegations down to it (the last one is its own),
    /// the reaction (to redo the fission) and the module.
    Delegation {
        chain: Vec<Delegation>,
        reaction: Reaction,
        module: Vec<u8>,
    },
    /// Coordinator → gluon, instead of `Welcome`: the chain, which the gluon verifies up to
    /// the source before computing, and the module.
    DelegatedWelcome {
        chain: Vec<Delegation>,
        module: Vec<u8>,
    },
    /// Coordinator → parent: reputation of an arriving child (§ 5.2, kept by the source for
    /// its whole cascade).
    Reputation {
        gluon: PeerId,
    },
    /// Parent → coordinator: the answer.
    ReputationReply {
        gluon: PeerId,
        reputation: u32,
        banned: bool,
    },
    /// Coordinator → parent: it is making progress (renews the lease of the delegation).
    Progress {
        accepted: u64,
    },
    /// Coordinator → parent: its range is finished; the parent answers `End`.
    Fusion(Box<FusionPion>),
    /// Gluon → parent of a failed coordinator, instead of `Hello`: admitted even if the
    /// fanout is full (up to twice the limit), to return its pions and take up the range
    /// again (orphan child, § 4.1).
    OrphanHello {
        abi: u16,
        reaction_id: Hash32,
        channels: u16,
        from: PeerId,
    },
    /// Coordinator → parent: pions of orphan children outside its range (computed for a
    /// failed coordinator, § 4.1); signed by their gluons.
    Orphans(Vec<Pion>),
    // --- Audits and promotion (design § 5.6, § 4.1), cascade 3/3.
    /// Parent → coordinator, after its fusion pion or after the `End` (as long as the parent
    /// keeps the connection, § 4.1, fold-back): the nucleons it wants proof of, by the start
    /// `a` of their range.
    Audit {
        a: Vec<u64>,
    },
    /// Coordinator → parent: one proof per requested nucleon, in order.
    Proofs(Vec<Proof>),
    /// Parent → coordinator: leaves of its range were wrong (or from banned gluons); these
    /// `gluons` are banned, the range is to be redone without their unmeasured results, then
    /// a new fusion pion (§ 5.6, point 3: without demotion).
    Redo {
        gluons: Vec<PeerId>,
    },
    /// Gluon → node, after the welcome: volunteers to coordinate (native, reachable); it
    /// will be promoted if the node exceeds its fanout (§ 4.1).
    Candidate,
    /// Node → candidate gluon, instead of a beam: it is promoted; it comes back to ask for a
    /// delegation with `Mandate`.
    Promotion,
    // --- Private mode (design § 5.5).
    /// First message of each side, before any other: the node that connects, then the one
    /// that listens (or `Refusal`).
    Credentials(Box<Credentials>),
    /// Node → child, before a reply or at any time to a coordinator: a newer revocation list
    /// goes down the cascade this way.
    Revocations(Box<Revocations>),
}

/// Messages between a node and a relay (design § 6.4), in the node ↔ relay Noise session.
/// The first message of a connection says what it is:
///
/// - `Hello`: **control** connection. The relay answers `Welcome`; the node stays reachable
///   on it (`Incoming`), publishes its photons on it (`Publish`) and follows those of others
///   on it (`Follow`, then `Photon`s pushed by the relay).
/// - `Circuit { to }`: this connection becomes a circuit to `to`; the relay notifies `to`
///   with `Incoming`, which opens an `Accept` connection. After `Open` is sent to both ends,
///   the relay only copies binary WebSocket frames from one end to the other: the two nodes
///   do their own Noise handshake inside (end to end).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum Relay {
    Hello,
    /// Relay → node: the IP under which it sees the node. Different from the node's local
    /// address = NAT between them, hence a ping every 25 s (§ 6.6).
    Welcome {
        seen_ip: String,
    },
    /// Node → relay (control): its photon, pushed to those who follow it.
    Publish(Photon),
    /// Node → relay (control): push me the photons of `peer`.
    Follow {
        peer: PeerId,
    },
    /// Relay → node (control): latest photon of a followed peer.
    Photon(Photon),
    Circuit {
        to: PeerId,
    },
    /// Relay → node (control): `from` wants a circuit; answer by opening an
    /// `Accept { token }` connection (within 10 s).
    Incoming {
        token: Hash32,
        from: PeerId,
    },
    Accept {
        token: Hash32,
    },
    /// Relay → both ends: the circuit is established, what follows is opaque.
    Open,
    Refusal {
        reason: String,
    },
    /// Node → relay (control): "who coordinates this reaction?" (§ 6.2): push me the photons
    /// of the coordinators that announce it, those already known then the new ones.
    FollowReaction {
        reaction: Hash32,
    },
}
