// Identity of the node: one Ed25519 key per tab open **at the same time** (two tabs
// are two nodes), found again from one visit to the next. Not extractable with
// WebCrypto; falls back to a seed, signed in wasm (see nuclear-web, key.js).
//
// The database, store, lock and record names are frozen: browsers already hold keys under them.
const wait = (r) => new Promise((ok, ko) => { r.onsuccess = () => ok(r.result); r.onerror = () => ko(r.error); });

function open() {
  const r = indexedDB.open('nuclear-onglet', 1);
  r.onupgradeneeded = () => r.result.createObjectStore('cles');
  return wait(r);
}

// First free number; the lock is released when the tab closes.
async function slot() {
  for (let i = 0; ; i++) {
    const taken = await new Promise((ok, ko) => {
      navigator.locks.request(`nuclear-onglet-${i}`, { ifAvailable: true }, (v) => {
        ok(!!v);
        return v && new Promise(() => {});
      }).catch(ko);
    });
    if (taken) return i;
  }
}

async function create() {
  try {
    const p = await crypto.subtle.generateKey({ name: 'Ed25519' }, false, ['sign', 'verify']);
    return { privee: p.privateKey, publique: new Uint8Array(await crypto.subtle.exportKey('raw', p.publicKey)) };
  } catch {
    return { graine: crypto.getRandomValues(new Uint8Array(32)) };
  }
}

export async function identity({ sign_with_seed, seed_public }) {
  const n = await slot();
  let k;
  try {
    const db = await open();
    k = await wait(db.transaction('cles').objectStore('cles').get(n));
    if (!k) {
      k = await create();
      await wait(db.transaction('cles', 'readwrite').objectStore('cles').put(k, n));
    }
    db.close();
  } catch {
    k = await create(); // private browsing without storage: a key for this visit
  }
  if (k.graine) return { public: seed_public(k.graine), sign: async (o) => sign_with_seed(k.graine, o) };
  return {
    public: k.publique,
    sign: async (o) => new Uint8Array(await crypto.subtle.sign({ name: 'Ed25519' }, k.privee, o)),
  };
}
