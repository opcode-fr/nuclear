// Builds the weights of every variant on the card from the base weights and a seed: only the base crosses the bus.
@group(0) @binding(0) var<storage, read> base: array<u32>;
@group(0) @binding(1) var<storage, read_write> variants: array<u32>;
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = g.x;
    if (w >= NW || g.y >= p.count) { return; }
    let v = p.first + g.y;
    let pair = v / 2u;
    let sign = select(-p.sigma, p.sigma, v % 2u == 0u);
    let q = bitcast<i32>(base[w]);
    var out = 0u;
    for (var k = 0u; k < 4u; k++) {
        let noise = i32(countOneBits(word(w * 4u + k, word(pair, p.gen)) & 15u)) - 2;
        let x = clamp(extractBits(q, 8u * k, 8u) + sign * noise, -127, 127);
        out |= (bitcast<u32>(x) & 255u) << (8u * k);
    }
    variants[g.y * NW + w] = out;
}
