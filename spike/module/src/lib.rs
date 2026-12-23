//! Compute module of the spike: hexadecimal digits of π by BBP (f64),
//! plus a chaotic floating-point "soup" and a NaN soup, to detect
//! the slightest difference in rounding or NaN bits between engines.
//!
//! ABI (no imports): `in_ptr() -> u32` (128 KB input buffer, two 64 KB outputs for `fuse`),
//! `run(in_len: u32, a: u64, b: u64) -> u32` (length of the output),
//! `out_ptr() -> u32`, `fuse(left_len, right_len) -> u32` (inputs concatenated
//! in the input buffer). Throwaway.

use core::hint::black_box;

const IN_CAP: usize = 128 * 1024;
const OUT_CAP: usize = 64 * 1024;
static mut IN_BUF: [u8; IN_CAP] = [0; IN_CAP];
static mut OUT_BUF: [u8; OUT_CAP] = [0; OUT_CAP];

// ---- only basic IEEE operations (+ - * / sqrt trunc), all
// defined bit for bit by WASM except for NaN bits ----

/// fract(x) for x >= 0, without libm: x - trunc(x).
#[inline]
fn fract(x: f64) -> f64 {
    x - trunc(x)
}

#[inline]
fn trunc(x: f64) -> f64 {
    // f64.trunc in wasm, frintz natively: IEEE, deterministic.
    x.trunc()
}

/// 16^p mod m in floating point, like Bailey's reference implementation.
fn expm(p: f64, ak: f64) -> f64 {
    if ak == 1.0 {
        return 0.0;
    }
    let mut pt = 1.0f64;
    while pt * 2.0 <= p {
        pt *= 2.0;
    }
    let mut p1 = p;
    let mut r = 1.0f64;
    loop {
        if p1 >= pt {
            r = 16.0 * r;
            r = r - trunc(r / ak) * ak;
            p1 -= pt;
        }
        pt *= 0.5;
        if pt >= 1.0 {
            r = r * r;
            r = r - trunc(r / ak) * ak;
        } else {
            break;
        }
    }
    r
}

/// BBP sum S_m at position id.
fn series(m: f64, id: u64) -> f64 {
    let eps = 1e-17;
    let mut s = 0.0f64;
    #[cfg(not(feature = "fcount"))]
    for k in 0..id {
        let ak = 8.0 * k as f64 + m;
        let p = (id - k) as f64;
        let t = expm(p, ak);
        s += t / ak;
        s = fract(s);
    }
    // Variant for the wasmtime x86 investigation: same values (integers exact in f64),
    // without integer -> float conversion in the loop.
    #[cfg(feature = "fcount")]
    {
        let (mut ak, mut p) = (m, id as f64);
        for _ in 0..id {
            let t = expm(p, ak);
            s += t / ak;
            s = fract(s);
            ak += 8.0;
            p -= 1.0;
        }
    }
    let mut k = id;
    loop {
        let ak = 8.0 * k as f64 + m;
        let t = pow16(-((k - id) as i32)) / ak; // 16^(id-k)
        if t < eps {
            break;
        }
        s += t;
        s = fract(s);
        k += 1;
    }
    s
}

fn pow16(e: i32) -> f64 {
    // 16^e, e <= 0
    let mut r = 1.0f64;
    let mut i = 0;
    while i > e {
        r /= 16.0;
        i -= 1;
    }
    r
}

/// Hexadecimal digit of π at position id (0 = first after the point).
pub fn pi_hex_digit(id: u64) -> u8 {
    let s1 = series(1.0, id);
    let s2 = series(4.0, id);
    let s3 = series(5.0, id);
    let s4 = series(6.0, id);
    let mut pid = 4.0 * s1 - 2.0 * s2 - s3 - s4;
    pid = pid - trunc(pid) + 1.0;
    let y = 16.0 * fract(pid.abs());
    y as u8 & 0xf
}

/// Chaotic soup: logistic map (r = 3.99), sensitive to the slightest ulp,
/// plus divisions and roots (sqrt is correctly rounded in IEEE).
fn chaos(n: u64, acc: f64) -> f64 {
    let mut x = 0.1 + (n % 997) as f64 * 1e-4 + acc * 1e-9;
    let mut i = 0;
    while i < 200 {
        x = 3.99 * x * (1.0 - x);
        i += 1;
    }
    let y = sqrt(x + n as f64) / (1.0 + x);
    fract(x + y)
}

#[inline]
fn sqrt(x: f64) -> f64 {
    x.sqrt() // f64.sqrt in wasm: correctly rounded (IEEE)
}

/// NaN soup: produces NaNs by arithmetic (bits unspecified by WASM)
/// and mixes their raw bits into a digest.
fn nan_soup(n: u64) -> u64 {
    let z = black_box(0.0f64) * (n as f64);
    let inf = black_box(f64::INFINITY);
    // signaling NaN with a payload, depending on n
    let snan = f64::from_bits(0x7FF0_0000_0000_0001 | (n & 0xFFFF));
    let neg_snan = f64::from_bits(0xFFF0_0000_0000_0001 | ((n * 7) & 0xFFFF));
    let a = z / z; // 0/0
    let b = inf - inf;
    let c = sqrt(black_box(-1.0 - n as f64));
    let d = black_box(snan) + 1.0; // payload propagation
    let e = black_box(1.0) * black_box(neg_snan);
    let f = black_box(snan) + black_box(neg_snan); // which payload wins?
    let g = (black_box(snan) as f32) as f64; // demotion then promotion
    let h = f32::from_bits(0x7F80_0001 | (n as u32 & 0xFF)) as f64 * 2.0;
    let mut acc = 0u64;
    for v in [a, b, c, d, e, f, g, h] {
        acc = acc.rotate_left(7) ^ black_box(v).to_bits();
    }
    acc
}

pub fn compute(a: u64, b: u64, out: &mut [u8]) -> usize {
    let n = (b - a) as usize;
    let digits_len = n.div_ceil(2);
    // Digests: xor of contributions that depend only on the position,
    // so that `fuse(run(a, b), run(b, c)) == run(a, c)` for any even
    // `b`: the slice size follows the gluons' throughput (design § 4.4).
    let mut acc = 0u64;
    let mut nan_acc = 0u64;
    let mut i = 0;
    while i < n {
        let id = a + i as u64;
        let d = pi_hex_digit(id);
        if i % 2 == 0 {
            out[i / 2] = d << 4;
        } else {
            out[i / 2] |= d;
        }
        acc ^= chaos(id, 0.0).to_bits();
        nan_acc ^= nan_soup(id).rotate_left((id % 64) as u32);
        i += 1;
    }
    let mut o = digits_len;
    out[o..o + 8].copy_from_slice(&acc.to_le_bytes());
    o += 8;
    out[o..o + 8].copy_from_slice(&nan_acc.to_le_bytes());
    o + 8
}

// ---------------- exports wasm ----------------

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn in_ptr() -> u32 {
    core::ptr::addr_of!(IN_BUF) as u32
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn out_ptr() -> u32 {
    core::ptr::addr_of!(OUT_BUF) as u32
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn run(_in_len: u32, a: u64, b: u64) -> u32 {
    if b < a || (b - a) as usize > 2 * (OUT_CAP - 16) {
        core::arch::wasm32::unreachable()
    }
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT_BUF) };
    compute(a, b, out) as u32
}

/// Associative combiner: concatenation of the digits, xor of the digests.
/// Inputs: left then right, concatenated in the input buffer.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn fuse(left_len: u32, right_len: u32) -> u32 {
    let inp = unsafe { &*core::ptr::addr_of!(IN_BUF) };
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT_BUF) };
    fuse_bytes(
        &inp[..left_len as usize],
        &inp[left_len as usize..(left_len + right_len) as usize],
        out,
    ) as u32
}

pub fn fuse_bytes(l: &[u8], r: &[u8], out: &mut [u8]) -> usize {
    let (ld, lt) = l.split_at(l.len() - 16);
    let (rd, rt) = r.split_at(r.len() - 16);
    out[..ld.len()].copy_from_slice(ld);
    out[ld.len()..ld.len() + rd.len()].copy_from_slice(rd);
    let mut o = ld.len() + rd.len();
    for i in 0..16 {
        out[o + i] = lt[i] ^ rt[i];
    }
    o += 16;
    o
}

/// Native access to the same computation (for the native runner).
pub fn compute_vec(a: u64, b: u64) -> Vec<u8> {
    let mut out = vec![0u8; ((b - a) as usize).div_ceil(2) + 16];
    let n = compute(a, b, &mut out);
    out.truncate(n);
    out
}
