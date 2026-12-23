//! Noise XX handshake, binding to the Ed25519 identity and `/nuclear/1` frames,
//! **without I/O**: the same code serves the native [`Session`](crate::Session)
//! (tungstenite) and the browser gluon (WebSocket of the browser, WebCrypto key
//! with asynchronous signature).
//!
//! Binding (design § 6.1, home-made assembly to be reviewed, Q10): right after the
//! handshake, each peer sends, encrypted, its Ed25519 public key and its signature
//! of `DOMAIN_role ‖ h`, where `h` is the hash of the handshake. The role
//! (initiator or responder) is in the signed bytes: a peer cannot send back the
//! proof of the other as its own (reflection).
//!
//! Frames: a message = `u32 LE length ‖ borsh`, split into Noise messages of at
//! most 65,535 encrypted bytes, one per binary WebSocket frame.
//!
//! Sequence: [`Handshake`] (3 XX messages) → [`Binding`] (the proof to sign, then
//! the peer's proof to verify) → [`Channel`] (encrypted messages).

use std::io;

use borsh::{BorshDeserialize, BorshSerialize};
use nuclear_core::PeerId;

use crate::verify_bytes;

pub(crate) const NOISE: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
/// Biggest Noise message, hence biggest WebSocket frame.
pub const NOISE_MAX: usize = 65_535;
const TAG: usize = 16;
/// Biggest `/nuclear/1` message accepted (a module included).
pub const MSG_MAX: usize = 8 << 20;
const INITIATOR_DOMAIN: &[u8] = b"nuclear/1 noise initiateur\0";
const RESPONDER_DOMAIN: &[u8] = b"nuclear/1 noise repondeur\0";
/// Ed25519 public key (32) then signature (64).
const PROOF: usize = 96;

pub(crate) fn err(m: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.into())
}

fn noise_err(e: snow::Error) -> io::Error {
    err(format!("noise: {e}"))
}

/// Noise XX handshake in progress: `-> e ; <- e, ee, s, es ; -> s, se`.
pub struct Handshake {
    hs: snow::HandshakeState,
    initiator: bool,
}

impl Handshake {
    pub fn new(initiator: bool) -> io::Result<Self> {
        Self::build(initiator, None)
    }

    /// `keys`: imposed Noise (static, ephemeral) keys, for the test vectors only.
    fn build(initiator: bool, keys: Option<(&[u8; 32], &[u8; 32])>) -> io::Result<Self> {
        let b = snow::Builder::new(NOISE.parse().map_err(noise_err)?);
        // Noise static key per session: the durable identity is the Ed25519 key.
        let kp = b.generate_keypair().map_err(noise_err)?;
        let b = match keys {
            None => b.local_private_key(&kp.private).map_err(noise_err)?,
            Some((s, e)) => b.local_private_key(s).map_err(noise_err)?.fixed_ephemeral_key_for_testing_only(e),
        };
        let hs = if initiator { b.build_initiator() } else { b.build_responder() }.map_err(noise_err)?;
        Ok(Handshake { hs, initiator })
    }

    /// True when it is our turn to send the next message.
    pub fn for_me(&self) -> bool {
        self.hs.is_my_turn()
    }

    pub fn finished(&self) -> bool {
        self.hs.is_handshake_finished()
    }

    /// The next message of the handshake, to send as is.
    pub fn write(&mut self) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; NOISE_MAX];
        let n = self.hs.write_message(&[], &mut buf).map_err(noise_err)?;
        buf.truncate(n);
        Ok(buf)
    }

    pub fn read(&mut self, m: &[u8]) -> io::Result<()> {
        let mut plain = vec![0u8; NOISE_MAX];
        self.hs.read_message(m, &mut plain).map_err(noise_err)?;
        Ok(())
    }

    /// Handshake finished: moves on to the exchange of identity proofs.
    pub fn finish(self) -> io::Result<Binding> {
        if !self.finished() {
            return Err(err("unfinished handshake"));
        }
        let h = self.hs.get_handshake_hash().to_vec();
        let noise = self.hs.into_transport_mode().map_err(noise_err)?;
        Ok(Binding { noise, h, initiator: self.initiator })
    }
}

/// Noise channel established but not yet bound to the identities.
pub struct Binding {
    noise: snow::TransportState,
    h: Vec<u8>,
    initiator: bool,
}

impl Binding {
    fn domains(&self) -> (&'static [u8], &'static [u8]) {
        if self.initiator { (INITIATOR_DOMAIN, RESPONDER_DOMAIN) } else { (RESPONDER_DOMAIN, INITIATOR_DOMAIN) }
    }

    /// The bytes that our Ed25519 key must sign: `DOMAIN_role ‖ h`.
    pub fn to_sign(&self) -> Vec<u8> {
        [self.domains().0, &self.h].concat()
    }

    /// Our encrypted proof, to send: public key and signature of [`Self::to_sign`].
    pub fn proof(&mut self, me: &PeerId, sig: &[u8; 64]) -> io::Result<Vec<u8>> {
        let mut plain = me.0.to_vec();
        plain.extend_from_slice(sig);
        let mut buf = vec![0u8; PROOF + TAG];
        let n = self.noise.write_message(&plain, &mut buf).map_err(noise_err)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// Verifies the peer's proof; returns the channel and the authenticated peer.
    pub fn check(mut self, m: &[u8]) -> io::Result<(Channel, PeerId)> {
        let mut plain = vec![0u8; NOISE_MAX];
        let n = self.noise.read_message(m, &mut plain).map_err(noise_err)?;
        if n != PROOF {
            return Err(err("identity proof: 96 bytes expected"));
        }
        let peer = PeerId(plain[..32].try_into().unwrap());
        let sig: [u8; 64] = plain[32..PROOF].try_into().unwrap();
        if !verify_bytes(&peer, &[self.domains().1, &self.h].concat(), &sig) {
            return Err(err("invalid identity proof"));
        }
        Ok((Channel { noise: self.noise, received: Vec::new() }, peer))
    }
}

/// Encrypted and authenticated channel: borsh messages split into frames.
pub struct Channel {
    noise: snow::TransportState,
    /// Message being reassembled (length prefix included).
    received: Vec<u8>,
}

impl Channel {
    /// Encrypts a message: the frames to send, in order.
    pub fn encrypt<T: BorshSerialize>(&mut self, msg: &T) -> io::Result<Vec<Vec<u8>>> {
        let mut plain = vec![0u8; 4];
        msg.serialize(&mut plain)?;
        let n = plain.len() - 4;
        if n > MSG_MAX {
            return Err(err("message too big"));
        }
        plain[..4].copy_from_slice(&(n as u32).to_le_bytes());
        let mut buf = vec![0u8; NOISE_MAX];
        plain
            .chunks(NOISE_MAX - TAG)
            .map(|piece| {
                let c = self.noise.write_message(piece, &mut buf).map_err(noise_err)?;
                Ok(buf[..c].to_vec())
            })
            .collect()
    }

    /// Decrypts a frame; returns the message when it is complete.
    /// Strict decoding: extra bytes rejected.
    pub fn decrypt<T: BorshDeserialize>(&mut self, frame: &[u8]) -> io::Result<Option<T>> {
        let mut plain = vec![0u8; NOISE_MAX];
        let c = self.noise.read_message(frame, &mut plain).map_err(noise_err)?;
        if self.received.is_empty() && c < 4 {
            return Err(err("frame too short"));
        }
        self.received.extend_from_slice(&plain[..c]);
        let n = u32::from_le_bytes(self.received[..4].try_into().unwrap()) as usize;
        if n > MSG_MAX {
            return Err(err("message too big"));
        }
        match self.received.len().cmp(&(n + 4)) {
            std::cmp::Ordering::Less => Ok(None),
            std::cmp::Ordering::Greater => Err(err("frame: extra bytes")),
            std::cmp::Ordering::Equal => {
                let m = std::mem::take(&mut self.received);
                nuclear_core::decode(&m[4..]).map(Some)
            }
        }
    }
}

/// Test vectors of the binding (Q10 review, `docs/binding.md`): fixed Noise and
/// Ed25519 keys, hence fixed bytes from end to end. Another implementation (or a
/// future version) must produce exactly these bytes.
/// Regenerate, only for an intended change of the format:
/// `NUCLEAR_WRITE_VECTORS=1 cargo test -p nuclear-net vectors`.
#[cfg(test)]
mod vectors {
    use super::*;
    use crate::Identity;
    use nuclear_core::hex;

    const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/binding-vectors.txt");

    fn compute() -> String {
        let mut v = vec![
            "# Vectors of the Noise ↔ identity binding of /nuclear/1 (docs/binding.md).".to_string(),
            format!("# Noise: {NOISE}; bytes in hexadecimal; raw Noise X25519 private keys."),
        ];
        let mut l = |k: &str, o: &[u8]| v.push(format!("{k} = {}", hex(o)));
        let (gi, gr) = ([0x11u8; 32], [0x22u8; 32]);
        let (si, ei, sr, er) = ([0x33u8; 32], [0x44u8; 32], [0x55u8; 32], [0x66u8; 32]);
        let (idi, idr) = (Identity::from_seed(gi), Identity::from_seed(gr));
        l("ed25519_seed_initiator", &gi);
        l("ed25519_public_initiator", &idi.peer_id().0);
        l("ed25519_seed_responder", &gr);
        l("ed25519_public_responder", &idr.peer_id().0);
        l("noise_static_initiator", &si);
        l("noise_ephemeral_initiator", &ei);
        l("noise_static_responder", &sr);
        l("noise_ephemeral_responder", &er);
        let mut i = Handshake::build(true, Some((&si, &ei))).unwrap();
        let mut r = Handshake::build(false, Some((&sr, &er))).unwrap();
        for (k, n) in [("handshake_1_i_to_r", 1), ("handshake_2_r_to_i", 2), ("handshake_3_i_to_r", 3)] {
            let m = if n == 2 { r.write().unwrap() } else { i.write().unwrap() };
            if n == 2 {
                i.read(&m).unwrap()
            } else {
                r.read(&m).unwrap()
            }
            l(k, &m);
        }
        let (mut li, mut lr) = (i.finish().unwrap(), r.finish().unwrap());
        assert_eq!(li.h, lr.h);
        l("h_handshake_hash", &li.h);
        let (ai, ar) = (li.to_sign(), lr.to_sign());
        l("signed_by_initiator", &ai);
        l("signed_by_responder", &ar);
        let (sigi, sigr) = (idi.sign_bytes(&ai), idr.sign_bytes(&ar));
        l("signature_initiator", &sigi);
        l("signature_responder", &sigr);
        let (pi, pr) = (li.proof(&idi.peer_id(), &sigi).unwrap(), lr.proof(&idr.peer_id(), &sigr).unwrap());
        l("encrypted_proof_i_to_r", &pi);
        l("encrypted_proof_r_to_i", &pr);
        let (mut ci, peer_r) = li.check(&pr).unwrap();
        let (mut cr, peer_i) = lr.check(&pi).unwrap();
        assert_eq!((peer_r, peer_i), (idr.peer_id(), idi.peer_id()));
        let t = ci.encrypt(&nuclear_core::msg::Msg::End).unwrap();
        assert_eq!(t.len(), 1);
        l("frame_msg_end_i_to_r", &t[0]);
        assert_eq!(cr.decrypt::<nuclear_core::msg::Msg>(&t[0]).unwrap(), Some(nuclear_core::msg::Msg::End));
        v.join("\n") + "\n"
    }

    #[test]
    fn binding_vectors() {
        let computed = compute();
        if std::env::var_os("NUCLEAR_WRITE_VECTORS").is_some() {
            std::fs::write(FILE, &computed).unwrap();
        }
        let expected = std::fs::read_to_string(FILE).expect("docs/binding-vectors.txt");
        assert_eq!(computed, expected, "the binding no longer produces the bytes of the vectors");
    }

    #[test]
    fn signature_domains_share_no_prefix() {
        // A signature of one type of object cannot be valid for another: no domain
        // (terminated by \0, without an inner \0) is a prefix of another.
        use nuclear_core::{PhotonBody, PionBody, Signable};
        let with_zero = |d: &[u8]| [d, &[0]].concat();
        let ds = [
            INITIATOR_DOMAIN.to_vec(),
            RESPONDER_DOMAIN.to_vec(),
            with_zero(PionBody::DOMAIN),
            with_zero(PhotonBody::DOMAIN),
        ];
        for (i, a) in ds.iter().enumerate() {
            assert_eq!(a.iter().filter(|&&x| x == 0).count(), 1, "a single \\0, at the end");
            for (j, b) in ds.iter().enumerate() {
                assert!(i == j || !b.starts_with(a), "{i} prefix of {j}");
            }
        }
    }

    #[test]
    fn proof_from_another_handshake_rejected() {
        // A valid signature of the key, but over the hash of another handshake
        // (replay of a captured proof): rejected.
        let handshake = || {
            let (mut i, mut r) = (Handshake::new(true).unwrap(), Handshake::new(false).unwrap());
            r.read(&i.write().unwrap()).unwrap();
            i.read(&r.write().unwrap()).unwrap();
            r.read(&i.write().unwrap()).unwrap();
            (i.finish().unwrap(), r.finish().unwrap())
        };
        let id = Identity::generate().unwrap();
        let (l1, _) = handshake();
        let (mut i2, r2) = handshake();
        let sig_h1 = id.sign_bytes(&l1.to_sign());
        let proof = i2.proof(&id.peer_id(), &sig_h1).unwrap();
        let e = r2.check(&proof).err().expect("rejection expected");
        assert!(e.to_string().contains("invalid"), "{e}");
    }
}
