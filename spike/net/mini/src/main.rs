//! Spike 2: minimal stack (snow + ed25519-dalek + blake3 + tungstenite), std threads.
//!
//! mini listen <ip:port>        accepts WebSocket peers
//! mini dial ws://<ip:port>     connects and stays connected, doing nothing
//!
//! Handshake: Noise_XX_25519_ChaChaPoly_SHA256 (the libp2p-noise suite), then each peer
//! sends its Ed25519 key and its signature of the handshake hash; PeerId = blake3(key).
//! Env KEEPALIVE_S: periodic WebSocket ping (default: none, the socket sleeps).
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use tungstenite::{Message, WebSocket};

const NOISE: &str = "Noise_XX_25519_ChaChaPoly_SHA256";

fn recv(ws: &mut WebSocket<TcpStream>) -> Vec<u8> {
    loop {
        match ws.read().expect("read") {
            Message::Binary(b) => return b.to_vec(),
            Message::Close(_) => panic!("closed"),
            _ => {}
        }
    }
}

fn session(mut ws: WebSocket<TcpStream>, initiator: bool, id: &SigningKey) {
    let b = snow::Builder::new(NOISE.parse().unwrap());
    let kp = b.generate_keypair().unwrap();
    let b = b.local_private_key(&kp.private).unwrap();
    let mut hs = if initiator { b.build_initiator() } else { b.build_responder() }.unwrap();
    let mut buf = vec![0u8; 65535];
    let mut out = vec![0u8; 65535];
    // XX: -> e ; <- e, ee, s, es ; -> s, se
    for step in 0..3 {
        let my_turn = (step % 2 == 0) == initiator;
        if my_turn {
            let n = hs.write_message(&[], &mut buf).unwrap();
            ws.send(Message::binary(buf[..n].to_vec())).unwrap();
        } else {
            let m = recv(&mut ws);
            hs.read_message(&m, &mut out).unwrap();
        }
    }
    let h = hs.get_handshake_hash().to_vec();
    let mut tr = hs.into_transport_mode().unwrap();
    // Bind the Ed25519 identity to this Noise session.
    let mut proof = id.verifying_key().to_bytes().to_vec();
    proof.extend_from_slice(&id.sign(&h).to_bytes());
    let n = tr.write_message(&proof, &mut buf).unwrap();
    ws.send(Message::binary(buf[..n].to_vec())).unwrap();
    let m = recv(&mut ws);
    let n = tr.read_message(&m, &mut out).unwrap();
    assert_eq!(n, 96);
    let vk = VerifyingKey::from_bytes(out[..32].try_into().unwrap()).unwrap();
    let sig = Signature::from_bytes(out[32..96].try_into().unwrap());
    vk.verify(&h, &sig).expect("identity");
    println!("CONNECTED {}", blake3::hash(vk.as_bytes()).to_hex());

    let ka = std::env::var("KEEPALIVE_S").ok().and_then(|v| v.parse::<u64>().ok());
    ws.get_mut().set_read_timeout(ka.map(Duration::from_secs)).unwrap();
    loop {
        match ws.read() {
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                ws.send(Message::Ping(Default::default())).unwrap();
            }
            Err(e) => {
                println!("CLOSED {e}");
                break;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap();
    let id = SigningKey::from_bytes(&seed);
    println!("ME {}", blake3::hash(id.verifying_key().as_bytes()).to_hex());
    match args[1].as_str() {
        "listen" => {
            let l = TcpListener::bind(&args[2]).unwrap();
            println!("LISTEN ws://{}", l.local_addr().unwrap());
            for s in l.incoming() {
                let s = s.unwrap();
                let id = id.clone();
                std::thread::spawn(move || session(tungstenite::accept(s).unwrap(), false, &id));
            }
        }
        "dial" => {
            let url = &args[2];
            let host = url.trim_start_matches("ws://");
            let s = TcpStream::connect(host).unwrap();
            let (ws, _) = tungstenite::client(url.as_str(), s).unwrap();
            session(ws, true, &id);
        }
        _ => panic!("usage: mini listen|dial <addr>"),
    }
}
