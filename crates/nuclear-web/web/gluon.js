// Browser gluon: the dedicated network worker (design § 4.3, § 6.1).
//
// It holds the WebSocket, the key (key.js) and one Web Worker per channel
// (channel.js); the whole protocol is in Rust (nuclear_web, wasm), which returns
// actions after each event. No timer: without traffic or computation, nothing
// wakes this worker up (the source's lease covers a frozen tab).
import init, { Gluon, seed_public, sign_with_seed } from './nuclear_web.js';
import { identity } from './key.js';

const SEND = 1, SIGN = 2, MODULE = 3, EXECUTE = 4, END = 5;

let g = null;
let ws = null;
let sign = null;
let channels = [];
let free = [];
let queue = [];
let pump = Promise.resolve();
let computed = 0;
let finished = false;

const hex = (o) => Array.from(o, (x) => x.toString(16).padStart(2, '0')).join('');

onmessage = (ev) => {
  if (g || finished) return; // only one link per worker
  start(ev.data).catch((e) => stop('error', String(e && e.message ? e.message : e)));
};

async function start({ link, channels: c, key }) {
  await init();
  const id = await identity(key, { seed_public, sign_with_seed });
  sign = id.sign;
  g = new Gluon(link, id.public, c);
  postMessage({ state: 'connecting', me: hex(id.public), key: id.kind, source: g.source(),
                reaction: g.reaction(), url: g.url(), channels: g.channels() });
  ws = new WebSocket(g.url());
  ws.binaryType = 'arraybuffer';
  ws.onopen = () => event(() => g.opened());
  ws.onmessage = (e) => event(() => g.frame(new Uint8Array(e.data)));
  ws.onclose = () => stop('error', 'connection closed by the source');
}

// Applies an event to the protocol, then drains its actions, in order:
// a WebCrypto signature is asynchronous, the following actions wait for it.
function event(f) {
  if (finished) return;
  try {
    f();
  } catch (e) {
    stop('error', String(e && e.message ? e.message : e));
    return;
  }
  pump = pump.then(drain).catch((e) => stop('error', String(e && e.message ? e.message : e)));
}

async function drain() {
  let a;
  while (!finished && (a = g.action())) {
    try {
      switch (a.kind) {
        case SEND:
          ws.send(a.bytes());
          break;
        case SIGN: {
          const sig = await sign(a.bytes());
          if (!finished) g.signed(sig);
          break;
        }
        case MODULE:
          openChannels(a.bytes());
          break;
        case EXECUTE:
          queue.push({ tag: a.tag, input: a.bytes(), a: a.a, b: a.b,
                      fuelMax: a.fuel_max, memMax: a.mem_max });
          dispatch();
          break;
        case END:
          stop('finished', `reaction finished, ${a.pions} pions returned`);
          break;
      }
    } finally {
      a.free();
    }
  }
}

function openChannels(module) {
  for (let i = 0; i < g.channels(); i++) {
    const w = new Worker(new URL('./channel.js', import.meta.url));
    w.onmessage = (e) => result(w, e.data);
    w.onerror = (e) => stop('error', 'channel: ' + e.message);
    w.postMessage({ module });
    channels.push(w);
    free.push(w);
  }
}

function dispatch() {
  while (free.length && queue.length) {
    const t = queue.shift();
    free.pop().postMessage(t, [t.input.buffer]);
  }
}

function result(w, r) {
  if (r.error) return stop('error', r.error);
  free.push(w);
  if (r.failed) {
    event(() => g.failed(r.tag));
  } else {
    computed++;
    event(() => g.done(r.tag, r.outcome, r.output, r.fuelUsed));
    postMessage({ state: 'computing', computed });
  }
  dispatch();
}

function stop(state, detail) {
  if (finished) return;
  finished = true;
  if (ws) {
    ws.onclose = null;
    ws.close();
  }
  for (const w of channels) w.terminate();
  channels = free = queue = [];
  postMessage({ state, detail, computed });
}
