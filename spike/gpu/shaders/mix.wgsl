// Integer operations the matrix product does not exercise: xor, shifts, division, remainder,
// signed arithmetic. Little data, a lot of computation.
@group(0) @binding(0) var<storage, read> a: array<u32>;
@group(0) @binding(1) var<storage, read> b: array<u32>;
@group(0) @binding(2) var<storage, read_write> out: array<u32>;
@group(0) @binding(3) var<uniform> p: vec4<u32>; // length, rounds, first group, unused

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let i = g.x + p.z * 64u;
    if (i >= p.x) { return; }
    var x = a[i];
    let y = b[i];
    for (var r = 0u; r < p.y; r++) {
        x = x * 1664525u + y;
        x = x ^ (x >> (r & 31u));
        x = x + x / ((y & 1023u) + 1u) + x % ((y >> 20u) + 1u);
        let s = bitcast<i32>(x);
        x = bitcast<u32>((s >> 3u) - (s / 7) * 5 + s % 13);
        x = (x << 5u) | (x >> 27u);
    }
    out[i] = x;
}
