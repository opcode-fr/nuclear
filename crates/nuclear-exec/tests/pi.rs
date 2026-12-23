//! The floating-point module of spike 1 (fixtures/pi-spike1.wasm) under wasmtime.

use std::sync::Arc;

use nuclear_core::{ABI, InlineOrRef, Nucleon, Outcome, hash};
use nuclear_exec::{Channels, Error, Runtime, Work};

const PI: &[u8] = include_bytes!("../../../fixtures/pi-spike1.wasm");
/// First hexadecimal digits of π after the point.
const PI_HEX: &str = "243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89";

fn nucleon(a: u64, b: u64, fuel_max: u64) -> Nucleon {
    Nucleon { abi: ABI, module_id: hash(PI), input: InlineOrRef::Inline(vec![]), a, b, fuel_max, mem_max: 64 }
}

fn digits(output: &[u8], n: usize) -> String {
    nuclear_core::hex(&output[..output.len() - 16])[..n].to_string()
}

#[test]
fn computes_pi() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    let r = m.execute(&module, &nucleon(0, 64, u64::MAX)).unwrap();
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!(digits(&r.output, 64), PI_HEX);
    assert_eq!(r.output.len(), 32 + 16);
    assert!(r.fuel_used > 0);
    // Deterministic: same verdict, fuel included.
    assert_eq!(m.execute(&module, &nucleon(0, 64, u64::MAX)).unwrap(), r);
}

#[test]
fn fuel_runs_out_at_the_same_point() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    let complete = m.execute(&module, &nucleon(0, 16, u64::MAX)).unwrap();
    let correct = m.execute(&module, &nucleon(0, 16, complete.fuel_used)).unwrap();
    assert_eq!(correct.outcome, Outcome::Ok, "fuel exact to the unit");
    let short = m.execute(&module, &nucleon(0, 16, complete.fuel_used - 1)).unwrap();
    assert_eq!(short.outcome, Outcome::OutOfFuel);
    assert!(short.output.is_empty());
    assert_eq!(short, m.execute(&module, &nucleon(0, 16, complete.fuel_used - 1)).unwrap());
}

#[test]
fn trap_and_bounded_memory() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    // b < a: the module executes `unreachable`.
    assert_eq!(m.execute(&module, &nucleon(5, 4, u64::MAX)).unwrap().outcome, Outcome::Trap);
    // The module wants 20 pages at the start: 17 are not enough.
    let mut n = nucleon(0, 4, u64::MAX);
    n.mem_max = 17;
    assert_eq!(m.execute(&module, &n).unwrap().outcome, Outcome::Trap);
}

#[test]
fn module_hash_is_checked() {
    let m = Runtime::new().unwrap();
    assert!(matches!(m.load(&[0; 32], PI), Err(Error::HashModule)));
    let mut wrong = PI.to_vec();
    wrong[100] ^= 1;
    assert!(matches!(m.load(&hash(&wrong), &wrong), Err(Error::Module(_)) | Ok(_)));
}

#[test]
fn fusion_is_associative() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    let r = |a, b| m.execute(&module, &nucleon(a, b, u64::MAX)).unwrap().output;
    let f = |l: &[u8], d: &[u8]| m.fuse(&module, l, d, u64::MAX, 64).unwrap();
    let (x, y, z) = (r(0, 10), r(10, 20), r(20, 32));
    let left = f(&f(&x, &y).output, &z);
    let right = f(&x, &f(&y, &z).output);
    assert_eq!(left.output, right.output);
    // The digests are xors by position: the fusion equals one block, byte for byte.
    assert_eq!(left.output, r(0, 32));
    assert_eq!(digits(&left.output, 32), &PI_HEX[..32]);
}

/// Adaptive slices (design § 4.4): a nucleon of several grains returns exactly
/// the fusion of its grains, whatever the (even) cut.
#[test]
fn free_split() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    let run = |a, b| m.execute(&module, &nucleon(a, b, u64::MAX)).unwrap().output;
    let fuse = |g: &[u8], d: &[u8]| m.fuse(&module, g, d, u64::MAX, 64).unwrap().output;
    let whole = run(0, 200);
    for cut in [2, 60, 100, 198] {
        assert_eq!(fuse(&run(0, cut), &run(cut, 200)), whole, "cut {cut}");
    }
    let three = fuse(&fuse(&run(0, 40), &run(40, 120)), &run(120, 200));
    assert_eq!(three, whole);
}

/// Large fusion (design § 4.6): two results well beyond the 4 KB of an inline
/// input, up to an output of 64 KB.
#[test]
fn large_fusion() {
    let m = Runtime::new().unwrap();
    let module = m.load(&hash(PI), PI).unwrap();
    // Results of the π module: digits then 16 bytes of digests.
    let partial = |n: usize, x: u8| [vec![x; n], vec![x; 16]].concat();
    let (g, d) = (partial(32_000, 0x12), partial(32_000, 0x34));
    let f = m.fuse(&module, &g, &d, u64::MAX, 64).unwrap();
    assert_eq!(f.outcome, Outcome::Ok);
    assert_eq!(f.output.len(), 64_000 + 16);
    assert!(f.output[..32_000].iter().all(|&o| o == 0x12) && f.output[32_000..64_000].iter().all(|&o| o == 0x34));
    assert!(f.output[64_000..].iter().all(|&o| o == 0x12 ^ 0x34));
    // Output beyond 64 KB: deterministic trap, no truncated result.
    let (g, d) = (partial(40_000, 1), partial(40_000, 2));
    assert_eq!(m.fuse(&module, &g, &d, u64::MAX, 64).unwrap().outcome, Outcome::Trap);
    // Inputs beyond two outputs: rejected before entering the module.
    let (g, d) = (vec![0; nuclear_exec::OUTPUT_MAX], vec![0; nuclear_exec::OUTPUT_MAX + 1]);
    assert!(matches!(m.fuse(&module, &g, &d, u64::MAX, 64), Err(Error::FusionInput)));
}

#[test]
fn channels_in_parallel() {
    let m = Arc::new(Runtime::new().unwrap());
    let module = m.load(&hash(PI), PI).unwrap();
    let c = Channels::start(m.clone(), 3);
    for i in 0..6u64 {
        c.submit(Work { tag: i, module: module.clone(), nucleon: nucleon(i * 8, i * 8 + 8, u64::MAX) });
    }
    let mut completed: Vec<_> = (0..6).map(|_| c.completed.recv().unwrap()).collect();
    completed.sort_by_key(|f| f.tag);
    let all: String = completed.iter().map(|f| digits(&f.result.as_ref().unwrap().output, 8)).collect();
    assert_eq!(all, &PI_HEX[..48]);
}
