//! Control connection of a source or a coordinator to a relay (design § 6.4): it
//! publishes its photons there, receives the circuits of the gluons that cannot
//! reach it directly, and (coordinator) follows its source's photons there.
//! Reconnection after a cut (doubled wait, 60 s at most): the last photon and the
//! subscriptions are sent again.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nuclear_core::msg::Relay;
use nuclear_core::{PeerId, Photon, relay_address};
use nuclear_net::relay::{Control, Ping};
use nuclear_net::{Identity, Session, Writer};

use crate::Error;
use crate::node::{Node, serve};

pub struct RelayLink {
    pub url: String,
    pub relay: PeerId,
    writer: Mutex<Option<Writer>>,
    last_photon: Mutex<Option<Photon>>,
    /// `Follow` and `FollowReaction` sent, to send again after a reconnection.
    subscriptions: Mutex<Vec<Relay>>,
    /// Where to push the received photons (coordinator), if it wants them.
    photons: Option<Sender<Photon>>,
    /// The node that serves the incoming circuits (a coordinator has one only
    /// during a delegation).
    pub target: Mutex<Option<Arc<Node>>>,
}

impl RelayLink {
    pub fn launch(
        url: &str,
        ping: Ping,
        id: Arc<Identity>,
        photons: Option<Sender<Photon>>,
    ) -> Result<Arc<Self>, Error> {
        let c = Control::connect(url, None, &id, ping)?;
        println!("RELAY {} nat={}", c.relay.hex(), c.nat);
        let r = Arc::new(RelayLink {
            url: url.to_string(),
            relay: c.relay,
            writer: Mutex::new(None),
            last_photon: Mutex::new(None),
            subscriptions: Mutex::new(Vec::new()),
            photons,
            target: Mutex::new(None),
        });
        *r.writer.lock().unwrap() = Some(c.writer.clone());
        let r2 = r.clone();
        std::thread::spawn(move || listen(r2, id, ping, c));
        Ok(r)
    }

    /// Address "open a circuit to me on this relay", for the photon.
    pub fn address(&self) -> String {
        relay_address(&self.url, &self.relay)
    }

    /// Publishes the photon, and keeps it to publish it again after a
    /// reconnection.
    pub fn publish(&self, photon: Photon) {
        self.send(&Relay::Publish(photon.clone()));
        *self.last_photon.lock().unwrap() = Some(photon);
    }

    pub fn subscribe(&self, m: Relay) {
        self.send(&m);
        self.subscriptions.lock().unwrap().push(m);
    }

    fn send(&self, m: &Relay) {
        if let Some(e) = self.writer.lock().unwrap().as_ref()
            && let Err(err) = e.send(m)
        {
            eprintln!("relay {}: {err}", self.url);
            e.cut();
        }
    }
}

fn listen(r: Arc<RelayLink>, id: Arc<Identity>, ping: Ping, first: Control) {
    let mut c = Some(first);
    let mut waiting = Duration::from_secs(1);
    loop {
        let mut ctl = match c.take() {
            Some(ctl) => ctl,
            None => match Control::connect(&r.url, Some(r.relay), &id, ping) {
                Ok(ctl) => {
                    // Reconnected: the relay has forgotten everything about us.
                    let last = r.last_photon.lock().unwrap().clone();
                    let resend = last.map(Relay::Publish).into_iter().chain(r.subscriptions.lock().unwrap().clone());
                    for m in resend {
                        let _ = ctl.writer.send(&m);
                    }
                    ctl
                }
                Err(e) => {
                    eprintln!("relay {}: {e}", r.url);
                    std::thread::sleep(waiting);
                    waiting = (waiting * 2).min(Duration::from_secs(60));
                    continue;
                }
            },
        };
        *r.writer.lock().unwrap() = Some(ctl.writer.clone());
        waiting = Duration::from_secs(1);
        loop {
            match ctl.reader.receive::<Relay>() {
                Ok(Relay::Incoming { token, .. }) => {
                    let target = r.target.lock().unwrap().clone();
                    if let Some(n) = target {
                        let (url, relay) = (r.url.clone(), r.relay);
                        serve(&n, move |n| Session::accept_circuit(&url, relay, token, &n.id));
                    }
                }
                Ok(Relay::Photon(p)) => {
                    if let Some(tx) = &r.photons {
                        let _ = tx.send(p);
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("relay {}: {e}", r.url);
                    break;
                }
            }
        }
        *r.writer.lock().unwrap() = None;
        std::thread::sleep(waiting);
    }
}
