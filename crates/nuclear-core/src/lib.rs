//! Core of Nuclear: the formats of the design (§ 3), their canonical encoding and the
//! source's scheduler. No I/O, no clock, no randomness: the time (milliseconds) and the draw
//! secret are supplied by the caller.
//!
//! Rule of the formats (design § 3.2): every hashed or signed object is encoded in borsh,
//! without floats or `HashMap` (integers, bytes and ordered lists).

pub mod fission;
pub mod logbook;
pub mod merkle;
pub mod msg;
pub mod scheduler;

use borsh::{BorshDeserialize, BorshSerialize};

/// Version of the formats (`abi` field of the nucleon and the photon).
pub const ABI: u16 = 1;

/// Maximum size of an inline input (design § 3.2); beyond it, a blob by hash.
pub const INLINE_MAX: usize = 4096;

/// Maximum size of a photon: a single UDP datagram without fragmentation (§ 3.5).
pub const PHOTON_MAX: usize = 1200;

/// BLAKE3, 32 bytes.
pub type Hash32 = [u8; 32];

pub fn hash(bytes: &[u8]) -> Hash32 {
    *blake3::hash(bytes).as_bytes()
}

/// Canonical encoding (borsh) of a value.
pub fn encode<T: BorshSerialize>(v: &T) -> Vec<u8> {
    borsh::to_vec(v).expect("borsh into a Vec cannot fail")
}

/// Strict decoding: refuses trailing bytes.
pub fn decode<T: BorshDeserialize>(bytes: &[u8]) -> Result<T, borsh::io::Error> {
    borsh::from_slice(bytes)
}

/// Identity of a node: its Ed25519 public key (design § 6.1).
#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub [u8; 32]);

impl PeerId {
    pub fn hex(&self) -> String {
        hex(&self.0)
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let o = unhex(s)?;
        Some(PeerId(o.try_into().ok()?))
    }
}

impl core::fmt::Debug for PeerId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PeerId({}…)", &self.hex()[..12])
    }
}

/// Ed25519 signature (64 bytes).
#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Signature(pub [u8; 64]);

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum InlineOrRef {
    Inline(Vec<u8>),
    /// Blob fetched by its hash from the source (not handled yet: § 10, Q3).
    Ref(Hash32),
}

/// Pure block (design § 3.2).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Nucleon {
    pub abi: u16,
    pub module_id: Hash32,
    pub input: InlineOrRef,
    pub a: u64,
    pub b: u64,
    pub fuel_max: u64,
    pub mem_max: u32,
}

impl Nucleon {
    /// `nucleon_id = BLAKE3(borsh(Nucleon))`.
    pub fn id(&self) -> Hash32 {
        hash(&encode(self))
    }
}

/// Batch of independent nucleons entrusted at once (design § 3.3).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Beam {
    pub lease_id: u64,
    /// Lease, in milliseconds from reception.
    pub deadline_ms: u64,
    pub nucleons: Vec<Nucleon>,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Ok,
    OutOfFuel,
    Trap,
}

/// What two entangled copies must have in common to be coherent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Verdict {
    pub result_hash: Hash32,
    pub outcome: Outcome,
    pub fuel_used: u64,
}

/// Body of a pion (design § 3.4), signed by the gluon.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct PionBody {
    pub nucleon_id: Hash32,
    pub result_hash: Hash32,
    pub result: InlineOrRef,
    pub fuel_used: u64,
    pub outcome: Outcome,
    pub gluon: PeerId,
}

impl PionBody {
    pub fn verdict(&self) -> Verdict {
        Verdict { result_hash: self.result_hash, outcome: self.outcome, fuel_used: self.fuel_used }
    }
}

impl Signable for PionBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 pion";
    fn signer(&self) -> PeerId {
        self.gluon
    }
}

/// A signed object: the body, then the signature of its signer. Same borsh bytes as the
/// structure in the design with `sig` as the last field.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Signed<T> {
    pub body: T,
    pub sig: Signature,
}

pub type Pion = Signed<PionBody>;
pub type Photon = Signed<PhotonBody>;

/// Object signed by a node. The signature covers `DOMAIN ‖ borsh(body)`: the domain prefix
/// prevents passing off a signature of one object type as another.
pub trait Signable: BorshSerialize {
    const DOMAIN: &'static [u8];
    fn signer(&self) -> PeerId;

    fn signed_bytes(&self) -> Vec<u8> {
        let mut o = Self::DOMAIN.to_vec();
        o.push(0);
        self.serialize(&mut o).expect("borsh into a Vec cannot fail");
        o
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Source,
    Coordinator,
    Relay,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Public,
    Private,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct ReactionInfo {
    pub id: Hash32,
    pub module_id: Hash32,
    /// Nucleons still to be entrusted.
    pub need: u64,
    /// Children the emitter still admits (fanout of § 4.1 minus its children).
    pub room: u32,
}

/// Mandate signed by a parent (design § 3.3 bis): "coordinate the range `[a, b)` of this
/// reaction". The chain of mandates, from the source to the coordinator, travels alongside
/// ([`verify_chain`]): each link signs only its own, the links fit together by `parent` /
/// `child` and by the range.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct DelegationBody {
    pub reaction_id: Hash32,
    pub a: u64,
    pub b: u64,
    pub parent: PeerId,
    pub child: PeerId,
    /// Number at the parent: a range taken back then delegated again changes number, the
    /// parent accepts the fusion only from the delegation still open.
    pub number: u64,
    /// Lease: the parent takes the range back after this delay without news from the
    /// coordinator.
    pub deadline_ms: u64,
}

impl Signable for DelegationBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 delegation";
    fn signer(&self) -> PeerId {
        self.parent
    }
}

pub type Delegation = Signed<DelegationBody>;

/// Maximum depth of a cascade accepted by a gluon (typical: 2 to 3, § 3.3 bis).
pub const CHAIN_MAX: usize = 8;

/// Verifies the chain of delegations `chain` (from the source to the coordinator): it starts
/// from `source`, concerns `reaction_id`, each link is signed (`is_signed`, the caller's
/// Ed25519 verification) by the child of the previous one and its range fits within that
/// one's, and the last one mandates `coordinator`. Returns the range entrusted to the
/// coordinator.
pub fn verify_chain(
    chain: &[Delegation],
    source: &PeerId,
    reaction_id: &Hash32,
    coordinator: &PeerId,
    is_signed: impl Fn(&Delegation) -> bool,
) -> Option<(u64, u64)> {
    if chain.is_empty() || chain.len() > CHAIN_MAX {
        return None;
    }
    let (mut parent, mut a, mut b) = (*source, 0, u64::MAX);
    for d in chain {
        let c = &d.body;
        if c.reaction_id != *reaction_id || c.parent != parent || c.a >= c.b || c.a < a || c.b > b || !is_signed(d) {
            return None;
        }
        (parent, a, b) = (c.child, c.a, c.b);
    }
    (parent == *coordinator).then_some((a, b))
}

/// Fusion pion of a coordinator (design § 3.4, § 5.6): the fused result of its whole range
/// and its commitment, the Merkle root of the signed pions of the range, in order (one leaf
/// per pion, [`leaf`]).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct FusionBody {
    pub reaction_id: Hash32,
    /// Number of the delegation (at the parent) that this pion ends.
    pub number: u64,
    pub a: u64,
    pub b: u64,
    pub result_hash: Hash32,
    pub result: InlineOrRef,
    pub merkle_root: Hash32,
    /// Number of leaves under the root (it is part of the commitment).
    pub leaves: u64,
    /// Reputation passed up (§ 5.2): nucleons verified per child during the delegation,
    /// sorted by `PeerId`.
    pub gains: Vec<(PeerId, u32)>,
    /// Children banned during the delegation, sorted.
    pub banned: Vec<PeerId>,
    /// Executions and checks of the range.
    pub count: scheduler::Stats,
    pub coordinator: PeerId,
}

impl Signable for FusionBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 fusion";
    fn signer(&self) -> PeerId {
        self.coordinator
    }
}

pub type FusionPion = Signed<FusionBody>;

/// Merkle leaf of a signed object (pion, or fusion pion of a sub-coordinator): BLAKE3 of its
/// domain, then of its signed bytes and of the signature.
pub fn leaf<T: Signable>(s: &Signed<T>) -> Hash32 {
    let mut o = s.body.signed_bytes();
    o.extend(s.sig.0);
    hash(&o)
}

/// What one level of a [`Proof`] proves: a gluon's pion (the final leaf), or the fusion pion
/// of a sub-coordinator with the mandate that the audited coordinator signed for it (the
/// next level goes down into its range).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
// A proof lives for the duration of an audit: not worth an indirection.
#[allow(clippy::large_enum_variant)]
pub enum AuditedLeaf {
    /// A gluon's pion and the range `[a, b)` of its nucleon (one or more grains, § 4.4): the
    /// verifier reassembles the nucleon to check its id.
    Pion {
        pion: Pion,
        a: u64,
        b: u64,
    },
    Fusion {
        delegation: Delegation,
        fusion: FusionPion,
    },
}

/// One level: a leaf of a coordinator's tree and its path.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Level {
    pub leaf: AuditedLeaf,
    pub siblings: Vec<merkle::Sibling>,
}

/// Audit proof of a nucleon (design § 5.6): from the tree of the audited coordinator down to
/// the gluon's pion, one level per coordinator crossed (at most [`CHAIN_MAX`]). Flat, not
/// recursive: decoding it cannot dig into the stack.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Proof {
    pub levels: Vec<Level>,
}

/// What the verification of a proof needs from outside the core: the Ed25519 signatures and
/// the module's fusion.
pub trait Verif {
    fn pion_signed(&self, p: &Pion) -> bool;
    fn fusion_signed(&self, f: &FusionPion) -> bool;
    fn delegation_signed(&self, d: &Delegation) -> bool;
    fn fuse(&self, left: &[u8], right: &[u8]) -> Option<Vec<u8>>;
}

/// Verifies the proof of position `x` of the range of `reaction` under the commitment `pf`
/// (fusion pion whose signature is already verified). Returns the pion of the leaf that
/// covers `x` and its nucleon (the coordinator chose its fission, § 4.4), which remains to
/// be recomputed outside the branch, or the coordinator **whose signed root is
/// contradicted**: leaf missing or misplaced, invalid gluon signature, fusion or range that
/// cannot be reproduced, inconsistent mandate (§ 5.6, point 3). This coordinator signed the
/// commitment: the proof of its fraud is this very proof.
pub fn verify_proof(
    v: &impl Verif,
    pf: &FusionBody,
    reaction: &Reaction,
    x: u64,
    proof: &Proof,
) -> Result<(Pion, Nucleon), PeerId> {
    let (mut coord, mut root, mut range, mut res_hash) = (pf.coordinator, pf.merkle_root, (pf.a, pf.b), pf.result_hash);
    let reaction_id = pf.reaction_id;
    if proof.levels.is_empty() || proof.levels.len() > CHAIN_MAX || reaction.id() != reaction_id {
        return Err(coord);
    }
    let mut nucleon = None;
    for (k, e) in proof.levels.iter().enumerate() {
        let last = k + 1 == proof.levels.len();
        let (hash_f, fa, fb, partial, next) = match &e.leaf {
            AuditedLeaf::Pion { pion: p, a, b } => {
                let c = &p.body;
                let InlineOrRef::Inline(r) = &c.result else { return Err(coord) };
                // The nucleon of the leaf: whole grains of the reaction, which cover `x`.
                let n = reaction.nucleon(*a, *b).filter(|n| n.a <= x && x < n.b).ok_or(coord)?;
                if !last || c.nucleon_id != n.id() || hash(r) != c.result_hash || !v.pion_signed(p) {
                    return Err(coord);
                }
                nucleon = Some(n);
                (leaf(p), *a, *b, r.clone(), None)
            }
            AuditedLeaf::Fusion { delegation: d, fusion: f } => {
                let (dc, fc) = (&d.body, &f.body);
                let InlineOrRef::Inline(r) = &fc.result else { return Err(coord) };
                let consistent = !last
                    && dc.parent == coord
                    && dc.child == fc.coordinator
                    && dc.reaction_id == reaction_id
                    && fc.reaction_id == reaction_id
                    && (dc.a, dc.b, dc.number) == (fc.a, fc.b, fc.number)
                    && fc.a <= x
                    && x < fc.b
                    && hash(r) == fc.result_hash;
                if !consistent || !v.delegation_signed(d) || !v.fusion_signed(f) {
                    return Err(coord);
                }
                (leaf(f), fc.a, fc.b, r.clone(), Some((fc.coordinator, fc.merkle_root, (fc.a, fc.b), fc.result_hash)))
            }
        };
        let top = merkle::climb(&hash_f, (fa, fb), partial, &e.siblings, |g, d| v.fuse(g, d));
        match top {
            Some(s) if s.value == root && (s.a, s.b) == range && hash(&s.partial) == res_hash => {}
            _ => return Err(coord),
        }
        match (next, &e.leaf) {
            (Some(s), _) => (coord, root, range, res_hash) = s,
            (None, AuditedLeaf::Pion { pion, .. }) => return Ok((pion.clone(), nucleon.expect("leaf verified"))),
            (None, _) => unreachable!("a fusion has a next level"),
        }
    }
    unreachable!("the last level is a pion or an error")
}

/// Longest name in a certificate: a photon that carries one still fits in a datagram.
pub const NAME_MAX: usize = 64;
/// Revoked nodes at most in a list.
pub const REVOKED_MAX: usize = 10_000;

/// Private mode (design § 5.5): the network key admits `node` until `until`.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct CertBody {
    pub network: PeerId,
    pub node: PeerId,
    /// For the humans only; visible in the photons of an emitter.
    pub name: String,
    /// Unix time, in seconds.
    pub until: u64,
}

impl Signable for CertBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 cert";
    fn signer(&self) -> PeerId {
        self.network
    }
}

pub type Cert = Signed<CertBody>;

/// The nodes that the network no longer admits although their certificate has not
/// expired. The list with the highest `seq` replaces the others, whoever carries it.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct RevocationsBody {
    pub network: PeerId,
    pub seq: u64,
    /// Each node with the expiry of its last certificate: past it, the entry is useless.
    pub revoked: Vec<(PeerId, u64)>,
}

impl Signable for RevocationsBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 revocations";
    fn signer(&self) -> PeerId {
        self.network
    }
}

pub type Revocations = Signed<RevocationsBody>;

/// What a member shows at its admission: its certificate, and the revocation list it
/// holds.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Credentials {
    pub cert: Cert,
    pub revocations: Option<Revocations>,
}

/// Signed announcement (design § 3.5).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct PhotonBody {
    pub abi: u16,
    pub emitter: PeerId,
    pub role: Role,
    pub mode: Mode,
    /// Addresses where the emitter can be reached, e.g. `ws://192.168.1.12:7340`.
    pub addrs: Vec<String>,
    pub reactions: Vec<ReactionInfo>,
    pub seq: u64,
    pub cert: Option<Cert>,
}

impl Signable for PhotonBody {
    const DOMAIN: &'static [u8] = b"nuclear/1 photon";
    fn signer(&self) -> PeerId {
        self.emitter
    }
}

/// Prefix of a gluon's entry link (design § 6.2), above all for a browser.
pub const LINK: &str = "nuclear:";

/// `nuclear:` link of a photon: its borsh encoding, in hexadecimal.
pub fn link(p: &Photon) -> String {
    format!("{LINK}{}", hex(&encode(p)))
}

/// Photon of a `nuclear:` link (decoding only: the signature remains to be verified).
pub fn from_link(s: &str) -> Option<Photon> {
    let o = unhex(s.trim().strip_prefix(LINK)?)?;
    if o.len() > PHOTON_MAX {
        return None;
    }
    decode(&o).ok()
}

/// Prefix of an address reachable through a relay circuit (design § 6.1, § 6.4).
pub const VIA_RELAY: &str = "relay+";

/// Photon address meaning "open a circuit to me on this relay":
/// `relay+<relay url>#<relay PeerId>`, e.g. `relay+wss://r.example#ab12…`.
pub fn relay_address(url: &str, relay: &PeerId) -> String {
    format!("{VIA_RELAY}{url}#{}", relay.hex())
}

/// The URL (`ws://` or `wss://`) and the `PeerId` of a [`relay_address`] address.
pub fn parse_relay_address(a: &str) -> Option<(&str, PeerId)> {
    let (url, pid) = a.strip_prefix(VIA_RELAY)?.rsplit_once('#')?;
    if !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return None;
    }
    Some((url, PeerId::from_hex(pid)?))
}

/// A computation submitted by a source (design § 2). The range is cut into **grains** of
/// `slice` units (the calibration slice, § 4.4); a nucleon covers one or more contiguous
/// grains, depending on the measured rate of the gluon that receives it, without exceeding
/// `slice_max` units ([`fission`]).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Reaction {
    pub source: PeerId,
    pub module_id: Hash32,
    pub input: Vec<u8>,
    pub a: u64,
    pub b: u64,
    pub slice: u64,
    /// Maximum size of a nucleon, in range units (at least `slice`).
    pub slice_max: u64,
    /// Maximum fuel **per grain**: a nucleon of `k` grains receives `k` times more.
    pub fuel_max: u64,
    pub mem_max: u32,
    /// Distinguishes two identical reactions launched by the same source.
    pub nonce: u64,
}

impl Reaction {
    pub fn id(&self) -> Hash32 {
        hash(&encode(self))
    }

    /// Fission into grains `[a, b)` of size `slice`, in range order.
    pub fn fission(&self) -> Vec<Nucleon> {
        self.fission_of(self.a, self.b).expect("the whole range is aligned")
    }

    /// The nucleons of the subrange `[a, b)`, identical to those of [`Self::fission`] (same
    /// slices, so same `nucleon_id`s): `None` if the subrange does not fall on slice bounds.
    /// This is how a coordinator redoes the fission of its range: a pion returned to it is
    /// also valid at its parent (orphan child).
    pub fn fission_of(&self, a: u64, b: u64) -> Option<Vec<Nucleon>> {
        assert!(self.slice > 0 && self.a <= self.b);
        let bound = |x: u64| x == self.b || (x - self.a).is_multiple_of(self.slice);
        if a > b || a < self.a || b > self.b || !bound(a) || !bound(b) {
            return None;
        }
        let mut v = Vec::new();
        let mut a = a;
        while a < b {
            let end = b.min(a.saturating_add(self.slice));
            v.push(Nucleon {
                abi: ABI,
                module_id: self.module_id,
                input: InlineOrRef::Inline(self.input.clone()),
                a,
                b: end,
                fuel_max: self.fuel_max,
                mem_max: self.mem_max,
            });
            a = end;
        }
        Some(v)
    }

    /// The nucleon that covers exactly `[a, b)` (one or more whole grains, at most
    /// `slice_max` units), as a scheduler assembles it: `None` if the range is not one. Used
    /// to check the leaf of an audit proof (§ 5.6) without knowing the coordinator's
    /// fission.
    pub fn nucleon(&self, a: u64, b: u64) -> Option<Nucleon> {
        if a >= b || b - a > self.slice_max.max(self.slice) {
            return None;
        }
        Some(assemble(&self.fission_of(a, b)?))
    }
}

/// The nucleon of contiguous grains (in range order): their ranges joined, their fuel added
/// up (§ 4.4).
pub fn assemble(grains: &[Nucleon]) -> Nucleon {
    let (first, last) = (grains.first().expect("at least one grain"), grains.last().expect("at least one grain"));
    debug_assert!(grains.windows(2).all(|w| w[0].b == w[1].a));
    Nucleon { b: last.b, fuel_max: grains.iter().fold(0u64, |f, g| f.saturating_add(g.fuel_max)), ..first.clone() }
}

pub fn hex(o: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(o.len() * 2);
    for b in o {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nucleon() -> Nucleon {
        Nucleon {
            abi: ABI,
            module_id: [7; 32],
            input: InlineOrRef::Inline(vec![1, 2, 3]),
            a: 10,
            b: 20,
            fuel_max: 1000,
            mem_max: 17,
        }
    }

    #[test]
    fn nucleon_encoding_is_frozen() {
        // Frozen borsh layout: a change breaks the nucleon_id values of the whole network.
        let o = encode(&nucleon());
        let mut expected = vec![1, 0];
        expected.extend([7; 32]);
        expected.extend([0, 3, 0, 0, 0, 1, 2, 3]);
        expected.extend(10u64.to_le_bytes());
        expected.extend(20u64.to_le_bytes());
        expected.extend(1000u64.to_le_bytes());
        expected.extend(17u32.to_le_bytes());
        assert_eq!(o, expected);
        assert_eq!(nucleon().id(), hash(&expected));
    }

    #[test]
    fn strict_decoding() {
        let mut o = encode(&nucleon());
        assert_eq!(decode::<Nucleon>(&o).unwrap(), nucleon());
        o.push(0);
        assert!(decode::<Nucleon>(&o).is_err());
    }

    #[test]
    fn signs_the_same_bytes_as_the_design() {
        // Signed<T> = body then sig: the layout of design § 3.4 (sig last).
        let body = PionBody {
            nucleon_id: [1; 32],
            result_hash: [2; 32],
            result: InlineOrRef::Inline(vec![]),
            fuel_used: 5,
            outcome: Outcome::Ok,
            gluon: PeerId([3; 32]),
        };
        let p = Pion { body: body.clone(), sig: Signature([9; 64]) };
        let mut expected = encode(&body);
        expected.extend([9; 64]);
        assert_eq!(encode(&p), expected);
        assert!(body.signed_bytes().starts_with(b"nuclear/1 pion\0"));
    }

    #[test]
    fn fission_covers_the_range() {
        let r = Reaction {
            source: PeerId([0; 32]),
            module_id: [0; 32],
            input: vec![],
            a: 3,
            b: 25,
            slice: 10,
            slice_max: 10,
            fuel_max: 1,
            mem_max: 1,
            nonce: 0,
        };
        let n = r.fission();
        assert_eq!(n.iter().map(|n| (n.a, n.b)).collect::<Vec<_>>(), [(3, 13), (13, 23), (23, 25)]);
        // Aligned subrange: the same nucleons (same ids); not aligned: refused.
        assert_eq!(r.fission_of(13, 25).unwrap(), n[1..]);
        assert_eq!(r.fission_of(3, 13).unwrap(), n[..1]);
        assert!(r.fission_of(4, 13).is_none() && r.fission_of(3, 14).is_none() && r.fission_of(0, 13).is_none());
        assert!(r.fission_of(13, 35).is_none());
    }

    fn hop(parent: u8, child: u8, a: u64, b: u64) -> Delegation {
        Delegation {
            body: DelegationBody {
                reaction_id: [1; 32],
                a,
                b,
                parent: PeerId([parent; 32]),
                child: PeerId([child; 32]),
                number: 1,
                deadline_ms: 1000,
            },
            sig: Signature([0; 64]),
        }
    }

    #[test]
    fn delegation_chain() {
        let (s, c, r) = (PeerId([0; 32]), PeerId([2; 32]), [1; 32]);
        let ok = |_: &Delegation| true;
        let chain = [hop(0, 1, 0, 100), hop(1, 2, 10, 50)];
        assert_eq!(verify_chain(&chain, &s, &r, &c, ok), Some((10, 50)));
        // Signature refused, other source, other coordinator, other reaction: refused.
        assert_eq!(verify_chain(&chain, &s, &r, &c, |d: &Delegation| d.body.child != c), None);
        assert_eq!(verify_chain(&chain, &PeerId([9; 32]), &r, &c, ok), None);
        assert_eq!(verify_chain(&chain, &s, &r, &PeerId([1; 32]), ok), None);
        assert_eq!(verify_chain(&chain, &s, &[2; 32], &c, ok), None);
        // Links that do not fit together: range that overflows, parent that is not the
        // previous child.
        assert_eq!(verify_chain(&[hop(0, 1, 0, 100), hop(1, 2, 50, 101)], &s, &r, &c, ok), None);
        assert_eq!(verify_chain(&[hop(0, 1, 0, 100), hop(3, 2, 10, 50)], &s, &r, &c, ok), None);
        assert_eq!(verify_chain(&[hop(0, 2, 5, 5)], &s, &r, &c, ok), None, "empty range");
        assert_eq!(verify_chain(&[], &s, &r, &c, ok), None);
        let long: Vec<_> = (0..9).map(|k| hop(k, k + 1, 0, 100)).collect();
        assert_eq!(verify_chain(&long, &s, &r, &PeerId([9; 32]), ok), None, "more than CHAIN_MAX links");
        assert_eq!(verify_chain(&long[..8], &s, &r, &PeerId([8; 32]), ok), Some((0, 100)));
    }

    #[test]
    fn leaf_binds_the_type_and_the_signature() {
        let body = hop(0, 1, 0, 1).body;
        let a = Delegation { body: body.clone(), sig: Signature([1; 64]) };
        let b = Delegation { body, sig: Signature([2; 64]) };
        assert_ne!(leaf(&a), leaf(&b));
    }

    #[test]
    fn link_round_trip() {
        let p = Photon {
            body: PhotonBody {
                abi: ABI,
                emitter: PeerId([5; 32]),
                role: Role::Source,
                mode: Mode::Public,
                addrs: vec!["ws://127.0.0.1:7340".into()],
                reactions: vec![],
                seq: 1,
                cert: None,
            },
            sig: Signature([6; 64]),
        };
        let l = link(&p);
        assert!(l.starts_with("nuclear:"));
        assert_eq!(from_link(&l), Some(p));
        assert_eq!(from_link(&l[1..]), None);
        assert_eq!(from_link(&format!("{l}00")), None, "trailing bytes");
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(unhex(&hex(&[0, 0xab, 0xff])).unwrap(), [0, 0xab, 0xff]);
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
        assert!(PeerId::from_hex(&"00".repeat(31)).is_none());
    }
}
