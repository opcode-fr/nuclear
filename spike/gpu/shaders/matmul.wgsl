// n x n matrix product, one 4 x 4 tile of the result per invocation. Each element is summed strictly in
// k order, like the CPU reference. __T__ is replaced by u32 or f32 before compilation, natively and in the browser.
@group(0) @binding(0) var<storage, read> a: array<vec4<__T__>>;
@group(0) @binding(1) var<storage, read> b: array<vec4<__T__>>;
@group(0) @binding(2) var<storage, read_write> out: array<vec4<__T__>>;
@group(0) @binding(3) var<uniform> p: vec4<u32>; // n, n / 4, first tile row, unused

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = p.y;
    let y = g.y + p.z;
    if (g.x >= w || y >= w) { return; }
    let r0 = y * 4u * w;
    let r1 = r0 + w;
    let r2 = r1 + w;
    let r3 = r2 + w;
    var o0 = vec4<__T__>();
    var o1 = vec4<__T__>();
    var o2 = vec4<__T__>();
    var o3 = vec4<__T__>();
    for (var q = 0u; q < w; q++) {
        let k = q * 4u * w + g.x;
        let b0 = b[k];
        let b1 = b[k + w];
        let b2 = b[k + 2u * w];
        let b3 = b[k + 3u * w];
        let a0 = a[r0 + q];
        let a1 = a[r1 + q];
        let a2 = a[r2 + q];
        let a3 = a[r3 + q];
        o0 = (((o0 + a0.x * b0) + a0.y * b1) + a0.z * b2) + a0.w * b3;
        o1 = (((o1 + a1.x * b0) + a1.y * b1) + a1.z * b2) + a1.w * b3;
        o2 = (((o2 + a2.x * b0) + a2.y * b1) + a2.z * b2) + a2.w * b3;
        o3 = (((o3 + a3.x * b0) + a3.y * b1) + a3.z * b2) + a3.w * b3;
    }
    out[r0 + g.x] = o0;
    out[r1 + g.x] = o1;
    out[r2 + g.x] = o2;
    out[r3 + g.x] = o3;
}
