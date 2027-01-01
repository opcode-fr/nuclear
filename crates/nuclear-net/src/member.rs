//! Membership of a private network (design § 5.5): the network key signs a
//! certificate for each node; two nodes show them to each other right after the
//! handshake, which has proven their keys. Without a valid certificate, nothing
//! else is said.
//!
//! Revocation: a list signed by the network key, numbered. Each node keeps the
//! most recent one it has seen (in memory and in a file, so as not to forget it at
//! a restart) and shows it at each admission.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use nuclear_core::msg::Msg;
use nuclear_core::{Cert, Credentials, Mode, NAME_MAX, PeerId, Photon, REVOKED_MAX, Revocations, decode, encode};

use crate::{HANDSHAKE_TIMEOUT, Session, check};

/// Unix time, in seconds. A clock before 1970 makes every certificate expired.
pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(u64::MAX, |d| d.as_secs())
}

/// This node as a member of its private network.
pub struct Member {
    cert: Cert,
    list: Mutex<Option<Revocations>>,
    file: PathBuf,
}

/// What an admission established.
#[derive(Clone, Copy, Debug)]
pub struct Admitted {
    /// Expiry of the peer's certificate.
    pub until: u64,
    /// Number of the revocation list that we showed to the peer.
    pub seq: u64,
}

fn denied(m: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, m.into())
}

/// Writes `o` to `path` in one go (temporary file, then rename).
pub fn write_atomic(path: &Path, o: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    std::fs::write(&tmp, o)?;
    std::fs::rename(&tmp, path)
}

impl Member {
    /// `cert` must admit `me`; `file`: the revocation list, which may not exist yet.
    pub fn new(cert: Cert, me: PeerId, file: PathBuf) -> io::Result<Self> {
        let m = Member { cert, list: Mutex::new(None), file };
        m.reload()?;
        m.verify(&m.cert, me).map_err(|e| denied(format!("our certificate: {e}")))?;
        Ok(m)
    }

    pub fn network(&self) -> PeerId {
        self.cert.body.network
    }

    pub fn cert(&self) -> &Cert {
        &self.cert
    }

    pub fn list(&self) -> Option<Revocations> {
        self.list.lock().unwrap().clone()
    }

    /// Number of the list held (0: none).
    pub fn seq(&self) -> u64 {
        self.list.lock().unwrap().as_ref().map_or(0, |l| l.body.seq)
    }

    pub fn is_revoked(&self, node: &PeerId) -> bool {
        self.list.lock().unwrap().as_ref().is_some_and(|l| l.body.revoked.iter().any(|(g, _)| g == node))
    }

    /// Reads the file again; true if it holds a newer list.
    pub fn reload(&self) -> io::Result<bool> {
        let o = match std::fs::read(&self.file) {
            Ok(o) => o,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", self.file.display()));
        let l = decode::<Revocations>(&o).map_err(named)?;
        self.valid(&l).map_err(named)?;
        Ok(self.replace(&l))
    }

    /// A list received from a peer: kept, and written to the file, if it is newer.
    pub fn take(&self, l: &Revocations) -> io::Result<bool> {
        self.valid(l)?;
        let newer = self.replace(l);
        if newer && let Err(e) = write_atomic(&self.file, &encode(l)) {
            eprintln!("revocations: {}: {e}", self.file.display());
        }
        Ok(newer)
    }

    fn valid(&self, l: &Revocations) -> io::Result<()> {
        if l.body.network != self.network() || l.body.revoked.len() > REVOKED_MAX || !check(l) {
            return Err(denied("invalid revocation list"));
        }
        Ok(())
    }

    fn replace(&self, l: &Revocations) -> bool {
        let mut mine = self.list.lock().unwrap();
        let newer = mine.as_ref().is_none_or(|m| l.body.seq > m.body.seq);
        if newer {
            *mine = Some(l.clone());
        }
        newer
    }

    /// Does `cert` admit `node` into our network, now?
    fn verify(&self, cert: &Cert, node: PeerId) -> Result<(), &'static str> {
        let c = &cert.body;
        if c.network != self.network() || c.node != node || c.name.len() > NAME_MAX || !check(cert) {
            return Err("not a member of this network");
        }
        if c.until <= unix_now() {
            return Err("certificate expired");
        }
        if self.is_revoked(&node) {
            return Err("certificate revoked");
        }
        Ok(())
    }

    fn credentials(&self) -> (Msg, u64) {
        let revocations = self.list();
        let seq = revocations.as_ref().map_or(0, |l| l.body.seq);
        (Msg::Credentials(Box::new(Credentials { cert: self.cert.clone(), revocations })), seq)
    }

    /// The credentials of `peer`; returns the expiry of its certificate.
    fn examine(&self, m: Msg, peer: PeerId) -> io::Result<u64> {
        let c = match m {
            Msg::Credentials(c) => c,
            Msg::Refusal { reason } => return Err(denied(format!("refused: {reason}"))),
            _ => return Err(denied("private network: certificate required")),
        };
        // A stranger is not listened to, not even for a list.
        self.verify(&c.cert, peer).map_err(denied)?;
        if let Some(l) = &c.revocations {
            self.take(l)?;
            // Its own list may revoke it.
            self.verify(&c.cert, peer).map_err(denied)?;
        }
        Ok(c.cert.body.until)
    }
}

/// Is this photon for us? In public mode, the public ones; in a private network,
/// those of its members.
pub fn concerns(member: Option<&Member>, p: &Photon) -> bool {
    match (member, &p.body.mode, &p.body.cert) {
        (None, Mode::Public, _) => true,
        (Some(m), Mode::Private, Some(c)) => m.verify(c, p.body.emitter).is_ok(),
        _ => false,
    }
}

impl Session {
    /// Private mode: mutual admission, right after the handshake. The node that
    /// connects (`initiator`) speaks first: the one that listens says nothing of
    /// itself to a stranger.
    pub fn admit(&mut self, m: &Member, initiator: bool) -> io::Result<Admitted> {
        self.tcp().set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        let peer = self.peer();
        let a = if initiator {
            let (c, seq) = m.credentials();
            self.send(&c)?;
            Admitted { until: m.examine(self.receive()?, peer)?, seq }
        } else {
            let until = match self.receive().and_then(|c| m.examine(c, peer)) {
                Ok(u) => u,
                Err(e) => {
                    let _ = self.send(&Msg::Refusal { reason: e.to_string() });
                    return Err(io::Error::new(e.kind(), format!("{} not admitted: {e}", peer.hex())));
                }
            };
            let (c, seq) = m.credentials();
            self.send(&c)?;
            Admitted { until, seq }
        };
        self.tcp().set_read_timeout(None)?;
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;
    use nuclear_core::{ABI, CertBody, PhotonBody, RevocationsBody, Role};
    use std::net::TcpListener;

    fn cert(net: &Identity, node: PeerId, until: u64) -> Cert {
        net.sign(CertBody { network: net.peer_id(), node, name: "m".into(), until })
    }

    fn list(net: &Identity, seq: u64, revoked: &[PeerId]) -> Revocations {
        let revoked = revoked.iter().map(|g| (*g, u64::MAX)).collect();
        net.sign(RevocationsBody { network: net.peer_id(), seq, revoked })
    }

    fn file(k: &str) -> PathBuf {
        let f = std::env::temp_dir().join(format!("nuclear-member-{}-{k}", std::process::id()));
        let _ = std::fs::remove_file(&f);
        f
    }

    fn member(net: &Identity, id: &Identity, k: &str) -> Member {
        Member::new(cert(net, id.peer_id(), u64::MAX), id.peer_id(), file(k)).unwrap()
    }

    fn identity() -> Identity {
        Identity::generate().unwrap()
    }

    /// Both ends of an admission over a real connection (initiator, responder).
    fn meet(a: (&Identity, &Member), b: (&Identity, &Member)) -> (io::Result<Admitted>, io::Result<Admitted>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", l.local_addr().unwrap());
        std::thread::scope(|s| {
            let r = s.spawn(move || Session::accept(l.accept().unwrap().0, b.0).unwrap().admit(b.1, false));
            let i = Session::connect(&url, a.0).unwrap().admit(a.1, true);
            (i, r.join().unwrap())
        })
    }

    #[test]
    fn certificate_checks() {
        let (net, other, a, b) = (identity(), identity(), identity(), identity());
        let m = member(&net, &a, "checks");
        let now = unix_now();
        assert_eq!(m.verify(&cert(&net, b.peer_id(), now + 60), b.peer_id()), Ok(()));
        assert_eq!(m.verify(&cert(&net, b.peer_id(), now), b.peer_id()), Err("certificate expired"));
        let strange = Err("not a member of this network");
        assert_eq!(m.verify(&cert(&other, b.peer_id(), now + 60), b.peer_id()), strange, "other network");
        assert_eq!(m.verify(&cert(&net, b.peer_id(), now + 60), a.peer_id()), strange, "certificate of another");
        let mut forged = cert(&net, b.peer_id(), now);
        forged.body.until = now + 60;
        assert_eq!(m.verify(&forged, b.peer_id()), strange, "expiry pushed back by hand");
        // Signed by the node itself, in the name of the network.
        let mut own = b.sign(CertBody { network: b.peer_id(), node: b.peer_id(), name: "m".into(), until: now + 60 });
        own.body.network = net.peer_id();
        assert_eq!(m.verify(&own, b.peer_id()), strange);
        // A node does not start with a certificate that is not its own.
        assert!(Member::new(cert(&net, b.peer_id(), now + 60), a.peer_id(), file("other")).is_err());
    }

    #[test]
    fn mutual_admission_and_refusals() {
        let (net, other, a, b) = (identity(), identity(), identity(), identity());
        let (ma, mb) = (member(&net, &a, "a"), member(&net, &b, "b"));
        let (i, r) = meet((&a, &ma), (&b, &mb));
        assert_eq!((i.unwrap().until, r.unwrap().until), (u64::MAX, u64::MAX));
        // Another network: refused, and the responder does not show its certificate.
        let mc = member(&other, &a, "c");
        let (i, r) = meet((&a, &mc), (&b, &mb));
        assert!(i.unwrap_err().to_string().contains("refused: not a member"));
        assert!(r.is_err());
    }

    #[test]
    fn newest_list_travels_and_survives() {
        let (net, a, b) = (identity(), identity(), identity());
        let (ma, mb) = (member(&net, &a, "la"), member(&net, &b, "lb"));
        let gone = identity().peer_id();
        assert!(ma.take(&list(&net, 2, &[gone])).unwrap());
        assert!(!ma.take(&list(&net, 1, &[])).unwrap(), "an older list does not bring it back");
        let (i, r) = meet((&a, &ma), (&b, &mb));
        assert!(i.is_ok() && r.is_ok());
        assert!(mb.is_revoked(&gone));
        // Restarted: the list is read back from the file.
        let again = Member::new(mb.cert().clone(), b.peer_id(), mb.file.clone()).unwrap();
        assert!(again.is_revoked(&gone));
        assert!(mb.take(&list(&identity(), 9, &[])).is_err(), "list of another key");
        // Revoked: refused as a responder and as an initiator.
        ma.take(&list(&net, 3, &[b.peer_id()])).unwrap();
        assert!(meet((&a, &ma), (&b, &mb)).0.is_err());
        let (i, r) = meet((&b, &mb), (&a, &ma));
        assert!(i.is_err() && r.is_err());
    }

    #[test]
    fn photons_of_members_only() {
        let (net, a, b) = (identity(), identity(), identity());
        let m = member(&net, &a, "photons");
        let photon = |mode: Mode, cert: Option<Cert>| {
            b.sign(PhotonBody {
                abi: ABI,
                emitter: b.peer_id(),
                role: Role::Source,
                mode,
                addrs: Vec::new(),
                reactions: Vec::new(),
                seq: 1,
                cert,
            })
        };
        let good = cert(&net, b.peer_id(), u64::MAX);
        assert!(concerns(Some(&m), &photon(Mode::Private, Some(good.clone()))));
        assert!(!concerns(Some(&m), &photon(Mode::Private, Some(cert(&net, a.peer_id(), u64::MAX)))), "borrowed");
        assert!(!concerns(Some(&m), &photon(Mode::Private, None)));
        assert!(!concerns(Some(&m), &photon(Mode::Public, None)));
        assert!(!concerns(None, &photon(Mode::Private, Some(good))));
        assert!(concerns(None, &photon(Mode::Public, None)));
    }
}
