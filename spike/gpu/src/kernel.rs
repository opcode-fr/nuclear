//! CPU side of the trial, shared by the native program and by the page (compiled to WASM).
//! The work is cut into bands that threads pick one after the other, so slow cores do not hold back the others.

/// Rows per band of the matrix product.
pub const ROWS: usize = 16;
/// Values per band of `mix`.
pub const MIX_BAND: usize = 4096;
pub const MIX_ROUNDS: u32 = 2048;

/// `out` = band of rows `a` times the whole of `b`, n x n with n a multiple of 4. Blocks of 64 k keep `b`
/// in cache, four k at a time spare loads and stores; every sum stays strictly in k order.
#[inline(always)]
pub fn matmul<T: Copy>(n: usize, a: &[T], b: &[T], out: &mut [T], step: impl Fn(T, T, T) -> T) {
    for kb in (0..n).step_by(64) {
        for (line, a) in out.chunks_exact_mut(n).zip(a.chunks_exact(n)) {
            for k in (kb..(kb + 64).min(n)).step_by(4) {
                let (x0, x1, x2, x3) = (a[k], a[k + 1], a[k + 2], a[k + 3]);
                let (b0, r) = b[k * n..(k + 4) * n].split_at(n);
                let (b1, r) = r.split_at(n);
                let (b2, b3) = r.split_at(n);
                for ((((o, &y0), &y1), &y2), &y3) in line.iter_mut().zip(b0).zip(b1).zip(b2).zip(b3) {
                    *o = step(step(step(step(*o, x0, y0), x1, y1), x2, y2), x3, y3);
                }
            }
        }
    }
}

pub fn mix(mut x: u32, y: u32) -> u32 {
    for r in 0..MIX_ROUNDS {
        x = x.wrapping_mul(1_664_525).wrapping_add(y);
        x ^= x >> (r & 31);
        x = x.wrapping_add(x / ((y & 1023) + 1)).wrapping_add(x % ((y >> 20) + 1));
        let s = x as i32;
        x = (s >> 3).wrapping_sub((s / 7).wrapping_mul(5)).wrapping_add(s % 13) as u32;
        x = x.rotate_left(5);
    }
    x
}
