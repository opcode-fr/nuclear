// Directory of the demonstrator (design § 4.8): introduces nodes to each other and
// keeps their logbook, without understanding it. No calculation, no say in the calculation.
//
// - `contact`: who is the root? If there is none, the caller becomes it, for a
//   short lease that it renews. Also returns its mail.
// - `quitter` (leave): the root goes away, the place is free at once.
// - `courrier` (mail): the letters (WebRTC offers and answers) waiting for the caller.
// - `lettre` (letter): leave one for another node.
// - `carnet` (logbook) / `deposer` (deposit): read the deposits; add one (root only).
//   Nothing is ever overwritten: a wrong deposit is thrown away by those who read it.
//
// Every request carries the caller's card (an invitation signed by the source) and a
// signature of its body. The store is injected: DynamoDB, or memory for the tests.
//
// The French words in the requests, the replies, the storage and the signed domains are
// a frozen wire format: the calculation running online uses them. They change with
// the next tier, not before.
import { createPublicKey, randomBytes, verify } from 'node:crypto';

const LEASE_MS = 30_000;
const LETTER_MS = 60_000;
const DRIFT_MS = 120_000;
const BODY_MAX = 200_000;
const LETTER_MAX = 20_000;
const CARD_MIN = 32 + 32 + 8 + 4 + 64 + 64 + 64;

const SPKI = Buffer.from('302a300506032b6570032100', 'hex');
const publicKey = (raw) => createPublicKey({ key: Buffer.concat([SPKI, raw]), format: 'der', type: 'spki' });
const signed = (domain, body, who, sig) =>
  verify(null, Buffer.concat([Buffer.from(domain + '\0'), body]), publicKey(who), sig);

// Card: borsh of nuclear_core::logbook::Card; returns the node's key, or null.
export function readCard(o, source, now) {
  if (o.length < CARD_MIN || o.length > CARD_MIN + 200) return null;
  const name = o.readUInt32LE(72);
  if (o.length !== CARD_MIN + name) return null;
  const f = 76 + name;
  const [invitation, sigI] = [o.subarray(0, f), o.subarray(f, f + 64)];
  const [membership, sigM] = [o.subarray(f + 64, f + 128), o.subarray(f + 128)];
  const invitee = o.subarray(32, 64);
  if (!o.subarray(0, 32).equals(source) || !membership.subarray(0, 32).equals(invitee)) return null;
  if (o.readBigUInt64LE(64) * 1000n < BigInt(now)) return null;
  if (!signed('nuclear/1 invitation', invitation, source, sigI)) return null;
  if (!signed('nuclear/1 adhesion', membership, invitee, sigM)) return null;
  return membership.subarray(32);
}

const PEER = /^[0-9a-f]{64}$/;

export function create(store, sourceHex, reactions) {
  const source = Buffer.from(sourceHex, 'hex');
  return async (body, sig, now = Date.now()) => {
    const no = (code, error) => [code, { erreur: error }];
    if (typeof body !== 'string' || body.length > BODY_MAX) return no(413, 'too big');
    let m, who;
    try {
      m = JSON.parse(body);
      who = readCard(Buffer.from(m.carte, 'hex'), source, now);
      if (!who || !signed('nuclear/1 annuaire', Buffer.from(body), who, Buffer.from(sig, 'hex'))) who = null;
    } catch {
      who = null;
    }
    if (!who) return no(403, 'not invited');
    if (!(Math.abs(m.t - now) < DRIFT_MS)) return no(400, "this computer's clock is wrong");
    if (!reactions.includes(m.reaction)) return no(404, 'unknown reaction');
    const [r, me] = [m.reaction, who.toString('hex')];
    switch (m.quoi) {
      case 'contact': {
        const root = await store.lease(r, me, now, now + LEASE_MS);
        return [200, { racine: root, courrier: await store.collect(r, me, now) }];
      }
      case 'quitter':
        await store.release(r, me);
        return [200, {}];
      case 'courrier':
        return [200, { courrier: await store.collect(r, me, now) }];
      case 'lettre':
        if (!PEER.test(m.vers) || typeof m.octets !== 'string' || m.octets.length > LETTER_MAX) return no(400, 'letter');
        await store.post(r, m.vers, { de: me, octets: m.octets }, now + LETTER_MS);
        return [200, {}];
      case 'carnet':
        return [200, await store.read(r, typeof m.apres === 'string' ? m.apres : null)];
      case 'deposer': {
        if (typeof m.octets !== 'string' || !m.octets) return no(400, 'deposit');
        if ((await store.root(r, now)) !== me) return no(409, 'not the root');
        const key = String(now).padStart(15, '0') + '-' + randomBytes(4).toString('hex');
        await store.deposit(r, key, m.octets);
        return [200, {}];
      }
      default:
        return no(400, 'what?');
    }
  };
}

// In-memory store (tests); same contract as the DynamoDB one (index.mjs).
export function memory() {
  const leases = new Map(), letters = new Map(), deposits = new Map();
  return {
    deposits,
    async root(r, t) {
      const b = leases.get(r);
      return b && b.end > t ? b.me : null;
    },
    async lease(r, me, t, end) {
      const b = leases.get(r);
      if (b && b.end > t && b.me !== me) return b.me;
      leases.set(r, { me, end });
      return me;
    },
    async release(r, me) {
      if (leases.get(r)?.me === me) leases.delete(r);
    },
    async post(r, to, l, end) {
      const k = r + to;
      letters.set(k, [...(letters.get(k) || []), { ...l, end }]);
    },
    async collect(r, me, t) {
      const l = (letters.get(r + me) || []).filter((x) => x.end > t);
      letters.delete(r + me);
      return l.map(({ de, octets }) => ({ de, octets }));
    },
    async deposit(r, key, octets) {
      deposits.set(r, [...(deposits.get(r) || []), [key, octets]]);
    },
    async read(r, after) {
      const d = (deposits.get(r) || []).filter(([k]) => !after || k > after).sort(([a], [b]) => (a < b ? -1 : 1)).slice(0, 20);
      return { depots: d.map(([, o]) => o), suite: d.length === 20 ? d[19][0] : null };
    },
  };
}
