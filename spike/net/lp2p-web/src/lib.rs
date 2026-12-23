//! Spike 2: libp2p browser gluon (strict set). `start(addr)` builds the swarm and connects.
#![cfg(target_arch = "wasm32")]
use futures::StreamExt;
use libp2p::{
    core::{muxing::StreamMuxerBox, upgrade::Version, Transport},
    identify, kad, noise, relay,
    swarm::{NetworkBehaviour, SwarmEvent},
    webrtc_websys, websocket_websys, yamux, Multiaddr, StreamProtocol,
};
use std::{cell::RefCell, time::Duration};
use wasm_bindgen::prelude::*;

#[derive(NetworkBehaviour)]
struct Behaviour {
    relay: relay::client::Behaviour,
    identify: identify::Behaviour,
    kad: kad::Behaviour<kad::store::MemoryStore>,
}

thread_local! { static STATE: RefCell<String> = RefCell::new(String::from("init")); }

#[wasm_bindgen]
pub fn state() -> String {
    STATE.with(|s| s.borrow().clone())
}

#[wasm_bindgen]
pub fn start(addr: String) -> Result<(), JsError> {
    let addr: Multiaddr = addr.parse()?;
    let mut swarm = libp2p::SwarmBuilder::with_new_identity()
        .with_wasm_bindgen()
        .with_other_transport(|key| {
            Ok(websocket_websys::Transport::default()
                .upgrade(Version::V1)
                .authenticate(noise::Config::new(key)?)
                .multiplex(yamux::Config::default())
                .boxed())
        })?
        .with_other_transport(|key| {
            Ok(webrtc_websys::Transport::new(webrtc_websys::Config::new(key))
                .map(|(p, c), _| (p, StreamMuxerBox::new(c))))
        })?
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
                identify: identify::Behaviour::new(identify::Config::new(
                    "/nuclear/1".into(),
                    key.public(),
                )),
                kad,
            })
        })?
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(24 * 3600)))
        .build();
    swarm.dial(addr)?;
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            let ev = swarm.select_next_some().await;
            let s = match ev {
                SwarmEvent::ConnectionEstablished { peer_id, .. } => format!("connected {peer_id}"),
                SwarmEvent::ConnectionClosed { cause, .. } => format!("closed {cause:?}"),
                SwarmEvent::OutgoingConnectionError { error, .. } => format!("error {error}"),
                _ => continue,
            };
            STATE.with(|st| *st.borrow_mut() = s);
        }
    });
    Ok(())
}
