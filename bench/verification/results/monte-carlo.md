# Monte Carlo of the real scheduler (Dec 21, 2026)

`NUCLEAR_DRAWS=10 cargo test --release -p nuclear-core --test cheaters -- --nocapture --test-threads 5`
(5 s on 10 ARM64 cores). Design settings: `R` = 300, `p` = 2%, `q` = 3, 7 votes.

## Lone trusted cheaters: 100 gluons including 10 cheaters, `m` = 100, 80 reactions per point (800 cheaters)

| s | wrong per cheater | bound min(m·s, 1/(e·p)) | cheaters banned | honest banned | overhead |
|---|---|---|---|---|---|
| 0.01 | 0.95 | 1.00 | 4% | 0 | +2.24% |
| 0.1 | 7.02 | 10.00 | 31% | 0 | +3.41% |
| 0.3 | 9.40 | 18.39 | 71% | 0 | +5.21% |
| 0.5 | 6.90 | 18.39 | 87% | 0 | +5.32% |
| 1 | 1.82 | 18.39 | 98% | 0 | +4.39% |

## Trusted accomplices: 100 gluons including 10 accomplices (same wrong result), 40 reactions per point

| s | wrong per reaction (10 accomplices) | bound f·G·min(m·s, 1/(e·p·(1−f))) | accomplices banned (out of 400) | honest banned (out of 3,600) |
|---|---|---|---|---|
| 0.1 | 70.2 | 100.0 | 121 | 1 |
| 1 | 3.1 | 204.4 | 399 | 8 |

## Without cheater, 50 trusted gluons, 10,000 nucleons, 20 reactions

overhead: +1.98% (p = 2%)
