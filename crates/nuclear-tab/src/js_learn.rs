//! JavaScript binding of the training node (design § 4.9), built with the `learn` feature
//! only: the π page does not carry it. No I/O here: `demo/learn/web/` holds the links,
//! the channels and the directory.

use nuclear_core::learn::{self, Chain, Settings};
use nuclear_core::logbook::{State, WorkOrder};
use nuclear_core::{PeerId, hex};
use wasm_bindgen::prelude::*;

use crate::js::{array, common, ko, read};

/// The scores of variants `[a, b)` on the base `w`: what a channel computes (a worker).
#[wasm_bindgen]
pub fn learn_scores(w: &[u8], text: &[u8], settings: &[u8], round: u32, a: u32, b: u32) -> Result<Vec<u8>, JsError> {
    let s: Settings = read(settings)?;
    if w.len() != learn::NP || text.len() <= learn::K {
        return Err(JsError::new("weights or text of the wrong size"));
    }
    let w: Vec<i8> = w.iter().map(|&x| x as i8).collect();
    Ok(learn::to_bytes(&learn::scores(&w, text, &s, round, a, b)))
}

#[wasm_bindgen]
pub struct Learner(crate::Node<Chain>);

common!(Learner);

#[wasm_bindgen]
impl Learner {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &[u8],
        work_order: &[u8],
        me: &[u8],
        card: &[u8],
        text: Vec<u8>,
        channels: u16,
        fanout: usize,
        random: u64,
    ) -> Result<Learner, JsError> {
        let c: WorkOrder = read(work_order)?;
        let (source, me) = (PeerId(array(source)?), PeerId(array(me)?));
        crate::Node::learning(source, &c, me, read(card)?, text, None, channels, fanout, random)
            .map(Learner)
            .map_err(ko)
    }

    pub fn module_id(&mut self) -> Vec<u8> {
        self.0.logbook().work_order().body.reaction.module_id.to_vec()
    }
    pub fn settings(&mut self) -> Vec<u8> {
        self.0.logbook().work_order().body.reaction.input.clone()
    }

    /// What a channel needs for `grain`: `round (4, little end) ‖ generation (4) ‖ weights`;
    /// empty if the grain belongs to no generation kept.
    pub fn task(&mut self, grain: u32) -> Vec<u8> {
        let Some((g, round, w)) = self.0.logbook().task(grain as usize) else { return Vec::new() };
        let mut o = Vec::with_capacity(8 + w.len());
        o.extend(round.to_le_bytes());
        o.extend(g.to_le_bytes());
        o.extend(w.iter().map(|&x| x as u8));
        o
    }

    /// 1 byte per grain of the open generation: 0 free, 1 a single receipt, 2 confirmed,
    /// 3 disputed; +4 if I contributed to it.
    pub fn grid(&mut self) -> Vec<u8> {
        let to = |s: State| match s {
            State::Free => 0,
            State::Single => 1,
            State::Confirmed => 2,
            State::Disputed => 3,
        };
        self.0.logbook().grid().into_iter().map(|(s, mine)| to(s) + u8::from(mine) * 4).collect()
    }

    /// nodes, channels, coordinators, root, children, participants, banned, refused,
    /// generation, generations, reopened.
    pub fn state(&mut self) -> Vec<u32> {
        let (n, c, k) = self.0.network();
        let (r, e, f) = (self.0.is_root(), self.0.children(), self.0.refused_entries());
        let b = self.0.logbook();
        let (a, x) = (b.participants(), b.banned().len());
        let (g, total, reopened) = (b.current().g, b.settings().generations, b.reopened);
        vec![n, c, k, r.into(), e as u32, a as u32, x as u32, f as u32, g, total, reopened]
    }

    /// BLAKE3 of the weights of the open generation (the same in every honest tab).
    pub fn weights_hash(&mut self) -> String {
        let w: Vec<u8> = self.0.logbook().current().weights.iter().map(|&x| x as u8).collect();
        hex(&nuclear_core::hash(&w))
    }

    /// Bits per letter on `text` (never used for training), first `limit` positions.
    pub fn bits(&mut self, text: &[u8], limit: usize) -> f64 {
        self.0.logbook().bits(text, limit)
    }

    /// `n` letters written by the model after `prompt`.
    pub fn sample(&mut self, prompt: &str, n: usize, seed: u32) -> String {
        learn::sample(&self.0.logbook().current().weights, prompt, n, seed)
    }
}
