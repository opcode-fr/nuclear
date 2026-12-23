# Spike 1: determinism, background, energy

> Throwaway, outside the product code. Code in `spike/` (compute module, instrumentation forge, wasmtime runner, browser pages, measurement scripts). Measurements of Dec. 19, 2026.

## Bench

- **Module**: hexadecimal digits of π by BBP in `f64` (division, `trunc`, `sqrt`), plus two probes: a chaotic logistic map (the slightest rounding difference changes everything) and a "NaN soup" (0/0, ∞−∞, √−1, signaling NaNs with payload, demotion/promotion), whose raw bits are hashed. Rust → `wasm32-unknown-unknown`, 27 KB, no import, exports `run` and `fuse`.
- **Forge** (`spike/forge`, ~300 lines): `wasmparser` + `wasm-encoder` (Bytecode Alliance, already in wasmtime's tree: zero extra dependency). Validates with a closed feature set (no SIMD, threads, memory64, exceptions), refuses any import, strips custom sections, injects fuel, canonicalizes NaNs.
  - Fuel: exported `i64` global; at the entry of each linear segment (after any control operator or call), the number of **original** operators of the segment is subtracted, `unreachable` if negative. The stopping point depends only on the bytecode.
  - NaN, two variants: *eager* (after each floating-point operator that can produce a NaN, like Cranelift) and *sink* (only where the bits become observable: `store`, `reinterpret`, sign operand of `copysign`, floating-point `global.set`). Without imports, a NaN leaves the module only through these paths; what remains is to forbid exports that return a float.
- **Pion**: `BLAKE3(outcome ‖ fuel_left ‖ output)`, same module bytes everywhere.
- **Machines**: ARM64 (Linux container on an Apple Silicon Mac, 10 cores); x86-64 (EC2 c7i.2xlarge, Xeon 8488C, Sapphire Rapids, sandbox, destroyed afterwards). Engines: wasmtime 51.0.2, Chromium 156 (V8), Firefox 157 (SpiderMonkey), via Playwright 1.64.

## 1. Same hash everywhere? Yes, once instrumented

13 cases (small and large slices, fuel exhausted at various places, fuel exact to the unit, trap) × 3 engines × 2 architectures, **the same module bytes** (`.wasm` built once on ARM, copied to x86).

| Module | ARM: 3 engines | x86: 3 engines | ARM vs x86 |
|---|---|---|---|
| raw (no instrumentation) | identical | identical | **different** (`2a1603…` vs `bd684f…`) |
| canonicalized NaNs (eager or sink) | identical | identical | **identical** |
| fuel + NaN sink | identical | identical | **identical** |

- **Verified**: the real non-determinism comes from NaN bits, and it separates **architectures**, not engines (on the same machine, V8, SpiderMonkey and wasmtime give the same bits). Canonicalization removes it. The rest (rounding, `sqrt`, `trunc`, chaos over 200 iterations) is identical everywhere, as the spec promises.
- **Verified**: the stop on fuel is identical in the 6 combinations: same `outcome`, same `fuel_left` (−3, −1), and with exact fuel (15,065,090,035) all three finish with `fuel_left = 0`; one unit less and all three stop.
- **`wasm-instrument` (the doc's lead): ruled out.** It goes through `parity-wasm`, archived since 2022, which refuses the module produced by current rustc (`UnknownOpcode(252)`: prefix `0xFC`, saturating conversions and *bulk memory*, enabled by default) and even a `target-cpu=mvp` build (`InvalidTableReference(128)`). Last useful commit in 2024. The home-made forge on `wasmparser`/`wasm-encoder` does the job in ~300 lines, without home-made crypto or parsing.
- **Pitfall seen**: the `.wasm` files built on two machines differ (absolute source paths in the panic strings). The `module_id` covers the published instrumented module, so there is no verification problem, but a reproducible build will require `--remap-path-prefix`.

Cost of instrumentation, ARM, slice of 16 digits at position 300,000 (time of one core, 3 repetitions, spread < 2%):

| Variant | wasmtime | vs raw |
|---|---|---|
| raw | 1.19 s | — |
| NaN *sink* | 1.18 s | ~0% |
| NaN *eager* | 3.76 s | **+215%** |
| fuel only | 1.55 s | +30% |
| fuel + NaN *sink* | 1.55 s | **+30%** |

→ NaN: *sink* variant, free. Per-segment fuel costs 30% on this code with tight loops: first item to optimize (charging per loop rather than per segment, or a counter decremented only at loop headers and calls).

## 2. Worker in the background: no loss

Chromium 156 launched by hand (Playwright forces `visibilityState = visible` on all its tabs, and its flags disable throttling: the measurement through Playwright is worthless), under Xvfb, driven in raw CDP. A worker loops on a nucleon of ~110 ms; at t = 40 s a new tab comes to the front (the worker's tab becomes `hidden`, verified), measurement for 7 min.

| Phase | Nucleons/s | Median duration |
|---|---|---|
| foreground | 8.83 | 111 ms |
| background 0-60 s | 8.83 | 111 ms |
| background 1-5 min | 8.79 | 112 ms |
| background > 5 min | 8.74 | 113 ms |
| frozen tab (`Page.setWebLifecycleState frozen`, 30 s) | **0** | — |
| after unfreezing | 8.71 | 114 ms |

- **Verified (Chromium)**: a Web Worker that computes loses nothing in the background (−1%, within the noise), even after 5 min. Meanwhile, the page's one-second timer drops to **1 tick per minute** (intensive throttling): driving the gluon (network, pions) must never depend on the page's timers, it lives in a worker.
- **Verified**: a **frozen** tab also freezes its workers (0 nucleons in 30 s), then resumes without loss. But Chrome freezes, in Energy Saver mode, a tab that has been hidden and silent for more than 5 min and exceeds a CPU threshold (Intent to Ship "Freezing on Energy Saver", blink-dev, Chrome 133, gradual rollout): **exactly the profile of a browser gluon**. Ways out planned by Chrome: an opt-out *origin trial*, then a "Progress API" tied to a user interface. On Android, Chrome is said to freeze background pages and their workers after a few minutes (*secondary source, not verified*). Consequence: the lease of § 4.5 and the pull cover the loss, but the throughput of a hidden browser gluon is guaranteed only outside Energy Saver (a mode that turns on by default on low battery, and that the "mains power only" policy of § 4.7 already largely avoids).
- **Not measured: Firefox.** Playwright Firefox also forces visibility, and standard Firefox cannot be driven in CDP. *Assumed*: same behavior (Firefox throttles only the timers of hidden tabs).

## 3. Energy: CPU time indicator (Decision)

For this spike, we stick to CPU time, without energy measurement (Decision). The measurement method remains open (design § 10, Q8).

**Verified**: RAPL is absent from the container (Docker VM on a Mac) **and** from a virtualized EC2 (`/sys/class/powercap` empty on c7i.2xlarge). It takes x86 bare metal, an Apple Silicon Mac (`powermetrics`) or a meter at the plug. The bench (`spike/energy.py`, RAPL packages + DRAM, idle subtracted, k parallel streams) is ready for bare metal Linux.

In the meantime, the CPU time of one core for the same slice (16 digits at 300,000), a *proxy* for energy at equal frequency (*deduced*, not an energy measurement):

| Engine | ARM64 | x86-64 (Sapphire Rapids) |
|---|---|---|
| native, generic target | 1.24 s | 5.11 s |
| native, `x86-64-v3` | — | 2.46 s |
| wasmtime raw | 1.19 s | 4.69 s |
| wasmtime instrumented | 1.55 s | 4.40 s |
| Chromium instrumented (n = 1) | 1.69 s | 3.34 s |
| Firefox instrumented (n = 1) | 1.97 s | 3.87 s |

- ARM: raw WASM on par with native; instrumented, +25% (wasmtime) to +60% (Firefox).
- x86: **wasmtime is 1.9× slower than `v3` native and 1.4× slower than V8** on this kernel. Cause found: see "wasmtime x86 investigation" below.
- "Generic" x86 native is 2× slower than `v3`: the WASM / native comparison of the § 4.7 criterion must fix the native target (that of the machine).

## wasmtime x86 investigation: a false register dependency

Same EC2 c7i.2xlarge (Sapphire Rapids), wasmtime 51.0.2, same slice (16 digits at 300,000). Machine code read with `wasmtime compile` + `objdump`, profile with `perf` + `--profile=perfmap`.

- **Verified: it is not `trunc`.** wasmtime detects SSE4.1, AVX2, AVX-512 (`wasmtime settings`) and emits `vroundsd` inline, like `v3` native. 99.9% of the time is in a single function (the BBP series, `expm` inlined).
- **Verified: the hot loop has the same computation chain as native** (`vmulsd → vdivsd → vroundsd → vmulsd → vsubsd`). The difference is in the integer → float conversion of each iteration of `k` (`ak = 8k + m`, `p = id − k`): Cranelift emits `cvtsi2sd` in legacy SSE encoding (`f2 48 0f 2a`), which rewrites only the low 64 bits of the xmm register and keeps the rest. The target register contains the result of the previous iteration (`t / ak`): each iteration therefore waits for the end of the previous one. LLVM, for its part, breaks this dependency (`vxorps` or `vcvtsi2sd` on a zeroed register) and the processor overlaps the iterations of `k`, which are independent.
- **Verified by A/B**: a variant of the module (feature `fcount`) that keeps `ak` and `p` as floating-point counters, without conversion in the loop, same exact values:

| | raw | raw `fcount` | fuel + NaN *sink* | same, `fcount` | native `v3` | native `v3` `fcount` |
|---|---|---|---|---|---|---|
| CPU time | 4.68 s | **2.47 s** | 4.39 s | **3.06 s** | 2.39 s | 2.39 s |
| pion hash | `4bdb5e…` | `4bdb5e…` | `08a6d0…` | `82ad11…` | `4bdb5e…` | `4bdb5e…` |

  Without the conversion, raw wasmtime comes within 3% of native; native does not move. Same pion in raw; in instrumented the hash changes only because the remaining fuel changes (different number of operators), as expected.
- **Deduced**: the mechanism is the false dependency of `cvtsi2sd` (consistent with ARM, where `scvtf` rewrites the whole register: no gap on ARM). The defect is in Cranelift (`cvtsi2sd` modeled as a read-write of the register, without `vcvtsi2sd` or prior zeroing when AVX is there): to be confirmed by a cycle counter or a Cranelift patch, then reported upstream.
- **Consequence**: not a fundamental defect of wasmtime on x86, but a code generation pitfall that affects any floating-point loop where an integer is converted at each iteration, and that a module author should not have to know about. Possible workaround on the forge side (inserting a register zeroing cannot be expressed in WASM): no; on the module source side: yes (floating-point counters); real fix: Cranelift.
