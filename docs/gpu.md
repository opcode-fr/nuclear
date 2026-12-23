# Generic GPU in Nuclear, with a replaceable checking rule

> Design note, no code. Replaces an earlier note that started from a layer reserved for LLMs: the goal is to distribute CPU or GPU compute **without Nuclear knowing what it computes**. Nothing has been carried over into `design.md` yet.
> *Verified* = read in the cited source or in this repo. *Deduced* = computed or reasoned from there. *Assumed* = to be verified.

## 1. The essentials

- **Principle (Decision)**: Nuclear receives a module and data, computes on CPU or GPU, returns a result. Training an LLM is one application among others, like π.
- **Checking (Decision)**: Nuclear's exact comparison remains the default rule. A module can provide its own when its computation needs a tolerance.
- **Recommendation**: go for the trial of § 6, no-go for writing product code before its result.

## 2. The checking rule

Today a module exports `run` and `fuse`. It could export a third, optional function:

```text
agree(input: bytes, a: u64, b: u64, left: bytes, right: bytes) -> bool
```

| | Without `agree` (default) | With `agree` |
|---|---|---|
| Two results agree if | their hashes are equal | `agree` answers yes |
| Who chooses it | nobody, it is Nuclear | the author of the module |
| Use | WASM on CPU, GPU in integers | GPU in floating point |

All the rest of the checking keeps its role: random draw, reputation, arbitration, audits. `agree` replaces only the comparison of outputs.

A WASM module on CPU **does not need it**: it already returns the same result everywhere (spike 1). This rule is only of interest with the GPU.

### Safeguards

1. **Tied to the computation**: `agree` is part of the module, hence of its `module_id`. A gluon cannot change it.
2. **Exact itself**: it runs in WASM on CPU, without imports, with bounded fuel and memory. Everyone gets the same verdict. A failure or exhausted fuel counts as "no".
3. **Symmetric**: the order of the two results must not matter. It is an obligation of the author, which Nuclear can test at random.
4. **Contained damage**: reputation is held per source. A rule that is too lax only distorts the results of the source that chose it.

### What tolerance changes in the foundation

- **"Close enough" does not propagate**: A can agree with B, and B with C, without A agreeing with C. Results can therefore no longer be grouped by hash. Proposed rule: a result is accepted if enough others agree **directly with it**.
- **The whole results are needed**, not only their hash, until the end of the checks and audits.
- **Fuel is no longer compared**: it has no equivalent on GPU.
- **A cheater can hide within the margin**, and these small deviations can add up over the fusions. It is up to the author of the module to choose a margin that their computation can bear.
- **The total can vary from one execution to the next.** The fusions, however, remain exact: `fuse` runs in WASM on results frozen by the Merkle tree.

### Later, maybe

Some computations can be checked without being redone. For a matrix product, Freivalds' algorithm is enough: a few multiplications by a vector drawn at random. The energy saving would be real, but it takes a draw that the gluon cannot predict. To be added only if an application asks for it.

## 3. The GPU module

Lead: **WebGPU**, with programs in WGSL. A single program targets NVIDIA, AMD, Intel, Mac and browsers. In native, the `wgpu` library (Rust); in the browser, the API provided.

- **Integers**: the [WGSL][wgsl] specification fixes the result, overflow included. Exact equality should therefore hold (*deduced*, to be proven by the trial).
- **Floating point**: the same specification allows operations to be reordered and merged. Differences between cards are normal: this is the use case of `agree`.
- **Browsers**: enabled by default in Chrome, Safari 26 and Firefox on some of the systems; Linux is the weak point.
- **Alternatives rejected**: CUDA (NVIDIA only); one executor per brand (as many attack surfaces as brands).

Price to pay: WebGPU does not use all the features of the cards, so it will probably be slower than CUDA on an LLM (*assumed*).

## 4. What is missing

| Topic | Today | To do |
|---|---|---|
| GPU executor | none | optional, separate program |
| Data size | 4 KB in, 64 KB out | blobs by hash (Q3); WebGPU guarantees 128 MB per compute buffer, more depending on the card |
| Compute limit | fuel, exact | maximum time and small slices: there is no clean way to stop a GPU computation to the exact unit |
| Choice of gluons | measured rate | also announce the GPU memory and the limits of the card |

**Budgets**: the gluon is at 118 crates out of 130 and 5.40 MB out of 6. The GPU cannot fit in: it will be a separate program, and the base gluon does not change.

**Security**: this is the largest increase in attack surface of the project. Unknown code reaches the graphics driver. Countermeasures: program validated before execution, isolated process without access to files or to the network, short slices, GPU enabled only by an explicit choice of the participant.

**Energy**: nothing when idle, the GPU is opened only when a nucleon requires it. The value of a GPU nucleon is judged with transfers included.

## 5. What about training LLMs?

Nuclear can ignore what it computes, but **whoever sends the work must know how to cut it** into independent pieces. This difficulty moves to the application, it does not disappear.

| Partitioning | Fits on a small machine? | Suited to Nuclear? |
|---|---|---|
| Slices of layers ([Pluralis][agora]) | 24 GB of VRAM and 200 Mbit/s required | no: the machines wait for each other |
| Small experts trained separately ([SPES][spes]) | shown on 48 GB cards, not below | yes, if the expert is small enough |
| Scored variants, or evolution strategies ([study][es]) | the whole model must fit | very well: a seed in, a score out |
| Reinforcement rollouts ([Reliquary][gumbel]) | the whole model must fit | yes, with a powerful machine for the weights |

LLM projects have already dealt with the differences between GPUs, each for its own case: [SamePath][same] forces an identical result, [TOPLOC][toploc] and [Reliquary][gumbel] tolerate a deviation. The second group shows that an application-specific tolerance works; `agree` is its generic version. Their check does not carry over as is: it runs the text through the model again, which is too heavy for WASM on CPU.

## 6. The smallest trial

**Question**: does the same GPU program return the same result everywhere, and is it worth the cost?

- **Computation**: a matrix product, in integers then in floating point.
- **Machines**: a PC with an NVIDIA or AMD card, a Mac, and a browser on each. No rental.
- **No network, no change to Nuclear**: throwaway code in `spike/`.
- **We measure**: equality of the hashes, the maximum deviation in floating point, the time with transfers included against the CPU, the number of crates and the size of the program.

| Result | Conclusion |
|---|---|
| Integers identical everywhere, and GPU at least 5 times faster than the whole CPU of the same machine | **success**: we write the GPU part of the design |
| Integers different somewhere, with no bug found | **failure**: WebGPU is not suitable |
| GPU less than 5 times faster | **failure**: too much complexity and risk for the gain |

Deviations in floating point do not make the trial fail: they tell what margin `agree` should accept. The factor of 5 is a proposal, to be adjusted.

## 7. To be decided

1. Launch the trial of § 6, and on which machines.
2. The speed threshold (5 times proposed).
3. Only after the trial: write `agree` and the GPU module into `design.md`.

[wgsl]: https://www.w3.org/TR/WGSL/
[agora]: https://arxiv.org/abs/2607.13332
[spes]: https://arxiv.org/abs/2602.11543
[es]: https://arxiv.org/abs/2509.24372
[gumbel]: https://arxiv.org/abs/2611.27375
[same]: https://arxiv.org/abs/2612.11575
[toploc]: https://arxiv.org/abs/2501.16007
