//! Spike 2: minimal libp2p peer to measure weight (binary, RSS, wakeups, network when idle).
//!
//! lp2p listen <multiaddr>           listens, prints its /p2p/... addresses
//! lp2p dial <multiaddr/p2p/...>     connects to the peer and stays connected, doing nothing
//!
//! Env: QUIC_KEEPALIVE_S (libp2p default: 5 s), QUIC_IDLE_S (default: 10 s).
use futures::StreamExt;
use libp2p::{
    dcutr, identify, kad, noise, relay, swarm::NetworkBehaviour, swarm::SwarmEvent, tcp, yamux,
    Multiaddr, StreamProtocol,
};
use std::time::Duration;

#[derive(NetworkBehaviour)]
struct Behaviour {
    relay: relay::client::Behaviour,
    dcutr: dcutr::Behaviour,
    identify: identify::Behaviour,
    kad: kad::Behaviour<kad::store::MemoryStore>,
    #[cfg(feature = "full")]
    gossipsub: libp2p::gossipsub::Behaviour,
    #[cfg(feature = "full")]
    ping: libp2p::ping::Behaviour,
}

fn env_secs(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|v| v.parse().ok())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (cmd, addr) = (args[1].as_str(), args[2].parse::<Multiaddr>()?);

    let mut quic_cfg = |mut c: libp2p::quic::Config| {
        if let Some(s) = env_secs("QUIC_KEEPALIVE_S") {
            c.keep_alive_interval = Duration::from_secs(s);
        }
        if let Some(s) = env_secs("QUIC_IDLE_S") {
            c.max_idle_timeout = (s * 1000) as u32;
        }
        c
    };

    let builder = libp2p::SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)?
        .with_quic_config(&mut quic_cfg);
    #[cfg(feature = "full")]
    let builder = builder
        .with_dns()?
        .with_websocket(noise::Config::new, yamux::Config::default)
        .await?;
    let mut swarm = builder
        .with_relay_client(noise::Config::new, yamux::Config::default)?
        .with_behaviour(|key, relay| {
            let pid = key.public().to_peer_id();
            let mut kad = kad::Behaviour::with_config(
                pid,
                kad::store::MemoryStore::new(pid),
                kad::Config::new(StreamProtocol::new("/nuclear/kad/1")),
            );
            kad.set_mode(Some(kad::Mode::Client));
            Ok(Behaviour {
                relay,
                dcutr: dcutr::Behaviour::new(pid),
                identify: identify::Behaviour::new(identify::Config::new(
                    "/nuclear/1".into(),
                    key.public(),
                )),
                kad,
                #[cfg(feature = "full")]
                gossipsub: libp2p::gossipsub::Behaviour::new(
                    libp2p::gossipsub::MessageAuthenticity::Signed(key.clone()),
                    libp2p::gossipsub::Config::default(),
                )?,
                #[cfg(feature = "full")]
                ping: libp2p::ping::Behaviour::default(),
            })
        })?
        // Keep the connection open without application traffic ("a connected peer").
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(24 * 3600)))
        .build();

    match cmd {
        "listen" => {
            swarm.listen_on(addr)?;
        }
        "dial" => {
            swarm.dial(addr)?;
        }
        _ => panic!("usage: lp2p listen|dial <multiaddr>"),
    }
    let me = *swarm.local_peer_id();
    loop {
        match swarm.select_next_some().await {
            SwarmEvent::NewListenAddr { address, .. } => println!("LISTEN {address}/p2p/{me}"),
            SwarmEvent::ConnectionEstablished { peer_id, .. } => println!("CONNECTED {peer_id}"),
            SwarmEvent::ConnectionClosed { peer_id, cause, .. } => {
                println!("CLOSED {peer_id} {cause:?}")
            }
            _ => {}
        }
    }
}
