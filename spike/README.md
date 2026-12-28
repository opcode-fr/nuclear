# spike/: throwaway, outside the product code

Report and figures: `docs/spike-1.md`.

- `module/`: compute module (π BBP in f64 + chaos and NaN probes), `wasm32-unknown-unknown`.
- `forge/`: validation + fuel + NaN (`--no-fuel`, `--no-nan`, `--nan-sink`).
- `runner/`: native, wasmtime, and computation of the pion hash.
- `wi/`: trial of `wasm-instrument` (fails, see the report).
- `web/`: page + worker; `determinism.py`, `bg-cdp.sh`/`bg-cdp.mjs`/`bg-analyze.py`, `energy.py` (RAPL, bare metal Linux).
- `aws/`: throwaway EC2 measurement box (sandbox, `nuclear-spike`, self-terminating), driven over SSM.
- `net/` (spike 2, `docs/spike-2.md`): separate workspace. `lp2p` / `lp2p-web` (libp2p 0.57.1, native and browser), `mini` / `mini-web` (snow + ed25519-dalek + blake3 + WebSocket), `measure_static.py` (crates, binaries, bundles), `measure_idle.py` (connected idle), `measure_web.py` (connection from Chromium). Raw results in `net/results/`.
- `sim/` (simulation 1, `docs/simulation-1.md`): separate workspace, no dependencies. Reaction simulator (honest gluons, failing gluons, cheaters, accomplices, cascade), `sweep all` → `sim/results/*.csv`, `tables.py` → `sim/results/tables.md`.
- `gpu/` (GPU trial, `docs/gpu.md` § 6, `docs/spike-3.md`): separate workspace. The same WGSL shaders run natively (`wgpu`, `make native`) and in a page (`make web`), next to the same work on the CPU (`cpu/`, WASM). `make page` rebuilds `web/data.js` and `web/cpu.wasm`; `aws/deploy.py` puts the page online behind a private link; `test_web.py` checks it on software Vulkan, wrong shader included.

```sh
cargo build --release -p spike-module --target wasm32-unknown-unknown
cargo build --release -p spike-forge -p spike-runner
spike-forge spike_module.wasm sink.wasm --nan-sink
```
