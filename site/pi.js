// "Be a gluon": the real module (fixtures/pi-spike1.wasm) in the real channel of the
// browser gluon (crates/nuclear-web/web/channel.js). This page only stands in for the
// network: it cuts the range, hands out the slices and fuses the results.
import { stage, still, count, $, GLUON, NUCLEON, PION, PHOTON, LINE, TAU } from './stage.js';

const N = 10000, GRAIN = 20, SLICE_MAX = 1000, TARGET = .5; // digits, digits, digits, seconds
const MEMORY = 64, FUEL = (1n << 63n) - 1n, DIGESTS = 16; // pages, instructions, bytes after the digits
// SHA-256 of the 10,000 digits computed another way: Machin's formula, in integers.
const EXPECTED = '200a62bf0516d42010f6b8cd4cfec10ed05b8e247932fcb9d62c5974047fc14e';
const COLORS = [GLUON, NUCLEON, PION, PHOTON];

const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const cost = (a, b) => (b - a) * ((a + b) / 2 + 30); // the digit at position n takes about n steps

export function beAGluon() {
  const go = $('pi-go'), status = $('pi-status'), detail = $('pi-detail'), text = $('pi-digits'), box = $('cores'), canvas = $('pi-plate');
  const cores = Math.max(1, navigator.hardwareConcurrency || 2), half = Math.max(1, Math.floor(cores / 2));
  for (const [n, label] of new Map([[1, 'one core'], [half, half > 1 ? `half (${half})` : 'one core'], [cores, cores > 1 ? `all ${cores}` : 'one core']])) {
    const l = document.createElement('label'), r = Object.assign(document.createElement('input'), { type: 'radio', name: 'cores', value: n, checked: n === half });
    l.append(r, label); box.append(l);
  }

  const digits = new Int8Array(N).fill(-1), owner = new Uint8Array(N);
  let module = null, channels = [], results = [], next = 0, done = 0, started = 0, fuel = 0n, running = false, fresh = [];

  const size = () => { canvas.style.height = `${canvas.clientWidth * (canvas.clientWidth > 640 ? .4 : 1)}px`; };
  size(); addEventListener('resize', size);
  const wake = stage(canvas, (c, w, h, dt) => {
    const nx = w > 640 ? 160 : 100, ny = Math.ceil(N / nx), sx = w / nx, sy = h / ny, R = Math.min(sx, sy) * .56;
    const X = (i) => (i % nx + .5) * sx, Y = (i) => (Math.floor(i / nx) + .5) * sy;
    c.fillStyle = LINE;
    for (let i = 0; i < N; i++) if (digits[i] < 0) c.fillRect(X(i) - .8, Y(i) - .8, 1.6, 1.6);
    COLORS.forEach((color, k) => {
      c.fillStyle = color; c.beginPath();
      for (let i = 0; i < N; i++) {
        if (digits[i] < 0 || owner[i] % COLORS.length !== k) continue;
        const r = R * (.22 + .78 * digits[i] / 15);
        c.moveTo(X(i) + r, Y(i)); c.arc(X(i), Y(i), r, 0, TAU);
      }
      c.fill();
    });
    fresh = still() ? [] : fresh.filter((s) => (s.t += dt) < .5); // slices that have just landed
    c.fillStyle = '#fff';
    for (const s of fresh) {
      c.globalAlpha = .55 * (1 - s.t / .5);
      for (let i = s.a; i < s.b; i++) c.fillRect(X(i) - sx / 2, Y(i) - sy / 2, sx, sy);
    }
    c.globalAlpha = 1;
    return fresh.length > 0;
  });

  // As in the scheduler (design § 4.4): a slice follows the measured speed of its
  // channel, and never more than doubles.
  function hand(ch) {
    if (next >= N) return;
    let n = GRAIN;
    if (ch.speed) while (n < Math.min(SLICE_MAX, 2 * ch.size) && cost(next, next + n + GRAIN) <= ch.speed * TARGET) n += GRAIN;
    ch.size = n; ch.a = next; ch.b = next = Math.min(N, next + n); ch.at = performance.now();
    ch.worker.postMessage({ tag: ch.a, input: new Uint8Array(0), a: BigInt(ch.a), b: BigInt(ch.b), fuelMax: FUEL, memMax: MEMORY });
  }

  function landed(ch, r) {
    if (!running) return;
    if (r.error || r.failed || r.outcome !== 0) return stop(`Your browser could not run the module (${r.error || r.failed || 'it stopped early'}).`);
    const s = (performance.now() - ch.at) / 1000, { a, b } = ch;
    ch.speed = cost(a, b) / Math.max(s, .001);
    fuel += r.fuelUsed;
    const h = hex(r.output.subarray(0, r.output.length - DIGESTS));
    for (let i = a; i < b; i++) { digits[i] = parseInt(h[i - a], 16); owner[i] = ch.id; }
    results.push({ a, b, output: r.output });
    fresh.push({ a, b, t: 0 });
    done += b - a;
    text.textContent = `…${h}…`;
    status.textContent = `${count(done)} of ${count(N)} digits`;
    detail.textContent = `Last piece: digits ${count(a + 1)} to ${count(b)}, in ${s.toFixed(2)} s, on core ${ch.id + 1}.`;
    wake();
    if (done === N) finish().catch((e) => stop(`Something broke: ${e.message}.`)); else hand(ch);
  }

  async function finish() {
    const s = (performance.now() - started) / 1000, n = channels.length;
    end();
    // Fusion, by the module itself: neighbours two by two.
    const { exports: m } = await WebAssembly.instantiate(await WebAssembly.compile(module), {});
    const fuse = (l, r) => {
      m.fuel.value = FUEL; // first: even in_ptr burns some
      const input = new Uint8Array(m.memory.buffer, m.in_ptr(), l.length + r.length);
      input.set(l); input.set(r, l.length);
      const length = m.fuse(l.length, r.length);
      return new Uint8Array(m.memory.buffer, m.out_ptr(), length).slice();
    };
    let level = results.sort((x, y) => x.a - y.a).map((r) => r.output);
    while (level.length > 1) {
      const up = [];
      for (let i = 0; i < level.length; i += 2) up.push(i + 1 < level.length ? fuse(level[i], level[i + 1]) : level[i]);
      level = up;
    }
    const answer = level[0].subarray(0, level[0].length - DIGESTS);
    let check = 'This browser could not check them.';
    if (globalThis.crypto?.subtle) {
      const same = hex(new Uint8Array(await crypto.subtle.digest('SHA-256', answer))) === EXPECTED;
      check = same ? 'The digits match those computed by a different method.' : 'The digits are not the expected ones. That is a bug: please tell us.';
      canvas.dataset.checked = same; // read by ci/site.py
    }
    text.textContent = `3.${hex(answer)}`;
    status.textContent = `You were a gluon. ${count(N)} digits of π in ${s.toFixed(1)} s, on ${n === 1 ? 'one core' : `${n} cores`}.`;
    detail.textContent = `${count(results.length)} pieces, ${(Number(fuel) / 1e9).toFixed(1)} billion instructions, joined into one answer. ${check}`;
  }

  const lock = (on) => { for (const i of box.querySelectorAll('input')) i.disabled = on; };
  function end() {
    for (const c of channels) c.worker.terminate();
    channels = []; running = false; lock(false);
    go.textContent = 'Do it again';
  }
  function stop(problem) {
    end();
    status.textContent = problem || `You left after ${count(done)} digits.`;
    detail.textContent = problem ? '' : 'In a network, the pieces you had not finished would go to someone else.';
  }

  go.addEventListener('click', async () => {
    if (running) return stop();
    running = true; lock(true);
    go.textContent = 'Stop';
    digits.fill(-1); results = []; fresh = []; next = done = 0; fuel = 0n;
    delete canvas.dataset.checked;
    status.textContent = 'Starting…'; detail.textContent = text.textContent = ''; wake();
    try {
      if (!module) {
        const r = await fetch('pi.wasm');
        if (!r.ok) throw new Error(`error ${r.status}`);
        module = await r.arrayBuffer();
      }
    } catch (e) { return stop(`The module did not load (${e.message}).`); }
    if (!running || channels.length) return;
    started = performance.now();
    channels = Array.from({ length: +box.querySelector('input:checked').value }, (_, id) => {
      const ch = { id, worker: new Worker('channel.js'), speed: 0, size: GRAIN };
      ch.worker.onmessage = (e) => landed(ch, e.data);
      ch.worker.onerror = () => { if (running) stop('Your browser refused to start a worker.'); };
      ch.worker.postMessage({ module });
      return ch;
    });
    for (const ch of channels) hand(ch);
  });
  go.disabled = false;
}
