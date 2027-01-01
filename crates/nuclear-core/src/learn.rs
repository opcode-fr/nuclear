//! Training a small model together: a **chain** of reactions (design § 4.9).
//!
//! The model is the letter-by-letter text model of spike 4: the 8 previous symbols, each
//! turned into 16 numbers, feed 128 hidden units, which score each of the 50 possible next
//! symbols. Every weight is an 8-bit integer and every computation is in integers, so that
//! every CPU and every GPU gives the same score (mirror: `demo/learn/web/*.wgsl`).
//!
//! Generation `g` scores variants of the weights `W_g` (a variant = the base plus or minus a
//! seeded noise); `W_{g+1}` follows from the scores, in integers, in every node. Generation
//! `g` is the reaction of the work order whose input also carries `g` and `hash(W_g)`: its
//! receipts are tied to the weights they were computed on.
//!
//! No I/O.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use borsh::{BorshDeserialize, BorshSerialize};

use crate::logbook::{Card, Entry, Logbook, Refusal, State, VerifySig, WorkOrder, fingerprint};
use crate::{Hash32, InlineOrRef, Nucleon, PeerId, Pion, Signable, encode, hash};

// ---------------- the model ----------------

/// Symbols, in the order of `spike/learn/corpus.py`.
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
/// Number of weights.
pub const NP: usize = B2 + V;
/// The same in 32-bit words of four weights, as the GPU reads them.
pub const NW: usize = NP.div_ceil(4);

/// Shift after each layer; biases are multiplied by 64 before it.
const SHIFT: u32 = 7;
const BIAS: i32 = 64;
/// One unit of loss is 1/1024 nat.
pub const LOSS_PER_NAT: f64 = 1024.0;
/// ln 2 in units of 1/1024 nat.
const LN2: i32 = 710;

/// exp(-k / 16) in units of 2^-20.
#[rustfmt::skip]
pub static EXP: [u32; 256] = [
    1048576, 985046, 925365, 869300, 816632, 767155, 720675, 677012, 635993, 597461, 561262, 527257, 495312, 465303, 437112, 410628,
    385750, 362378, 340423, 319798, 300422, 282220, 265122, 249059, 233969, 219793, 206477, 193967, 182215, 171175, 160804, 151062,
    141909, 133311, 125235, 117647, 110519, 103823, 97533, 91624, 86072, 80857, 75959, 71356, 67033, 62972, 59157, 55572,
    52206, 49043, 46071, 43280, 40658, 38194, 35880, 33706, 31664, 29746, 27944, 26251, 24660, 23166, 21763, 20444,
    19205, 18042, 16949, 15922, 14957, 14051, 13200, 12400, 11649, 10943, 10280, 9657, 9072, 8522, 8006, 7521,
    7065, 6637, 6235, 5857, 5502, 5169, 4856, 4562, 4285, 4026, 3782, 3553, 3337, 3135, 2945, 2767,
    2599, 2442, 2294, 2155, 2024, 1902, 1786, 1678, 1576, 1481, 1391, 1307, 1228, 1153, 1083, 1018,
    956, 898, 844, 793, 745, 700, 657, 617, 580, 545, 512, 481, 452, 424, 399, 374,
    352, 330, 310, 292, 274, 257, 242, 227, 213, 200, 188, 177, 166, 156, 147, 138,
    129, 122, 114, 107, 101, 95, 89, 84, 78, 74, 69, 65, 61, 57, 54, 51,
    48, 45, 42, 39, 37, 35, 33, 31, 29, 27, 25, 24, 22, 21, 20, 19,
    18, 16, 15, 15, 14, 13, 12, 11, 11, 10, 9, 9, 8, 8, 7, 7,
    6, 6, 6, 5, 5, 5, 4, 4, 4, 4, 3, 3, 3, 3, 3, 3,
    2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// ln(1 + f / 256) in units of 1/1024 nat.
#[rustfmt::skip]
pub static LN: [u32; 256] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 35, 39, 43, 47, 51, 55, 58,
    62, 66, 70, 73, 77, 81, 84, 88, 92, 95, 99, 103, 106, 110, 113, 117,
    121, 124, 128, 131, 135, 138, 142, 145, 149, 152, 156, 159, 162, 166, 169, 173,
    176, 179, 183, 186, 189, 193, 196, 199, 203, 206, 209, 212, 216, 219, 222, 225,
    228, 232, 235, 238, 241, 244, 248, 251, 254, 257, 260, 263, 266, 269, 272, 275,
    278, 282, 285, 288, 291, 294, 297, 300, 303, 306, 308, 311, 314, 317, 320, 323,
    326, 329, 332, 335, 338, 341, 343, 346, 349, 352, 355, 358, 360, 363, 366, 369,
    372, 374, 377, 380, 383, 385, 388, 391, 394, 396, 399, 402, 404, 407, 410, 413,
    415, 418, 421, 423, 426, 428, 431, 434, 436, 439, 442, 444, 447, 449, 452, 454,
    457, 460, 462, 465, 467, 470, 472, 475, 477, 480, 482, 485, 487, 490, 492, 495,
    497, 500, 502, 505, 507, 509, 512, 514, 517, 519, 521, 524, 526, 529, 531, 533,
    536, 538, 541, 543, 545, 548, 550, 552, 555, 557, 559, 562, 564, 566, 568, 571,
    573, 575, 578, 580, 582, 584, 587, 589, 591, 593, 596, 598, 600, 602, 605, 607,
    609, 611, 613, 616, 618, 620, 622, 624, 626, 629, 631, 633, 635, 637, 639, 642,
    644, 646, 648, 650, 652, 654, 656, 659, 661, 663, 665, 667, 669, 671, 673, 675,
    677, 679, 681, 683, 685, 688, 690, 692, 694, 696, 698, 700, 702, 704, 706, 708,
];
/// Mixing function, the same as the shaders.
#[inline(always)]
pub fn word(i: u32, seed: u32) -> u32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ seed;
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}

/// Noise of weight `j` for the pair whose seed is `pair = word(p, round)`: -2 to 2, variance 1.
#[inline(always)]
fn noise(pair: u32, j: u32) -> i32 {
    (word(j, pair) & 0xF).count_ones() as i32 - 2
}

/// Position `b` of the batch of the generation, among `len` symbols: the symbol to guess.
#[inline(always)]
pub fn position(round: u32, b: u32, len: u32) -> u32 {
    K as u32 + word(b, round ^ 0x5EED_0001) % (len - K as u32)
}

/// Weights of variant `v`: pair v / 2, plus the noise for even variants, minus for odd ones.
pub fn perturb(base: &[i8], round: u32, v: u32, sigma: i32, out: &mut [i8]) {
    let (pair, sign) = (word(v / 2, round), if v.is_multiple_of(2) { sigma } else { -sigma });
    for (j, (o, &q)) in out.iter_mut().zip(base).enumerate() {
        *o = (q as i32 + sign * noise(pair, j as u32)).clamp(-127, 127) as i8;
    }
}

#[inline(always)]
fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(&x, &y)| x as i32 * y as i32).sum()
}

/// Scores (in units of 1/16 nat) of each next symbol after `context` (K symbols).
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

/// Cross-entropy of `target`, in units of 1/1024 nat. Exact integer arithmetic.
pub fn loss(z: &[i32; V], target: u8) -> i32 {
    let m = *z.iter().max().expect("V > 0");
    let sum: u32 = z.iter().map(|&v| EXP[((m - v) as u32).min(255) as usize]).sum();
    let e = 31 - sum.leading_zeros(); // sum >= 2^20, so e >= 20
    let frac = (sum >> (e - 8)) & 255;
    (m - z[target as usize]) * 64 + (e as i32 - 20) * LN2 + LN[frac as usize] as i32
}

/// Total loss of weights `w` over the batch of the generation.
pub fn score(w: &[i8], text: &[u8], round: u32, batch: u32) -> i32 {
    let mut z = [0; V];
    let mut total = 0i32;
    for b in 0..batch {
        let pos = position(round, b, text.len() as u32) as usize;
        logits(w, &text[pos - K..pos], &mut z);
        total = total.wrapping_add(loss(&z, text[pos]));
    }
    total
}

/// Scores of variants `[a, b)`: what a grain computes on the CPU.
pub fn scores(base: &[i8], text: &[u8], s: &Settings, round: u32, a: u32, b: u32) -> Vec<i32> {
    let mut w = vec![0i8; NP];
    (a..b)
        .map(|v| {
            perturb(base, round, v, s.sigma, &mut w);
            score(&w, text, round, s.batch)
        })
        .collect()
}

/// Mean loss in bits per symbol over the first `limit` positions of `text` (display only).
pub fn bits(w: &[i8], text: &[u8], limit: usize) -> f64 {
    let n = (text.len() - K).min(limit);
    let mut z = [0; V];
    let total: i64 = (K..K + n)
        .map(|pos| {
            logits(w, &text[pos - K..pos], &mut z);
            i64::from(loss(&z, text[pos]))
        })
        .sum();
    total as f64 / n as f64 / LOSS_PER_NAT / std::f64::consts::LN_2
}

/// Initial weights, from the seed: uniform, scaled so that each layer stays in range.
pub fn init(seed: u32) -> Vec<i8> {
    (0..NP)
        .map(|j| {
            let span = match j {
                j if j < W1 => 31,
                j if j < B1 => 19,
                j if j < W2 => 0,
                j if j < B2 => 7,
                _ => 0,
            };
            if span == 0 { 0 } else { ((word(j as u32, seed ^ 0x1A17) % (2 * span + 1)) as i32 - span as i32) as i8 }
        })
        .collect()
}

fn isqrt(n: u64) -> u64 {
    let mut x = (n as f64).sqrt() as u64;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

/// Moves the base toward the better variant of each pair, **in integers only**: every node
/// gets the same bytes. Each pair votes with its centered rank; each weight follows the
/// noise of the winners, with a seeded rounding so that small steps still move on average.
/// `step`: the learning rate in units of 2^-16.
pub fn update(base: &mut [i8], scores: &[i32], round: u32, step: u32) {
    let pairs = scores.len() / 2;
    if pairs < 2 {
        return;
    }
    // Positive when the "+" variant did better (lower loss).
    let diff: Vec<i64> = (0..pairs).map(|p| i64::from(scores[2 * p + 1]) - i64::from(scores[2 * p])).collect();
    let mut order: Vec<usize> = (0..pairs).collect();
    order.sort_by_key(|&p| (diff[p], p));
    let mut rank = vec![0i32; pairs];
    for (r, &p) in order.iter().enumerate() {
        rank[p] = 2 * r as i32 - (pairs as i32 - 1);
    }
    let norm = isqrt(rank.iter().map(|&r| (i64::from(r) * i64::from(r)) as u64).sum()).max(1) as i64;
    let mut g = vec![0i32; base.len()];
    for (p, &r) in rank.iter().enumerate() {
        let pair = word(p as u32, round);
        for (j, g) in g.iter_mut().enumerate() {
            *g += r * noise(pair, j as u32);
        }
    }
    for (j, (w, &g)) in base.iter_mut().zip(&g).enumerate() {
        // Units of 2^-32 of a weight, then a seeded dither, then the floor.
        let scaled = i64::from(g) * i64::from(step) * 65_536 / norm;
        let moved = (scaled + i64::from(word(j as u32, round ^ 0xD17E))) >> 32;
        *w = (i64::from(*w) + moved).clamp(-127, 127) as i8;
    }
}

/// Samples `n` symbols after `prompt` (display only, floats allowed).
pub fn sample(w: &[i8], prompt: &str, n: usize, seed: u32) -> String {
    let mut s = vec![0u8; K];
    s.extend(encode_text(prompt));
    let mut z = [0; V];
    for i in 0..n {
        logits(w, &s[s.len() - K..], &mut z);
        let m = *z.iter().max().expect("V > 0");
        let weights: Vec<f64> = z.iter().map(|&v| (f64::from(v - m) / 16.0).exp()).collect();
        let mut r = f64::from(word(i as u32, seed)) / 4_294_967_296.0 * weights.iter().sum::<f64>();
        let mut pick = V - 1;
        for (k, &x) in weights.iter().enumerate() {
            if r < x {
                pick = k;
                break;
            }
            r -= x;
        }
        s.push(pick as u8);
    }
    decode_text(&s[K..])
}

pub fn decode_text(s: &[u8]) -> String {
    let a: Vec<char> = ALPHABET.chars().collect();
    s.iter().filter_map(|&c| a.get(c as usize)).collect()
}

pub fn encode_text(s: &str) -> Vec<u8> {
    s.chars().filter_map(|c| ALPHABET.chars().position(|a| a == c).map(|i| i as u8)).collect()
}

/// Scores of a receipt: i32, little end first.
pub fn to_bytes(scores: &[i32]) -> Vec<u8> {
    scores.iter().flat_map(|s| s.to_le_bytes()).collect()
}

pub fn from_bytes(b: &[u8]) -> Vec<i32> {
    b.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect()
}

// ---------------- the chain ----------------

/// Settings of the training, in the input of the work order (signed by the source).
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Settings {
    /// Positions of the text scored per variant.
    pub batch: u32,
    /// Size of the trial steps, in weight units.
    pub sigma: i32,
    /// Learning rate, in units of 2^-16.
    pub step: u32,
    /// Seed of the initial weights and of each generation.
    pub seed: u32,
    pub generations: u32,
    /// BLAKE3 of the training text (symbols).
    pub text: Hash32,
}

/// Seed of generation `g`: its noises and its batch.
pub fn round_of(s: &Settings, g: u32) -> u32 {
    word(g, s.seed)
}

/// Generations kept: a cheater found later than that is only banned from now on.
pub const KEEP: usize = 8;
/// Receipts kept that belong to no known generation yet (ahead of us, or a branch left).
const PENDING_MAX: usize = 4096;

pub struct Generation {
    pub g: u32,
    pub weights: Vec<i8>,
    book: Logbook,
    /// Scores it was closed with.
    closed: Option<Vec<i32>>,
}

/// The generations kept, the last one open. Everything is deduced from the receipts: two
/// nodes that hold the same receipts hold the same weights, whatever the order of arrival.
pub struct Chain {
    order: WorkOrder,
    source: PeerId,
    me: PeerId,
    verify: VerifySig,
    settings: Settings,
    text: Vec<u8>,
    gens: Vec<Generation>,
    cards: BTreeMap<PeerId, Card>,
    pending: VecDeque<Pion>,
    /// Banned in a generation no longer kept.
    sticky: BTreeSet<PeerId>,
    banned: BTreeSet<PeerId>,
    all: bool,
    /// Times a closed generation was reopened (a cheater found late).
    pub reopened: u32,
}

#[derive(Clone, Default, Debug)]
struct Author {
    returned: u32,
    confirmed: u32,
}

impl Author {
    /// Checks still due: at least 3 confirmed receipts, then 5% (design § 4.8).
    fn due(&self) -> u32 {
        let target = 3u32.max(self.returned / 20).min(self.returned);
        target.saturating_sub(self.confirmed)
    }
}

impl Chain {
    /// `start`: a checkpoint `(g, W_g)` deposited by others; `None` starts from the seed.
    pub fn new(
        order: &WorkOrder,
        source: PeerId,
        me: PeerId,
        verify: VerifySig,
        text: Vec<u8>,
        start: Option<(u32, Vec<i8>)>,
    ) -> Option<Self> {
        let settings = Settings::try_from_slice(&order.body.reaction.input).ok()?;
        let fits = order.body.reaction.slice as usize * 4 <= crate::logbook::RESULT_MAX;
        if hash(&text) != settings.text || text.len() <= K + 1 || !fits {
            return None;
        }
        let (g, weights) = start.unwrap_or_else(|| (0, init(settings.seed)));
        if weights.len() != NP || g > settings.generations {
            return None;
        }
        let mut c = Chain {
            order: order.clone(),
            source,
            me,
            verify,
            settings,
            text,
            gens: Vec::new(),
            cards: BTreeMap::new(),
            pending: VecDeque::new(),
            sticky: BTreeSet::new(),
            banned: BTreeSet::new(),
            all: false,
            reopened: 0,
        };
        let first = c.open(g, weights)?;
        c.gens.push(first);
        Some(c)
    }

    fn open(&self, g: u32, weights: Vec<i8>) -> Option<Generation> {
        let suffix = encode(&(g, hash(&weights.iter().map(|&w| w as u8).collect::<Vec<u8>>())));
        let mut book = Logbook::derived(&self.order, self.source, self.me, self.verify, &suffix)?;
        for c in self.cards.values() {
            let _ = book.add(Entry::Card(c.clone()));
        }
        book.exclude(&self.banned);
        Some(Generation { g, weights, book, closed: None })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    pub fn text(&self) -> &[u8] {
        &self.text
    }
    pub fn work_order(&self) -> &WorkOrder {
        &self.order
    }
    /// Grains per generation.
    pub fn per_generation(&self) -> usize {
        self.gens[0].book.grains()
    }
    pub fn generations(&self) -> &[Generation] {
        &self.gens
    }
    /// The open generation.
    pub fn current(&self) -> &Generation {
        self.gens.last().expect("at least one")
    }
    /// Every generation is closed.
    pub fn finished(&self) -> bool {
        self.current().g >= self.settings.generations
    }
    pub fn banned(&self) -> &BTreeSet<PeerId> {
        &self.banned
    }
    pub fn is_banned(&self, g: &PeerId) -> bool {
        self.banned.contains(g)
    }
    pub fn check_all(&mut self) {
        self.all = true;
    }
    pub fn valid_card(&self, c: &Card) -> bool {
        self.gens[0].book.valid_card(c)
    }
    pub fn card(&self, g: &PeerId) -> Option<&Card> {
        self.cards.get(g)
    }

    fn locate(&self, grain: usize) -> Option<(usize, usize)> {
        let n = self.per_generation();
        let g = u32::try_from(grain / n).ok()?;
        let k = g.checked_sub(self.gens[0].g)? as usize;
        (k < self.gens.len()).then_some((k, grain % n))
    }

    fn global(&self, k: usize, i: usize) -> usize {
        self.gens[k].g as usize * self.per_generation() + i
    }

    /// Grains numbered across generations: `g * per_generation + i`.
    pub fn grains(&self) -> usize {
        (self.current().g as usize + 1) * self.per_generation()
    }
    pub fn grain(&self, grain: usize) -> Option<&Nucleon> {
        let (k, i) = self.locate(grain)?;
        self.gens[k].book.grain(i)
    }
    pub fn receipts(&self, grain: usize) -> &[Pion] {
        self.locate(grain).map_or(&[], |(k, i)| self.gens[k].book.receipts(i))
    }

    /// What a channel needs to compute a grain: its generation, the seed, the base weights.
    pub fn task(&self, grain: usize) -> Option<(u32, u32, &[i8])> {
        let (k, _) = self.locate(grain)?;
        let one = &self.gens[k];
        Some((one.g, round_of(&self.settings, one.g), &one.weights))
    }

    /// Adds an entry after verifying it, like [`Logbook::add`]; `Some(usize::MAX)` for a card
    /// or a receipt kept aside (of a generation not known here).
    pub fn add(&mut self, p: Entry) -> Result<Option<usize>, Refusal> {
        match p {
            Entry::Card(c) => {
                if self.cards.contains_key(&c.gluon()) {
                    return Ok(None);
                }
                if !self.valid_card(&c) {
                    return Err(Refusal::Card);
                }
                for one in &mut self.gens {
                    let _ = one.book.add(Entry::Card(c.clone()));
                }
                self.cards.insert(c.gluon(), c);
                Ok(Some(usize::MAX))
            }
            Entry::Receipt(p) => {
                let at =
                    self.gens.iter().enumerate().find_map(|(k, g)| Some((k, g.book.grain_of(&p.body.nucleon_id)?)));
                match at {
                    Some((k, i)) => {
                        let grain = self.global(k, i);
                        let r = self.gens[k].book.add(Entry::Receipt(p))?;
                        if r.is_some() {
                            self.settle();
                        }
                        Ok(r.map(|_| grain))
                    }
                    None => self.aside(p),
                }
            }
        }
    }

    fn aside(&mut self, p: Pion) -> Result<Option<usize>, Refusal> {
        if !self.cards.contains_key(&p.body.gluon) {
            return Err(Refusal::Unknown);
        }
        let ok = matches!(&p.body.result, InlineOrRef::Inline(r)
            if r.len() <= crate::logbook::RESULT_MAX && hash(r) == p.body.result_hash);
        if !ok {
            return Err(Refusal::RunResult);
        }
        let e = fingerprint(&Entry::Receipt(p.clone()));
        if self.pending.iter().any(|q| fingerprint(&Entry::Receipt(q.clone())) == e) {
            return Ok(None);
        }
        if !(self.verify)(&p.body.signer(), &p.body.signed_bytes(), &p.sig) {
            return Err(Refusal::Signature);
        }
        self.pending.push_back(p);
        if self.pending.len() > PENDING_MAX {
            self.pending.pop_front();
        }
        Ok(Some(usize::MAX))
    }

    /// Receipts and checks, summed over the generations kept.
    fn authors(&mut self) -> BTreeMap<PeerId, Author> {
        let mut out: BTreeMap<PeerId, Author> = BTreeMap::new();
        for one in &mut self.gens {
            for (p, a) in &one.book.tally().authors {
                let o = out.entry(*p).or_default();
                o.returned += a.returned;
                o.confirmed += a.confirmed;
            }
        }
        out
    }

    /// The unbanned author of a grain that has a single receipt.
    fn single_author(&self, k: usize, i: usize) -> Option<PeerId> {
        self.gens[k].book.receipts(i).iter().map(|p| p.body.gluon).find(|g| !self.banned.contains(g))
    }

    fn results(&mut self, k: usize) -> Option<Vec<i32>> {
        let r = self.gens[k].book.results()?;
        Some(r.iter().flat_map(|b| from_bytes(b)).collect())
    }

    /// Complete, and the checks due on the authors it relies on are done.
    fn closable(&mut self, k: usize, authors: &BTreeMap<PeerId, Author>) -> bool {
        if !self.gens[k].book.tally().complete() {
            return false;
        }
        let states = self.gens[k].book.tally().states.clone();
        states.iter().enumerate().filter(|(_, s)| **s == State::Single).all(|(i, _)| {
            self.single_author(k, i).is_none_or(|a| a == self.me || authors.get(&a).is_none_or(|x| x.due() == 0))
        })
    }

    /// Rejudges after a change: bans, closed generations still holding, new generations.
    fn settle(&mut self) {
        loop {
            loop {
                let mut b = self.sticky.clone();
                for one in &mut self.gens {
                    b.extend(one.book.tally().banned.iter().copied());
                }
                if b == self.banned {
                    break;
                }
                self.banned = b;
                let banned = self.banned.clone();
                for one in &mut self.gens {
                    one.book.exclude(&banned);
                }
            }
            // A closed generation whose result has changed reopens: what follows is set aside.
            let last = self.gens.len() - 1;
            if let Some(k) = (0..last).find(|&k| {
                let closed = self.gens[k].closed.clone();
                self.results(k) != closed
            }) {
                for one in self.gens.drain(k + 1..) {
                    for i in 0..one.book.grains() {
                        self.pending.extend(one.book.receipts(i).iter().cloned());
                    }
                }
                while self.pending.len() > PENDING_MAX {
                    self.pending.pop_front();
                }
                self.gens[k].closed = None;
                self.reopened += 1;
                continue;
            }
            let authors = self.authors();
            if self.finished() || !self.closable(last, &authors) {
                return;
            }
            let scores = self.results(last).expect("complete");
            let one = &self.gens[last];
            let mut weights = one.weights.clone();
            update(&mut weights, &scores, round_of(&self.settings, one.g), self.settings.step);
            let next = self.open(one.g + 1, weights).expect("same work order");
            self.gens[last].closed = Some(scores);
            self.gens.push(next);
            self.absorb();
            if self.gens.len() > KEEP {
                let mut old = self.gens.remove(0);
                self.sticky.extend(old.book.tally().banned.iter().copied());
            }
        }
    }

    /// The receipts set aside that belong to the open generation go into it.
    fn absorb(&mut self) {
        let k = self.gens.len() - 1;
        for p in std::mem::take(&mut self.pending) {
            match self.gens[k].book.grain_of(&p.body.nucleon_id) {
                Some(_) => {
                    let _ = self.gens[k].book.add(Entry::Receipt(p));
                }
                None => self.pending.push_back(p),
            }
        }
    }

    /// The oldest generation kept and its weights: what a node far behind starts again from.
    pub fn oldest(&self) -> (u32, &[i8]) {
        (self.gens[0].g, &self.gens[0].weights)
    }

    /// Starts again from `(g, W_g)`, handed by a link or the directory, if it is ahead of the
    /// open generation and a receipt set aside, signed by an invited and unbanned gluon, was
    /// computed on it (its derived reaction carries `hash(W_g)`). The generations kept here
    /// are dropped: they are behind. Limit (§ 4.9): an invitee may attest false weights with
    /// its own receipts; the training then starts again from worse weights.
    pub fn adopt(&mut self, g: u32, weights: Vec<i8>) -> bool {
        if weights.len() != NP || g <= self.current().g || g > self.settings.generations {
            return false;
        }
        let Some(one) = self.open(g, weights) else { return false };
        let attested = self
            .pending
            .iter()
            .any(|p| !self.banned.contains(&p.body.gluon) && one.book.grain_of(&p.body.nucleon_id).is_some());
        if !attested {
            return false;
        }
        for mut old in std::mem::replace(&mut self.gens, vec![one]) {
            self.sticky.extend(old.book.tally().banned.iter().copied());
        }
        self.absorb();
        self.settle();
        true
    }

    /// A grain worth computing by one of `members`: a disputed grain first, then a check
    /// that is due, then a free grain of the open generation. `random` chooses where to
    /// start: a cheater cannot predict its checks.
    pub fn choose(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        self.pick(members, taken, random, true)
    }

    /// Only what holds this node back: a disputed grain or a check due before closing. A node
    /// that is not the root uses it when its parent, ahead, hands it nothing it can use: the
    /// root trusts its own receipts, the others check them.
    pub fn check(&mut self, members: &[PeerId], taken: &dyn Fn(usize) -> bool, random: u64) -> Option<usize> {
        self.pick(members, taken, random, false)
    }

    fn pick(
        &mut self,
        members: &[PeerId],
        taken: &dyn Fn(usize) -> bool,
        random: u64,
        free_too: bool,
    ) -> Option<usize> {
        let authors = self.authors();
        let n = self.per_generation();
        let start = (random % n as u64) as usize;
        let mut check = None;
        let mut free = None;
        for k in (0..self.gens.len()).rev() {
            let states = self.gens[k].book.tally().states.clone();
            for s in 0..n {
                let i = (start + s) % n;
                let grain = self.global(k, i);
                let r = self.gens[k].book.receipts(i);
                let possible = !taken(grain)
                    && r.len() < 8
                    && members.iter().any(|m| !self.banned.contains(m) && r.iter().all(|p| p.body.gluon != *m));
                if !possible {
                    continue;
                }
                match states[i] {
                    State::Disputed => return Some(grain),
                    State::Single if check.is_none() => {
                        let due = self.single_author(k, i).and_then(|a| authors.get(&a)).is_some_and(|a| a.due() > 0);
                        if due || self.all {
                            check = Some(grain);
                        }
                    }
                    State::Free if free_too && free.is_none() && k == self.gens.len() - 1 && !self.finished() => {
                        free = Some(grain)
                    }
                    _ => {}
                }
            }
        }
        check.or(free)
    }

    /// The entries absent from `known`, cards first.
    pub fn missing(&self, known: &[u64]) -> Vec<Entry> {
        let known: BTreeSet<u64> = known.iter().copied().collect();
        let mut seen = BTreeSet::new();
        let cards = self.cards.values().cloned().map(Entry::Card);
        let kept = self.gens.iter().flat_map(|g| (0..g.book.grains()).flat_map(|i| g.book.receipts(i).iter().cloned()));
        let receipts = kept.chain(self.pending.iter().cloned()).map(Entry::Receipt);
        cards
            .chain(receipts)
            .filter(|p| {
                let e = fingerprint(p);
                !known.contains(&e) && seen.insert(e)
            })
            .collect()
    }

    pub fn fingerprints(&self) -> Vec<u64> {
        self.missing(&[]).iter().map(fingerprint).collect()
    }

    /// Checkpoint to deposit: the open generation and its weights.
    pub fn checkpoint(&self) -> (u32, &[i8]) {
        let c = self.current();
        (c.g, &c.weights)
    }

    /// Distinct authors of receipts in the generations kept.
    pub fn participants(&mut self) -> usize {
        self.authors().len()
    }

    /// State of each grain of the open generation, and whether `me` signed a receipt for it.
    pub fn grid(&mut self) -> Vec<(State, bool)> {
        let me = self.me;
        let c = self.gens.last_mut().expect("at least one");
        let states = c.book.tally().states.clone();
        states
            .into_iter()
            .enumerate()
            .map(|(i, s)| (s, c.book.receipts(i).iter().any(|p| p.body.gluon == me)))
            .collect()
    }

    /// Bits per letter of the open generation's weights on `text` (display only).
    pub fn bits(&self, text: &[u8], limit: usize) -> f64 {
        bits(&self.current().weights, text, limit)
    }
}

#[cfg(test)]
mod tests;
