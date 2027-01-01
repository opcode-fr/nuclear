//! Nuclear network (design § 6.1), without an async runtime: threads of the
//! standard library, blocking sockets (no wakeup without traffic).
//!
//! - [`Identity`]: Ed25519 key of the node, signature and verification of objects.
//! - [`binding`]: Noise XX (`snow`) bound to the Ed25519 identities and
//!   `/nuclear/1` frames, without I/O; the only part also compiled to wasm32, for
//!   the browser gluon (`nuclear-web`).
//! - `Session`: the binding over a native WebSocket (native only).
//! - `member`: certificates and revocations of a private network (native only).
//! - `photon`: signed announcements over UDP multicast on the local network (native only).

pub mod binding;
#[cfg(not(target_arch = "wasm32"))]
pub mod member;
#[cfg(not(target_arch = "wasm32"))]
pub mod photon;
#[cfg(not(target_arch = "wasm32"))]
pub mod relay;
#[cfg(not(target_arch = "wasm32"))]
mod session;

pub use binding::MSG_MAX;
#[cfg(not(target_arch = "wasm32"))]
pub use session::{HANDSHAKE_TIMEOUT, Raw, Reader, Session, Writer};

use std::io;
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use nuclear_core::{PeerId, Signable, Signature, Signed};

/// Ed25519 key of a node; its `PeerId` is the public key.
pub struct Identity {
    key: SigningKey,
}

impl Identity {
    /// New key, drawn from the system randomness.
    pub fn generate() -> io::Result<Self> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self::from_seed(seed))
    }

    /// Key derived from a 32-byte seed kept by the caller.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Identity { key: SigningKey::from_bytes(&seed) }
    }

    /// Reads the seed from `path`, or creates it (mode 0600) at the first start
    /// (design § 6.3: new key = zero reputation, this is intended).
    pub fn from_file(path: &Path) -> io::Result<Self> {
        match std::fs::read(path) {
            Ok(o) => {
                let seed: [u8; 32] =
                    o.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "key: 32 bytes expected"))?;
                Ok(Identity { key: SigningKey::from_bytes(&seed) })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Self::generate()?;
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
                io::Write::write_all(&mut opts.open(path)?, id.key.as_bytes())?;
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }

    pub fn peer_id(&self) -> PeerId {
        PeerId(self.key.verifying_key().to_bytes())
    }

    /// Signs `body`, whose signer must be this node.
    pub fn sign<T: Signable>(&self, body: T) -> Signed<T> {
        assert_eq!(body.signer(), self.peer_id(), "one signs only for oneself");
        let sig = Signature(self.key.sign(&body.signed_bytes()).to_bytes());
        Signed { body, sig }
    }

    /// Signs raw bytes, which must already start with a domain
    /// (`Signable::signed_bytes`, `binding::Binding::to_sign`).
    pub fn sign_bytes(&self, bytes: &[u8]) -> [u8; 64] {
        self.key.sign(bytes).to_bytes()
    }
}

/// Verifies the signature of an object by its declared signer.
pub fn check<T: Signable>(s: &Signed<T>) -> bool {
    verify_bytes(&s.body.signer(), &s.body.signed_bytes(), &s.sig.0)
}

/// Verifies an Ed25519 signature over raw bytes.
pub fn verify_bytes(peer: &PeerId, bytes: &[u8], sig: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(&peer.0) else { return false };
    // verify_strict: rejects weak keys and malleable signatures.
    key.verify_strict(bytes, &ed25519_dalek::Signature::from_bytes(sig)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuclear_core::{InlineOrRef, Outcome, PionBody};

    fn body(g: PeerId) -> PionBody {
        PionBody {
            nucleon_id: [1; 32],
            result_hash: [2; 32],
            result: InlineOrRef::Inline(vec![3]),
            fuel_used: 4,
            outcome: Outcome::Ok,
            gluon: g,
        }
    }

    #[test]
    fn valid_then_altered_signature() {
        let id = Identity::generate().unwrap();
        let mut p = id.sign(body(id.peer_id()));
        assert!(check(&p));
        p.body.fuel_used = 5;
        assert!(!check(&p));
    }

    #[test]
    fn signature_of_another_rejected() {
        let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let mut p = a.sign(body(a.peer_id()));
        p.body.gluon = b.peer_id();
        assert!(!check(&p));
    }

    #[test]
    fn persistent_key() {
        let dir = std::env::temp_dir().join(format!("nuclear-key-{}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let a = Identity::from_file(&dir).unwrap();
        let b = Identity::from_file(&dir).unwrap();
        assert_eq!(a.peer_id(), b.peer_id());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_file(&dir).unwrap();
    }
}
