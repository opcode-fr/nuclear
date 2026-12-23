# Review of the Noise ↔ identity binding (Q10)

> **Written, internal** review (design v0.15), with test vectors checked by a second implementation. It does not replace the **external review**, required before any announced public network (Decision, v0.15). Each point is classified: *verified* (test or measurement), *argued* (reasoning, without formal proof) or *accepted risk*.

## 1. What is reviewed

| Code | Role |
|---|---|
| `crates/nuclear-net/src/binding.rs` | Noise handshake, identity proof, frames: no I/O, the same code natively and in the browser |
| `crates/nuclear-net/src/session.rs` | the binding over a native WebSocket: direct, to a relay, through a circuit |
| `crates/nuclear-node/src/relay.rs` | the relay: control connections, circuits, photon table, limits |
| `crates/nuclear-web/src/lib.rs` | the browser gluon: same binding, plus going through a relay |

Primitives, all from recognized libraries: Noise `XX_25519_ChaChaPoly_SHA256` (`snow`), Ed25519 (`ed25519-dalek`, `verify_strict`; WebCrypto in the browser), system randomness (`getrandom`; `crypto.getRandomValues` in the browser). The assembly itself is ours: it is the subject of this review.

## 2. The construction

1. **Noise XX**, `-> e ; <- e, ee, s, es ; -> s, se`, empty prologue. Each side's Noise static key is **drawn for the session**: the durable identity is not there.
2. Once the handshake is finished, each side computes `h`, the handshake hash (32 bytes, full transcript: ephemeral and static keys of both sides, messages).
3. Each side sends, **encrypted** in the session, `PeerId (32) ‖ Ed25519 signature (64)` of `DOMAIN_role ‖ h`, with `DOMAIN_role` = `nuclear/1 noise initiateur\0` or `nuclear/1 noise repondeur\0`.
4. Each side verifies the peer's proof: exactly 96 bytes, `verify_strict` of the signature over `DOMAIN_peer_role ‖ h`. The authenticated peer is that `PeerId`.
5. Frames afterwards: little-endian `u32` length ‖ borsh, split into Noise messages of at most 65,535 bytes, one per binary WebSocket frame; at most 8 MB per message, strict decoding (extra bytes refused).

This is the SIGMA scheme ("sign the transcript of the key exchange"), the same principle as the channel binding of TLS exporters: the signature covers `h`, which summarizes the whole handshake. libp2p-noise, by contrast, signs the Noise static key and transmits it in the handshake; we sign the transcript, which also binds the ephemerals.

## 3. Properties and arguments

| Property | Argument | Status |
|---|---|---|
| Mutual authentication | To impersonate `P`, one needs a signature by `P` over the `h` of **this** session. `h` depends on the ephemerals of both sides: it does not repeat, and `P` signs only the `h` of its own sessions. | argued; test `proof_from_another_handshake_rejected` (a valid proof from another session is refused) |
| No man in the middle | An active intermediary holds two sessions with different `h`: it cannot produce the victim's signature over its own `h`. If it copies the messages without touching them, it has no session key and only relays (this is exactly the relay, § 4). | argued |
| No reflection | The role is in the signed bytes: sending the initiator its own proof back fails (it expects the responder domain). | verified, test `reflected_proof_rejected` |
| Domain separation | The four signed domains (`noise initiateur`, `noise repondeur`, `pion`, `photon`) end with `\0` with no inner `\0`: none is a prefix of another, a signature of one type is not valid for another. | verified, test `signature_domains_share_no_prefix` |
| Forward secrecy | Noise ephemerals and statics are thrown away after the session: stealing an Ed25519 key later decrypts no past session. | argued (property of XX with `ee`) |
| No key compromise impersonation (KCI) | With `A`'s Ed25519 key, an attacker can impersonate `A`, but not someone else to `A`: it would need the other's signature over its `h`. | argued |
| Weak keys and signatures | `verify_strict` refuses small-order keys and non-canonical signatures. Ed25519 malleability is of no use here: nobody identifies a message by its signature. | verified by the library |
| Bounds | Proof of exactly 96 bytes; message ≤ 8 MB; frame ≤ 65,535 bytes; handshake abandoned after 10 s. | verified (code, tests in `session.rs`) |
| Nonces | Managed by `snow`, one counter per direction; no session comes near 2⁶⁴ messages. On the split native side (reader/writer on two threads), a single lock covers encryption and sending: frames leave in the order of their nonces. | verified, test `split_session_reads_while_others_write` |

## 4. Through a relay

- **Two layers.** The node first opens a Noise session with the **relay** (same construction: the relay is authenticated by its `PeerId`, which comes from the source's signed photon; the node is too, for the per-`PeerId` limits). There it asks for `Circuit { to }`. After `Open`, this layer is **abandoned** and a second XX handshake, **end to end**, goes through the same WebSocket; from then on the relay only copies binary frames.
- **What the relay sees**: who talks to whom, when, how many bytes. **What it cannot do**: read or forge (AEAD of the inner session, end-to-end identity binding; the gluon checks that the inner peer is the issuer of the photon). Delay, cut, reorder: the inner session fails (wrong nonce or tag), which is a denial of service, not a forgery. *Verified*: test `end_to_end_circuit_and_refusals` (the peer of the circuit session is the intended node, not the relay).
- **Circuit token**: 256 random bits, sent only to the target, encrypted on its control connection; the relay accepts `Accept { token }` only from a session authenticated as the target. A stolen token is useless. *Verified*: same test (another `PeerId` with the right token is refused).
- **Abandoned outer layer**: an attacker on the node ↔ relay path can inject frames after `Open`. The inner session refuses them (AEAD) and breaks: denial of service, like a TCP RST. *Accepted risk.*
- **The relay's `PeerId` on the source side**: the source discovers it on its first connection (`--relay ws://…`), then requires it on reconnections and announces it in its signed photons. A fake relay on the first connection gains only denial of service and metadata. *Accepted risk* (a `--relay-id` option is possible if needed).
- **`wss://` (Caddy)**: TLS serves only to make the browser accept the connection and to hide the metadata from the network. No security property of Nuclear depends on it: a compromised Caddy is equivalent to a compromised relay (denial of service and metadata).
- **Client IPs behind Caddy**: the relay trusts `X-Forwarded-For` only if the TCP peer is a declared proxy (loopback by default). Otherwise a client would give itself the IP of its choice to get around the per-IP limit.

## 5. Residual risks and recommendations

1. **Home-made assembly, without formal proof.** The arguments of § 3 are standard (SIGMA), but this is precisely what an external review must confirm. *Accepted risk until the external review.*
2. **The initiator sends its proof before having verified the peer's** (both leave at the same time). An active attacker playing the responder therefore learns the initiator's `PeerId`, without being able to impersonate it. A gluon's `PeerId` is not secret (it signs its pions). *Accepted risk.*
3. **Empty Noise prologue.** The protocol version is not in `h`, but it is in the signed domains (`nuclear/1 …`): a `/nuclear/1` proof is not valid for any other protocol that follows the same rule. If `/nuclear/2` changes the binding one day, put the version in the prologue.
4. **Denial of service before authentication**: each connection costs a few X25519 operations (three Diffie-Hellman exchanges and two keys drawn per side) and one Ed25519 signature and one verification. The relay limits by IP before the handshake; a source has only a global cap (64 connections). Since keys are free, the per-`PeerId` limits are worth nothing against a patient attacker: only the per-IP one counts.
5. **Browser**: the non-extractable WebCrypto key cannot be copied, but a script in the same page can have proofs signed as long as it runs (Q5, already settled).

## 6. Test vectors

`docs/binding-vectors.txt`: fixed Ed25519 seeds and Noise keys, then every byte exchanged (three handshake messages, `h`, signed bytes, signatures, encrypted proofs, a first `Msg::End` frame).

- The test `binding_vectors` (`cargo test -p nuclear-net vectors`) regenerates them with our code and fails at the slightest difference: any change to the binding shows.
- **Second implementation** (*verified*): `docs/check-vectors.py` recomputes each line with `noiseprotocol` (Python, instead of `snow`), `cryptography` (OpenSSL, instead of `ed25519-dalek`) and a borsh encoding written by hand. The 13 values are identical byte for byte.

## 7. For the external review

Points to have examined first: the construction of § 2 and the arguments of § 3; the abandonment of the outer layer after `Open` (§ 4); the order in which proofs are sent (§ 5.2); the bounds and strict decoding of frames; the handling of randomness in the browser (seed fallback, Q5).
