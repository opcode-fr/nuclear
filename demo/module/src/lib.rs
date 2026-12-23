//! Hexadecimal digits of π from position `d` (0 = the first one after the
//! point), with the BBP formula:
//!
//! `frac(16^d π) = frac(4·S1 − 2·S4 − S5 − S6)`, `Sj = Σ_k 16^(d−k) / (8k + j)`.
//!
//! The unit of the range is the term `k`; the whole range is `[0, d + QUEUE)`.
//! Input: `d` (u64 LE). Output: the partial sum modulo 1, in fixed point with
//! [`BITS`] bits (u128 LE). `fuse` is thus an addition modulo 1: associative,
//! and the way the range is split does not change the total (design § 3.1).
//!
//! Integers only: no floating point, so no rounding difference between engines.
//! Each term is truncated by less than 2^-84; for d = 10^12 the total error
//! stays below 2^-40, that is 10 safe hexadecimal digits.
//!
//! Odd modulus `m` (the factors 2 of 8k+4 and 8k+6 move into the exponent),
//! Montgomery multiplication with R = 2^64. For `r = 2^n mod m`, the Montgomery
//! form `x = r·R mod m` gives the fraction **without a long division**:
//! `r·R = q·m + x`, so `q = −x·m⁻¹ mod R` is the fraction `r/m` on 64 bits,
//! and `x/m` gives what follows.

/// Bits of the fixed point: 64 (exact quotient) + 20 (what follows).
pub const BITS: u32 = 84;
const MASK: u128 = (1 << BITS) - 1;
/// Terms beyond `d`: 16^-22 / (8d) is already below 2^-84.
pub const QUEUE: u64 = 24;
/// 8d + 6 < 2^44: the remainders shifted by 20 bits fit in a u64.
pub const D_MAX: u64 = (1 << 41) - 1;

#[inline(always)]
fn mulhi(a: u64, b: u64) -> u64 {
    // By hand: in wasm, `a as u128 * b as u128` is a function call.
    const M: u64 = 0xffff_ffff;
    let (al, ah, bl, bh) = (a & M, a >> 32, b & M, b >> 32);
    let t = ah * bl + ((al * bl) >> 32);
    let u = al * bh + (t & M);
    ah * bh + (t >> 32) + (u >> 32)
}

/// `a·b/R mod m`; `inv = m⁻¹ mod R`, `a, b < m`.
#[inline(always)]
fn mont(a: u64, b: u64, m: u64, inv: u64) -> u64 {
    let q = a.wrapping_mul(b).wrapping_mul(inv);
    let (h, s) = (mulhi(a, b), mulhi(q, m));
    // h - s, brought back into [0, m) without a branch.
    let t = h.wrapping_sub(s);
    t.wrapping_add(m & ((t as i64) >> 63) as u64)
}

/// `frac(2^n / m)` on [`BITS`] bits, `m` odd and < 2^44.
#[inline(always)]
fn fraction(n: u64, m: u64) -> u128 {
    if m == 1 {
        return 0;
    }
    // Newton: 3m ^ 2 is correct on 5 bits, then 10, 20, 40, 80.
    let mut inv = m.wrapping_mul(3) ^ 2;
    inv = inv.wrapping_mul(2u64.wrapping_sub(m.wrapping_mul(inv)));
    inv = inv.wrapping_mul(2u64.wrapping_sub(m.wrapping_mul(inv)));
    inv = inv.wrapping_mul(2u64.wrapping_sub(m.wrapping_mul(inv)));
    inv = inv.wrapping_mul(2u64.wrapping_sub(m.wrapping_mul(inv)));
    // The 4 high bits of n at once (2^15·R fits in 64 bits), then the
    // others from the highest to the lowest.
    let mut i = (64 - n.leading_zeros()).saturating_sub(4);
    let mut x = ((m.wrapping_neg() % m) << (n >> i)) % m;
    while i > 0 {
        i -= 1;
        x = mont(x, x, m, inv);
        // Doubling if the bit is 1, without a branch.
        let bit = (n >> i & 1).wrapping_neg();
        let y = x.wrapping_add(x & bit);
        let t = y.wrapping_sub(m);
        x = t.wrapping_add(m & ((t as i64) >> 63) as u64);
    }
    let q = x.wrapping_neg().wrapping_mul(inv);
    ((q as u128) << 20) | ((x << 20) / m) as u128
}

/// Term `k` of the sum, modulo 1.
#[inline(always)]
fn term(d: u64, k: u64) -> u128 {
    if k < d {
        let e = 4 * (d - k);
        let s1 = fraction(e, 8 * k + 1);
        let s4 = fraction(e - 2, 2 * k + 1);
        let s5 = fraction(e, 8 * k + 5);
        let s6 = fraction(e - 1, 4 * k + 3);
        (s1 << 2).wrapping_sub(s4 << 1).wrapping_sub(s5).wrapping_sub(s6)
    } else {
        // 16^(d−k) ≤ 1: a few terms, direct long division.
        let u = (1u128 << BITS) >> (4 * (k - d)).min(127);
        let q = |j: u64| u / (8 * k + j) as u128;
        (q(1) << 2).wrapping_sub(q(4) << 1).wrapping_sub(q(5)).wrapping_sub(q(6))
    }
}

pub fn sum(d: u64, a: u64, b: u64) -> u128 {
    let mut s = 0u128;
    let mut k = a;
    while k < b {
        s = s.wrapping_add(term(d, k));
        k += 1;
    }
    s & MASK
}

pub fn fusion(g: u128, d: u128) -> u128 {
    g.wrapping_add(d) & MASK
}

/// The first `n` hexadecimal digits of a complete sum.
pub fn digits(s: u128, n: u32) -> String {
    format!("{:021x}", s & MASK)[..n as usize].to_string()
}

// ---------------- ABI (design § 3.1), without imports ----------------

#[cfg(target_arch = "wasm32")]
mod abi {
    const INPUT: usize = 4096;
    static mut IN: [u8; INPUT] = [0; INPUT];
    static mut OUT: [u8; 16] = [0; 16];

    fn give_back(s: u128) -> u32 {
        unsafe { *core::ptr::addr_of_mut!(OUT) = s.to_le_bytes() };
        16
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn in_ptr() -> u32 {
        core::ptr::addr_of!(IN) as u32
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn out_ptr() -> u32 {
        core::ptr::addr_of!(OUT) as u32
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn run(n: u32, a: u64, b: u64) -> u32 {
        let e = unsafe { &*core::ptr::addr_of!(IN) };
        if n != 8 {
            core::arch::wasm32::unreachable()
        }
        let d = u64::from_le_bytes([e[0], e[1], e[2], e[3], e[4], e[5], e[6], e[7]]);
        if d > super::D_MAX || a > b || b > d + super::QUEUE {
            core::arch::wasm32::unreachable()
        }
        give_back(super::sum(d, a, b))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn fuse(g: u32, d: u32) -> u32 {
        if g != 16 || d != 16 {
            core::arch::wasm32::unreachable()
        }
        let e = unsafe { &*core::ptr::addr_of!(IN) };
        let read = |o: usize| {
            let mut v = [0u8; 16];
            v.copy_from_slice(&e[o..o + 16]);
            u128::from_le_bytes(v)
        };
        give_back(super::fusion(read(0), read(16)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pi(d: u64, n: u32) -> String {
        digits(sum(d, 0, d + QUEUE), n)
    }

    #[test]
    fn start_of_pi() {
        // π = 3.243F6A8885A308D313198A2E…
        assert_eq!(pi(0, 16), "243f6a8885a308d3");
        assert_eq!(pi(1, 16), "43f6a8885a308d31");
        assert_eq!(pi(8, 14), "85a308d313198a");
    }

    #[test]
    fn published_positions() {
        // Values from Bailey, Borwein and Plouffe (1997): the table counts the
        // digits from 1, so "position 10^6" skips 10^6 − 1 digits.
        assert_eq!(pi(999_999, 14), "26c65e52cb4593");
        if cfg!(not(debug_assertions)) {
            assert_eq!(pi(9_999_999, 14), "17af5863efed8d");
        }
    }

    #[test]
    fn split_has_no_effect() {
        let d = 5000;
        let all = sum(d, 0, d + QUEUE);
        for b in [0, 1, 777, 4999, 5000, 5001, 5024] {
            assert_eq!(fusion(sum(d, 0, b), sum(d, b, d + QUEUE)), all);
        }
    }
}