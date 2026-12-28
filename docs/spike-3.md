# Spike 3: the same GPU program on real graphics cards

> **Provisional.** Two Apple machines so far; no NVIDIA, AMD, Intel or Android result yet. Throwaway, outside the product code. Code in `spike/gpu/`, raw figures in `spike/gpu/results/`. Measurements of Dec. 28, 2026.

Question (`docs/gpu.md` § 6): does the same WebGPU program return the same result on every card, and does it go at least 5 times faster than the whole CPU of the same machine, transfers included?

**Answer so far**: integers are identical on both machines. The speed goal is not met everywhere: on the reference computation the iPhone reaches ×5.0 (4.97) and the Mac stops at ×3.1.

## Bench

- **A page behind a private link**, nothing to install. It runs each computation on the GPU, then on the CPU, and compares both with the expected hash. The result is sent only if the person clicks: card, browser, hashes and times.
- **Computations**: n × n matrix products, in integers and in floats, and a mix of integer operations (xor, shifts, divisions, remainders) with little data and a lot of work. The integer product of size 2048 is the reference, chosen before the first real result.
- **Time**: median of 5 runs after a warm-up run, from sending the inputs to holding the output.
- **CPU side**: Rust compiled to WASM with SIMD, one worker per thread announced by the browser. On one ARM64 thread it was within about 10% of the native program (528 to 553 ms against 498 ms on the reference). Not measured on x86, where native code has wider vectors than WASM: a ratio close to 5 on a PC will have to be checked natively.

## 1. Same results?

- **Verified**: the four integer computations give the expected hash on the M4 Pro (Chrome 159, Metal) and on the iPhone (Safari, iOS 27), as on the CPU and on two software renderers.
- **Verified**: a mistake slipped into the shader is caught.
- **Verified**: floats differ from the CPU on both machines, but the two machines agree with each other bit for bit. Probable cause, not checked: the Apple GPU fuses multiplication and addition into a single rounding.
- **Unknown**: any card that is not from Apple. "Identical everywhere" cannot be claimed yet.

## 2. Fast enough?

| Computation | M4 Pro, GPU / CPU | ratio | iPhone, GPU / CPU | ratio |
|---|---|---|---|---|
| Integer matrices, 512 | 1.9 / 0.8 ms | ×0.4 | 3.3 / 3.0 ms | ×0.9 |
| Integer matrices, 1024 | 7.2 / 8.1 ms | ×1.1 | 12.3 / 27.0 ms | ×2.2 |
| **Integer matrices, 2048** | 18.4 / 57.8 ms | ×3.1 | 49.2 / 244.8 ms | ×5.0 |
| Float matrices, 512 | 1.8 / 1.0 ms | ×0.5 | 3.5 / 3.2 ms | ×0.9 |
| Float matrices, 1024 | 6.0 / 7.7 ms | ×1.3 | 13.0 / 27.7 ms | ×2.1 |
| Float matrices, 2048 | 13.2 / 58.8 ms | ×4.5 | 36.0 / 249.6 ms | ×6.9 |
| Mixed integer operations | 18.2 / 496.6 ms | ×27.3 | 50.4 / 1678.5 ms | ×33.3 |

- **By the rule of `docs/gpu.md`, the Mac fails** on the reference computation.
- The larger the matrix, the better the GPU does. The reference moves 48 MB for 18 ms in total on the Mac, so transfers probably weigh a lot; their share was not measured.
- The mixed operations flatter the GPU: they are full of divisions, which CPUs do slowly.

## 3. What this does not say

The planned training (evolution strategies) keeps the model on the card, chains matrix products and returns only a score. None of the computations above has that shape: the matrices move everything each time, the mix has no matrix. The speed that matters is therefore still **unknown**, and is best measured on the model itself.

## 4. Still to do

1. Results from a PC (NVIDIA, AMD or Intel) and from an Android phone, through the same page.
2. The ×5 on the real evaluation of a small model, data staying on the card.
