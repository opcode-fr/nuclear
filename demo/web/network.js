// The node of this tab: I/O around nuclear_tab (wasm), which holds the whole
// protocol. Here: direct WebRTC links, signatures, compute channels, directory.
//
// The directory only serves to find the root, to exchange the first letter and to
// keep the logbook. After that the tabs talk to each other directly, and the next
// introductions go through them.
//
// The French words in the requests, the replies and the letters (`quoi`, `carte`, `racine`,
// `courrier`, `octets`, `vers`, `de`, `apres`, `depots`, `suite`, `erreur`; `contact`, `quitter`,
// `lettre`, `carnet`, `deposer`) and the domain `nuclear/1 annuaire` are a frozen wire format,
// shared with the page online: do not translate them.
import init, { Node, make_card, hash, seed_public, sign_with_seed } from './nuclear_tab.js';
import { identity } from './key.js';

const SEND = 1, SIGN = 2, CLOSE = 3, CONNECT = 4, SIGNAL = 5, EXECUTE = 6, ORPHAN = 7;
export const FANOUT = 8;
const LINK_SETUP_MS = 20_000;
const LINK_SETUPS_MAX = 32;
const ENTRIES_PER_DEPOSIT = 200;

export const hex = (o) => Array.from(o, (x) => x.toString(16).padStart(2, '0')).join('');
export const deHex = (h) => Uint8Array.from(h.match(/../g) || [], (x) => parseInt(x, 16));
const text = (o) => new TextDecoder().decode(o);
const bytes = (t) => new TextEncoder().encode(t);
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

export async function load(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return new Uint8Array(await r.arrayBuffer());
}

let me = null; // the identity of the tab, kept from one pause to the next

export class Network {
  constructor({ invitation, channels, config, followed }) {
    Object.assign(this, { invitation, channels, config, followed });
    this.links = new Map(); // link → { pc, dc }
    this.waiting = new Map(); // node called → its answer
    this.incoming = 0;
    this.free = [];
    this.queue = [];
    this.pump = Promise.resolve();
    this.beats = 0;
    this.contact = null;
    this.stopped = false;
  }

  async start() {
    await init();
    const id = await (me ??= identity({ sign_with_seed, seed_public }));
    this.sign = id.sign;
    this.me = hex(id.public);
    this.card = make_card(this.invitation, id.public);
    const [random] = crypto.getRandomValues(new BigUint64Array(1));
    await this.prepare(id, random | 1n);
    this.reaction = this.n.reaction();
    this.n.tick(Date.now());
    await this.reread();
    this.check();
    if (this.finished) return;
    for (let i = 0; i < this.channels; i++) this.openChannel();
    this.tick = new Worker('tick.js');
    this.tick.onmessage = () => this.beat();
    addEventListener('pagehide', () => this.leave());
    this.search();
  }

  // The node and its compute program; the training page (demo/learn) has its own.
  async prepare(id, random) {
    const [workOrder, module] = await Promise.all([load('work-order.bin'), load('module.wasm')]);
    this.n = new Node(deHex(this.config.source), workOrder, id.public, this.card, this.channels, FANOUT, random);
    if (hex(hash(module)) !== hex(this.n.module_id())) throw new Error('altered compute program');
    this.module = module;
  }

  // ---------------- directory ----------------

  async request(what, rest = {}) {
    const body = JSON.stringify({ t: Date.now(), quoi: what, reaction: this.reaction, carte: hex(this.card), ...rest });
    const sig = await this.sign(bytes('nuclear/1 annuaire\0' + body));
    return { method: 'POST', headers: { 'x-sig': hex(sig), 'content-type': 'text/plain' }, body: body };
  }

  async api(what, rest) {
    const r = await fetch('/api', await this.request(what, rest));
    const o = await r.json().catch(() => ({}));
    if (!r.ok) throw Object.assign(new Error(o.erreur || `directory: ${r.status}`), { code: r.status });
    return o;
  }

  async reread() {
    let after = null;
    do {
      const p = await this.api('carnet', { apres: after });
      for (const d of p.depots) this.n.load(Uint8Array.fromBase64 ? Uint8Array.fromBase64(d) : deB64(d));
      after = p.suite;
    } while (after);
  }

  // Finds where to attach; only one search at a time.
  search() {
    this.contact ??= this.makeContact().catch((e) => e).then(async (e) => {
      if (e instanceof Error) {
        if (e.code === 403) return this.stop(e.message);
        await sleep(2000 + Math.random() * 3000);
      }
      this.contact = null;
      if (!this.stopped && !this.n.state()[3] && !this.connected()) this.search();
    });
  }

  connected() {
    return this.links.size > 0 && this.branch;
  }

  async makeContact() {
    const { racine: root, courrier: mail } = await this.api('contact');
    if (root === this.me) {
      await this.reread(); // what the former root has deposited since
      this.event(() => this.n.root(true));
      for (const l of mail) this.letter(l, 'directory');
      return;
    }
    const link = await this.call(root, 'directory');
    this.branch = true;
    return link;
  }

  beat() {
    if (this.stopped) return;
    this.event(() => this.n.tick(Date.now()));
    this.beats++;
    const root = this.n.state()[3];
    if (root && this.beats % 5 === 0 && !this.inContact) {
      this.inContact = true;
      this.keep().catch(() => {}).finally(() => { this.inContact = false; });
    }
    this.check();
    this.follow();
  }

  // The root renews its lease, collects its mail, deposits the logbook.
  async keep() {
    const { racine: root, courrier: mail } = await this.api('contact');
    if (root !== this.me) {
      // Lease lost (computer asleep): another root has taken over.
      this.event(() => this.n.root(false));
      return this.search();
    }
    for (const l of mail) this.letter(l, 'directory');
    this.farewell = await this.request('quitter');
    await this.deposit(); // nothing to write if nothing is new
  }

  // The tab closes: the neighbors and the directory know it at once, instead of
  // waiting for the end of the lease. Nothing asynchronous here: the farewell is signed in advance.
  // Pause: we deposit what we know, then leave the network as when closing.
  async pause() {
    if (!this.stopped && this.n.state()[3]) {
      await this.deposit().catch(() => {});
      this.farewell = await this.request('quitter');
    }
    this.leave();
  }

  leave() {
    if (this.stopped) return;
    if (this.farewell && this.n.state()[3]) fetch('/api', { ...this.farewell, keepalive: true }).catch(() => {});
    this.stop(null);
  }

  async deposit() {
    let d;
    while ((d = this.n.deposit(ENTRIES_PER_DEPOSIT)).length) {
      await this.api('deposer', { octets: enB64(d) });
      this.n.deposited(d);
    }
  }

  // ---------------- direct links ----------------

  // Calls `peer`: offer, answer, then an open link. `by`: directory or tree.
  async call(peer, by) {
    const pc = this.connection();
    try {
      const dc = pc.createDataChannel('nuclear');
      dc.binaryType = 'arraybuffer';
      const opened = new Promise((ok, ko) => {
        dc.onopen = ok;
        pc.onconnectionstatechange = () => pc.connectionState === 'failed' && ko(new Error('direct link impossible'));
        setTimeout(() => ko(new Error('no answer')), LINK_SETUP_MS);
      });
      opened.catch(() => {});
      await pc.setLocalDescription(await pc.createOffer());
      const reply = new Promise((ok) => this.waiting.set(peer, ok));
      await this.post(peer, await description(pc), by);
      const limit = Date.now() + LINK_SETUP_MS;
      let r = null;
      while (!r && Date.now() < limit && !this.stopped) {
        if (by === 'directory') for (const l of (await this.api('courrier')).courrier) this.letter(l, 'directory');
        r = await Promise.race([reply, sleep(1000)]);
      }
      if (!r) throw new Error('no answer');
      await pc.setRemoteDescription(r);
      await opened;
      this.attach(pc, dc, peer, true);
    } catch (e) {
      pc.close();
      throw e;
    } finally {
      this.waiting.delete(peer);
    }
  }

  connection() {
    return new RTCPeerConnection({ iceServers: this.config.stun ? [{ urls: this.config.stun }] : [] });
  }

  async post(to, desc, by) {
    const o = JSON.stringify({ type: desc.type, sdp: desc.sdp });
    if (by === 'directory') return this.api('lettre', { vers: to, octets: o });
    let ok = false;
    this.event(() => { ok = this.n.signal(deHex(to), bytes(o)); });
    if (!ok) throw new Error('no route');
  }

  // Letter received: an expected answer, or the offer of a newcomer.
  letter({ de: from, octets: o }, by) {
    let d;
    try { d = JSON.parse(o); } catch { return; }
    if (d.type === 'answer') return this.waiting.get(from)?.(d);
    if (d.type === 'offer' && this.incoming < LINK_SETUPS_MAX) this.respond(from, d, by).catch(() => {});
  }

  async respond(from, offer, by) {
    this.incoming++;
    const pc = this.connection();
    try {
      const channel = new Promise((ok, ko) => {
        pc.ondatachannel = ({ channel: dc }) => {
          dc.binaryType = 'arraybuffer';
          // Frames can arrive before onopen: we attach right away.
          this.attach(pc, dc, from, false);
          ok();
        };
        setTimeout(() => ko(new Error('took too long')), LINK_SETUP_MS);
      });
      channel.catch(() => {});
      await pc.setRemoteDescription(offer);
      await pc.setLocalDescription(await pc.createAnswer());
      await this.post(from, await description(pc), by);
      await channel;
    } catch (e) {
      pc.close();
      throw e;
    } finally {
      this.incoming--;
    }
  }

  attach(pc, dc, peer, initiator) {
    let link;
    this.event(() => { link = this.n.link_opened(deHex(peer), initiator); this.links.set(link, { pc, dc }); });
    dc.onmessage = (e) => this.event(() => this.n.frame(link, new Uint8Array(e.data)));
    const dropped = () => {
      if (!this.links.delete(link)) return;
      pc.close();
      this.event(() => this.n.link_closed(link));
    };
    dc.onclose = dropped;
    // "disconnected" can be temporary (wifi): 8 s of grace.
    pc.onconnectionstatechange = () => {
      if (['failed', 'closed'].includes(pc.connectionState)) dropped();
      else if (pc.connectionState === 'disconnected') setTimeout(() => pc.connectionState === 'disconnected' && dropped(), 8000);
    };
  }

  // ---------------- protocol ----------------

  // An event, then its actions in order; a signature is asynchronous, the next ones wait for it.
  event(f) {
    if (this.stopped) return;
    f();
    this.pump = this.pump.then(() => this.drain()).catch((e) => console.error(e));
  }

  async drain() {
    let a;
    while (!this.stopped && (a = this.n.action())) {
      const { kind, link } = a;
      const o = a.bytes(), peer = hex(a.peer());
      const task = kind === EXECUTE && { tag: link, input: o, a: a.a, b: a.b, fuelMax: a.fuel_max, memMax: a.mem_max };
      a.free();
      if (kind === SEND) {
        const l = this.links.get(link);
        if (l && l.dc.readyState !== 'closed') await send(l.dc, o);
      } else if (kind === SIGN) {
        this.n.signed(await this.sign(o));
      } else if (kind === CLOSE) {
        const l = this.links.get(link);
        this.links.delete(link);
        if (l) setTimeout(() => l.pc.close(), 500); // lets the last frame go out
      } else if (kind === CONNECT) {
        this.call(peer, 'tree').catch(() => this.event(() => this.n.connect_failed()));
      } else if (kind === SIGNAL) {
        this.letter({ de: peer, octets: text(o) }, 'tree');
      } else if (kind === EXECUTE) {
        this.queue.push(task);
        this.dispatch();
      } else if (kind === ORPHAN) {
        this.branch = false;
        this.search();
      }
    }
  }

  // ---------------- calculation ----------------

  openChannel() {
    const w = new Worker('channel.js');
    w.onmessage = ({ data: r }) => {
      if (r.error) return this.stop(r.error);
      this.free.push(w);
      this.event(() => (r.failed ? this.n.failed(r.tag) : this.n.done(r.tag, r.outcome, r.output, r.fuelUsed)));
      this.dispatch();
    };
    w.onerror = (e) => this.stop('calculation: ' + e.message);
    w.postMessage({ module: this.module });
    (this.openChannels ??= []).push(w);
    this.free.push(w);
  }

  dispatch() {
    while (this.free.length && this.queue.length) {
      const t = this.queue.shift();
      this.free.pop().postMessage(t, [t.input.buffer]);
    }
  }

  // Everything is computed: we add up, and compare with the known value.
  check() {
    const e = this.n.state();
    if (!e[8] || this.verifying) return;
    this.verifying = true;
    this.assemble().then(async (digits) => {
      const correct = digits.startsWith(this.config.expected);
      if (correct && !this.finished) {
        this.digits = digits;
        this.finished = true;
        if (this.n.state()[3]) await this.deposit().catch(() => {});
        setTimeout(() => this.stop(null), 5000); // time for the last receipts to go around
      } else if (!correct) {
        this.wrong = true;
        this.event(() => this.n.check_all());
      }
      this.follow();
    }).catch((x) => console.error(x)).finally(() => { this.verifying = false; });
  }

  async assemble() {
    const { instance: { exports: x } } = await WebAssembly.instantiate(this.module, {});
    const r = this.n.results();
    let s = r.slice(0, 16);
    for (let i = 16; i < r.length; i += 16) {
      x.fuel.value = 1n << 40n;
      const e = new Uint8Array(x.memory.buffer, x.in_ptr(), 32);
      e.set(s);
      e.set(r.subarray(i, i + 16), 16);
      x.fuse(16, 16);
      s = new Uint8Array(x.memory.buffer, x.out_ptr(), 16).slice();
    }
    return hex(s.reverse()).slice(-21); // 84 bits, 21 hexadecimal digits
  }

  follow() {
    const [nodes, cores, coordinators, root, children, participants, banned, refused, complete, control] = this.n.state();
    this.followed({
      nodes, cores, coordinators, root: !!root, children, participants, banned, refused, complete: !!complete,
      control: !!control, branch: !!root || this.connected(), grid: this.n.grid(), finished: !!this.finished,
      digits: this.digits, wrong: !!this.wrong, me: this.me,
    });
  }

  stop(error) {
    if (this.stopped) return;
    this.follow();
    this.stopped = true;
    this.tick?.terminate();
    for (const w of this.openChannels || []) w.terminate();
    for (const { pc } of this.links.values()) pc.close();
    if (error) this.followed({ error });
  }
}

// The description goes out in one piece, with the addresses found in 3 s at most.
async function description(pc) {
  if (pc.iceGatheringState !== 'complete') {
    await Promise.race([
      new Promise((ok) => pc.addEventListener('icegatheringstatechange', () => pc.iceGatheringState === 'complete' && ok())),
      sleep(3000),
    ]);
  }
  return pc.localDescription;
}

async function send(dc, o) {
  if (dc.readyState === 'connecting') await new Promise((ok) => { dc.addEventListener('open', ok, { once: true }); setTimeout(ok, 5000); });
  while (dc.readyState === 'open' && dc.bufferedAmount > 4 << 20) await sleep(20);
  if (dc.readyState === 'open') dc.send(o);
}

function enB64(o) {
  let s = '';
  for (let i = 0; i < o.length; i += 8192) s += String.fromCharCode(...o.subarray(i, i + 8192));
  return btoa(s);
}
const deB64 = (b) => Uint8Array.from(atob(b), (c) => c.charCodeAt(0));
