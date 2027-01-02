<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Nuclear. Millions of small, pure computations, on machines already switched on."></p>

**Nuclear cuts a huge calculation into millions of small independent pieces and runs them on whatever machines volunteer: servers, laptops, browser tabs.** It checks their work as it goes, because some of them will lie.

It wins on throughput, never on latency. A calculation that takes a few seconds will always finish sooner on your own machine. Nuclear is for the ones that would keep it busy for weeks, provided they can be cut into pieces that don't need each other.

The names come from particle physics. You don't need to know any: every image below is followed by what it means in plain computing terms.

> **Status: working prototype, not ready for a public network.** Native nodes, browser nodes, relays, checking and delegation all run and are tested in CI. The way we bind encrypted connections to identities still needs an external security review, and no public network will be announced before that.

## The four particles

<p align="center"><img src="docs/images/particles.svg" width="100%" alt="Nucleon: a task. Gluon: a worker. Pion: a signed result. Photon: a signed announcement."></p>

In an atom, nucleons are the protons and neutrons, pions carry the force that holds them together, and gluons bind the quarks inside. Photons are light. Here:

| Name | In plain terms |
|---|---|
| **Nucleon** | A task: some code, its input and a range `[a, b)`. It has no access to the network, the disk or the clock, so it gives the same answer on every machine. It is identified by its hash. |
| **Gluon** | A worker: a native program or a browser tab that runs nucleons on its cores. |
| **Pion** | A result, signed by the gluon that computed it. |
| **Photon** | A small signed announcement: who I am, where to reach me, what I need computed. |

One more word: the **source** is the machine that asks for the calculation and gets the answer.

## A reaction, from start to finish

A whole calculation is called a **reaction**. Take one that works well: the digits of π. A known formula (BBP) gives the digit at any position in base 16 without computing the ones before it, so a thousand machines can each take their own stretch.

<p align="center"><img src="docs/images/reaction.svg" width="100%" alt="A nucleus splits into four slices, each slice is computed inside a gluon, and the results fuse in pairs into the digits of pi."></p>

1. **Fission.** The source cuts the range into slices. It measures how fast each gluon really is and aims for about two seconds of work per slice, so that the trip over the network stays small next to the computing.
2. **Compute.** Each gluon asks for work, keeps one slice ahead per core, and sends back a pion for each one.
3. **Fusion.** Neighbouring results are joined two by two until one is left.

In code, this is a map-reduce. You write two functions, compile them to WebAssembly, and Nuclear does the rest:

```text
run(input, a, b)   -> bytes    compute the slice [a, b)
fuse(left, right)  -> bytes    join two neighbouring results
```

The same WebAssembly file runs in the browser and in the native program. CI checks that Chromium, Firefox and the native engine return the same result, down to the number of instructions counted.

## The cascade

One source can't talk to a million gluons: at two seconds per slice and four cores each, it would receive about two million pions per second. So it delegates.

<p align="center"><img src="docs/images/cascade.svg" width="100%" alt="One source, a hundred coordinators, ten thousand gluons, a million with one level more. Ranges go down, pions come up."></p>

When a high-energy particle hits the atmosphere, it breaks into a shower of others, which break in turn. The **cascade** has that shape. The source gives large ranges to **coordinators**, which cut them again for their own gluons, fuse the results and send a single pion up.

In plain terms, it is a delegation tree with about 100 children per node. It grows by itself: when a node has too many gluons, it promotes one that has at least 10,000 checked results behind it. If a coordinator disappears, its range is given to someone else and the pions already signed are still good.

The million is arithmetic, not a measurement. The checking rules were simulated with up to 100,000 gluons; the tests with real processes use about a dozen, over three levels or more.

## Entanglement: catching a liar

Anyone can join, so anyone can send back rubbish. Nuclear gives the same nucleon to several gluons without telling them. Those copies are **entangled**: once you know what one returned, you know what the others must return.

<p align="center"><img src="docs/images/entanglement.svg" width="100%" alt="Left: two gluons return the same hash, the result is accepted. Right: one hash differs, more copies are asked for until three agree, and the gluon that lied is banned."></p>

When the hashes differ, that is **decoherence**. More copies go out until three agree, with seven votes at most. The gluon that lied is banned, and everything it returned that was never checked is computed again.

Copying everything would double the work, so the amount of checking depends on trust:

| Who | What gets checked |
|---|---|
| A new gluon | Every result, until 300 have been verified |
| A trusted gluon | 2% of its results, picked at random. It never knows which |
| A coordinator | At least 30 results per delegation, recomputed outside its branch, before its answer is accepted |

The expected overhead is about 3% on a network of mostly native machines and 8% with browser tabs that stay an hour. These two figures are derived from a simulation.

**Checking bounds the error, it does not remove it.** On a public network, a trusted gluon that starts cheating gets at most 18 wrong results per reaction accepted, on average, before it is caught. If you need an exact answer, have everything computed twice or verify the final result yourself.

### Where the metaphor stops

Measure two entangled particles and each outcome is random; only the link between them is not. Our copies have nothing random about them: they agree because the computation is deterministic. In physics, decoherence is also something else, a system losing its quantum behaviour to its surroundings. There is no quantum computing here. We borrow the names because they are easy to picture.

## How a gluon arrives

<p align="center"><img src="docs/images/arrival.svg" width="100%" alt="On the local network the source calls out. Through a link, the same announcement travels as text to a browser. Across the Internet, a relay passes encrypted frames it cannot read."></p>

A gluon has to catch a photon first. There are three ways:

- **Local network.** The source announces itself by UDP multicast, and native gluons hear it.
- **Link.** The same photon written as text, `nuclear:…`. A browser tab or `nuclear join` opens it.
- **Relay.** When the two sides can't reach each other directly, both connect out to a relay, which passes the traffic along. It can delay or cut it, but it can't read or forge it.

A photon only says where to knock. The gluon then checks that the machine on the other side holds the right key (Noise XX for encryption, Ed25519 for identity). By default a gluon works for nobody: its owner chooses which source to serve.

## Light when idle

Nuclear is meant to use machines that are already on, so it should cost almost nothing when there is no work. These limits are enforced in CI, and going over one fails the build:

| | Measured | Limit |
|---|---|---|
| Wake-ups when following no source | 0 | 0 |
| Memory, idle | 5.7 MB | 16 MB |
| Network, idle but connected | 635 B/min | 1,000 B/min |
| Native program | 5.45 MB | 6 MB |
| Browser download, compressed | 114 KB | 150 KB |
| Third-party crates, native | 118 | 130 |

<sub>x86-64, GitHub Actions, December 23, 2026.</sub>

## Try it

You need [Rust](https://rustup.rs). Build, then ask for the first 2,000 hexadecimal digits of π:

```sh
cargo build --release --locked -p nuclear-node
target/release/nuclear run fixtures/pi-spike1.wasm 0..2000
```

It uses every core of your machine and prints the digits, followed by a 16-byte checksum. π is 3.243f6a88… in base 16:

```text
243f6a8885a308d313198a2e03707344…
```

To add a machine of the same network, ask for more digits, so that there is time to join. `run` prints the command to copy there, with its link:

```sh
target/release/nuclear run fixtures/pi-spike1.wasm 0..20000 --out pi.bin
# on the other machine
target/release/nuclear join nuclear:0100…
```

Give the link only to machines you trust: whoever holds it can take part, and only 0.5% of the results are checked. `nuclear help` lists the options. To choose who does what, and for the checking described above, use `nuclear source` and `nuclear gluon`: their options are at the top of [`main.rs`](crates/nuclear-node/src/main.rs).

To see liars, a dead coordinator and a relay at work, run the tests. They start real processes, some of them built to cheat, and take under a minute once compiled:

```sh
cargo test --release --locked -p nuclear-node --all-features
```

## On your own machines only

In a private network, every machine holds a certificate signed by the network key, and nobody else gets in. Since the machines are trusted, almost nothing is computed twice: no trial period, and 0.5% of the results checked, to spot a failing machine.

```sh
# On your own computer. admin/ holds the network key: it goes on no compute machine.
nuclear network create --dir admin
# On each machine: creates its key, prints its identity.
nuclear id --key node.key
# On your own computer, once per machine; then copy office-3.cert to that machine.
nuclear network admit --dir admin --node <identity> --name office-3 --out office-3.cert
# Source, coordinators and gluons start as usual, with their key and certificate.
nuclear gluon --follow <identity> --key node.key --cert office-3.cert
```

A certificate lasts 90 days (`--days`). To throw a machine out sooner, run `nuclear network revoke --dir admin --node office-3` and copy `admin/revocations` to the source, next to its certificate, as `<certificate>.revocations`. The list travels down to the coordinators, and the machine is cut off even in the middle of a reaction. Browsers can't join a private network yet.

## What it is not

- **Not a blockchain.** There is no token, no global consensus and no economy. Nuclear is a runtime, and each application built on it brings its own reason to take part.
- **Not confidential on a public network.** A gluon sees the data it computes on. Use a [private network](#on-your-own-machines-only), with machines you admit yourself, for anything sensitive.
- **Not for arbitrary programs.** If a task needs the network, a file or the time of day, it isn't a nucleon.

## Inside the repo

| Crate | Role |
|---|---|
| [`nuclear-core`](crates/nuclear-core) | Formats, hashing, scheduler, checking and cascade. No I/O; also compiles to wasm32 |
| [`nuclear-exec`](crates/nuclear-exec) | Runs modules with wasmtime, one thread per core, with bounded instructions and memory |
| [`nuclear-net`](crates/nuclear-net) | Identity, encrypted WebSocket connections, multicast photons, relay client |
| [`nuclear-node`](crates/nuclear-node) | The `nuclear` program: gluon, source, coordinator, or relay (optional feature) |
| [`nuclear-web`](crates/nuclear-web) | The browser gluon |
| [`nuclear-tab`](crates/nuclear-tab) | The browser node of the π demo |

[`demo/`](demo/README.md) is the first application: browser tabs compute distant digits of π together while the page plays the known ones as music. It is private and by invitation.

[CI](.github/workflows/ci.yml) runs the tests, `cargo audit`, `cargo deny`, the limits above, and end-to-end runs in Chromium and Firefox. The lockfile is frozen.

To go further: the [design document](docs/design.md), the [simulation behind the checking rules](docs/simulation-1.md), the [security notes on connections](docs/binding.md), and the [benchmarks](bench), including 100,000 digits of π computed through a cascade and compared with an independent reference.

## License

Copyright 2026 opcode. Licensed under the [Apache License 2.0](LICENSE). The sounds of the demo come from [VCSL](https://github.com/sgossner/VCSL) (CC0).
