# Nuclear: design doc v0.21

> Lightweight, massively parallel p2p compute, on native nodes and browsers. Core in Rust. Status: skeleton on a local network in code (`crates/`), one native source, coordinators delegated in a cascade (promoted automatically, audited by their parent), native and browser gluons, on a local network or through a relay.
>
> v0.21: **two commands for a person** (`crates/nuclear-node/src/cli.rs`): `nuclear run` is a source and a gluon in one process, `nuclear join` serves the source of a link. The link is the key of the reaction: never announced by multicast, random nonce in the reaction id; its holders are checked like the members of a private network (no trial period, `p` = 0.5%; Decision), otherwise the source recomputes everything a newcomer returns and a second machine brings nothing (*verified*: 51 copies for 70 nucleons, against 0). Protocol unchanged. Touches § 5.5, § 6.2.
>
> v0.20: **private mode in code** (`nuclear-net/src/member.rs`, `nuclear network`, § 5.5): the network key signs a certificate per machine (name, 90 days by default, Decision), checked by both sides at each connection; a signed revocation list, dropped on the source, goes down the cascade and cuts a machine in the middle of a reaction (Decision). Between admitted machines: no trial period, `p` = 0.5% (Decision), adjustable audits. Certificates instead of the lists of `PeerId`s planned so far. Native nodes only. Touches § 1.1, § 3.5, § 5.5, § 6.3, § 7, § 8, § 10 (Q11).
>
> v0.19: **the π demonstrator** (`crates/nuclear-tab`, `demo/`, § 4.8): tabs compute together, connected directly over WebRTC and organized in a cascade, with no source online and no server running. AWS, fully serverless, makes the introductions and keeps the **logbook** of signed receipts for the times when nobody is there (Decision). First tier: position 10¹⁰. Private and by invitation (Q10). Touches § 4.8, § 6.1, § 8, § 9, § 10 (Q6), § 11.
>
> v0.18: **large fusions and adaptive slices**: fusion stays with the coordinator, with an input of two full outputs (2 × 64 KB) instead of the 4 KB of an inline nucleon input; neither fusion handed to a gluon, nor results by reference (Decision, § 4.6, Q3). The size of a nucleon follows the measured rate of each gluon: calibration grains assembled into nucleons of 2 s per channel, trimmed at the end of the reaction (§ 4.4); new module contract: the slicing does not change the result (§ 3.1). π to 100,000 digits end to end, cascade included, exact against a reference (`bench/pi/`, 46 min on 1 CPU). Binary: 5,400,168 bytes on x86-64 (+18 KB), 118 crates, budgets green in CI. Touches § 1.1, § 3.1, § 4.4, § 4.6, § 9, § 10 (Q3), § 11.
>
> v0.17: **native binary diet**: wasmtime 52 no longer compiles Pulley, its portable interpreter, on a machine Cranelift can compile for; the native gluon goes from 5.93 to **5.38 MB** on x86-64, a 10.3% margin under the 6 MB, with no change in behavior. CI guard against the return of Pulley; compact relocations (RELR) rejected, to keep glibc 2.34 (Decision). Touches § 1.1.
>
> v0.16: **the complete cascade in code** (cascade 1/3 to 3/3, `bench/verification/`, `bench/cascade/`): checking in the star (§ 5.1), signed delegation, coordinators, fusion pion with Merkle root, orphan children (§ 3.3 bis, § 4.1), then `max(0.3%, 30)` audits with proof and recomputation outside the branch, ×10 escalation, attribution of the fault, ground truth by the source across the whole cascade, automatic promotion and fold-back of branches (§ 4.1, § 5.6). Deviations from the design: the Merkle tree also commits to each intermediate fusion (§ 3.4); a fusion pion is accepted only after its audit, and a coordinator that let a false leaf through redoes its range (§ 5.6); a node that has delegated everything releases its gluons (§ 4.1). What simulation 1 had not seen: § 5.6. Touches § 1.1, § 3.4, § 4.1, § 5.1, § 5.6, § 8, § 9, § 10 (Q9), § 11 (π demonstrator).
>
> v0.15: **relay** (`nuclear relay`, feature of `nuclear-node`, § 6.4): opaque circuits, photon table, limits, `wss://` through Caddy; a browser gluon and native gluons behind a NAT compute for a source through a relay on AWS, same pion as on the LAN; budgets for connected idle in CI; written review of the binding and test vectors (Q10, `docs/binding.md`), external review required before any announced public network (Decision). Touches § 1.1, § 6.4, § 10, § 11.
>
> v0.14: **browser gluon** (`nuclear-web`): the same module returns the same pion as native in Chromium and Firefox (in CI) and WebKit (locally); browser budgets of § 1.1 in CI (47 crates, 107.9 KB brotli); **Q5 settled** (non-extractable WebCrypto key, IndexedDB as fallback) and **Q6 settled** (no source in the browser in v1), Decision; format of the `nuclear:` link. Touches § 1.1, § 4.3, § 6.1 to 6.3, § 8, § 9, § 10, § 11.
>
> v0.13: **checking and cascade settings settled by simulation 1** (`docs/simulation-1.md`, Decision): `p` = 2%, `R` = 300, `r` = 0.5%, `q` = 3, audit ≥ 30 nucleons per delegation with ×10 escalation, fanout 100, promotion at 10,000 checked nucleons; four holes of v0.12 filled (arbitration, reaction without trusted gluons, reputation per cascade, public result with bounded error); lessons from the LAN skeleton (budgets measured in CI, deviations from the design). Touches § 1.1, § 3.1, § 3.2, § 3.4, § 4.1, § 4.7, § 5, § 6.1 to 6.3, § 7, § 8, § 9, § 10 (Q7, Q9 settled), § 11.
>
> v0.12: **minimal network stack everywhere, libp2p abandoned** (Decision): Noise (`snow`) + Ed25519 + WebSocket, Internet through WebSocket relays of our own, no more DHT or NAT hole punching; budgets of § 1.1 approved, checked in CI from the first code (Decision). Touches principles 7 and 8, § 1.1, § 3.3 bis to 3.5, § 4.1, § 6, § 7, § 8, § 9, § 10.
>
> v0.11: spike 2 (`docs/spike-2.md`): lightness budgets proposed (§ 1.1, requirement: minimalism, reduced attack surface); libp2p measured, crates of v0.4 corrected; network stack under revision (§ 6.1, § 6.6, § 8, § 11).
>
> v0.10: results of spike 1 (`docs/spike-1.md`): determinism verified on V8, SpiderMonkey and wasmtime, ARM and x86, once the module is instrumented; `wasm-instrument` rejected in favor of a forge built on `wasmparser`/`wasm-encoder`; a Web Worker loses nothing in the background, but a frozen tab freezes its workers (§ 3.1, § 4.3, § 4.7, § 5.4, § 10, § 11).
>
> v0.9: coordination goes from a star to a **cascade** of delegated coordinators, modeled on fission and fusion (Decision): § 4.1, formats § 3.3 and § 3.5, checking of coordinators § 5.6, addressing § 6.1, threats.
>
> v0.8: Nuclear is a foundation, not an application; π demonstrator (§ 0.1).
>
> v0.7: "nucleus" becomes **reaction** (Decision).
>
> v0.6: canonical encoding settled, borsh (§ 3.2).
>
> v0.5: energy frugality prerequisite (principle 10, § 4.7, § 6.6, spike § 11).
>
> v0.4: libp2p network stack (Decision: DHT, NAT and WebRTC provided); the three photon discovery channels are kept (local multicast, link, relay) (§ 6); doc versioned in the repository.

## 0. Founding trade-off

**Nuclear gains in throughput, never in latency.** A computation of a few seconds will always be faster locally. Nuclear is useful when you have millions of independent units of work and want the total as soon as possible.

Non-goals, accepted as such:
- latency of a small task;
- confidentiality of data on the public network;
- arbitrary programs with I/O (network, disk, clock): a nucleon is a pure function;
- blockchain, token, global consensus;
- deciding who provides the gluons and why: that is the application's role, not the foundation's.

### 0.1 A foundation, not an application

Nuclear is a **runtime**: it executes reactions on the gluons it is given, on a local network as on a public one, with the same protocol. It does not provide the gluons and has no economy of its own. Each application built on top brings its own reason to take part: a company's fleet, a cause, an experience offered in exchange.

**Public demonstrator: π in music.** The visitor listens to endless music, played from the digits of π, while their tab computes those digits as a gluon. The music is the counterpart, and it makes the computation tangible. The case fits the foundation (*deduced*): the BBP formula gives the n-th hexadecimal digit of π without computing the previous ones, so each slice `[a, b)` is a pure and independent nucleon. The network's throughput only has to exceed the listening pace; entanglement prevents a gluon from slipping in wrong notes. The demonstrator is its own work item, outside the scope of this doc.

## 1. Principles

1. **Block granularity, not instruction granularity.** P2p latency is 50-200 ms, or 10⁷ to 10⁸ times a CPU instruction. A block must compute at least 10 times longer than it travels: target **0.5 to 5 s of computation, I/O of a few KB**.
2. **Content addressing.** Block = pure function, identified by `hash(code + inputs + range)`. Result identified by its hash. From this we get: entanglement by hash comparison, caching, any gluon executes any nucleon.
3. **Adaptive slicing.** You write `f(data, [a, b))` and a combiner. Each coordinator sizes the slices according to the measured speed of each gluon.
4. **Two-level parallelism.** Between gluons (the network) and inside each gluon (all its cores, with a beam of nucleons in advance).
5. **Permanent checking by entanglement**, dosed according to the reputation of each gluon.
6. **Two modes, one protocol**: public (data of no value, entanglement) and private (admitted gluons, end-to-end encryption).
7. **Transport-agnostic.** The Nuclear protocol (`/nuclear/1`) runs over a byte stream encrypted by Noise, whatever the transport underneath (WebSocket today, § 6.1). Adding a transport (QUIC, WebTransport) touches neither the protocol nor the computation.
8. **Minimum dependencies, minimum attack surface. Never homemade crypto** (Decision, v0.12). Crypto and exposed formats: recognized libraries (`snow` for Noise, `ed25519-dalek`, `blake3`, `tungstenite` for WebSocket, `borsh`). Everything else (photons, relay, scheduler, entanglement) is written in the repo. The budgets of § 1.1 bound the result.
9. **A single runtime: WASM, everywhere.** The same module runs in a browser (V8, SpiderMonkey), in a native daemon (wasmtime) or in a container. Native has no separate execution path: it executes the same module, faster. This is what guarantees that a nucleon has the same hash and the same result everywhere.
10. **Energy frugality (prerequisite).** Nuclear consumes only the **marginal** energy of machines already on and plugged in: it turns nothing on, wakes nothing up, does not run on battery by default, and computes nothing twice without a reason. A distributed computation is not more frugal than a well-loaded server for the same work; it becomes so only by recycling capacity already paid for. Each mechanism of the protocol is also judged on what it costs when idle.

### 1.1 Lightness budgets (Decision, v0.12)

**Requirement**: minimalism and the smallest possible attack surface, hence few crates. Budgets **approved**; each one is checked in CI from the first code; an overrun is a bug, not a remark. Reference figures: `docs/spike-2.md` (ARM64); LAN skeleton measurements (v0.13): GitHub Actions CI on x86-64 (`ci/budgets.py`, which fails the CI), and ARM64 locally.

| Budget | Value | Measurement | Spike 2 reference | Skeleton, x86-64 (CI) / ARM64 |
|---|---|---|---|---|
| Crates of the native gluon (compute + network) | ≤ 130 | `cargo tree -e normal`, native target, (name, version) pairs | 113 (wasmtime 78 + minimal stack) | **118** / 116 since wasmtime 52 (119 / 117 before), in CI |
| Crates of the browser gluon | ≤ 60 | same, `wasm32-unknown-unknown` | 39 (network) | **47**, in CI (v0.14) |
| Native gluon binary | ≤ 6 MB | stripped, size profile (`opt-level = "z"`, LTO) | ~4.5 MB (*deduced*) | **5.50 MB (91.6%)** in v0.21 (5.45 MB in v0.20, 5.40 MB in v0.18, 5.38 MB since wasmtime 52, v0.17; 5.93 MB with the cascade, 5.68 MB at the skeleton) / 4.07 MB, in CI |
| Browser gluon bundle | ≤ 150 KB brotli | `.wasm` after `wasm-opt -Oz` + JS glue | 77 KB (network) | **107.9 KB (72%)**, in CI (v0.14): `.wasm` 99.5 KB, JS and HTML 8.4 KB |
| Idle RAM, network only | ≤ 4 MB RSS | daemon without work, one peer connected | 2.2 MB | not measured separately |
| Idle RAM, full gluon | ≤ 16 MB RSS | same, wasmtime loaded, no module | *not measured* | **5.6 MB** / 4.3 MB, with no source followed, in CI |
| Idle CPU, connected | ≤ 0.1 wakeup/s and ≤ 100 ms CPU/h | `schedstat` and context switches, 3 min | 0.05 wakeup/s, 22 ms/h (keepalive 25 s) | **0.067 wakeup/s, 32.8 ms/h** (ARM64, 25 s ping forced), in CI (v0.15) |
| Idle CPU, no source followed | 0 wakeups apart from received multicast | same | 0 | **0 wakeups, 0 ns of CPU** in 3 min, in CI |
| Idle network | ≤ 1 KB/min per open connection; 0 with no source followed | bytes sent, 3 min | 0.8 KB/min (keepalive 25 s) | **544 B/min** (upper bound, TCP/IP headers and ACKs counted), in CI (v0.15) |

**Binary diet (v0.17, verified)**: measured by `cargo bloat` on x86-64, the 5.93 MB binary was 70% wasmtime and Cranelift code. The `small` profile was already as tight as it gets (`panic = "abort"`, `opt-level = "z"`, LTO, `codegen-units = 1`, strip; `opt-level = "s"` costs +1.1 MB), and so were the wasmtime features (`cranelift`, `runtime`, `std`: no cache, no wat, no profiling, no component model that can be enabled). The dead weight came from wasmtime itself: up to version 51, it always compiled Pulley, its portable interpreter (~490 KB of code, plus the tables that go with it), which an x86-64 or ARM64 gluon never uses. wasmtime 52 enables it only on a machine without a Cranelift backend: **5,929,024 → 5,382,312 bytes** in CI (−547 KB, −9.2%), one crate fewer (`async-trait`), all tests and e2e green, same pion; 4,068,328 bytes on ARM64. What remains in the binary, because we cannot cut it from our manifest, is the component model's share (~176 KB). **Guard rule**: `ci/budgets.py binary` fails if `cranelift-codegen` receives the `pulley` or `all-arch` feature (through `wasmtime/pulley`, `all-arch` or a crate that pulls them in), even under the 6 MB; turn it back on only for a target without Cranelift, with figures. Rejected, measured: compact relocations (RELR, `-z pack-relative-relocs`, −188 KB), which would require glibc 2.36 and exclude Ubuntu 22.04, Amazon Linux 2023 and RHEL 9 (Decision: keep glibc 2.34); unwind tables cut (0 bytes, LTO keeps those of `std`); identical code folding (0 in safe mode, aggressive mode refused: it can merge functions whose addresses the code compares). **Point of attention (verified)**: on x86-64, the binary took up 98.8% of its budget with the cascade and wasmtime 51 (source and coordinator roles in the same binary as the gluon: +36 KB for checking, +94 KB for delegation, +90 KB for audits and promotion, no extra crate); it took up 95% of it at the skeleton, almost all for wasmtime (4.2 MB on ARM64, x86 code is larger). Any new native dependency is first costed on x86-64; the CI refuses it beyond 6 MB. The browser gluon adds nothing to native: its dependencies (`wasm-bindgen`) are pulled in only for `wasm32`, the native gluon stays at 117 crates on ARM64. The browser budgets have been in CI since v0.14 (`ci/budgets.py crates-web` and `bundle`, which also refuses any timer in the gluon's JavaScript), those for connected idle since v0.15 (`ci/budgets.py idle-connected`: a gluon follows an absent source on a local relay, 25 s ping forced, the worst case; the network is counted by a TCP proxy). The relay role is a feature of `nuclear-node`, absent from the gluon binary; the client side of the relay (control connection, circuits, pushed photons) does go into it: +64 KB (4,199,360 → 4,264,896 bytes on ARM64, +1.6%), no extra crate (117).

## 2. Vocabulary

Interaction physics, with one rule: a physics term only for a distinct concept, otherwise the technical word. The right-hand column remains the reference for anyone who does not know the image. The metaphors are not models: our entangled copies are deterministic, whereas two entangled measurements in physics are random and correlated.

| Term | Definition | Classical equivalent |
|---|---|---|
| **Nucleon** | Pure block: a module, inputs, a range `[a, b)`. Immutable, identified by its hash. | task |
| **Pion** | Signed message that carries the result of a nucleon to whatever depends on it. Pions bind nucleons together, as in Yukawa's picture of the atomic nucleus. | result |
| **Reaction** | A submitted computation: the graph of nucleons of one piece of work, made of fissions and fusions. The source launches a reaction. | job, DAG |
| **Gluon** | Node that executes nucleons (tab, daemon, container). It carries the interaction, it does the work. | worker |
| **Source** | Node that launches a reaction; root of its cascade and owner of the final result. | client |
| **Coordinator** | Trusted native gluon that receives a delegated range, fissions it again for its children, fuses their results and returns a single pion to its parent. The source is the root coordinator. | delegated scheduler |
| **Cascade** | The tree of coordinators of a reaction, modeled on the tree of fission (downward) and fusion (upward). Image: the shower of particles born from a single collision. | delegation tree |
| **Delegation** | Mandate signed by a parent: "coordinate the range `[a, b)` of this reaction". | sub-job |
| **Photon** | Signed announcement from a source, a coordinator or a relay: who it is, where to reach it, what it offers. | beacon |
| **Beam** | Batch of independent nucleons handed to a gluon at once. Each nucleon keeps its identity and its checking. | batch |
| **Channel** | An execution slot in a gluon (one core: a native thread or a Web Worker). | slot |
| **Fission** | Splitting of a range into slices the size of a channel. | partitioning |
| **Fusion** | Application of the combiner to two partial results. Fusions form a tree. | reduction |
| **Entanglement** | One nucleon handed to several gluons; its copies are entangled: knowing the result of one tells what the others must return. | replication |
| **Decoherence** | Entangled copies return different hashes: cheating or an unstable module. | divergence |
| **Measurement** | Random check of a nucleon already returned, by entangling it after the fact. | spot-check |
| **Module** | The WASM code of a nucleon, identified by its hash. | binary |
| **Critical mass** | Minimum number of trusted gluons for a public reaction to be checkable. | available quorum |

## 3. Formats

### 3.1 Module (the code)

A module exports two functions, with no imports at all (no WASI: no clock, no randomness, no I/O):

```text
run(input: bytes, a: u64, b: u64) -> bytes      // computes the slice [a, b)
fuse(left: bytes, right: bytes) -> bytes        // combiner, associative
```

- `fuse` must be **associative** (the order of fusions in the tree does not change the result). Commutativity is not required: the tree always fuses left then right.
- The **slicing does not change the result** (v0.18): `fuse(run(a, b), run(b, c)) = run(a, c)` for any grain boundary `b` (§ 4.4), otherwise the size of the slices, which follows the rate of the gluons, would change the total from one execution to the next. A module that does not guarantee this is launched with `--slice-max` equal to `--slice` (fixed slices). The π module guarantees it for even boundaries (two digits per byte, digests as a xor of per-position contributions).
- **Instrumentation at publication**: before being published, the module goes once through `nuclear-forge`, which injects a fuel counter and canonicalizes NaNs. The `module_id` is the hash of the **instrumented** module. This way the same bytecode runs everywhere, and the stop on exhausted fuel falls at the same place in a browser and in wasmtime. *Verified by spike 1*: same pion on V8, SpiderMonkey and wasmtime, on ARM64 as on x86-64, stop on fuel included, to the exact unit; without canonicalization, NaN bits differ between ARM and x86.
  - **Tool**: `wasmparser` + `wasm-encoder` (Bytecode Alliance, already in wasmtime's tree, zero extra dependencies), ~300 lines in the spike. `wasm-instrument` (Parity) is rejected: it relies on `parity-wasm`, archived, which refuses the WASM produced by current rustc.
  - **Fuel**: an exported `i64` global, decremented on entry to each linear segment by the number of original operators, `unreachable` below zero. Measured cost: +30% on a kernel with tight loops; to be reduced (counting at loop headers and calls).
  - **NaN**: canonicalized only where their bits become observable (`store`, `reinterpret`, sign of `copysign`, floating-point `global.set`), which is enough for a module without imports; measured cost zero, against +215% when canonicalizing after every operation. Exports that return a float are refused.
  - The build of a module is not reproducible from one machine to another (embedded source paths): the forge strips custom sections, and a module's build chain will have to set `--remap-path-prefix`.
- **Execution ABI** (fixed by the skeleton, v0.13, `nuclear-exec`): the signature above is abstract; an instrumented module actually exports `memory`, `in_ptr() -> u32`, `out_ptr() -> u32`, `run(in_len: u32, a: u64, b: u64) -> u32` and `fuse(left_len: u32, right_len: u32) -> u32` (length of the output; for `fuse`, the two inputs are concatenated in the input buffer), plus the mutable `i64` global `fuel`. The **call sequence is canonical**, the same on all engines, otherwise the fuel consumed differs: `fuel = fuel_max`, `in_ptr` and `out_ptr`, copy of the input, `fuel = fuel_max` again, call; `fuel_used = fuel_max - fuel`. After a trap, negative `fuel` = `OutOfFuel`, otherwise `Trap`, empty output in both cases. A module with an import is refused at execution too (defense in depth).
- Forbidden WASM features (sources of non-determinism): *relaxed SIMD*, *threads*. Refused at publication. The spike validates with a **closed** list (MVP + saturating conversions, sign extension, multi-value, *bulk memory*, reference types): everything else is refused until it is tested. Parallelism happens **between** instances (one channel = one instance), never inside a module.

### 3.2 Nucleon

```text
Nucleon {
  abi:        u16          // format version
  module_id:  Hash32       // BLAKE3 of the instrumented module
  input:      InlineOrRef  // ≤ 4 KB inline, otherwise Hash32 of a blob
  a, b:       u64          // range
  fuel_max:   u64          // maximum fuel
  mem_max:    u32          // maximum memory pages
}
nucleon_id = BLAKE3(borsh(Nucleon))
```

- A fusion nucleon has the same form: `input` = the two `result_hash` to fuse, empty range.
- **Canonical encoding: borsh** (Decision). A single binary representation per value, otherwise two honest gluons compute two different `nucleon_id`. borsh is designed for this guarantee (fixed sizes, sorted maps); postcard, more compact, does not give it in its specification. All hashed or signed objects (nucleon, pion, photon) are encoded in borsh, and the signature covers those bytes, **preceded by a domain** specific to the type (`nuclear/1 pion`, `nuclear/1 photon`… then a null byte): a pion signature cannot pass for a photon signature (v0.13, skeleton). On the wire, a signed object is `borsh(body)` followed by `sig`, the layout of the structures below. Additional rules: no float or `HashMap` in these structures (integers and sorted lists only), version frozen in the lockfile.

### 3.3 Beam

```text
Beam {
  lease_id:  u64
  deadline:  duration
  nucleons:  [Nucleon]     // independent of each other
}
```

A transport envelope: one round trip for N nucleons. No compute identity, each nucleon returns its own pion.

### 3.3 bis Delegation

```text
Delegation {
  reaction_id:  Hash32
  range:        (u64, u64)    // range [a, b) handed over
  parent:       PeerId
  child:        PeerId        // the mandated coordinator
  deadline:     duration      // lease of the delegation
  chain:        [Delegation]  // mandates of the ancestors, up to the source
  sig:          Signature     // by parent
}
```

The chain proves to anyone that this coordinator acts for this reaction, up to the source's key: a gluon verifies the chain before accepting work. Typical depth: 2 to 3, so a few hundred bytes.

### 3.4 Pion

```text
Pion {
  nucleon_id:  Hash32
  result_hash: Hash32        // BLAKE3 of the output
  result:      InlineOrRef
  fuel_used:   u64
  outcome:     Ok | OutOfFuel | Trap
  gluon:       PeerId        // Ed25519 public key of the gluon
  sig:         Signature     // over everything above
}
```

- Two entangled copies are **coherent** when they have the same `result_hash`, the same `outcome` and the same `fuel_used`: fuel is deterministic (§ 3.1), a discrepancy is a decoherence like any other (v0.13, skeleton).
- `OutOfFuel` and `Trap` are **deterministic** results like the others, entangled in the same way. A nucleon that exhausts its fuel is fissioned again into smaller slices.
- The signature ties the result to a gluon: basis of reputation, no possible replay of a pion on another nucleon.
- The pions of a beam go back **as they are ready**, not in one block at the end.
- As long as blobs are not done (Q3), a result travels inline, 64 KB at most; a pion by reference is refused.
- **Fusion pion** of a coordinator: same form, plus `merkle_root`, the Merkle root of the signed pions of its whole range (`nucleon_id`, `result_hash`, signature of the gluon). It is its commitment: it can no longer change a result of its branch without contradicting itself in writing (§ 5.6).
- **Committed fusion tree** (v0.16, in code, `crates/nuclear-core/src/merkle.rs`): a leaf is `H(0x00 ‖ signed pion)` (the signed fusion pion for a sub-delegation); a node is `H(0x01 ‖ left ‖ right ‖ a ‖ b ‖ H(partial result))`, RFC 6962 split. The root therefore also commits to **each intermediate fusion** and its range: a proof carries, for each sibling, its value, its range and its partial result, and the verifier redoes the fusions of the path up to the signed root. A false fusion is proven like a missing leaf, with no separate "sample of fusions". A proof is flat (one level per level of the cascade, `CHAIN_MAX` at most): its decoding does not recurse.
- A signed pion remains valid whichever node carries it: if a coordinator goes down, its children send their pions again to the replacement, nothing is recomputed.

### 3.5 Photon

```text
Photon {
  abi:      u16
  emitter:  PeerId         // Ed25519 public key of the source, coordinator or relay
  role:     Source | Coordinator | Relay
  mode:     Public | Private
  addrs:    [Addr]         // e.g. ws://192.168.1.12:7340, wss://relay.example/n, Relay(<PeerId of the relay>)
  reactions: [ReactionInfo] // id, module_id, estimated need, load (coordinator); empty for a relay
  seq:      u64            // increasing, rules out stale photons
  cert:     Option<Cert>   // private mode: the network's key admits emitter (§ 5.5)
  sig:      Signature      // by emitter, over everything above
}
```

Target size: under 1,200 bytes, to fit in a single UDP datagram without fragmentation. The same photon travels by multicast, in a link or through a relay (§ 6.2).

## 4. Adaptive scheduler

### 4.1 Cascade (settled)

A star does not scale: 1 million gluons with 4 channels and nucleons of 2 s is about **2 million pions per second** toward a single source. Coordination therefore follows the tree that fission already cuts.

- **The source** is the root: it keeps the reaction (module, inputs, final result) and delegates large ranges to a few coordinators.
- **A coordinator** receives a delegation (§ 3.3 bis), fissions its range again for its children (gluons or sub-coordinators), schedules them exactly as described in § 4.2 to 4.5, fuses their results and returns **a single fusion pion** to its parent.
- **Target fanout: 100 children per node** (Decision, v0.13): 2 levels cover 10,000 gluons, 3 levels 1 million. The load of a node depends on its fanout, never on the size of the network. *Verified* (simulation 1, § 4.1): from 100 up, auditing the delegations costs less than `p` (+2.9% in total against +6.2% at 10); *deduced*: a coordinator receives ~`F·c/t` pions/s, 200 pions/s at 100 children with 4 channels and nucleons of 2 s, sustainable for a native node, not at 1,000.
- **The tree grows by itself.** A small reaction stays a star. When a coordinator exceeds the target fanout, it promotes its best children (native, reachable, volunteering for the role, **at least `R_coord` = 10,000 checked nucleons**, Decision, v0.13) and delegates part of its remaining range to them. *In code* (v0.16): a `--coordinate` gluon declares itself a candidate; the node that refused a gluon for lack of room promotes the candidate if it has the reputation and if at least two fanouts remain to be delegated; the promoted gluon returns its pions in progress, asks for a delegation with the same `Mandate` as a coordinator, and promotion repeats at each level (*verified*: 12 candidate gluons under a source with fanout 2 form 3 to 4 levels, `bench/cascade/`). *Deduced* (not simulated): a promoted coordinator loses its role at the first proven fraud (§ 5.6, point 3), so its long-term share of false results stays under `1/(1 + R_coord·(a + r))`, ≤ 1.2% with the audit of § 5.6; and it needs ~40 min of honest computation by a native node with 8 channels before covering for anyone. When the reaction finishes, the branches fold back: *in code*, a coordinator keeps its fusion tree and the connection to its parent after the `End`, to answer the audits that come down from above; the source closes everything at the end of the reaction, each level closes the next, a promoted gluon becomes a gluon again.
- **Released gluons** (v0.16, not foreseen by the design): a node whose entire remainder is delegated lets go of its inactive gluons, which go and serve the branches further down (their photons). *Verified*: without this, a deep cascade deadlocks, the gluons waiting at the top for the fusions of levels that no longer have anyone to compute. A range taken back calls them back with a photon.
- **Finding work without going through the source**: each coordinator emits a photon (role `Coordinator`, its load, its delegation chain on request) by multicast and to its relays; the relay keeps the last photon of each emitter. An arriving gluon asks a relay "who coordinates this reaction?", verifies the delegation chain, and joins the least loaded coordinator. The source sees only its ~100 direct coordinators.
- **Coordinator failure**: its delegation has a lease. When it expires, the parent reassigns the part not returned; the orphan children find another coordinator through photons (relay, multicast) and hand it their signed pions.
- **Source failure**: the reaction is paused at the root; the coordinators finish their range and keep their fusion pion until it returns, within the limit of their lease. Replicated root: out of v1.

### 4.2 *Pull* model

Gluons **ask** their coordinator for work; it pushes nothing.
- A browser does not receive classic incoming connections: pull suits it naturally.
- Work stealing is free: a free gluon asks again.
- A throttled gluon (background tab, phone on battery) asks for less, with no special protocol.

### 4.3 Local parallelism: channels and beams

A gluon announces `c` channels (its usable cores, capped by its owner). Each channel is an isolated WASM instance: a wasmtime thread in native, a Web Worker in a browser.

It asks for a **beam** of up to `2c` nucleons: one in progress and one in advance per channel. Two distinct gains:
1. **the cores**: `c` nucleons in parallel instead of one;
2. **the pipeline**: the next nucleon is already there when the previous one finishes. Without prefetching, the round trip (50-200 ms) costs 4 to 40% on blocks of 0.5 to 5 s.

What the beam does not change:
- **each nucleon is still checked on its own**: no big merged nucleon, otherwise we lose fine-grained measurement and exceed the 5 s target;
- a beam never contains two entangled copies of the same nucleon, nor the measurement of a nucleon that this gluon itself returned;
- measurements and new nucleons are mixed in the beam, indistinguishable.

Limit on hoarding: `2c` is a hard cap, and the beam of a young or slow gluon is reduced (a single nucleon in advance in total) as long as its rate is not measured.

*Verified by spike 1 (Chromium 156)*: a computing Web Worker loses nothing when its tab goes to the background (8.83 then 8.74 nucleons/s after 5 min), whereas the page's one-second timer drops to one tick per minute. The driving of the browser gluon (network, pions) therefore lives in a worker, never on the page's timers (*in code since v0.14*: a worker dedicated to the network, which itself creates one Web Worker per channel; the page only launches the first; no timer, the CI checks it). However, a **frozen** tab freezes its workers (0 nucleons during the freeze, resumption without loss afterwards), and Chrome in Energy Saver mode freezes tabs that have been hidden for more than 5 min and are CPU-hungry: it is the lease (§ 4.5) that covers this loss. Firefox: not measured (Playwright forces visibility), *assumed* identical.

### 4.4 Slice size (fission)

For each **channel** of a child, the coordinator keeps a measured rate `v` (range units per second, moving average).

1. **Calibration**: small first nucleon, with a fixed size per module.
2. **Target size**: `t = v × 2 s` (middle of the 0.5-5 s window).
3. **Guided self-scheduling**: `size = min(t, rest / (2 × active_channels))`. Slices shrink at the end of the reaction, everyone finishes together.
4. Hard bounds: never more than `v × 5 s`, never less than what costs 10 times the transport.
5. **End of reaction**: the size of beams goes down with that of slices (to `c`, without prefetching).

**In code (v0.18, Decision, `crates/nuclear-core/src/fission.rs`)**:
- The range of a reaction is cut once and for all into **grains** of `slice` units, the calibration size. A nucleon is made of one or more contiguous free grains, `slice_max` units at most (`--slice-max`, 16 grains by default), with the sum of their fuel. The scheduler's state (ready, delegations, audits) stays per grain: a nucleon that is expired, banned or without a majority comes apart into grains, each of which leaves again on its own (`Scheduler::lend_slices`).
- The rate is **measured by the node itself**, never announced: units returned per second while the gluon has work in progress, the past halved every 20 s of activity (the cost of a unit of π grows along the range). A gluon that slows down on purpose only gets smaller nucleons.
- Points 1 to 3 are in code; point 4 reduces to `[slice, slice_max]`, and **never more than double the largest nucleon the gluon has already returned**: the rate measured on a calibration grain (for π, the cheapest of the range) does not immediately earn a nucleon a hundred times larger, which could exceed the 60 s lease (*deduced*). Point 5 is not done (prefetching stays at `2c`).
- The size is chosen by the node that lends: an audit leaf therefore carries its range (`AuditedLeaf::Pion { a, b }`), and the parent checks that it is a nucleon of whole grains of the reaction, which covers the drawn position, before checking its id (§ 5.6). Two positions drawn in the same leaf give a single recomputation.
- *Verified* (`bench/pi/`, container with 1 CPU, 4 gluons of one channel, 2 coordinators): π to 100,000 hexadecimal digits, exact against a reference computed by another method (Machin in integers), in 46 min, 0 expired leases, 0 decoherences, 2 delegations audited and accepted, checking overhead 1.9%. With a grain of 10 digits, 10,000 digits fit in 209 nucleons for 1,000 grains (4.8 grains per nucleon on average). At 100,000 digits and a grain of 100, a grain already costs more than 2 s at the end of the range on this shared CPU: 937 nucleons for 1,000 grains, the size does follow the rate, downward.

### 4.5 Lease and end of reaction

- Each beam has a **lease**: deadline = 3 × estimated duration on its channels. A nucleon without a pion at the deadline is reassigned; those already returned are kept. The gluon loses a little availability reputation (not reliability).
- **Speculative execution** at the end of the reaction: the last nucleons are also handed to fast, free channels, and the first checked result is kept.

### 4.6 Fusions

The fusion tree is the cascade traversed upward. Each coordinator itself fuses the results of its children, as the pions come in: a fusion is small, and what it computes itself, it does not need to have checked by a third party (its parent checks it, § 5.6). A fusion is handed to a gluon only if it exceeds 0.5 s.

**Large fusions (v0.18, Decision)**: a fusion takes two full outputs, 2 × 64 KB (`FUSION_MAX`, `nuclear-exec`). Up to v0.17, it went through the 4 KB limit of a **nucleon input** (`INLINE_MAX`), made for what travels, whereas the inputs of a fusion do not travel: π got stuck around 4,000 digits. The three options compared:

| Option | Cost | Risk | Reversible |
|---|---|---|---|
| **Fusion input of 2 × 64 KB, at the coordinator** (chosen) | one constant and a module buffer of 128 KB | no new message; ceiling: one output of 64 KB (131,040 digits of π) | yes |
| Fusion handed to a gluon | fusion nucleon, transport of both inputs, checking by a third party | same 64 KB ceiling (the inputs travel), extra network surface, for a fusion that takes milliseconds | yes |
| Results by reference (Q3) | blobs, storage, transfer, cache at the source | the largest work item; necessary only beyond 64 KB per result | costly |

The binary budget is not affected (one constant). Beyond an output of 64 KB, results by reference will be needed (Q3).

### 4.7 Energy frugality

The sources of waste, from the most to the least costly, and their countermeasure:

| Waste | Countermeasure |
|---|---|
| **Duplicate computation** (entanglement, audits, ground truth) | Overhead `p + r + a + R/L` in steady state, not `k`: **+3.1%** for a mostly native network, **+8.4%** for one-hour tabs (*deduced* from simulation 1, each term *verified* separately; settings of § 5.1, Decision, v0.13). The `R/L` term (copies of newcomer gluons, `L` = nucleons a gluon computes for one source over its whole life) explains the gap: a native node on for days makes it negligible, a short-lived tab pays it. Private mode: `p` = 0 possible. The cache by hash never recomputes a nucleon already accepted. |
| **Discarded computation** (expired lease, speculative at the end of the reaction, `OutOfFuel` nucleon) | Lease set from the measured rate; speculative execution limited to the last nucleons and only on channels already inactive; short calibration before the large slices. |
| **Machine on battery or woken up** | Default policy of the gluon: compute **only on mains power and with the machine inactive**; never prevent sleep (no *wake lock*); cap on channels and CPU load set by the owner. Browser: the battery state is readable only in Chromium (*assumed, to be verified*); elsewhere, the browser gluon follows the user's explicit opt-in. |
| **Inefficient hardware** | Each coordinator first serves the channels with the best measured rate; very slow gluons (phones) receive work only if the fast ones are saturated. High rate = nucleon finished earlier = less fixed energy per nucleon (*deduced*). |
| **Runtime overhead** | WASM costs more than native code compiled for the target. CPU time measured in spike 1 (a proxy for energy, not an energy measurement): on ARM64, raw WASM on par with native, instrumented +25% (wasmtime) to +60% (Firefox); on x86-64, instrumented wasmtime 1.8× the `x86-64-v3` native, because of a false register dependency that Cranelift leaves on the integer → float conversion (*verified* by A/B: without the conversion in the loop, raw wasmtime is within 3% of native; fix to be contributed to Cranelift, `docs/spike-1.md`). For spike 1, CPU time serves as the indicator (Decision); energy itself remains **to be measured** (§ 10, Q8). wasmtime compiles each module once and keeps the compiled code in cache (by `module_id`). |
| **Radio and network wakeups** | Beams (one round trip for `2c` nucleons) and pions grouped when they are small; never any polling (§ 6.6). |

Measurable criterion of proper operation: on a reference reaction, total energy consumed by Nuclear divided by the energy of the same computation on a single native machine. Target: a ratio close to `1 + p + r + a + R/L` (§ 5.1) plus the WASM overhead, with no term tied to idling.

### 4.8 Reaction without a source online: work order and logbook (demonstrator, v0.19)

**Decision**: for the demonstrator, everything happens between browsers, cascade included; AWS only makes the introductions, serverless, and temporarily keeps the state when nobody is connected any more. In code in `nuclear-core::logbook`, `nuclear-tab` and `demo/`.

- **Work order**: the reaction, signed in advance by the source, which no longer has to be present. A node executes only the work order of the source it knows: neither a coordinator nor the directory can make it compute anything else.
- **Card**: the source signs an invitation key (its secret is in the link), which signs the tab's key. Without a card, no link and no directory.
- **Sharing** (Decision): the "Share" button, visible only to invitees, passes on their own link. The invitation is therefore a bearer one: same expiry for everyone, and a person cannot be removed without waiting for the expiry or changing the source's key.
- **Receipt**: a signed pion (§ 3.4), result inline. The **logbook** is the set of cards and receipts; it only grows, and two logbooks merge in any order. Everything else is deduced from it: grains done, confirmed, disputed, gluons banned.
- **Judgment**: if the node has computed the grain itself, its verdict settles it; otherwise it takes a verdict carried by at least two gluons and by more than any other. Whoever contradicts a settled grain is banned, and all its receipts are ignored, hence redone. Each author owes at least 3 confirmed receipts, then 5% of its own.
- **Cascade**: a tree of fanout 8. The root chooses the grains from the logbook; beyond the fanout, a newcomer is handed to a child, which becomes a coordinator. Difference from § 4.1: receipts go up one by one, without fusion, to keep their signature. The total is made in each tab, at the end.
- **Directory** (Lambda, HTTP API, on-demand DynamoDB): it designates the root with a 30 s lease, passes on the introduction letters (one minute) and keeps the logbook deposits, without ever overwriting one. It does not read the receipts and has no key. Only the root queries it continuously (every 5 s); after that, introductions go through the tree.
- **Nobody left**: nothing runs and no request goes out. The next invitee rereads the logbook, verifies the signatures, becomes root, resumes, and has receipts checked at random. What is lost: the blocks in progress and the receipts not yet deposited (one deposit every 5 s or so, if there is anything new).
- **Music**: the known decimals, unrelated to the computation; real recorded instruments (VCSL, CC0), mixed in a worker. Five lo-fi styles and a classical one, solo piano in two voices (Decision), each loading only its own instruments. Random start within 10,000 decimals, and a button to jump elsewhere (Decision). The sounds have their own budget (600 KB in all), separate from the bundle's.
- **Pause**: the tab deposits what it knows and leaves the network, as when it closes; it comes back with the same identity (Decision).
- **End**: the sum is compared with the published value. If it is wrong, everything is checked again.

**What this guarantees, and no more**: a signature says *who* returned a receipt, not that it is correct. An invitee who lies only rarely can get past the checks; the final comparison reveals it here, because the answer is known. For a reaction open to all, with an unknown answer, § 5.1 applies. A malicious directory can hide receipts or turn people away, not fabricate receipts.

**Verified** (`demo/e2e.py`, on the local directory and on AWS, position 10⁸): three Chromium and Firefox tabs connected directly; root gone, network re-formed in 2 to 3 s; 30 s without any request once everyone has left; resumption by a newcomer; cheater banned; published value found again. **Not verified**: Safari (in Playwright's WebKit, two WebRTC connections of the same page do not connect to each other), more than a few real tabs, and networks that block direct connections: without a TURN relay, such a tab cannot join the others.

**Idle cost**: zero tabs, zero requests. During the computation, the tab has a one-second timer, an exception to the rule of § 6.6: it is computing anyway.

## 5. Entanglement and reputation

### 5.1 Checking

A result is **accepted** when `q` pions from distinct gluons carry the same verdict (§ 3.4). Two channels of the same gluon never count as two.

| Gluon profile | Treatment |
|---|---|
| Newcomer (fewer than `R` checked nucleons) | Always entangled with a trusted gluon |
| Trusted | Measured at random with probability `p` |
| Decoherence observed | Nucleon entangled again until `q` = 3 matching verdicts, at most 7 votes |

**Settings (Decision, v0.13, based on simulation 1, `docs/simulation-1.md` § 6)**:

| Parameter | Value | Compute cost | Why |
|---|---|---|---|
| Measurement floor `p` (Q7) | **2%** | +2% | *verified*: measurement costs exactly `p`; a trusted cheater gets at most `1/(e·p)` false results accepted per reaction, 18 at 2% |
| Trust threshold `R` | **300** checked nucleons | +0.3% (native) to +5.6% (one-hour tab) | *verified*: over time, an attacker who recruits identities gets false results accepted for at most `1/(1 + R·p)` of its capacity, 14% here |
| Ground truth `r` | **0.5%** | +0.5% | only defense against the collusion of a whole branch (§ 5.6) |
| Arbitration `q` | **3**, at most 7 votes | negligible | *verified*: `q` = 2 bans honest gluons (61 per reaction with 10% accomplices, 17 at `q` = 3) |

- **What deters is `D = R·p`, not `p` alone** (*verified*). The network pays `p` on every nucleon, `R` only once per identity: a low `p` and a high `R` are better (*deduced*: the cost `p + R/L` is minimal at `R = √(D·L)`, a few hundred for `L` from 10⁴ to 10⁵).
- **The coordinator chooses** who measures what among its children, at random (a draw with a secret key, which the gluon cannot predict), without saying so: a gluon never knows whether its nucleon will be measured, nor by whom.
- **Arbiters** of a decoherence: drawn outside the branch and preferably among the oldest (*assumed* useful, not simulated), so that a complicit branch does not win its own arbitrations.
- **Ground truth**: the source has a fraction `r` of the nucleons of the **whole** cascade recomputed, drawn at random down to the leaves thanks to Merkle proofs, by gluons it chooses outside the branch concerned, or by itself. It is the only defense against massive collusion (§ 5.3, § 5.6).
- **Reaction without a trusted gluon** (gap in v0.12, *verified*: a branch whose trusted gluons have all left gets stuck, the newcomers' copies wait forever): a coordinator admits newcomer gluons only within the copy capacity of its trusted ones; if none is left, it makes the copies itself, or asks its parent for them. A reaction always moves forward, more slowly.
- **In code in the star** (cascade 1/3, `crates/nuclear-core/src/scheduler.rs`, figures in `bench/verification/`): all of the above except ground truth and out-of-branch arbiters, which require the cascade (in code since v0.16, § 5.6: audit and ground truth recomputations outside the branch). The measurer and the arbiters are drawn by the source among the connected trusted gluons (*verified*: giving the vote to the first trusted gluon that asks for work lets accomplices take the measurements of their own, 835 false results per reaction against a bound of 204). Measured on the real scheduler and in real processes: at most 9.4 false results per trusted cheater (bound 18.4), overhead +1.96 to +1.98% without cheaters, 0 false results from newcomer cheaters. Without any trusted gluon, the source makes the copies itself (`--channels`).

### 5.2 Reputation

- **Held by the source for its whole cascade** (Decision, v0.13): a coordinator rates its children and reports to the source, in its fusion pion, the checked nucleons of each one; a gluon that changes coordinator within the same cascade keeps its reputation. Otherwise it would pay `R` again at every change, and `R/L` would explode for browsers (gap in v0.12, simulation 1 § 5). Always attached to the `PeerId`. No **global** reputation between sources: it would take a consensus, hence a blockchain, which we refuse.
- A counter reported by a lying coordinator inflates the reputation of its accomplices: it is part of its signed commitment (§ 5.6) and of its audits, just like its fusions.
- Rises slowly (one checked nucleon = +1), falls sharply: proven false result = key banned by the source, and **all the unmeasured results of that key are recomputed**. *Verified* (simulation 1): this rule carries the load; without it, a systematic cheater gets 3 to 3.5 times more false results accepted.
- A first isolated decoherence is not punished if the module is known to be unstable (§ 5.4).
- Sharing reputation between sources: out of v1.

### 5.3 Sybil and collusion

Creating an identity costs nothing. A new key starts at zero and everything it computes is entangled, so 1,000 fresh fake identities gain nothing: *verified* (simulation 1), newcomer cheaters get no false result through, from 5 to 50% of the gluons; they only cost their copies (+3 to +14%). The real risk: an attacker who controls a fraction `f` of the **trusted** gluons and returns identical false results. The measurer is then an accomplice with probability `f`, and detection drops to `p·(1−f)` (*verified*). Defenses:
1. reputation slow to earn (`R` = 300: the attack costs real honest compute beforehand, redone after every catch);
2. ground truth `r` drawn by the source in the whole cascade, with recomputations outside the branch;
3. measurers and arbiters drawn preferably among the oldest;
4. for the reactions that require it: `k = 3`.

### 5.4 Residual non-determinism

With the instrumentation of § 3.1, an honest module gives the same hash everywhere: **verified** by spike 1 on V8, SpiderMonkey and wasmtime, on ARM64 and x86-64, on a chaotic floating-point computation and a battery of NaNs. Still not covered: Safari (JavaScriptCore), RISC-V, and WASM features outside the closed list. A module that decoheres between honest gluons is marked *unstable*: its nucleons switch to `k = 3` by majority, without penalizing reputation.

### 5.5 Private mode

**Who is in: a certificate per machine (in code since v0.20).** The network is an Ed25519 key. It signs, for each machine, a certificate; each machine keeps its own private key, which never travels.

```text
Cert        { network: PeerId, node: PeerId, name: String (≤ 64 bytes), until: u64 (Unix time, s), sig }
Revocations { network: PeerId, seq: u64, revoked: [(PeerId, until)] (≤ 10,000), sig }
```

Signed like the other objects, domains `nuclear/1 cert` and `nuclear/1 revocations` (§ 3.2). A certificate rather than a list of admitted `PeerId`s: a list would have to be distributed and kept up to date on each coordinator.

- **At the connection**, right after the Noise handshake (which has proven the keys) and before any other message: the node that connects shows its certificate, the other one checks it and answers with its own, or refuses. Checked: the network, the key of the peer, the signature, the date, the revocation list. A stranger learns nothing but the refusal. A gluon ignores the photons whose emitter has no valid certificate. In public mode, nothing changes: no message, no thread.
- **Invited by link (v0.21, Decision).** The holders of the link of a `nuclear run` get the same checking settings, without a certificate. Accepted risk: a leaked link lets a stranger return wrong results that will most often go unnoticed. `nuclear source` keeps the public settings.
- **No fallback.** `--cert` requires a lasting key (`--key`); a missing, expired or foreign certificate, or an unreadable revocation file, stops the node at launch: it never falls back to public mode.
- **Validity: 90 days by default** (Decision), chosen at each admission. Renewal: admit the same key again, copy the certificate, restart the node. It relies on the clock of the machine that checks.
- **Revocation** (Decision): the administrator drops the signed list on the source, which reads the file again every 2 s during a reaction (nothing when idle). The list goes down the cascade on the connections already open, and every admission exchanges it; each node keeps the most recent one (`seq`) in a file. The revoked machine is **cut in the middle of the reaction** and treated as banned (§ 5.1): what it returned unverified is computed again; a coordinator loses its open range. An expired certificate only cuts: what the machine returned while it was a member stays.
- **A revoked key never comes back**: the machine takes a new one. An entry leaves the list once the certificate it cancels has expired.
- **Management** (`nuclear network create | admit | revoke | list`, `nuclear id`): in a directory of the administrator's machine, which holds the network key (mode 0600) and a register. That key goes on no compute machine: whoever has it admits whoever they want.

**How much is checked.** The certificate says who computes, not that the result is right. Entanglement now serves against hardware failures, not cheaters: no trial period (`R` = 0, and `R_coord` = 0: a new machine coordinates right away) and `p` = **0.5%** by default (Decision), enough to spot a sick machine over time. *Verified* (simulation 1): against a machine that is wrong once in 1,000 times, `p` changes almost nothing in the false results accepted (9 per 10⁶ at `p` = 0, 7 to 10 from 2 to 10%). The audits of the coordinators (§ 5.6) and the ground truth keep their public values and are adjustable, down to 0 (`--audit-ppm`, `--audit-min`, `--truth-ppm`).

**Measured** (`bench/verification/private.py`, ARM64, same reaction of 2,400 nucleons, three new gluons, same result byte for byte):

| | Public | Private |
|---|---|---|
| Recomputation, star | +38.8% (903 copies, 29 measurements) | **+0.5%** (12 measurements) |
| Recomputation, cascade of one coordinator | +40.6% (38 audits) | **+2.1%** (38 audits, 13 measurements); +0.5% with the audits at 0 |
| Opening a connection (local, one CPU) | 0.35 ms | **0.49 ms**; 3.5 ms with 10,000 revoked |
| Bytes at the admission, each way | 0 | ~260 (certificate 150, list 108 + 40 per revoked machine) |

The public figure is that of newcomers, the worst case: in steady state it is ~3% (§ 4.7). Binary: 5,449,928 bytes on x86-64 in CI, no extra crate; idle budgets unchanged (0 wakeups with no source followed). The audits weigh on small ranges (at least 30 nucleons per delegation) and fade on large ones.

**Limits.**
- A range already fused and accepted is not redone when its coordinator, or one of its gluons, is revoked afterwards: it was audited, unless the audits are at 0.
- A revoked and hostile coordinator, cut from its parent, can keep the gluons it already has busy until they leave it: wasted computation, which never enters the result.
- A network split in two, or a machine that reaches no up-to-date member, does not know of the revocation: the expiry of the certificate is the safety net.
- Native nodes only: a browser has no certificate and is refused. The demonstrator's invitation link (§ 4.8) can be passed on: it is not a basis for lighter checking.
- The machine's name is readable in the photons of a source or a coordinator on the local network.

### 5.6 Checking the coordinators

A lying coordinator can fabricate a false fusion, or cover for the cheating gluons of its branch. Countermeasures:
1. **Commitment**: its fusion pion carries the Merkle root of the signed pions of its range. It is signed: changing a result afterwards means contradicting itself in writing.
2. **Audit by the parent**: the parent draws at random **`max(0.3% of the range, 30)` nucleons** per delegation (Decision, v0.13; the "a few nucleons" of v0.12 was too weak), asks for the leaf pion and its Merkle proof, checks the gluon's signature, and has it recomputed by a gluon **outside the branch**. It also redoes, on a sample, the intermediate fusions (small, hence cheap).
2 bis. **Escalation**: after a false leaf found outside the branch, the audit rate of this coordinator is multiplied by 10, a single step (Decision, v0.13). *Verified* (simulation 1, § 4.2, 2% of captured branches): it is the escalation that cleans up a captured branch (9,114 → 781 false results per 10⁶, +0.2% compute), not the base audit rate.
3. **Who is at fault**: a leaf missing from the root, an invalid gluon signature or a fusion that does not recompute = fraud **by the coordinator**, proven by its signed root: it is banned, its branch audited again, its range delegated again. A leaf that is properly signed but false = fraud **by the gluon**: the gluon is banned; the coordinator loses reputation (it let it through) and goes into escalation (point 2 bis), **without demotion**: *verified*, demoting it at the first false leaf gains nothing measurable and bans more honest ones.
4. **Collusion of a whole branch** (coordinator and gluons in league): only recomputations outside the branch see it, which is why the parent and the source never measure a branch with its own gluons.

**In code (v0.16, `bench/cascade/`)**: all of the above, with these details.
- **A fusion pion is accepted only after its audit** (proofs checked, leaves recomputed outside the branch). False leaf: its gluons are banned, the coordinator goes into escalation and **redoes** its range without them (`Redo` message), then returns a new fusion pion, audited at ×10. Contradicted root: the party at fault designated by the proof (the coordinator or one of its sub-coordinators) is banned, the range taken back.
- **A proof crosses the cascade**: each level adds the signed mandate and the fusion pion of its sub-coordinator, then its path. The ground truth `r` is drawn by the source alone, in the range of its direct coordinators, and its proofs go down to the leaves of all levels; the lower levels audit only their direct children.
- **The authors of the proven leaves are filed in the branch**, even if the coordinator did not declare them: they never recompute their own leaves.
- **Measured** (real processes): a lying coordinator is caught, proven and banned at its first audit; a complicit branch sees its gluons banned without demotion of the coordinator; π exact in both cases.

**What simulation 1 had not seen** (*verified*, Monte Carlo on the real scheduler, 2% of captured branches, 100 branches of 10⁴ per point):
1. A captured branch that cheats openly (`s` = 10% to 100%) no longer gets anything through: **0 false results per 10⁶**, against 1,468 and 781 in the simulation. The simulation accepted leaves as they came and audited afterwards; here nothing is accepted before the audit, and every gluon caught is banned with all its unmeasured results. The branch pays for itself: up to 26% of recomputations on its range and 8 fusion pions, 0.5% of the total at 2% of captured branches.
2. The stealthy branch (`s` = 1%) remains the limit: 166 false results per 10⁶ (193 simulated).
3. An honest branch costs 80 recomputations per 10⁴ (`a + r` = 0.8%), as expected.
4. A false intermediate fusion does not need separate sampling: the committed tree makes it provable by any audit that passes below it.
5. A deep cascade gets stuck if the gluons wait at the top (§ 4.1, released gluons), and a coordinator must hold its connection to the parent after the `End` for the audits from above (fold-back).

Cost: `a_min / (F·m)`, +0.3% at fanout 100, plus the Merkle proofs (log₂ of the size of the range, a few hundred bytes); negligible compared with `p` (*verified*, simulation 1). Limit: a **stealthy** branch (accomplices at 1% cheating) stays below the detection threshold, like a lone cheater in § 5.1 with `a + r` in place of `p`; the bound of § 5.7 covers it.

### 5.7 What public checking guarantees: a bounded error

In public mode, **a result is not exact, it has a bounded error** (v0.13, simulation 1): as long as trusted cheaters exist, a few false results get through. Bounds *verified* to within 5% by the simulation, with the settings of § 5.1:
- **within a reaction**: a trusted cheater gets at most `1/(e·p)` false results accepted (18), whatever its strategy; the false share of the result stays under `f/(e·p·m)` (`f` = share of the trusted gluons that cheat, `m` = nucleons per gluon): 1.8·10⁻³ for `f` = 1% and `m` = 100; a large reaction dilutes the cheaters;
- **over time**: an attacker who holds a share of the network's capacity gets false results accepted for at most `1/(1 + R·p)` of **its** capacity: with 1% of the network, at most 0.14% false.

An application that requires exactness takes `k` = 2 everywhere (+100%) or checks its result itself. Private mode (§ 5.5) does not have this problem: its gluons are admitted.

## 6. Arrival of a gluon

### 6.1 Network stack: minimal (Decision, v0.12)

**Decision**: no libp2p. A minimal stack, the same in native and in the browser:

- **Transport**: WebSocket (`tungstenite` in native, the browser's WebSocket API), one byte stream per connection. Native ↔ native over `ws://` on the local network; everything a browser reaches on the Internet is over `wss://` (public relays and coordinators, which have a domain; TLS by a proxy in front or by `rustls` in the relay build only).
- **Encryption**: Noise `XX_25519_ChaChaPoly_SHA256` via `snow` (the libp2p-noise suite), per connection, and end to end through a relay.
- **Identity**: Ed25519 key (`ed25519-dalek`). Right after the Noise handshake, each peer sends, encrypted, its public key and its signature of `role domain ‖ handshake hash` (*channel binding*): the session is bound to the key, a middleman can neither replay it nor slip into it. The **role** (initiator or responder) is in the signed bytes (v0.13, skeleton): without it, a peer could send the other its own proof back as if it were its own (reflection); a test checks this. It is a homemade assembly of recognized primitives, not homemade crypto; it **must be reviewed before any public version** (Q10). Since v0.14, the handshake, the binding and the frames are a single piece of code **without I/O** (`nuclear_net::binding`), compiled to native and to `wasm32`: the browser gluon reimplements nothing, it only provides the transport and the signature.
- **Frames**: a `/nuclear/1` message = length (`u32`) then borsh, split into Noise messages (65,535 bytes at most), one Noise message per binary WebSocket frame; 8 MB at most per message (a module included), handshake abandoned after 10 s.
- **No async runtime in native**: standard library threads (a gluon has few connections: its coordinator, a relay). The relay, which holds many, is the only candidate for an event loop, to be measured before adding anything.

**Why, measured** (`docs/spike-2.md`, ARM64): libp2p 0.57.1, even reduced to the bare minimum, missed 5 budgets out of 7 of § 1.1; its base alone is ~150 crates and cannot be split, its strict set embeds two TLS libraries, one of them in C (`aws-lc-sys`), and both QUIC and Gossipsub wake the machine about once per second with their default settings.

| Stack | Native crates | Browser crates | `small` binary | Brotli bundle | Idle RSS |
|---|---|---|---|---|---|
| libp2p 0.57.1, strict set | 202 | 168 | 3.9 MB | 335 KB | 5.6 to 8.1 MB |
| **Minimal stack (chosen)** | **46** | **39** | **0.6 MB** | **73 KB** | **2.2 MB** |

Whole native gluon (wasmtime + network): **113 crates** in spike 2 (119 measured on x86-64 on the skeleton, § 1.1), against 259 with libp2p. The 552 / 311 crates of v0.4 cannot be reproduced.

**What we lose, knowingly**: the direct connection between two natives behind NATs (everything goes through a relay, § 6.4); a public network without fixed infrastructure; the proven Noise ↔ identity binding of libp2p. *Deduced*: the forced relay costs little here, a nucleon exchanges a few KB for 0.5 to 5 s of compute (principle 1) and the latency of one more hop does not matter in a system that wins on throughput. If a public network without fixed relays is needed one day, another transport plugs in under `/nuclear/1` without touching the protocol (principle 7).

*History*: libp2p was the choice of v0.4, taken by default for the DHT, NAT hole punching and browser WebRTC, without measuring its weight. Abandoned in v0.12 on the measurements of spike 2.

| | Native gluon (daemon, container) | Browser gluon |
|---|---|---|
| Runtime | wasmtime, one thread per channel | the browser's WASM engine, one Web Worker per channel |
| Transports | WebSocket: listens on `ws://` on the local network, outgoing to relays | outgoing WebSocket only (`wss://` on the Internet) |
| Reachable | directly on the local network; otherwise via a relay | via a relay only |
| Possible roles | gluon, coordinator, source, relay | gluon only in v1 (Q6, Decision) |

**Browser gluon (v0.14, `crates/nuclear-web`).** The gluon's protocol is in Rust, without I/O: it receives events (WebSocket open, frame, signature done, nucleon computed) and returns actions (frame to send, bytes to sign, module to load, nucleon to compute). The JavaScript (`crates/nuclear-web/web`, without dependencies) does only the I/O: the browser's WebSocket in the network worker, the key, and one Web Worker per channel, which runs the module with the same canonical sequence as `nuclear-exec` (fuel included). The loop is that of the native gluon (`Hello`, `Welcome`, `Return` until `End`, `2c` nucleons in progress at most). A WebCrypto signature is asynchronous: a computed pion waits for its signature before leaving, which changes nothing in the protocol.

- **Key (Q5, Decision)**: **non-extractable** WebCrypto Ed25519, created at first launch and kept in IndexedDB (a `CryptoKey` is stored there without its bytes leaving the browser). A script of the same origin can read the object but not export it (*verified*: `extractable = false`, `exportKey` refused in the three engines tested): it cannot **steal** the gluon's reputation to use it elsewhere or later. It can however **make use of it** as long as it runs on the page; no browser key escapes this. Fallback, if WebCrypto does not offer Ed25519: a 32-byte seed in IndexedDB, signed in wasm by `ed25519-dalek` (can be stolen by a script of the same origin, this is the previous level). The gluon's signature is checked by the source with `verify_strict`, as in native.
- **Ed25519 support in WebCrypto**: *verified* in Chromium 156, Firefox 157 and WebKit 27.2 (Playwright build on Linux, not Safari), each end to end. Safari: *documented* since version 17 (MDN), not verified here for lack of a Mac; its signatures are randomized (`det-sigs-with-noise`) instead of deterministic (RFC 8032), with no effect here: they remain valid and entanglement compares verdicts, never signatures. Chrome has offered it since 137, Firefox since 129 (MDN).
- **Same pion as in native** (*verified*, `ci/web.py e2e`): a native source launches π (module of spike 1, 20 nucleons) and **measures every pion** of the browser gluon by recomputing it with wasmtime; 20 measurements, 0 decoherence, same result hash in Chromium and Firefox (in CI, x86-64) and WebKit (locally, ARM64). Three passes per browser: WebCrypto key, same key found again on reload, forced fallback to the seed. A channel that lies by a single unit of fuel makes the test fail (negative control).
- **Memory difference**: wasmtime refuses to grow memory beyond `mem_max`, the browser has no way to forbid it. If it goes over, the channel does not return a pion (the lease expires) rather than a pion that native might not have returned. The refusal of SIMD, done by wasmtime in native, has no equivalent in the browser: only the forge (§ 3.1) guarantees it.
- **Access to the local network**: a page served over `https://` cannot open a `ws://` (mixed content), and Chrome asks for a permission before a public page reaches a private address. The `ws://` of the local network is therefore only for tests; real use goes through the relays over `wss://` (§ 6.4, next step).

**Data topology**: one cascade per reaction (§ 4.1). Beams and pions travel in direct streams between a node and its parent (`/nuclear/1` protocol), never by broadcast. Photons serve only to find the sources and the coordinators.

**Addressing.** A node's address is its `PeerId`: its Ed25519 public key (32 bytes), which does not change when the IP changes and is enough to check its signatures. To reach it: a direct address from its photon (`ws://…`) or `Relay(<PeerId of the relay>)`, which means "open a circuit to me on this relay". Content is addressed by its hash (reaction, module, blob, result) and is requested from the source or the coordinator.

### 6.2 Three ways to pick up a photon

A single format (§ 3.5). The gluon trusts the photon only to know **where to knock**; the proof of identity comes next, with the Noise handshake and the signature that follows it.

| Channel | Reach | Who picks it up |
|---|---|---|
| **UDP multicast**: the source emits a photon every few seconds on an IPv4 and IPv6 multicast group | local network only (routers do not relay it) | native gluons; **not browsers**, which have no access to UDP |
| **Link** `nuclear:<encoded photon>`, as text or QR code | everywhere | all; the normal way in for a browser (the source's page contains the link); format (v0.14): `nuclear:` then the signed photon, borsh in hexadecimal; the native source prints it at launch (`LINK …`), the gluon's page reads it in the fragment of its URL (`#nuclear:…`, never sent to the server); `nuclear join` reads it too (v0.21), and it is the only way into a `nuclear run` |
| **Relay**: public native node that keeps the last photon of each emitter (bounded table) and answers the questions "which reactions?", "who coordinates reaction X?"; it pushes new photons to the gluons that follow a reaction, on the already open connection | Internet | all |

Why a multicast of our own rather than mDNS: mDNS announces only a peer and its addresses; the photon also carries the reactions, the mode, the certificate and a signature. Multicast rather than broadcast: broadcast does not exist in IPv6.

*Deviation of the skeleton (v0.13)*: the standard library is not enough, it cannot open a socket with `SO_REUSEPORT` before the `bind`, needed for several gluons on the same machine to listen on the same port; we take `socket2` (one more crate, on top of `libc`, already present; counted in the 119 of § 1.1). Group `239.255.73.40` (organization scope), port 7340, 1,024 emitters followed at most. IPv4 only for now; IPv6 (`ff02::`) will come with the same format.

### 6.3 Arrival sequence

1. **Identity.** At first start, the gluon generates its Ed25519 pair (its `PeerId`) and keeps it (file in native; in a browser, non-extractable WebCrypto key kept in IndexedDB, seed in IndexedDB as fallback, § 6.1). New key = zero reputation, this is intended.
2. **Pick up.** It listens for photons (multicast, link, relay).
3. **Filter.** Valid signature; `seq` more recent than the last one seen for this key; in private mode, `cert` signed by the network key, the only configuration to give the gluon. The rest is dropped without an answer.
4. **Choose (opt-in).** Its local policy decides which reactions it serves: "this source", "this private network", "any public reaction". By default: nothing, it has to be told. In a browser, consent is the user's click on the link's page.
5. **Find its coordinator.** For a small reaction, it is the source itself (address in the photon). Otherwise, it takes the photons of the reaction's coordinators (relay, multicast) and chooses the least loaded; it checks the delegation chain up to the source's key.
5 bis. **Connect.** Directly if an address in the photon answers (local network, public node); otherwise by a circuit on the relay indicated. Noise handshake, then Ed25519 signature of the handshake hash: it proves that the peer holds the announced key; a photon replayed by a third party leads nowhere.
6. **Hello** on `/nuclear/1`: version, target reaction, `c` channels, CPU cap (the skeleton does not send it yet). The coordinator accepts by sending the module (the gluon checks its hash) or refuses (in private mode, the certificates have been exchanged just before, § 5.5).
7. **Calibration,** then the beam loop (§ 4): the gluon returns its pions and asks for work in the same message; without work, it says so (`wait`) and the coordinator holds its answer until it has some, instead of letting the gluon poll (skeleton, v0.13; same effect as the pushed work of § 6.6).

### 6.4 Relays and bootstrap (irreducible on the Internet)

- **Bootstrap**: a signed list of a few relay addresses (`wss://` on domain names, resolved by the system), embedded in the client. Anyone can run a relay and add it to their own list.
- **Relay**: public native node, over `wss://`. Each node connects to it (Noise with the relay); an unreachable node stays connected to it, with a WebSocket ping every 25 s to keep the NAT open. To reach a `PeerId` present on the relay, one opens a **circuit**: the relay copies opaque frames between the two connections, and the two ends do their own Noise handshake inside. The relay sees nothing and can forge nothing; it can only delay or cut. Limits per circuit (duration, volume) and per `PeerId` and per IP. It also holds the photon table (§ 6.2). A small instance is enough.
- On a local network, neither one nor the other: multicast and direct connections are enough.

**In code since v0.15** (`nuclear relay`, `crates/nuclear-node/src/relay.rs`, feature `relay`: absent from the gluon binary, Decision):
- **Messages** (`nuclear_core::msg::Relay`, borsh, in the Noise session with the relay). The first message sets the role of the connection: `Hello` (control: the relay answers `Welcome` with the IP under which it sees the node; then `Publish`, `Follow`, and the relay pushes `Photon` and `Incoming`), `Circuit { to }` (the relay answers `Open` or `Refusal`) or `Accept { token }` (the target accepts a circuit announced by `Incoming`, 256-bit token).
- **Address** of a node reachable through a relay: `relay+<ws:// or wss:// url>#<PeerId of the relay>`, in its signed photon; the gluon therefore authenticates the relay, then the source end to end. A source behind a NAT is launched with `--relay ws://…` (native gluons) and `--relay-wss wss://…` (browsers); `--no-direct` removes its direct `ws://` address.
- **Circuit**: after `Open`, the relay drops its session with each end and copies the binary frames; the two ends do their Noise XX handshake in the same WebSocket. Review: `docs/binding.md`.
- **Photons**: the relay keeps the last photon of each connected node (signature and emitter checked, removed on disconnection) and pushes it to those who follow it; a `--relay` gluon follows its source this way, without multicast.
- **Limits** (adjustable): 1,024 connections, 32 per IP, 64 circuits to the same `PeerId`, 16 opened by the same `PeerId`, 4 h and 1 GiB per circuit, 16 peers followed per connection. Only the per-IP limit counts against an attacker: `PeerId`s are free.
- **NAT**: the node compares the IP seen by the relay with its local address; only if they differ does it ping every 25 s. The relay itself has no timer.
- **`wss://`**: TLS terminated by Caddy in front of the relay, on the same instance (Decision); no TLS in our binaries. The relay believes `X-Forwarded-For` only from a declared proxy (`--proxy`, loopback by default).
- One thread per connection (two per circuit, 256 KB stack): simple; an event loop will come only if a measurement calls for it.
- *Verified* (bench of December 21, 2026, `bench/relay-aws/`): relay on a t4g.micro (Caddy, `wss://`) in the AWS sandbox; a source and two native gluons behind the NAT of a home router (`nat=true`), then a Chromium gluon and a Firefox gluon over `wss://`, all reaching each other only through the relay: π correct, same module hash, 0 decoherence. The bench is destroyed at the end. Internet bots probed the relay within seconds of its opening.

### 6.5 Cache

- v1: **local** cache at each source (`nucleon_id` → accepted result).
- Later: cache shared between nodes. A cached result is only a signed claim: it is entangled like a fresh pion, otherwise it is a poisoning vector.

### 6.6 Idle network

When there is no work, Nuclear must cost almost nothing.
- **Multicast photons at increasing intervals**: fast at the start of a reaction (a few seconds), then spaced out up to one minute; **no photon** when the source has no open reaction.
- **No polling**: a gluon without work keeps, at most, one inactive connection and waits for the announcement of new work (message pushed on the already open connection, or photon). With no source followed, it closes its connections and listens only to multicast.
- **No heartbeat in the protocol**: no periodic message on an inactive connection, except the 25 s WebSocket ping, and only through a NAT (measured in spike 2: 0.05 wakeup/s, 22 ms of CPU per hour, 0.8 KB/min). The relay pushes photons to those who follow a reaction; nobody polls it for them.
- **Minimal fixed infrastructure**: bootstrap and relay on the smallest ARM instance that holds the load; a single process does both.

## 7. The two modes

| | Public | Private |
|---|---|---|
| Who computes | any volunteer gluon | machines admitted by the network key (§ 5.5) |
| Who emits | any source | sources certified by the network key |
| Data | public or worthless, **visible to the gluon** | sensitive data possible |
| Data protection | none during compute (accepted) | trust in the admitted gluons + end-to-end Noise |
| Checking | entanglement + reputation + local recomputation; result with a **bounded error** (§ 5.7) | no trial period, light measurement (failures), adjustable audits |

Why not better in public: homomorphic encryption is 10³ to 10⁶ times slower, multiparty computation takes one network round trip per operation, and there is no enclave in a browser. zk proofs remain a lead for reducing entanglement, later.

Admission in private mode: certificate signed by the network key, checked by both sides before the Hello (§ 5.5).

## 8. Threats

| Threat | Target | Countermeasure |
|---|---|---|
| Isolated false result | correctness | entanglement, random measurement, banning |
| Collusion / Sybil | correctness | § 5.3: slow reputation (`R` = 300), ground truth `r`, `k = 3`; bounded error (§ 5.7) |
| Accomplices who win the arbitration of a decoherence and get the honest one banned | correctness, reputation | `q` = 3, arbiters outside the branch and among the oldest (§ 5.1) |
| Self-checking via a beam | correctness | never a nucleon and its measurement at the same gluon; channels of one gluon = a single vote |
| Beam hoarding | availability | `2c` cap, reduced beam until the rate is measured, lease |
| Spoofed or replayed photon | identity | signature + `seq`; and above all the Noise handshake requires the emitter's private key |
| UDP amplification | third parties | a gluon never answers a photon over UDP: it opens a WebSocket connection, or does nothing |
| Photon flood | the gluon | cheap Ed25519 verification, cap on the rate and on the sources followed |
| Booby-trapped source on the local network | the gluon | opt-in, nothing by default; module without imports, bounded fuel and memory |
| Presence leak (multicast reveals Nuclear on the local network) | discretion | multicast can be disabled; in private mode, photon reduced to the strict minimum |
| Lying or absent relay (hides photons, cuts circuits) | availability | it can neither read nor forge (end-to-end Noise, signed photons and pions); several independent relays; the link and multicast do not depend on relays |
| Flaw in the Noise ↔ identity binding (homemade assembly) | identity | standard Noise suite via `snow`, Ed25519 signature of the handshake hash, role in the signed bytes (against reflection of the proof), test vectors, external review before any public version (Q10) |
| Signature of one object type presented for another | correctness, identity | a domain specific to each type in the signed bytes (§ 3.2) |
| Sandbox escape | the gluon | we depend on V8 and wasmtime: updates tracked, no homemade runtime |
| Script of the same origin that wants the key of a browser gluon | reputation | non-extractable WebCrypto key (Q5): no copy; still possible: signing as long as it runs on the page; in fallback (seed in IndexedDB), the key can be copied |
| Module that grows its memory beyond `mem_max` in a browser | correctness | the channel does not return a pion (§ 6.1), the lease expires |
| Data leak | confidentiality | public mode = worthless data; private mode = admitted gluons |
| Stolen or hacked machine of a private network | correctness, confidentiality | revocation that goes down the cascade in the middle of a reaction, its unverified results redone, expiry as a safety net (§ 5.5); what it has already seen is seen |
| Theft of the network key | everything in the network | never on a compute machine; if it leaks: new network, every machine admitted again |
| Old revocation list shown again | identity | increasing `seq`, kept on disk; the file must not be deleted |
| Cache poisoning | correctness | local cache in v1; shared cache = entangled pions |
| Pion replay or forgery | correctness | pion signed over `nucleon_id` + `result_hash` |
| Denial of service on a source or a coordinator | availability | limits per `PeerId` and per IP, short lease |
| Lying coordinator (false fusion, covers for its branch) | correctness | Merkle commitment of each fusion, audit outside the branch by the parent before accepting the fusion, proof of fraud, banning, escalation (§ 5.6, in code) |
| Coordinator that keeps its range then disappears | availability | delegation lease, reassignment by the parent, children's pions handed to the replacement |
| Fake coordinator (emits a `Coordinator` photon without a mandate) | correctness, availability | the gluon checks the delegation chain up to the source's key before accepting a beam |
| Coordinator that starves or overloads its children | availability | a gluon changes coordinator freely (pull + photons of the other coordinators) |
| False receipt in a logbook, or logbook injected into the directory (§ 4.8) | correctness | receipts signed by invited participants only, nothing is overwritten, random checks per author, banning that cancels all their receipts, final sum compared with the published value |
| Malicious or failed directory (§ 4.8) | availability | it can neither forge a receipt nor change the computation; it can hide receipts: lost time |
| Leaked invitation link | cost, correctness | named and dated invitation; capped rate on the API and the table |
| IP address visible to the other participants (direct WebRTC) | confidentiality | inherent to peer-to-peer: invitation-only network |
| Abuse of a relay | cost | limits per circuit (duration, volume), per `PeerId` and per IP |
| Gluon lying about its speed or its cores | scheduling | rate measured by the source; too many announced channels = beams that expire |
| Supply chain (119 crates for the native gluon on x86-64, measured in CI) | everything | budgets of § 1.1 in CI, frozen lockfile, `cargo audit` + `cargo deny` in CI, features at the strict minimum (in place since the skeleton) |

## 9. Software architecture

One Rust workspace (`crates/`, `spike/` excluded), one core, two targets. **In code since the LAN skeleton (v0.13)**: `nuclear-core`, `nuclear-exec`, `nuclear-net`, `nuclear-node`, plus `nuclear-web` since v0.14, on one source and a cascade of coordinators (v0.16: checking of § 5.1, delegation, audits and promotion of § 4.1 and 5.6), slices of adaptive size (v0.18, § 4.4), inline results (64 KB at most, fusion included, § 4.6); an end-to-end test launches a source and 2 gluons that find each other by multicast and compute the digits of π with the module of spike 1 (`fixtures/pi-spike1.wasm`). The default settings of the source are those of § 5.1 (`R` = 300, `p` = 2%, `q` = 3). The rest is indicative:
- `nuclear-core`: types (nucleon, beam, delegation, pion, photon), borsh encoding, hash, Merkle, scheduler and cascade, reputation. No I/O, compiled to native and to wasm32.
- `nuclear-net`: Noise (`snow`), binding to the Ed25519 identity and frames, without I/O (`binding`, native and `wasm32`); `tungstenite` WebSocket, relay circuits (client), photon multicast (native only).
- `nuclear-exec`: execution of modules on `c` channels, wasmtime + threads (native). In the browser, execution is in `nuclear-web` (JavaScript `WebAssembly` + Web Workers), same canonical sequence.
- `nuclear-node`: the native daemon (gluon, coordinator, source or relay depending on the config; container possible). The relay role (circuits, photon table, `wss://`) is behind a feature, absent from the ordinary gluon.
- `nuclear-web`: the browser gluon: protocol without I/O in Rust (`wasm32`, `wasm-bindgen`), network in a dedicated worker, compute in the channel workers, WebCrypto key (§ 6.1); `ci/web.py` builds the bundle and tests it end to end.
- `nuclear-tab`: the demonstrator's browser node (§ 4.8), gluon and coordinator, protocol without I/O; `demo/`: π module (BBP, integers only), page, serverless directory, deployment and tests.
- `nuclear-forge`: tool to publish a module (validation, instrumentation, `module_id`).

## 10. Open questions

1. ~~Canonical encoding~~: settled, borsh (§ 3.2).
2. ~~**Instrumentation**~~: settled by spike 1 (§ 3.1): forge on `wasmparser`/`wasm-encoder`, determinism verified. The cost of fuel (+30%) remains to be optimized.
3. **Large inputs and results**: blobs referenced by hash are fetched from the source in v1; sharing between gluons later. *Not needed up to a 64 KB output*: fusion takes two full outputs at the coordinator (§ 4.6, Decision, v0.18), which covers π up to 131,040 hexadecimal digits. Beyond that, or for inputs over 4 KB, blobs remain to be done.
4. **Prefetch depth**: is `2c` enough when latency approaches 200 ms and blocks 0.5 s? To be measured.
5. ~~**Gluon key in a browser**~~: settled, non-extractable WebCrypto Ed25519 key, IndexedDB as fallback (§ 6.1, Decision, v0.14). A script of the same page cannot copy the key, but can sign as long as it runs.
6. ~~**Source in a browser**~~: settled, not in v1: a web page computes, it does not launch a reaction (Decision, v0.14). The demonstrator is no exception: a tab coordinates there, but only the work order signed by the source (§ 4.8, v0.19). Possible later via a relay (outgoing WebSocket).
7. ~~**Floor of `p`**~~: settled, 2% with `R` = 300 (§ 5.1, Decision, v0.13, simulation 1). What deters is `R·p`, not `p` alone.
8. **Energy measurement**: RAPL (Linux) or a wall-plug meter for the criterion of § 4.7? A wall-plug meter is the only one that covers everything (CPU, memory, network). *Verified*: RAPL is readable neither in a container on a Mac nor on a virtualized EC2; it takes bare metal, `powermetrics` on a Mac, or the wall plug.
9. ~~**Cascade**~~: settled, fanout 100, promotion at 10,000 checked nucleons, audit `max(0.3%, 30)` per delegation with ×10 escalation (§ 4.1, § 5.6, Decision, v0.13). In code and measured since v0.16: false fusions (proven by the committed tree), dynamic promotion, captured branch against the real scheduler. Still not measured: capture of a high-level coordinator with its whole sub-cascade, latency and network cost of a deep cascade at large scale.
10. **Review of the Noise ↔ identity binding** (§ 6.1): internal review written and test vectors checked by a second implementation (`docs/binding.md`, v0.15). **External review required before any announced public network** (Decision, v0.15): by whom remains open.
11. **Private mode**: browsers are left out (v0.20): a per-browser certificate would need a key kept by the page and a way to hand it out. The certificate and its checks belong to the external review of Q10.

## 11. Next step

**Done**:
- **Spike 1** (`docs/spike-1.md`): same hash in V8, SpiderMonkey and wasmtime, on ARM64 and x86-64, fuel included; no loss for a Web Worker in the background as long as the tab is not frozen; CPU time as an energy indicator (Decision), energy measurement remains open (Q8).
- **Spike 2** (`docs/spike-2.md`): libp2p abandoned for a minimal stack everywhere, Internet through WebSocket relays of our own (Decision, v0.12, § 6.1).
- **Simulation 1** (`docs/simulation-1.md`): settings of the checking and of the cascade (§ 5.1, § 4.1, § 5.6) and four gaps of v0.12 closed (Decision, v0.13).
- **Native LAN skeleton** (`crates/`, § 9): native source and gluons on a local network, signed pions, measurement by the source; CI for the budgets of § 1.1, `cargo audit`, `cargo deny`, frozen lockfile.
- **Browser gluon** (`crates/nuclear-web`, § 6.1): it joins the skeleton's source over `ws://` through a `nuclear:` link; same pion as in native in Chromium and Firefox (in CI) and WebKit; browser budgets in CI; Q5 and Q6 settled (Decision, v0.14).

- **Relay** (`nuclear relay`, § 6.4): opaque circuits, photon table, limits, `wss://` through Caddy; native gluons behind a NAT and browsers through a relay on AWS; connected-idle budgets in CI; internal review of the binding (Q10, v0.15).
- **Checking in the star** (cascade 1/3, § 5.1, § 5.2, `bench/verification/`): entanglement, measurement at `p` = 2% drawn with a secret key, `R` = 300, arbitration `q` = 3, reputation and bans kept from one reaction to the next, fallback to the source when there is no trusted gluon; cheaters injected in native and in the browser; false results under `1/(e·p)`, overhead +2%.
- **Delegation** (cascade 2/3, § 3.3 bis, § 4.1): signed mandate and chain up to the source, coordinators, fusion pion with Merkle root, delegation lease, orphan children, reputation reported to the source; a killed coordinator does not prevent the exact result.
- **Audits and promotion** (cascade 3/3, § 4.1, § 5.6, `bench/cascade/`): audits with proof and recomputation outside the branch, ×10 escalation, attribution of the fault, ground truth across the cascade, automatic promotion and fold-back; lying coordinator and complicit branch detected and proven in real processes.

- **Binary diet** (v0.17, § 1.1): 5.38 MB on x86-64, 10.3% of margin under the 6 MB.
- **Large fusion and adaptive slices** (v0.18, § 4.4, § 4.6, `bench/pi/`): fusion of two 64 KB outputs at the coordinator, nucleon size set by the measured rate; π to 100,000 digits end to end, cascade included, exact.

- **π demonstrator** (v0.19, § 4.8, `demo/`): tabs in a cascade linked by WebRTC, signed work order and logbook, serverless directory; online, private and by invitation, at the 10¹⁰ tier (~2.5 h of one core, *deduced* from the measured cost per term).

**Next**: the 1.25·10¹² tier (value published by Bellard), native gluons in this network (WebRTC in native to be costed first against the binary budget, § 1.1), and the external review of the binding before any public announcement (Q10).
