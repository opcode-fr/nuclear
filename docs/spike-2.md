# Spike 2: runtime weight, libp2p against a minimal stack

> Throwaway, outside the product code. Code in `spike/net/` (separate workspace, its own lockfile), raw figures in `spike/net/results/`. Measurements of Dec. 20, 2026.

Question: does libp2p, adopted in v0.4 for the DHT, NAT hole punching and browser WebRTC, fit in a runtime that must stay **light** and keep a **minimal attack surface** (a project requirement)? We compare it to the smallest stack that does the same basic work: connect, authenticate, encrypt.

## Bench

- **Machine**: ARM64, Linux container on an Apple Silicon Mac (10 cores). rustc 1.100.1. A single connected peer, over loopback.
- **libp2p 0.57.1, strict set** (`lp2p`): `tokio`, TCP, QUIC, Noise, yamux, Ed25519, Kademlia as client, relay (client), DCUtR, identify (required by DCUtR). **Full set** (`lp2p -F full`): + WebSocket, DNS, Gossipsub, ping, i.e. roughly the set of design v0.10 § 6.1.
- **Browser libp2p** (`lp2p-web`): WebRTC and WebSocket (`websys`), Noise, yamux, Kademlia client, relay client.
- **Minimal stack** (`mini`, `mini-web`): `snow` (Noise), `ed25519-dalek`, `blake3`, and WebSocket (`tungstenite` natively, the browser's WebSocket via `web-sys`). Std threads, no async runtime. Handshake `Noise_XX_25519_ChaChaPoly_SHA256` (the libp2p-noise suite), then each peer sends its Ed25519 key and its signature of the handshake hash; peer identifier = `blake3(key)`. It does **only** that: no discovery, no NAT hole punching, no relay.
- **Profiles**: `release` (that of `cargo build --release`, `panic = abort`) and `small` (`opt-level = "z"`, LTO, one codegen unit, strip). Browser: `wasm-bindgen 0.2.108 --target web`, then `wasm-opt -Oz` (binaryen 134), gzip -9 and brotli 11 compression.
- **Crates**: `cargo tree -e normal --target <target>`, distinct (name, version) pairs, the bench package excluded.
- **Idle**: one peer listens, the other connects, 15 s of setup, then 180 s without any application traffic. RSS at the end of the window; CPU from `schedstat` of all threads; wakeups = context switches per second; network = `lo` counters (no other loopback traffic in the container, baseline verified at 0).

## 1. Static weight

| | libp2p strict | libp2p full | **minimal** |
|---|---|---|---|
| Crates, native | 202 | 247 | **46** |
| Stripped binary, `release` | 7.7 MB | 10.4 MB | **0.86 MB** |
| Stripped binary, `small` | 3.9 MB | 5.0 MB | **0.59 MB** |
| Clean `release` build (10 cores) | 102 s | 136 s | **10 s** |

| Browser | libp2p | **minimal** |
|---|---|---|
| Crates, wasm32 | 168 | **39** |
| `.wasm` after `wasm-opt -Oz` (`small`) | 999 KB | **152 KB** |
| same, gzip / brotli | 412 / **335 KB** | 83 / **73 KB** |
| JS glue (brotli) | 5.4 KB | 3.6 KB |
| Clean `release` build | 42 s | **9 s** |

- **Verified**: libp2p weighs 4 to 6 times the minimal stack in crates, 6 to 9 times in binary, 4.6 times in bundle. Two successive builds, started from scratch, give the same sizes to the byte.
- **Verified**: the native strict set ships **two** TLS crypto libraries, `ring` and `aws-lc-rs` (with `aws-lc-sys`, compiled C), plus `rustls` and `quinn`, solely for QUIC.
- **Floor of libp2p** (`cargo tree`, native target): the base alone (swarm, TCP, Noise, yamux, identity) makes **146 crates**; Kademlia adds 8, relay + DCUtR + identify 7, QUIC about forty. Only QUIC can be removed: **taking pieces of libp2p does not go below ~150 crates**, and copying them into the repo would make a fork of network and crypto code to maintain on our own.
- **Correction to design v0.10 § 6.1**: the announced **552 / 311** crates cannot be reproduced (method not kept). With `features = ["full"]`, libp2p 0.57.1 alone counts 318 crates for the native target, 414 across all platforms. The gap with the home-made stack remains a factor of 4 to 5.

**The whole native gluon** (compute + network). The spike 1 runner (wasmtime 51.0.2, `cranelift` + `runtime`, nothing else) makes **78 crates** and **3.9 MB** stripped in `small` (7.7 MB in `release`):

| Native gluon | Crates (union) | `small` binary |
|---|---|---|
| wasmtime + libp2p strict | **259** | ~7.8 MB (*deduced*: sum) |
| wasmtime + minimal | **113** | ~4.5 MB (*deduced*: sum) |

The crates are **verified** (union of the trees); the binary is a sum, hence a *deduced* upper bound (LTO and shared code will reduce it a little).

## 2. Idle, one connected peer

`small` binaries, values of the listening peer (`results/idle.json`; a first run, lost when the container restarted, gave the same orders of magnitude to within ±15%):

| Scenario | RSS | Wakeups/s | CPU/h | Network (both directions) |
|---|---|---|---|---|
| minimal, no keepalive | **2.2 MB** | **0** | **0** | **0** |
| minimal, WebSocket ping every 25 s | 2.2 MB | 0.05 | 22 ms | 0.8 KB/min |
| libp2p strict, TCP | 5.6 MB | 0 | 0 | 0 |
| libp2p strict, QUIC (default settings) | 6.1 MB (8.1 MB on the caller side) | **0.99** | **444 ms** | 2.0 KB/min |
| libp2p strict, QUIC, keepalive 25 s | 6.1 MB | 0.18 | 79 ms | 0.4 KB/min |
| libp2p full, TCP (Gossipsub + ping) | 6.8 MB | **0.59** | 216 ms | 3.8 KB/min |

- **Verified**: the minimal stack does nothing when there is nothing to do (no wakeup in 180 s). A 25 s keepalive for NATs costs one wakeup every 20 s.
- **Verified**: libp2p over TCP is just as frugal, at 2.6 times the RAM. It is **QUIC and Gossipsub** that wake the machine: QUIC sends a keepalive every 5 s by default (`libp2p-quic 0.14`, `keep_alive_interval`), Gossipsub beats every second (`libp2p-gossipsub 0.50`, `heartbeat_interval`, which clears the "to be verified" of § 6.6 of v0.10). Adjustable, but one has to know it and maintain it across all versions.
- **Assumed**: on a real network, a wakeup of the Wi-Fi card costs more than the CPU measured here; the relative order of magnitude remains.

## 3. Browser: both bundles connect

Headless Chromium (Playwright, build 1248), page served locally, the native peer listens on the same machine (`measure_web.py`):

| Bundle | Connected, peer identity verified | wasm linear memory | JS heap, after 60 s |
|---|---|---|---|
| minimal (`mini-web` → `mini`, WebSocket + Noise XX + Ed25519 proof) | yes | **1.1 MB** | 1.4 MB |
| libp2p (`lp2p-web` → `lp2p -F full`, `/ws`, Noise, yamux) | yes | 2.4 MB | 1.6 MB |

- **Verified**: the two bundles measured in § 1 really run and stay connected for 60 s without error. The browser's minimal stack does verify the native peer's signature over the Noise handshake hash (the reverse direction is verified between two natives, § 2).
- No CPU or network measurement of the idle browser: Playwright distorts background throttling (spike 1), and that is not the subject here.

## 4. What libp2p brings and the minimal stack does not have

| Function | libp2p | Without libp2p |
|---|---|---|
| Browser → native gluon without domain or certificate | WebRTC-direct, WebTransport (self-signed certificate designated by its hash) | impossible: a browser opens only `wss://` to a valid certificate. It takes a public relay or coordinator with a domain (TLS possible in front, through a proxy, outside the binary) |
| Two natives behind NATs | hole punching (DCUtR), relay as fallback | everything goes through a relay of ours, encrypted end to end by Noise |
| Discovery on the Internet | Kademlia DHT | link, local multicast, relay; the source knows its coordinators since it delegates (§ 4.1) |
| Photon broadcast | Gossipsub | rebroadcast by the relay on its open connections |
| Noise ↔ identity binding | specified and proven (libp2p-noise) | to be written ourselves (~30 lines on `snow` + `ed25519-dalek`): no home-made crypto, but a home-made protocol, to be reviewed |

**Deduced**: the forced relay costs little in our case. A nucleon exchanges a few KB for 0.5 to 5 s of compute (principle 1): the volume that transits through a relay is low, and the added latency (one hop) does not matter in a system that gains in throughput. NAT hole punching mostly gains latency and bandwidth, two things Nuclear needs little of.

## 5. Verdict against the proposed budgets (design § 1.1)

| Proposed budget | libp2p strict | minimal |
|---|---|---|
| Native gluon crates ≤ 130 | **259: no** | 113: yes |
| Browser gluon crates ≤ 60 (network) | **168: no** | 39: yes |
| Native gluon binary ≤ 6 MB (`small`) | **~7.8 MB: no** | ~4.5 MB: yes |
| Browser gluon network bundle ≤ 150 KB brotli | **335 KB: no** | 73 KB: yes |
| Idle RSS, network alone ≤ 4 MB | **5.6 to 8.1 MB: no** | 2.2 MB: yes |
| Connected idle ≤ 0.1 wakeup/s and ≤ 100 ms CPU/h | TCP yes; **QUIC and Gossipsub by default: no** | yes |
| Idle network ≤ 1 KB/min per connection | TCP yes; **QUIC default, Gossipsub: no** | yes (0.8 KB/min with keepalive) |

## 6. Recommendation

Three options:

- **A. libp2p everywhere** (design v0.10): misses 5 budgets out of 7, two TLS crypto libraries including one in C, and a floor of ~150 crates that cannot be reduced.
- **B. Minimal stack by default, libp2p behind an `internet` feature** (relays, bootstraps, gluons that want the public network): the default build meets the budgets, but there are two stacks to maintain, and the full tree still has to be audited as soon as an Internet version is published.
- **C. Minimal stack everywhere**, Internet through WebSocket relays of ours (TLS only on the public relays and coordinators); discovery by link, multicast and relay; no more DHT or NAT hole punching.

**Recommendation: C.** It is the only one that meets all the budgets and really reduces the attack surface (113 crates for the whole native gluon, half of them being wasmtime). Its costs are known and bounded: traffic between natives behind NATs goes through a relay (little volume, latency unimportant here), the public network depends on fixed relays (a small ARM instance, already planned in § 6.4), and the Noise ↔ identity binding must be reviewed before any public version. If the future calls for a public network without fixed infrastructure, option B remains open, provided that `/nuclear/1` does not depend on the transport.

**Decision: C, minimal stack everywhere (Dec. 20, 2026)**; budgets of design § 1.1 approved as they are, checked in CI from the first code. As a result, design § 6 (stack, photon channels, arrival sequence, relays, idle network), § 8 (threats) and § 9 (`nuclear-net`) are rewritten (design v0.12).

## Limits

- A single machine (ARM64); a single connected peer; loopback, so no real NAT or Wi-Fi.
- The bench's minimal stack has no stream multiplexing, no reconnection and no relay: the production code will add a few hundred lines, without any extra dependency (*deduced*).
- The RSS of the complete gluon (wasmtime loaded, no module) is not measured: the corresponding budget is to be verified on the skeleton.
- The native side of the minimal stack has no TLS: a public relay in `wss://` gets it from a proxy in front, or adds `rustls` (then to be counted in the crate budget of the relay only).
