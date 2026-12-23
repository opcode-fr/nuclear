//! Photons over UDP multicast on the local network (design § 6.2).
//!
//! A photon fits in one datagram (≤ 1,200 bytes). The receiver blocks on its
//! socket: no wakeup other than a received datagram. It never replies over UDP
//! (no amplification, § 8) and silently drops any invalid photon: size, version,
//! signature, or `seq` not more recent than the last one seen.
//!
//! IPv4 only for now; IPv6 (`ff02::`) will come with the same format.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

use nuclear_core::{ABI, PHOTON_MAX, PeerId, Photon, decode, encode};
use socket2::{Domain, Protocol, Socket, Type};

use crate::check;

/// Multicast group of Nuclear: organization-local scope (239.255/16).
pub const GROUP_V4: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 40);
pub const PORT: u16 = 7340;
/// Emitters tracked at most (photon flood, § 8).
const EMITTERS_MAX: usize = 1024;

/// Emits photons on the group.
pub struct Emitter {
    sock: UdpSocket,
    dest: SocketAddrV4,
}

impl Emitter {
    pub fn new(port: u16) -> io::Result<Self> {
        let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        sock.set_multicast_ttl_v4(1)?; // the local network, never beyond
        sock.set_multicast_loop_v4(true)?; // gluons of the same machine
        Ok(Emitter { sock, dest: SocketAddrV4::new(GROUP_V4, port) })
    }

    pub fn emit(&self, p: &Photon) -> io::Result<()> {
        let o = encode(p);
        if o.len() > PHOTON_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "photon > 1,200 bytes"));
        }
        self.sock.send_to(&o, self.dest)?;
        Ok(())
    }
}

/// Filter of received photons (multicast or relay): silently drops any photon
/// that is invalid (version, signature) or not more recent than the last one seen
/// from its emitter; 1,024 emitters tracked at most.
#[derive(Default)]
pub struct Filter {
    seen: BTreeMap<PeerId, u64>,
}

impl Filter {
    pub fn filter(&mut self, p: Photon) -> Option<Photon> {
        if p.body.abi != ABI || !check(&p) {
            return None;
        }
        let e = p.body.emitter;
        match self.seen.get(&e) {
            Some(&s) if p.body.seq <= s => return None,
            None if self.seen.len() >= EMITTERS_MAX => return None,
            _ => {}
        }
        self.seen.insert(e, p.body.seq);
        Some(p)
    }
}

/// Receives the photons of the group; several receivers per machine.
pub struct PhotonReceiver {
    sock: UdpSocket,
    filter: Filter,
}

impl PhotonReceiver {
    pub fn new(port: u16) -> io::Result<Self> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        // Several gluons on the same machine listen on the same port.
        s.set_reuse_address(true)?;
        #[cfg(unix)]
        s.set_reuse_port(true)?;
        s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
        s.join_multicast_v4(&GROUP_V4, &Ipv4Addr::UNSPECIFIED)?;
        Ok(PhotonReceiver { sock: s.into(), filter: Filter::default() })
    }

    /// Next valid and new photon (blocking).
    pub fn receive(&mut self) -> io::Result<Photon> {
        let mut buf = [0u8; PHOTON_MAX + 1];
        loop {
            let (n, _) = self.sock.recv_from(&mut buf)?;
            if let Some(p) = self.filter(&buf[..n]) {
                return Ok(p);
            }
        }
    }

    fn filter(&mut self, o: &[u8]) -> Option<Photon> {
        if o.len() > PHOTON_MAX {
            return None;
        }
        self.filter.filter(decode(o).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;
    use nuclear_core::{Mode, PhotonBody, ReactionInfo, Role};

    fn photon(id: &Identity, seq: u64) -> Photon {
        id.sign(PhotonBody {
            abi: ABI,
            emitter: id.peer_id(),
            role: Role::Source,
            mode: Mode::Public,
            addrs: vec!["ws://192.168.100.200:65535".into()],
            reactions: vec![ReactionInfo { id: [1; 32], module_id: [2; 32], need: u64::MAX, room: u32::MAX }],
            seq,
            cert: None,
        })
    }

    fn receiver() -> PhotonReceiver {
        PhotonReceiver { sock: UdpSocket::bind("127.0.0.1:0").unwrap(), filter: Filter::default() }
    }

    #[test]
    fn photon_fits_in_a_datagram() {
        let id = Identity::generate().unwrap();
        let n = encode(&photon(&id, u64::MAX)).len();
        assert!(n < PHOTON_MAX / 2, "{n} bytes");
    }

    #[test]
    fn filter_signature_seq_size() {
        let id = Identity::generate().unwrap();
        let mut r = receiver();
        assert!(r.filter(&encode(&photon(&id, 2))).is_some());
        assert!(r.filter(&encode(&photon(&id, 2))).is_none(), "replay");
        assert!(r.filter(&encode(&photon(&id, 1))).is_none(), "stale");
        assert!(r.filter(&encode(&photon(&id, 3))).is_some());
        let mut wrong = photon(&id, 9);
        wrong.body.addrs = vec!["ws://10.0.0.66:1".into()];
        assert!(r.filter(&encode(&wrong)).is_none(), "modified address");
        assert!(r.filter(&[0u8; PHOTON_MAX + 1]).is_none());
        assert!(r.filter(b"not a photon").is_none());
    }

    #[test]
    fn multicast_one_way() {
        // Two receivers on the same port (two gluons of the same machine).
        let port = 40_000 + (std::process::id() % 20_000) as u16;
        let (mut r1, mut r2) = (PhotonReceiver::new(port).unwrap(), PhotonReceiver::new(port).unwrap());
        let id = Identity::generate().unwrap();
        let p = photon(&id, 1);
        Emitter::new(port).unwrap().emit(&p).unwrap();
        assert_eq!(r1.receive().unwrap(), p);
        assert_eq!(r2.receive().unwrap(), p);
    }
}
