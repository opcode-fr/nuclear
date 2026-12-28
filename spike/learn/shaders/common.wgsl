// Shared by perturb.wgsl and eval.wgsl, prepended by src/gpu.rs. Mirror of src/model.rs.
const V: u32 = 50u;
const K: u32 = 8u;
const D: u32 = 16u;
const IN: u32 = 128u;
const H: u32 = 128u;
const EMB: u32 = 0u;
const W1: u32 = EMB + V * D;
const B1: u32 = W1 + H * IN;
const W2: u32 = B1 + H;
const B2: u32 = W2 + V * H;
const NP: u32 = B2 + V;
const NW: u32 = (NP + 3u) / 4u;

struct Params { gen: u32, sigma: i32, first: u32, batch: u32, len: u32, count: u32, unused0: u32, unused1: u32 }

fn word(i: u32, seed: u32) -> u32 {
    var x = (i * 0x9E3779B9u) ^ seed;
    x = (x ^ (x >> 16u)) * 0x85EBCA6Bu;
    x = (x ^ (x >> 13u)) * 0xC2B2AE35u;
    return x ^ (x >> 16u);
}
