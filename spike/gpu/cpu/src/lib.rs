//! CPU work of the page, one instance per Web Worker. No import, no dependency.
use std::cell::UnsafeCell;
#[path = "../../src/kernel.rs"]
mod kernel;

struct State {
    a: Vec<u32>,
    b: Vec<u32>,
    out: Vec<u32>,
}
struct Global(UnsafeCell<State>);
// SAFETY: an instance belongs to one worker and WASM without shared memory has a single thread.
unsafe impl Sync for Global {}
static STATE: Global = Global(UnsafeCell::new(State { a: vec![], b: vec![], out: vec![] }));

#[allow(clippy::mut_from_ref)]
fn state() -> &'static mut State {
    // SAFETY: see above; no export calls another one, so there is never a second reference.
    unsafe { &mut *STATE.0.get() }
}

/// Makes room for two inputs of `len` words and a band of `band` words. 0: a, 1: b, 2: out.
#[unsafe(no_mangle)]
pub extern "C" fn prepare(len: usize, band: usize) {
    // Frees the previous buffers first: phones close a tab that takes too much memory.
    *state() = State { a: vec![], b: vec![], out: vec![] };
    *state() = State { a: vec![0; len], b: vec![0; len], out: vec![0; band] };
}
#[unsafe(no_mangle)]
pub extern "C" fn pointer(which: u32) -> *const u32 {
    let s = state();
    [&s.a, &s.b, &s.out][which as usize].as_ptr()
}

fn floats(v: &[u32]) -> &[f32] {
    // SAFETY: same size and alignment, every bit pattern is a valid f32.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), v.len()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn matmul_u32(n: usize, band: usize) {
    let s = state();
    s.out.fill(0);
    let from = band * kernel::ROWS * n;
    kernel::matmul(n, &s.a[from..from + s.out.len()], &s.b, &mut s.out, |o, x, y| o.wrapping_add(x.wrapping_mul(y)));
}
#[unsafe(no_mangle)]
pub extern "C" fn matmul_f32(n: usize, band: usize) {
    let s = state();
    s.out.fill(0);
    let from = band * kernel::ROWS * n;
    // SAFETY: as in `floats`, on a slice borrowed mutably once.
    let out = unsafe { std::slice::from_raw_parts_mut(s.out.as_mut_ptr().cast::<f32>(), s.out.len()) };
    kernel::matmul(n, &floats(&s.a)[from..from + out.len()], floats(&s.b), out, |o, x, y| o + x * y);
}
#[unsafe(no_mangle)]
pub extern "C" fn mix(_: usize, band: usize) {
    let s = state();
    let from = band * kernel::MIX_BAND;
    for (i, o) in s.out.iter_mut().enumerate() {
        *o = kernel::mix(s.a[from + i], s.b[from + i]);
    }
}
