// node --test demo/directory/directory.test.mjs
import assert from 'node:assert/strict';
import { generateKeyPairSync, sign } from 'node:crypto';
import test from 'node:test';
import { create, memory } from './directory.mjs';

const T = 1_800_000_000_000;
const pair = () => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  return { pub: publicKey.export({ format: 'der', type: 'spki' }).subarray(-32), sign: (d, o) => sign(null, Buffer.concat([Buffer.from(d + '\0'), o]), privateKey) };
};
const source = pair();
function node({ by = source, expires = T / 1000 + 60 } = {}) {
  const [invitee, me] = [pair(), pair()];
  const [e, l, name] = [Buffer.alloc(8), Buffer.alloc(4), Buffer.from('été')];
  e.writeBigUInt64LE(BigInt(expires));
  l.writeUInt32LE(name.length);
  const inv = Buffer.concat([source.pub, invitee.pub, e, l, name]);
  const mem = Buffer.concat([invitee.pub, me.pub]);
  const card = Buffer.concat([inv, by.sign('nuclear/1 invitation', inv), mem, invitee.sign('nuclear/1 adhesion', mem)]).toString('hex');
  return { id: me.pub.toString('hex'), card, sign: me.sign };
}
function world() {
  const m = memory();
  const s = create(m, source.pub.toString('hex'), ['r1']);
  const say = (n, what, rest = {}, t = T, { sigFrom = n, alter = (c) => c } = {}) => {
    const body = JSON.stringify({ t, quoi: what, reaction: 'r1', carte: n.card, ...rest });
    return s(alter(body), sigFrom.sign('nuclear/1 annuaire', Buffer.from(body)).toString('hex'), T);
  };
  return { m, s, say };
}

test('intruders rejected', async () => {
  const { s, say } = world();
  const n = node();
  assert.equal((await say(n, 'contact'))[0], 200);
  assert.equal((await say(node({ by: pair() }), 'contact'))[0], 403, 'invitation signed by someone else');
  assert.equal((await say(node({ expires: T / 1000 - 1 }), 'contact'))[0], 403, 'expired invitation');
  assert.equal((await say(n, 'contact', {}, T, { sigFrom: node() }))[0], 403, 'card of someone else');
  assert.equal((await say(n, 'contact', {}, T, { alter: (c) => c.replace('contact', 'carnet ') }))[0], 403, 'altered body');
  assert.equal((await say(n, 'contact', {}, T - 300_000))[0], 400, 'request replayed later');
  assert.equal((await say(n, 'contact', { reaction: 'r2' }))[0], 404);
  for (const c of ['', '{}', 'null', '{"carte":"zz"}', undefined]) assert.equal((await s(c, 'ff', T))[0] >= 400, true);
});

test('a single root, the only one to deposit, nothing is overwritten', async () => {
  const { m, say } = world();
  const [a, b] = [node(), node()];
  assert.equal((await say(a, 'contact'))[1].racine, a.id);
  assert.equal((await say(b, 'contact'))[1].racine, a.id);
  assert.equal((await say(b, 'deposer', { octets: 'AAAA' }))[0], 409);
  await say(b, 'quitter');
  assert.equal((await say(b, 'contact'))[1].racine, a.id, 'the root cannot be evicted');
  await say(a, 'deposer', { octets: 'AAAA' });
  await say(a, 'deposer', { octets: 'BBBB' });
  assert.equal(m.deposits.get('r1').length, 2);
  await say(a, 'quitter');
  assert.equal((await say(b, 'contact'))[1].racine, b.id);
});

test('mail: certain sender, read once', async () => {
  const { say } = world();
  const [a, b] = [node(), node()];
  await say(b, 'lettre', { vers: a.id, octets: 'offer', de: 'x' });
  assert.deepEqual((await say(a, 'courrier'))[1].courrier, [{ de: b.id, octets: 'offer' }]);
  assert.deepEqual((await say(a, 'courrier'))[1].courrier, []);
  assert.equal((await say(b, 'lettre', { vers: a.id, octets: 'x'.repeat(30_000) }))[0], 400);
});

test('logbook read page by page', async () => {
  const { say } = world();
  const a = node();
  await say(a, 'contact');
  for (let i = 0; i < 45; i++) await say(a, 'deposer', { octets: `d${i}` });
  let [seen, after] = [[], null];
  do {
    const [, p] = await say(a, 'carnet', { apres: after });
    seen = seen.concat(p.depots);
    after = p.suite;
  } while (after);
  assert.equal(new Set(seen).size, 45);
});
