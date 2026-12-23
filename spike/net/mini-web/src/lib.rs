//! Spike 2: browser gluon, minimal stack. Same handshake as `mini` (Noise XX + Ed25519 proof).
#![cfg(target_arch = "wasm32")]
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, MessageEvent, WebSocket};

const NOISE: &str = "Noise_XX_25519_ChaChaPoly_SHA256";

enum Noise {
    Hs(snow::HandshakeState),
    Proof(snow::TransportState, Vec<u8>),
    Done(snow::TransportState),
    Gone,
}

thread_local! { static STATE: RefCell<String> = RefCell::new(String::from("init")); }

#[wasm_bindgen]
pub fn state() -> String {
    STATE.with(|s| s.borrow().clone())
}

fn set(s: String) {
    STATE.with(|st| *st.borrow_mut() = s);
}

#[wasm_bindgen]
pub fn start(url: String) -> Result<(), JsError> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| JsError::new(&e.to_string()))?;
    let id = SigningKey::from_bytes(&seed);
    let b = snow::Builder::new(NOISE.parse()?);
    let kp = b.generate_keypair()?;
    let hs = b.local_private_key(&kp.private)?.build_initiator()?;
    let ws = WebSocket::new(&url).map_err(|_| JsError::new("ws"))?;
    ws.set_binary_type(BinaryType::Arraybuffer);
    let st = Rc::new(RefCell::new(Noise::Hs(hs)));

    let (ws1, st1) = (ws.clone(), st.clone());
    let onopen = Closure::<dyn FnMut()>::new(move || {
        let mut buf = [0u8; 1024];
        if let Noise::Hs(hs) = &mut *st1.borrow_mut() {
            let n = hs.write_message(&[], &mut buf).unwrap();
            ws1.send_with_u8_array(&buf[..n]).unwrap();
        }
    });
    let (ws2, st2) = (ws.clone(), st.clone());
    let onmsg = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        let msg = js_sys::Uint8Array::new(&e.data()).to_vec();
        let (mut buf, mut out) = ([0u8; 1024], [0u8; 1024]);
        let mut cur = st2.borrow_mut();
        *cur = match std::mem::replace(&mut *cur, Noise::Gone) {
            Noise::Hs(mut hs) => {
                // <- e, ee, s, es ; -> s, se ; then proof of identity
                hs.read_message(&msg, &mut out).unwrap();
                let n = hs.write_message(&[], &mut buf).unwrap();
                ws2.send_with_u8_array(&buf[..n]).unwrap();
                let h = hs.get_handshake_hash().to_vec();
                let mut tr = hs.into_transport_mode().unwrap();
                let mut proof = id.verifying_key().to_bytes().to_vec();
                proof.extend_from_slice(&id.sign(&h).to_bytes());
                let n = tr.write_message(&proof, &mut buf).unwrap();
                ws2.send_with_u8_array(&buf[..n]).unwrap();
                Noise::Proof(tr, h)
            }
            Noise::Proof(mut tr, h) => {
                let n = tr.read_message(&msg, &mut out).unwrap();
                let vk = VerifyingKey::from_bytes(out[..32].try_into().unwrap()).unwrap();
                let sig = Signature::from_bytes(out[32..n].try_into().unwrap());
                match vk.verify(&h, &sig) {
                    Ok(()) => set(format!("connected {}", blake3::hash(vk.as_bytes()).to_hex())),
                    Err(e) => set(format!("error {e}")),
                }
                Noise::Done(tr)
            }
            s => s,
        };
    });
    ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(onmsg.as_ref().unchecked_ref()));
    onopen.forget();
    onmsg.forget();
    Ok(())
}
