// Identity of the browser gluon (design § 6.3, Q5 settled, Decision): a **non
// extractable** Ed25519 WebCrypto key, kept in IndexedDB (a CryptoKey is stored as
// is, its bytes never leave the browser). Fallback, if the browser does not offer
// Ed25519: a 32-byte seed in IndexedDB, signed in wasm by ed25519-dalek.
//
// What it protects: a script of the same origin cannot copy the key to sign
// elsewhere or later. What it does not protect: as long as it runs on the page, it
// can use the key to sign.

const BASE = 'nuclear';
const STORE = 'identity';

function open() {
  return new Promise((ok, ko) => {
    const r = indexedDB.open(BASE, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => ok(r.result);
    r.onerror = () => ko(r.error);
  });
}

function request(db, mode, f) {
  return new Promise((ok, ko) => {
    const t = db.transaction(STORE, mode);
    const r = f(t.objectStore(STORE));
    t.oncomplete = () => ok(r.result);
    t.onerror = () => ko(t.error);
    t.onabort = () => ko(t.error);
  });
}

async function newWebCryptoKey() {
  try {
    const kp = await crypto.subtle.generateKey({ name: 'Ed25519' }, false, ['sign', 'verify']);
    // The public key can always be exported; the private one, never (extractable = false).
    const publicKey = new Uint8Array(await crypto.subtle.exportKey('raw', kp.publicKey));
    return { kind: 'webcrypto', privateKey: kp.privateKey, publicKey };
  } catch {
    return null; // no Ed25519 in WebCrypto: fallback
  }
}

// mode 'seed': forces the fallback (tests); it has its own record.
// wasm: { sign_with_seed, seed_public } of the nuclear_web module.
export async function identity(mode, wasm) {
  const name = mode === 'seed' ? 'seed' : 'gluon';
  const db = await open();
  try {
    let rec = await request(db, 'readonly', (s) => s.get(name));
    if (!rec) {
      rec = (mode !== 'seed' && (await newWebCryptoKey())) || {
        kind: 'seed',
        seed: crypto.getRandomValues(new Uint8Array(32)),
      };
      try {
        // add, not put: if another tab created it in the meantime, we keep that one.
        await request(db, 'readwrite', (s) => s.add(rec, name));
      } catch {
        rec = await request(db, 'readonly', (s) => s.get(name));
      }
    }
    if (rec.kind === 'webcrypto') {
      return {
        kind: 'webcrypto',
        public: rec.publicKey,
        sign: async (o) => new Uint8Array(await crypto.subtle.sign({ name: 'Ed25519' }, rec.privateKey, o)),
      };
    }
    return {
      kind: 'seed',
      public: wasm.seed_public(rec.seed),
      sign: async (o) => wasm.sign_with_seed(rec.seed, o),
    };
  } finally {
    db.close();
  }
}
