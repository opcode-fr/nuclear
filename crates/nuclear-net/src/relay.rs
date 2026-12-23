//! Node side of a relay (design § 6.4): the **control** connection.
//!
//! An unreachable node (behind a NAT) stays connected to it: there it receives
//! circuit requests (`Incoming`), publishes its photons and follows those of the
//! others. The relay tells it under which IP it sees it; if that is not its local
//! address, a NAT separates them and the node sends a WebSocket ping every 25 s
//! to keep it open (§ 6.6). Without a NAT, no ping: the connection wakes nobody
//! up.
//!
//! The circuits themselves are sessions ([`crate::Session::circuit`],
//! [`crate::Session::accept_circuit`]).

use std::io;
use std::time::Duration;

use nuclear_core::PeerId;
use nuclear_core::msg::Relay;

use crate::binding::err;
use crate::{Identity, Reader, Session, Writer};

/// Interval of the ping through a NAT (design § 6.4, § 6.6).
pub const PING_NAT: Duration = Duration::from_secs(25);

/// When to ping the relay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ping {
    /// Only if a NAT separates the node from the relay.
    Auto,
    /// Always (measurement of the worst case of the connected idle state, CI).
    Always,
}

/// Established control connection.
pub struct Control {
    pub reader: Reader,
    pub writer: Writer,
    /// Authenticated `PeerId` of the relay.
    pub relay: PeerId,
    /// A NAT separates the node from the relay (the 25 s ping is active).
    pub nat: bool,
}

impl Control {
    /// Connects to the relay `url` (`ws://`); `relay`: its `PeerId` if it is known.
    pub fn connect(url: &str, relay: Option<PeerId>, id: &Identity, ping: Ping) -> io::Result<Self> {
        let mut s = Session::to_relay(url, relay, id)?;
        s.send(&Relay::Hello)?;
        let Relay::Welcome { seen_ip } = s.receive()? else {
            return Err(err("unexpected reply from the relay to Hello"));
        };
        let nat = seen_ip != s.tcp().local_addr()?.ip().to_string();
        let relay = s.peer();
        let (mut reader, writer) = s.split()?;
        reader.ping((nat || ping == Ping::Always).then_some(PING_NAT))?;
        Ok(Control { reader, writer, relay, nat })
    }
}
