//! The model and its score, in integers only, so that every CPU and every GPU gives the same score.
//! Mirror of shaders/eval.wgsl and shaders/perturb.wgsl: any change here must be made there too.
//!
//! A character-level model: the 8 previous symbols, each turned into 16 numbers (embedding), feed 128 hidden
//! units (ReLU), which give a score to each of the 50 possible next symbols. Every weight is an 8-bit integer.

/// Symbols, same order as corpus.py.
pub const ALPHABET: &str = " abcdefghijklmnopqrstuvwxyzàâçéèêëîïôùûü.,;:!?'-\n0";
pub const V: usize = 50;
pub const K: usize = 8;
pub const D: usize = 16;
pub const IN: usize = K * D;
pub const H: usize = 128;

pub const EMB: usize = 0;
pub const W1: usize = EMB + V * D;
pub const B1: usize = W1 + H * IN;
pub const W2: usize = B1 + H;
pub const B2: usize = W2 + V * H;
/// Number of weights, then the same rounded up to whole 32-bit words of four weights.
pub const NP: usize = B2 + V;
pub const NW: usize = NP.div_ceil(4);

/// Shift after each layer; biases are multiplied by 64 before it.
const SHIFT: u32 = 7;
const BIAS: i32 = 64;
/// After the last shift, one unit of score is 1/16 nat. The loss comes out in units of 1/1024 nat.
pub const LOSS_PER_NAT: f64 = 1024.0;

/// Same mixing function as spike/gpu and the shaders.
#[inline(always)]
pub fn word(i: u32, seed: u32) -> u32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ seed;
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}

/// Noise of weight `j` for pair `p` of generation `round`: -2 to 2, binomial, variance 1.
#[inline(always)]
pub fn noise(round: u32, p: u32, j: u32) -> i32 {
    (word(j, word(p, round)) & 0xF).count_ones() as i32 - 2
}

/// Training position `b` of the batch of generation `round`, among `len` symbols: the symbol to guess.
#[inline(always)]
pub fn position(round: u32, b: u32, len: u32) -> u32 {
    K as u32 + word(b, round ^ 0x5EED_0001) % (len - K as u32)
}

/// Weights of variant `v`: pair v / 2, plus the noise for even variants, minus for odd ones.
pub fn perturb(base: &[i8], round: u32, v: u32, sigma: i32, out: &mut [i8]) {
    let (p, sign) = (v / 2, if v % 2 == 0 { sigma } else { -sigma });
    for (j, (o, &q)) in out.iter_mut().zip(base).enumerate() {
        *o = (q as i32 + sign * noise(round, p, j as u32)).clamp(-127, 127) as i8;
    }
}

/// Lookup tables of the loss, computed once by whoever sends the work and shipped with it.
pub struct Tables {
    /// exp(-k / 16) in units of 2^-20.
    pub exp: [u32; 256],
    /// ln(1 + f / 256) in units of 1/1024 nat.
    pub ln: [u32; 256],
}
pub const LN2: i32 = 710; // ln 2 in units of 1/1024 nat

impl Tables {
    pub fn new() -> Self {
        let mut t = Tables { exp: [0; 256], ln: [0; 256] };
        for k in 0..256 {
            t.exp[k] = ((1u64 << 20) as f64 * (-(k as f64) / 16.0).exp()).round() as u32;
            t.ln[k] = (1024.0 * (1.0 + k as f64 / 256.0).ln()).round() as u32;
        }
        t
    }
}

#[inline(always)]
fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(&x, &y)| x as i32 * y as i32).sum()
}

/// Scores (in units of 1/16 nat) of each next symbol after `context` (K symbols).
#[inline(always)]
pub fn logits(w: &[i8], context: &[u8], z: &mut [i32; V]) {
    let mut x = [0i8; IN];
    for (k, &c) in context.iter().enumerate() {
        x[k * D..][..D].copy_from_slice(&w[EMB + c as usize * D..][..D]);
    }
    let mut h = [0i8; H];
    for (i, h) in h.iter_mut().enumerate() {
        let acc = w[B1 + i] as i32 * BIAS + dot(&w[W1 + i * IN..][..IN], &x);
        *h = (acc >> SHIFT).clamp(0, 127) as i8;
    }
    for (o, z) in z.iter_mut().enumerate() {
        *z = (w[B2 + o] as i32 * BIAS + dot(&w[W2 + o * H..][..H], &h)) >> SHIFT;
    }
}

/// Cross-entropy of `target` given the scores, in units of 1/1024 nat. Exact integer arithmetic.
#[inline(always)]
pub fn loss(z: &[i32; V], target: u8, t: &Tables) -> i32 {
    let m = *z.iter().max().unwrap();
    let sum: u32 = z.iter().map(|&v| t.exp[((m - v) as u32).min(255) as usize]).sum();
    let e = 31 - sum.leading_zeros(); // sum >= 2^20, so e >= 20
    let frac = (sum >> (e - 8)) & 255;
    (m - z[target as usize]) * 64 + (e as i32 - 20) * LN2 + t.ln[frac as usize] as i32
}

/// Total loss of weights `w` over the batch of generation `round`.
pub fn score(w: &[i8], text: &[u8], round: u32, batch: u32, t: &Tables) -> i32 {
    let mut z = [0; V];
    let mut total = 0i32;
    for b in 0..batch {
        let pos = position(round, b, text.len() as u32) as usize;
        logits(w, &text[pos - K..pos], &mut z);
        total = total.wrapping_add(loss(&z, text[pos], t));
    }
    total
}

/// Mean loss in bits per symbol over every position of `text` (or the first `limit`).
pub fn bits(w: &[i8], text: &[u8], limit: usize, t: &Tables) -> f64 {
    let n = (text.len() - K).min(limit);
    let mut z = [0; V];
    let total: i64 = (K..K + n)
        .map(|pos| {
            logits(w, &text[pos - K..pos], &mut z);
            loss(&z, text[pos], t) as i64
        })
        .sum();
    total as f64 / n as f64 / LOSS_PER_NAT / std::f64::consts::LN_2
}

/// Weights packed four per 32-bit word, little end first, as the GPU reads them.
pub fn pack(w: &[i8]) -> Vec<u32> {
    let mut out = vec![0u32; NW];
    for (j, &x) in w.iter().enumerate() {
        out[j / 4] |= (x as u8 as u32) << (8 * (j % 4));
    }
    out
}

pub fn decode(s: &[u8]) -> String {
    let a: Vec<char> = ALPHABET.chars().collect();
    s.iter().map(|&c| a[c as usize]).collect()
}
pub fn encode(s: &str) -> Vec<u8> {
    s.chars().filter_map(|c| ALPHABET.chars().position(|a| a == c).map(|i| i as u8)).collect()
}
