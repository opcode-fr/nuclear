# Cascade: audits, escalation, ground truth, promotion (design § 4.1, § 5.6)

Step 3 of the cascade. Code: `crates/nuclear-core/src/merkle.rs` (committed fusion tree,
proofs), `crates/nuclear-core/src/scheduler.rs` (audits, escalation, ground truth, faults),
`crates/nuclear-node/src/node.rs` and `coordinator.rs` (audits over the network, promotion,
fold-back). Raw figures in `results/`.

## What is in code

- **Committed fusion tree**: each node of the tree commits its range and the hash of its
  partial result, `H(0x01 ‖ left ‖ right ‖ a ‖ b ‖ H(partial))`, leaf
  `H(0x00 ‖ signed pion)`, split of RFC 6962. The root signed in the fusion pion
  therefore commits the pions of the leaves **and** every intermediate fusion.
- **Audit**: the parent draws `max(0.3%, 30)` nucleons of the range (secret-key draw on
  the received root), asks for the proofs, redoes the fusions of the path up to the signed root
  and has each leaf recomputed by gluons **outside the branch** (or by itself).
  A proof goes through the sub-coordinators: each adds its level (signed mandate, fusion
  pion, path). The fusion pion is accepted only after the audit.
- **Escalation ×10** after a wrong leaf, a single step.
- **Who is at fault**: a contradicted root (missing leaf, signature, range, wrong fusion,
  mandate of another) names its author, coordinator or sub-coordinator, proven by its
  signature: banned, range taken back. A leaf well signed but wrong: its gluon is banned,
  the coordinator goes into escalation and **redoes** its range without it (`Redo`), without
  removal, then returns a new fusion pion, audited again.
- **Ground truth** `r` = 0.5%: drawn by the source alone, in the range of each of its
  direct coordinators, with the same path as the audit: the proofs go down to the
  leaves of all levels.
- **Promotion**: a node that refused gluons for lack of room promotes a candidate gluon
  (`--coordinate`: native, reachable directly), with at least `R_coord` verified nucleons,
  if at least two fanouts remain to delegate. The promoted gluon returns its pions, then comes back
  to ask for a delegation with `Mandate`.
- **Fold-back**: a coordinator keeps its tree and the connection to its parent after the `End`,
  to answer the audits that come down from above; the source, at the end of the reaction, closes
  everything, and each level closes the next. A promoted gluon becomes a gluon again.
- **Released gluons**: a node whose whole remainder is delegated releases its inactive
  gluons (`End`), which go and serve the branches below.

## Results (Dec 21, 2026, ARM64, development container)

### Captured branch against the real scheduler (`tests/audits.rs`, Monte Carlo)

Delegations of 10⁴ nucleons, 100 accomplice gluons that each falsify their nucleons with
probability `s` (the same wrong result), accomplice coordinator that checks nothing; design settings.
Accepted wrong results scaled to 10⁶ nucleons with 2% of captured branches, like simulation 1
(§ 4.2, audit 30, ×10). 100 branches per point (`NUCLEAR_DRAWS=25`, `--release`).

| `s` | wrong per 10⁶ | simulation 1 | recomputations outside the branch per delegation | fusion pions per delegation |
|---|---|---|---|---|
| 0% | 0 | — | 80 (0.8%) | 1.0 |
| 1% | 166 | 193 | 2,593 | 8.2 |
| 10% | **0** | 1,468 | 2,075 | 6.7 |
| 100% | **0** | 781 | 788 | 3.0 |

- *Verified*: an honest branch costs `a + r` = 30 + 50 recomputations per 10⁴, 0.8%.
- *Verified*: a stealthy branch (`s` = 1%) lets as many through as in the simulation
  (166 against 193): the limit of § 5.6 remains.
- *Verified*: a branch that cheats openly no longer gets anything through, against 781 to 1,468
  in the simulation. The simulation accepted each leaf as it came and audited
  afterwards; here the fusion pion is accepted only after its audit, and each gluon caught is
  banned with all its unmeasured results: as long as the audit finds a wrong leaf, the
  range is redone. Price: the captured branch pays for itself (up to 26% of
  recomputations on its range, 0.5% of the total at 2% of captured branches).

### Real processes (`crates/nuclear-node/tests/audits.rs`, local multicast)

| Bench | Result |
|---|---|
| Lying coordinator (falsifies its fusion) | audit, `WRONG-PROOF` then `FRAUD` naming the coordinator, banned, range taken back, π exact, no wrong fusion accepted |
| Accomplice branch (coordinator without checking, 3 gluons that falsify everything, 1 honest) | `WRONG-LEAF … escalation=true`, the 3 accomplices banned, coordinator not removed, range redone, a single fusion accepted, π exact |
| Promotion (source with a fanout of 2, 12 candidate gluons) | promotions over 3 to 4 levels, audits down to the leaves of the last level, fold-back of all the promoted, π exact |
| Cascade with 3 coordinators, one of them killed (`tests/cascade.rs`) | unchanged, with audit: range taken back, fusions audited then accepted, same result as the star |

To reproduce: `cargo test -p nuclear-core --release --test audits -- --nocapture` (table),
`cargo test -p nuclear-node --features cheater --test audits`.
