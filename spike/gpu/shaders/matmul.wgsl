// n x n matrix product. Each element is summed strictly in k order, like the CPU reference.
// __T__ is replaced by u32 or f32 before compilation, natively and in the browser.
@group(0) @binding(0) var<storage, read> a: array<vec4<__T__>>;
@group(0) @binding(1) var<storage, read> b: array<vec4<__T__>>;
@group(0) @binding(2) var<storage, read_write> out: array<vec4<__T__>>;
@group(0) @binding(3) var<uniform> p: vec4<u32>; // n, n / 4, unused, unused

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = p.y;
    if (g.x >= w || g.y >= p.x) { return; }
    var acc = vec4<__T__>();
    for (var q = 0u; q < w; q++) {
        let r = a[g.y * w + q];
        let k = q * 4u;
        acc = acc + r.x * b[k * w + g.x];
        acc = acc + r.y * b[(k + 1u) * w + g.x];
        acc = acc + r.z * b[(k + 2u) * w + g.x];
        acc = acc + r.w * b[(k + 3u) * w + g.x];
    }
    out[g.y * w + g.x] = acc;
}
