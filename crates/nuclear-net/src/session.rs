//! Native `/nuclear/1` session: WebSocket (tungstenite) over TCP, around the
//! I/O-free protocol of [`crate::binding`] (Noise XX handshake, binding to the
//! Ed25519 identity, frames), shared with the browser gluon.
//!
//! Three ways to open a session: directly (`ws://` of the local network), to a
//! relay (the node ↔ relay session, design § 6.4), or through a relay circuit:
//! the session to the relay requests the circuit, then a second Noise handshake,
//! end to end, goes through the same WebSocket.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use borsh::{BorshDeserialize, BorshSerialize};
use nuclear_core::msg::Relay;
use nuclear_core::{Hash32, PeerId};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

use crate::Identity;
use crate::binding::{Channel, Handshake, NOISE_MAX, err};

/// A slower handshake is abandoned (no dangling connection).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Outgoing TCP connection abandoned beyond this (unreachable address of the photon).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

fn config_ws() -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(NOISE_MAX)).max_frame_size(Some(NOISE_MAX))
}

fn ws_err(e: tungstenite::Error) -> io::Error {
    match e {
        tungstenite::Error::Io(e) => e,
        e => io::Error::other(e.to_string()),
    }
}

/// TCP stream with shared writing: each write of tungstenite (whole frames) goes
/// out in one block under a lock. A reader and a writer, each on its own thread
/// and its own WebSocket, therefore never mix their frames, and the reader can
/// stay blocked reading without holding up the writer.
pub struct Stream {
    read: TcpStream,
    written: Arc<Mutex<TcpStream>>,
}

impl Stream {
    fn new(s: TcpStream) -> io::Result<Self> {
        Ok(Stream { written: Arc::new(Mutex::new(s.try_clone()?)), read: s })
    }

    fn twin(&self) -> io::Result<Self> {
        Ok(Stream { read: self.read.try_clone()?, written: self.written.clone() })
    }

    pub fn tcp(&self) -> &TcpStream {
        &self.read
    }
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.read.read(b)
    }
}

impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.written.lock().unwrap().write_all(b)?;
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.written.lock().unwrap().flush()
    }
}

type Ws = WebSocket<Stream>;

/// `ws://host:port[/path]` → `host:port`.
fn host(url: &str) -> io::Result<&str> {
    let h = url.strip_prefix("ws://").ok_or_else(|| err("ws:// address expected (no TLS in native)"))?;
    Ok(h.split('/').next().unwrap_or(h))
}

/// Opens the client WebSocket to `url`, one attempt per resolved address.
fn open_ws(url: &str) -> io::Result<Ws> {
    let mut last = err("no address");
    for a in host(url)?.to_socket_addrs()? {
        match connect_tcp(&a) {
            Ok(stream) => {
                let (ws, _) = tungstenite::client::client_with_config(url, Stream::new(stream)?, Some(config_ws()))
                    .map_err(|e| io::Error::other(e.to_string()))?;
                return Ok(ws);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn connect_tcp(a: &SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(a, CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// An authenticated and encrypted connection to `peer`.
pub struct Session {
    ws: Ws,
    channel: Channel,
    peer: PeerId,
    role: Role,
}

impl Session {
    /// Connects directly to `url` (`ws://ip:port`, local network).
    pub fn connect(url: &str, id: &Identity) -> io::Result<Self> {
        Self::handshake(open_ws(url)?, Role::Client, true, id)
    }

    /// Accepts an incoming connection.
    pub fn accept(stream: TcpStream, id: &Identity) -> io::Result<Self> {
        Self::accept_if(stream, id, |_| true)
    }

    /// Accepts an incoming connection if `filter` agrees, before the Noise
    /// handshake. `filter` receives the `X-Forwarded-For` header of the WebSocket
    /// request (the TLS proxy in front of a relay); it is up to the caller to decide
    /// whether it trusts the TCP peer to provide it.
    pub fn accept_if(stream: TcpStream, id: &Identity, filter: impl FnOnce(Option<&str>) -> bool) -> io::Result<Self> {
        stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        stream.set_nodelay(true)?;
        let reminder = |req: &Request, rep: Response| -> Result<Response, ErrorResponse> {
            let xff = req.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok());
            if filter(xff) {
                Ok(rep)
            } else {
                let mut r = ErrorResponse::new(Some("limit reached".into()));
                *r.status_mut() = tungstenite::http::StatusCode::TOO_MANY_REQUESTS;
                Err(r)
            }
        };
        let ws = tungstenite::accept_hdr_with_config(Stream::new(stream)?, reminder, Some(config_ws()))
            .map_err(|e| io::Error::other(e.to_string()))?;
        Self::handshake(ws, Role::Server, false, id)
    }

    /// Session to a relay (`ws://`), whose `PeerId` must be `relay` if it is
    /// known.
    pub fn to_relay(url: &str, relay: Option<PeerId>, id: &Identity) -> io::Result<Self> {
        let s = Self::connect(url, id)?;
        match relay {
            Some(r) if r != s.peer => Err(err("the relay does not have the expected PeerId")),
            _ => Ok(s),
        }
    }

    /// Circuit to `to` through the relay `relay` (design § 6.4); the session
    /// returned is end to end with `to` (it is up to the caller to check that
    /// [`Self::peer`] is indeed the one it wanted).
    pub fn circuit(url: &str, relay: PeerId, to: PeerId, id: &Identity) -> io::Result<Self> {
        let mut s = Self::to_relay(url, Some(relay), id)?;
        s.send(&Relay::Circuit { to })?;
        s.inner(true, id)
    }

    /// The other end of a circuit announced by `Incoming { token }` on our
    /// control connection to the relay: we respond to the inner handshake.
    pub fn accept_circuit(url: &str, relay: PeerId, token: Hash32, id: &Identity) -> io::Result<Self> {
        let mut s = Self::to_relay(url, Some(relay), id)?;
        s.send(&Relay::Accept { token })?;
        s.inner(false, id)
    }

    /// Waits for `Open` from the relay, then does a Noise handshake again in the
    /// same WebSocket, this time with the node at the end of the circuit.
    fn inner(mut self, initiator: bool, id: &Identity) -> io::Result<Self> {
        self.ws.get_ref().tcp().set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        match self.receive()? {
            Relay::Open => {}
            Relay::Refusal { reason } => return Err(io::Error::new(io::ErrorKind::ConnectionRefused, reason)),
            _ => return Err(err("unexpected reply from the relay")),
        }
        Self::handshake(self.ws, self.role, initiator, id)
    }

    /// The authenticated peer: it holds the private key of this `PeerId`.
    pub fn peer(&self) -> PeerId {
        self.peer
    }

    /// The underlying TCP stream (addresses, timeouts).
    pub fn tcp(&self) -> &TcpStream {
        self.ws.get_ref().tcp()
    }

    fn handshake(mut ws: Ws, role: Role, initiator: bool, id: &Identity) -> io::Result<Self> {
        let mut p = Handshake::new(initiator)?;
        while !p.finished() {
            if p.for_me() {
                send_frame(&mut ws, p.write()?)?;
            } else {
                p.read(&read_frame(&mut ws)?)?;
            }
        }
        let mut binding = p.finish()?;
        let sig = id.sign_bytes(&binding.to_sign());
        send_frame(&mut ws, binding.proof(&id.peer_id(), &sig)?)?;
        let (channel, peer) = binding.check(&read_frame(&mut ws)?)?;
        // Session established: blocking reads, without timeout (no wakeup when idle).
        ws.get_ref().tcp().set_read_timeout(None)?;
        Ok(Session { ws, channel, peer, role })
    }

    /// Sends a borsh message.
    pub fn send<T: BorshSerialize>(&mut self, msg: &T) -> io::Result<()> {
        for t in self.channel.encrypt(msg)? {
            send_frame(&mut self.ws, t)?;
        }
        Ok(())
    }

    /// Receives a borsh message (blocking). Strict decoding: extra bytes rejected.
    pub fn receive<T: BorshDeserialize>(&mut self) -> io::Result<T> {
        loop {
            if let Some(m) = self.channel.decrypt(&read_frame(&mut self.ws)?)? {
                return Ok(m);
            }
        }
    }

    /// Closes cleanly (Close frame); errors are ignored.
    pub fn close(mut self) {
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
    }

    /// Splits the session into a reader and a writer, to read on one thread
    /// while others write (control connection of a relay).
    pub fn split(self) -> io::Result<(Reader, Writer)> {
        let twin = WebSocket::from_raw_socket(self.ws.get_ref().twin()?, self.role, Some(config_ws()));
        let channel = Arc::new(Mutex::new(self.channel));
        let e = Writer { ws: Arc::new(Mutex::new(twin)), channel: channel.clone() };
        Ok((Reader { ws: self.ws, channel, writer: e.clone(), ping: None }, e))
    }

    /// Abandons the encryption of the session: only the WebSocket remains, in
    /// two halves (relay, after `Open`: it copies opaque frames).
    pub fn into_raw(self) -> io::Result<(Raw, Raw)> {
        let twin = WebSocket::from_raw_socket(self.ws.get_ref().twin()?, self.role, Some(config_ws()));
        Ok((Raw(self.ws), Raw(twin)))
    }
}

/// The reading half of a split session.
pub struct Reader {
    ws: Ws,
    channel: Arc<Mutex<Channel>>,
    writer: Writer,
    ping: Option<Duration>,
}

impl Reader {
    /// WebSocket ping after `interval` without receiving anything (keep a NAT
    /// open, design § 6.6); `None`: none (no wakeup when idle).
    pub fn ping(&mut self, interval: Option<Duration>) -> io::Result<()> {
        self.ping = interval;
        self.ws.get_ref().tcp().set_read_timeout(interval)
    }

    /// Receives a borsh message (blocking, ping included).
    pub fn receive<T: BorshDeserialize>(&mut self) -> io::Result<T> {
        loop {
            let t = match self.ws.read() {
                Ok(Message::Binary(b)) => b,
                Ok(Message::Close(_)) => return Err(io::ErrorKind::ConnectionAborted.into()),
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if self.ping.is_some()
                        && matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    self.writer.ping()?;
                    continue;
                }
                Err(e) => return Err(ws_err(e)),
            };
            if let Some(m) = self.channel.lock().unwrap().decrypt(&t)? {
                return Ok(m);
            }
        }
    }
}

/// The writing half of a split session; can be shared between threads.
#[derive(Clone)]
pub struct Writer {
    ws: Arc<Mutex<Ws>>,
    channel: Arc<Mutex<Channel>>,
}

impl Writer {
    pub fn send<T: BorshSerialize>(&self, msg: &T) -> io::Result<()> {
        // WebSocket lock first: the frames go out in the order of their nonces.
        let mut ws = self.ws.lock().unwrap();
        let frames = self.channel.lock().unwrap().encrypt(msg)?;
        for t in frames {
            send_frame(&mut ws, t)?;
        }
        Ok(())
    }

    fn ping(&self) -> io::Result<()> {
        self.ws.lock().unwrap().send(Message::Ping(Default::default())).map_err(ws_err)
    }

    /// Cuts the connection in both directions (the reader exits with an error).
    pub fn cut(&self) {
        let _ = self.ws.lock().unwrap().get_ref().tcp().shutdown(std::net::Shutdown::Both);
    }
}

/// One half of a WebSocket without encryption of ours: the relay reads or
/// writes opaque binary frames on it.
pub struct Raw(Ws);

impl Raw {
    /// Next binary frame; `None` if the peer closes.
    pub fn read(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            match self.0.read() {
                Ok(Message::Binary(b)) => return Ok(Some(b.to_vec())),
                Ok(Message::Close(_)) | Err(tungstenite::Error::ConnectionClosed) => return Ok(None),
                Ok(_) => {}
                Err(e) => return Err(ws_err(e)),
            }
        }
    }

    pub fn write(&mut self, t: Vec<u8>) -> io::Result<()> {
        send_frame(&mut self.0, t)
    }

    pub fn tcp(&self) -> &TcpStream {
        self.0.get_ref().tcp()
    }
}

fn send_frame(ws: &mut Ws, t: Vec<u8>) -> io::Result<()> {
    ws.send(Message::binary(t)).map_err(ws_err)
}

fn read_frame(ws: &mut Ws) -> io::Result<Vec<u8>> {
    loop {
        match ws.read().map_err(ws_err)? {
            Message::Binary(b) => return Ok(b.to_vec()),
            Message::Close(_) => return Err(io::ErrorKind::ConnectionAborted.into()),
            // Ping: tungstenite replies by itself at the next send or the next read.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::NOISE;
    use std::net::TcpListener;

    fn session_pair() -> (Session, Session, PeerId, PeerId) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", l.local_addr().unwrap());
        let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (pa, pb) = (a.peer_id(), b.peer_id());
        let t = std::thread::spawn(move || Session::accept(l.accept().unwrap().0, &b).unwrap());
        let its = Session::connect(&url, &a).unwrap();
        (its, t.join().unwrap(), pa, pb)
    }

    #[test]
    fn bound_identities_and_messages() {
        let (mut a, mut b, pa, pb) = session_pair();
        assert_eq!(a.peer(), pb);
        assert_eq!(b.peer(), pa);
        a.send(&(7u32, String::from("photon"))).unwrap();
        assert_eq!(b.receive::<(u32, String)>().unwrap(), (7, "photon".into()));
        // A message bigger than a Noise message: split then reassembled.
        let big: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        b.send(&big).unwrap();
        assert_eq!(a.receive::<Vec<u8>>().unwrap(), big);
    }

    #[test]
    fn unexpected_type_rejected() {
        let (mut a, mut b, _, _) = session_pair();
        a.send(&(1u8, 2u8)).unwrap();
        assert!(b.receive::<u8>().is_err(), "extra bytes");
    }

    #[test]
    fn split_session_reads_while_others_write() {
        let (a, mut b, _, _) = session_pair();
        let (mut reader, writer) = a.split().unwrap();
        reader.ping(Some(Duration::from_millis(50))).unwrap();
        // Reader blocked (with pings) while 4 threads write at the same time.
        let ts: Vec<_> = (0..4u32)
            .map(|k| {
                let e = writer.clone();
                std::thread::spawn(move || {
                    for i in 0..50u32 {
                        e.send(&(k, i, vec![k as u8; 70_000])).unwrap();
                    }
                })
            })
            .collect();
        let mut seen = [0u32; 4];
        for _ in 0..200 {
            let (k, i, v) = b.receive::<(u32, u32, Vec<u8>)>().unwrap();
            assert_eq!(i, seen[k as usize], "order per writer");
            assert!(v.iter().all(|&x| x == k as u8));
            seen[k as usize] += 1;
        }
        ts.into_iter().for_each(|t| t.join().unwrap());
        std::thread::sleep(Duration::from_millis(200)); // a few pings go out
        b.send(&9u8).unwrap();
        assert_eq!(reader.receive::<u8>().unwrap(), 9);
    }

    #[test]
    fn filter_rejects_before_noise() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let b = Identity::generate().unwrap();
            Session::accept_if(l.accept().unwrap().0, &b, |xff| xff.is_some()).is_err()
        });
        assert!(Session::connect(&url, &Identity::generate().unwrap()).is_err());
        assert!(t.join().unwrap());
    }

    #[test]
    fn reflected_proof_rejected() {
        // A responder that sends back the initiator's proof as its own.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let stream = Stream::new(l.accept().unwrap().0).unwrap();
            let mut ws = tungstenite::accept_with_config(stream, Some(config_ws())).unwrap();
            let b = snow::Builder::new(NOISE.parse().unwrap());
            let kp = b.generate_keypair().unwrap();
            let mut hs = b.local_private_key(&kp.private).unwrap().build_responder().unwrap();
            let (mut buf, mut plain) = (vec![0u8; NOISE_MAX], vec![0u8; NOISE_MAX]);
            hs.read_message(&read_frame(&mut ws).unwrap(), &mut plain).unwrap();
            let n = hs.write_message(&[], &mut buf).unwrap();
            ws.send(Message::binary(buf[..n].to_vec())).unwrap();
            hs.read_message(&read_frame(&mut ws).unwrap(), &mut plain).unwrap();
            let mut tr = hs.into_transport_mode().unwrap();
            let n = tr.read_message(&read_frame(&mut ws).unwrap(), &mut plain).unwrap();
            let proof = plain[..n].to_vec();
            let n = tr.write_message(&proof, &mut buf).unwrap();
            ws.send(Message::binary(buf[..n].to_vec())).unwrap();
        });
        let a = Identity::generate().unwrap();
        let r = Session::connect(&url, &a);
        assert!(r.is_err(), "the reflected proof must be rejected");
        t.join().unwrap();
    }
}
