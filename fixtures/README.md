# Fixtures

## `pi-spike1.wasm`

The floating-point module of spike 1 (π in hexadecimal by BBP, chaotic soup and NaN soup), already passed through the spike's forge: fuel injected (global `fuel`), NaNs canonicalized in the *sink* variant. Serves as the test module of the native skeleton as long as `nuclear-forge` does not exist.

- `module_id` (BLAKE3): `fcaafc3b1d13d4d18c233576746f0c248e7477254f9e6ac52995f07c0523b8d9`
- 46,785 bytes, initial memory 20 pages (a nucleon therefore asks for `mem_max` ≥ 20).
- Input buffer of 128 KB: `fuse` takes two full outputs of 64 KB (design § 4.6), that is
  up to 131,040 digits in a result.
- Digests (last 16 bytes) as a xor of per-position contributions: `run(a, c)` equals
  `fuse(run(a, b), run(b, c))` for every even `b`, which adaptive slices require
  (§ 4.4). Even ranges only: two digits per byte.
- The same bytes everywhere: that is what guarantees the same pion on all engines (design § 3.1).

Rebuilding (throwaway code of `spike/`, ARM64, rustc 1.100.1):

```sh
cd spike
RUSTFLAGS="--remap-path-prefix=$PWD/..=/n --remap-path-prefix=$CARGO_HOME=/cargo" \
  cargo build --locked --release -p spike-module --target wasm32-unknown-unknown
cargo run --locked --release -p spike-forge -- \
  target/wasm32-unknown-unknown/release/spike_module.wasm ../fixtures/pi-spike1.wasm --nan-sink
```
