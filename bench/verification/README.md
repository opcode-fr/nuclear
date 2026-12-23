# Checking in the star (design § 5.1, § 5.2): tests and benches

Step 1 of the cascade: the source still coordinates alone, but checks as the design
provides, natively and in the browser. Code: `crates/nuclear-core/src/scheduler.rs` (scheduler),
`crates/nuclear-node/src/source.rs` (source). Raw figures in `results/`.

## What is in code

- **Entanglement**: the pion of a new gluon (fewer than `R` = 300 verified nucleons) is
  always recomputed by a trusted one (one copy).
- **Measurement**: the pion of a trusted gluon is recomputed by another trusted one with probability
  `p` = 2%, a BLAKE3 draw with a secret key of the source.
- **The voter is drawn by the source** (secret-key draw among the connected trusted gluons that
  have not voted yet), not "the first one that asks for work". *Verified*: with the
  first comer, accomplices that ask right after one of their own take its measurements
  and confirm them (835 wrong per reaction against a bound of 204); with the draw, 3.
- **Arbitration**: a decoherence calls other trusted gluons until `q` = 3 concordant
  verdicts, 7 votes at most; the losers are banned; without a majority, the nucleon starts
  afresh without banning anyone.
- **Reputation and banning** (§ 5.2): +1 per verified nucleon for its author; a banned gluon
  loses its computations in progress, its pions accepted without a check (recomputed) and the checks
  where it votes; `--reputation <file>` keeps reputation and banned gluons from one reaction to the next
  (borsh, atomic write). A banned gluon is refused from its `Hello`.
- **No trusted gluon left**: a vote that no connected trusted gluon can give, or that none has
  taken after one lease, is computed by the source (`--channels`, 1 by default); its
  verdict settles alone. Newcomers receive fresh computation only within the limit of the
  copy capacity: 2 × (channels of the connected trusted gluons + channels of the source).
- Default settings of `nuclear source`: those of the design (`--threshold 300 --p-ppm 20000`).
- The gluon never knows whether a nucleon is fresh, a copy, a measurement or an arbitration.
  Protocol unchanged: no new message, the browser gluon has not changed.

## Results (Dec 21, 2026, ARM64, development container)

| Criterion | Measured | Expected | Status |
|---|---|---|---|
| Accepted wrong results per trusted cheater, real scheduler (Monte Carlo, 800 cheaters per point) | at most **9.4** (s = 30%) | ≤ `1/(e·p)` = 18.4 | *verified* |
| Same, real processes (5 gluons, 3,500 nucleons, 8 rounds, s = 1/(p·m)) | **6.1** per cheater, 7 banned out of 8 | ≤ 18.4 | *verified* |
| Overhead without cheater, Monte Carlo (20 × 10,000 nucleons) | **+1.98%** | +`p` = 2% | *verified* |
| Overhead without cheater, real processes (8 × 3,500 nucleons) | **+1.96%** | +2% | *verified* |
| New cheaters (30% of the gluons, falsify everything) | 0 wrong, all banned, 0 honest banned | 0 wrong | *verified* |
| Trusted accomplices (10%, same wrong result), s = 10% / 100% | 70 / 3 wrong per reaction | ≤ 100 / 204 | *verified* |
| No trusted gluon (first reaction) | the source copies everything, the reaction finishes | advances | *verified* |
| Cheating browser (Chromium, Firefox) | banned, π exact | banned | *verified* (`ci/web.py e2e`) |

- *Verified*: a lone cheater gets **fewer** wrong results through than in simulation 1 (9.4 against
  16.5 at worst). It cannot tell a check from a fresh computation: it also falsifies
  its measurements of the others, which gets it caught faster.
- *Verified*: under attack, the overhead rises (+3 to +5% in Monte Carlo, up to +11% with
  real processes when the cheater is caught late): it is the recomputation of everything it returned
  without a check, the load-bearing rule of § 5.2.
- *Verified*: with 10% of trusted accomplices, 8 honest gluons lose an arbitration out of 3,600
  (0.2%), in line with simulation 1 with `q` = 3.
- *Deduced*: the bootstrap is expensive in an isolated reaction (first reaction: the source
  does 96% of the copies, +98% of computation); hence `--reputation`, which makes it paid
  only once per gluon.
- Limit of the skeleton, outside this step: the final fusion goes through an inline input
  (≤ 4,096 bytes): a reaction of the π module beyond about 4,000 digits does not
  fuse ("input out of bounds"). The bench stays below 3,500.

## Budgets of § 1.1

- Binary of the native gluon (small profile, stripped): x86-64 **5,706,888 → 5,743,752 bytes**
  (+36 KB, 95.7% of 6 MB; the source role is in the same binary); ARM64 unchanged
  (4,264,896). Crates: 117 native, 47 browser, none new. The cheater (`--cheat`)
  is behind the `cheater` feature, absent from the shipped binary.

## To reproduce

```sh
cargo test -p nuclear-core --test cheaters -- --nocapture             # Monte Carlo (debug, ~10 s)
NUCLEAR_DRAWS=10 cargo test --release -p nuclear-core --test cheaters -- --nocapture
cargo test -p nuclear-node --features cheater --test verification     # real processes, cheaters
cargo build --release -p nuclear-node --features cheater && python3 bench/verification/bench.py
python3 ci/web.py e2e chromium firefox                                # browser, cheater included
```
