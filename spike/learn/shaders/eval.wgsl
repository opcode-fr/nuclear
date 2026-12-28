// Loss of each variant over the batch of the generation. One invocation per (position, variant), 64 positions
// of one variant per workgroup. Integers only: the sum is exact whatever the order of the additions.
@group(0) @binding(0) var<storage, read> variants: array<u32>;
@group(0) @binding(1) var<storage, read> text: array<u32>;
@group(0) @binding(2) var<storage, read> tables: array<u32>; // exp[256], then ln[256]
@group(0) @binding(3) var<storage, read_write> scores: array<atomic<i32>>;
@group(0) @binding(4) var<uniform> p: Params;

var<workgroup> part: atomic<i32>;

fn symbol(i: u32) -> u32 {
    return (text[i / 4u] >> (8u * (i % 4u))) & 255u;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) { atomicStore(&part, 0); }
    workgroupBarrier();
    let b = g.x;
    if (b < p.batch && g.y < p.count) {
        let base = g.y * NW;
        let pos = K + word(b, p.gen ^ 0x5EED0001u) % (p.len - K);
        // Embeddings of the 8 previous symbols, still packed four per word.
        var x: array<u32, 32>;
        for (var k = 0u; k < K; k++) {
            let c = symbol(pos - K + k);
            for (var q = 0u; q < 4u; q++) { x[k * 4u + q] = variants[base + (EMB + c * D) / 4u + q]; }
        }
        var h: array<u32, 32>;
        for (var i = 0u; i < H; i++) {
            let jb = B1 + i;
            var acc = extractBits(bitcast<i32>(variants[base + jb / 4u]), 8u * (jb % 4u), 8u) * 64;
            let row = base + (W1 + i * IN) / 4u;
            for (var w = 0u; w < 32u; w++) { acc += dot4I8Packed(variants[row + w], x[w]); }
            h[i / 4u] |= u32(clamp(acc >> 7u, 0, 127)) << (8u * (i % 4u));
        }
        var z: array<i32, 50>;
        var m = -2147483647;
        for (var o = 0u; o < V; o++) {
            let jb = B2 + o;
            var acc = extractBits(bitcast<i32>(variants[base + jb / 4u]), 8u * (jb % 4u), 8u) * 64;
            let row = base + (W2 + o * H) / 4u;
            for (var w = 0u; w < 32u; w++) { acc += dot4I8Packed(variants[row + w], h[w]); }
            z[o] = acc >> 7u;
            m = max(m, z[o]);
        }
        var sum = 0u;
        for (var o = 0u; o < V; o++) { sum += tables[min(u32(m - z[o]), 255u)]; }
        let e = 31u - countLeadingZeros(sum);
        let frac = (sum >> (e - 8u)) & 255u;
        let wanted = symbol(pos);
        atomicAdd(&part, (m - z[wanted]) * 64 + (i32(e) - 20) * 710 + i32(tables[256u + frac]));
    }
    workgroupBarrier();
    if (li == 0u) { atomicAdd(&scores[g.y], atomicLoad(&part)); }
}
