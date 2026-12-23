//! JavaScript binding (wasm-bindgen) of the browser gluon. No I/O here:
//! `web/gluon.js` holds the WebSocket, the key and the workers of the channels,
//! and drains the actions after each event.

use nuclear_core::{Outcome, PeerId, hex};
use wasm_bindgen::prelude::*;

fn js_err(e: std::io::Error) -> JsError {
    JsError::new(&e.to_string())
}

fn array<const N: usize>(o: &[u8], what: &str) -> Result<[u8; N], JsError> {
    o.try_into().map_err(|_| JsError::new(&format!("{what}: {N} bytes expected")))
}

#[wasm_bindgen]
pub struct Gluon(crate::Gluon);

#[wasm_bindgen]
impl Gluon {
    /// `me`: raw Ed25519 public key (32 bytes) of the gluon's identity.
    #[wasm_bindgen(constructor)]
    pub fn new(link: &str, me: &[u8], channels: u16) -> Result<Gluon, JsError> {
        let me = PeerId(array(me, "public key")?);
        crate::Gluon::new(link, me, channels).map(Gluon).map_err(js_err)
    }

    pub fn url(&self) -> String {
        self.0.url().to_string()
    }

    pub fn source(&self) -> String {
        self.0.source().hex()
    }

    pub fn reaction(&self) -> String {
        hex(&self.0.reaction().id)
    }

    pub fn channels(&self) -> u16 {
        self.0.channels()
    }

    pub fn opened(&mut self) -> Result<(), JsError> {
        self.0.opened().map_err(js_err)
    }

    pub fn frame(&mut self, t: &[u8]) -> Result<(), JsError> {
        self.0.frame(t).map_err(js_err)
    }

    pub fn signed(&mut self, sig: &[u8]) -> Result<(), JsError> {
        self.0.signed(array(sig, "signature")?).map_err(js_err)
    }

    /// `outcome`: 0 = Ok, 1 = OutOfFuel, 2 = Trap.
    pub fn done(&mut self, tag: u32, outcome: u8, output: Vec<u8>, fuel_used: u64) -> Result<(), JsError> {
        let o = match outcome {
            0 => Outcome::Ok,
            1 => Outcome::OutOfFuel,
            2 => Outcome::Trap,
            _ => return Err(JsError::new("unknown outcome")),
        };
        self.0.done(tag, o, output, fuel_used).map_err(js_err)
    }

    pub fn failed(&mut self, tag: u32) -> Result<(), JsError> {
        self.0.failed(tag).map_err(js_err)
    }

    pub fn action(&mut self) -> Option<Action> {
        self.0.action().map(Action::from)
    }
}

/// A flattened action: `kind` says which fields matter.
/// 1 Send (bytes), 2 Sign (bytes), 3 Module (bytes),
/// 4 Execute (tag, bytes = input, a, b, fuel_max, mem_max), 5 End (pions).
#[wasm_bindgen]
pub struct Action {
    pub kind: u8,
    pub tag: u32,
    pub a: u64,
    pub b: u64,
    pub fuel_max: u64,
    pub mem_max: u32,
    pub pions: u64,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
impl Action {
    /// The bytes of the action (the buffer passes to JavaScript, only once).
    pub fn bytes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}

impl From<crate::Action> for Action {
    fn from(a: crate::Action) -> Self {
        let mut x = Action { kind: 0, tag: 0, a: 0, b: 0, fuel_max: 0, mem_max: 0, pions: 0, bytes: Vec::new() };
        match a {
            crate::Action::Send(o) => (x.kind, x.bytes) = (1, o),
            crate::Action::Sign(o) => (x.kind, x.bytes) = (2, o),
            crate::Action::Module(o) => (x.kind, x.bytes) = (3, o),
            crate::Action::Execute { tag, nucleon } => {
                x.kind = 4;
                x.tag = tag;
                x.a = nucleon.a;
                x.b = nucleon.b;
                x.fuel_max = nucleon.fuel_max;
                x.mem_max = nucleon.mem_max;
                // Gluon::frame only emits inline inputs (the others are discarded).
                if let nuclear_core::InlineOrRef::Inline(o) = nucleon.input {
                    x.bytes = o;
                }
            }
            crate::Action::End { pions } => (x.kind, x.pions) = (5, pions),
        }
        x
    }
}

/// Fallback of the key (Q5) when WebCrypto does not offer Ed25519: the seed
/// lives in IndexedDB and the signature is done here, with `ed25519-dalek`.
#[wasm_bindgen]
pub fn sign_with_seed(seed: &[u8], bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    let id = nuclear_net::Identity::from_seed(array(seed, "seed")?);
    Ok(id.sign_bytes(bytes).to_vec())
}

/// Public key (the `PeerId`) of a fallback seed.
#[wasm_bindgen]
pub fn seed_public(seed: &[u8]) -> Result<Vec<u8>, JsError> {
    Ok(nuclear_net::Identity::from_seed(array(seed, "seed")?).peer_id().0.to_vec())
}
