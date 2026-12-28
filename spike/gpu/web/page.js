// Browser side of the GPU trial. Same shaders, same inputs, same hash as src/main.rs; the CPU side is
// src/kernel.rs compiled to WASM, on every core the browser announces.
import { SHADERS, EXPECTED } from './data.js';

const $ = (id) => document.getElementById(id);
const query = new URLSearchParams(location.search);
const RUNS = Number(query.get('runs')) || 5;
const ONLY = query.get('only') || '';
const DECIDES = 'matmul-u32-2048';
const threads = navigator.hardwareConcurrency || 4;
const median = (t) => t.sort((x, y) => x - y)[t.length >> 1];

function word(i, seed) {
  let x = Math.imul(i, 0x9E3779B9) ^ seed;
  x = Math.imul(x ^ (x >>> 16), 0x85EBCA6B);
  x = Math.imul(x ^ (x >>> 13), 0xC2B2AE35);
  return (x ^ (x >>> 16)) >>> 0;
}
const words = (n, seed) => Uint32Array.from({ length: n }, (_, i) => word(i, seed));
const floats = (n, seed) => new Uint32Array(
  Float32Array.from({ length: n }, (_, i) => (word(i, seed) >>> 8) / 8388608 - 1).buffer);

function hash(v) {
  let h = 0x811C9DC5, g = 0x12345678;
  for (const x of v) {
    h = Math.imul(h ^ x, 0x01000193); h ^= h >>> 15;
    g = Math.imul(g ^ x, 0x85EBCA6B); g ^= g >>> 13;
  }
  return [h, g].map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
}

const key = (x) => (x >>> 31 ? -(x & 0x7FFFFFFF) : x);
function drift(out, ref) {
  const fo = new Float32Array(out.buffer), fr = new Float32Array(ref.buffer);
  let n = 0, ulp = 0, abs = 0;
  for (let i = 0; i < out.length; i++) {
    if (out[i] !== ref[i]) n++;
    ulp = Math.max(ulp, Math.abs(key(out[i]) - key(ref[i])));
    abs = Math.max(abs, Math.abs(fo[i] - fr[i]));
  }
  return `${(100 * n / out.length).toFixed(1)}% of values differ, at most ${ulp} ulp, ${abs.toExponential(1)}`;
}

// The computation is submitted in `parts`: a phone or a PC resets a card held too long by one submission.
async function runGpu(device, c, a, b) {
  const U = GPUBufferUsage, size = a.byteLength;
  const buffer = (size, usage) => device.createBuffer({ size, usage });
  const ba = buffer(size, U.STORAGE | U.COPY_DST), bb = buffer(size, U.STORAGE | U.COPY_DST);
  const bo = buffer(size, U.STORAGE | U.COPY_SRC), bp = buffer(16, U.UNIFORM | U.COPY_DST);
  const back = buffer(size, U.MAP_READ | U.COPY_DST);
  const pipeline = await device.createComputePipelineAsync({
    layout: 'auto', compute: { module: device.createShaderModule({ code: c.src }), entryPoint: 'main' },
  });
  const group = device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: [ba, bb, bo, bp].map((buffer, binding) => ({ binding, resource: { buffer } })),
  });
  const times = [];
  let out;
  for (let i = 0; i <= RUNS; i++) {
    const t = performance.now();
    device.queue.writeBuffer(ba, 0, a);
    device.queue.writeBuffer(bb, 0, b);
    for (let part = 0; part < c.parts; part++) {
      device.queue.writeBuffer(bp, 0, new Uint32Array([...c.params, part * c.offset, 0]));
      const enc = device.createCommandEncoder(), pass = enc.beginComputePass();
      pass.setPipeline(pipeline);
      pass.setBindGroup(0, group);
      pass.dispatchWorkgroups(...c.groups);
      pass.end();
      if (part === c.parts - 1) enc.copyBufferToBuffer(bo, 0, back, 0, size);
      device.queue.submit([enc.finish()]);
    }
    await back.mapAsync(GPUMapMode.READ);
    out = new Uint32Array(back.getMappedRange().slice(0));
    back.unmap();
    if (i > 0) times.push(performance.now() - t); // the first run warms up
  }
  for (const x of [ba, bb, bo, bp, back]) x.destroy();
  return [out, median(times)];
}

let workers;
const everyWorker = (message) => Promise.all(workers.map((w) => new Promise((ok, no) => {
  w.onmessage = (e) => ok(e.data);
  w.onerror = (e) => no(new Error(e.message || 'CPU worker failed'));
  w.postMessage(message);
})));
async function startCpu() {
  if (workers) return;
  const module = await WebAssembly.compileStreaming(fetch('cpu.wasm'));
  // Fetched once: a request per thread would hit the limit of the server.
  const code = URL.createObjectURL(await (await fetch('worker.js')).blob());
  workers = Array.from({ length: threads }, () => new Worker(code));
  await everyWorker({ module });
}
async function runCpu(c, a, b) {
  const bands = a.length / c.band, times = [], next = new SharedArrayBuffer(4);
  const shared = (v) => { const s = new Uint32Array(new SharedArrayBuffer(v.byteLength)); s.set(v); return s; };
  await everyWorker({ a: shared(a), b: shared(b), band: c.band });
  let parts;
  for (let i = 0; i <= RUNS; i++) {
    new Int32Array(next)[0] = 0;
    const t = performance.now();
    parts = await everyWorker({ work: c.work, n: c.n, band: c.band, bands, next });
    if (i > 0) times.push(performance.now() - t);
  }
  const out = new Uint32Array(a.length);
  for (const [i, v] of parts.flat()) out.set(v, i * c.band);
  return [out, median(times)];
}

function cases() {
  const list = [];
  for (const type of ['u32', 'f32']) for (const [n, parts] of [[512, 1], [1024, 2], [2048, 8]]) {
    const make = type === 'f32' ? floats : words;
    list.push({ name: `matmul-${type}-${n}`, type, n, work: `matmul_${type}`,
      label: `${type === 'u32' ? 'Integers' : 'Decimals'}, ${n} × ${n}`, band: 16 * n,
      src: SHADERS.matmul.replaceAll('__T__', type), make: () => [make(n * n, 1), make(n * n, 2)],
      params: [n, n / 4], parts, offset: n / 4 / parts, groups: [n / 32, n / 32 / parts] });
  }
  const len = 1 << 18, parts = 8;
  list.push({ name: 'mix-u32', type: 'u32', n: len, label: 'Mixed integer operations', work: 'mix', band: 4096, src: SHADERS.mix,
    make: () => [words(len, 3), words(len, 4)],
    params: [len, 2048], parts, offset: len / 64 / parts, groups: [len / 64 / parts, 1] });
  return list.filter((c) => c.name.includes(ONLY));
}

// WebGPU only gives the family of the card in most browsers; WebGL usually gives its model.
function cardName(adapter) {
  const i = adapter.info || {};
  const gl = document.createElement('canvas').getContext('webgl', { powerPreference: 'high-performance' });
  const ext = gl?.getExtension('WEBGL_debug_renderer_info');
  const model = gl?.getParameter(ext ? ext.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
  gl?.getExtension('WEBGL_lose_context')?.loseContext();
  return [i.vendor, i.architecture, i.device, i.description, model].filter(Boolean).join(' | ')
    .replace(/[^\x20-\x7e]/g, '').slice(0, 200) || 'unknown';
}
// Name and major version only: the full user agent says more than needed.
function browserName(ua = navigator.userAgent) {
  const v = (re) => ua.match(re)?.[1];
  const apple = /iPhone|iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1) ? ' iOS' : '';
  const mobile = /Android/.test(ua) ? ' Android' : apple;
  for (const [name, re] of [['Edge', /Edg\w*\/(\d+)/], ['Opera', /OPR\/(\d+)/], ['Samsung Internet', /SamsungBrowser\/(\d+)/],
    ['Firefox', /(?:Firefox|FxiOS)\/(\d+)/], ['Chrome', /(?:Chrome|CriOS)\/(\d+)/], ['Safari', /Version\/(\d+).*Safari/]]) {
    if (v(re)) return `${name}${mobile} ${v(re)}`;
  }
  return 'other';
}

let result;
const say = (text, kind = '') => { $('state').textContent = text; $('state').className = kind; };
const time = (ms) => (ms < 1000 ? `${ms.toFixed(1)} ms` : `${(ms / 1000).toFixed(2)} s`);

// Plates: SIDE x SIDE tiles, each coloured by the xor of all the values of its part of the result.
const SIDE = 32, COLOURS = ['#17392e', '#1f5a46', '#2f7a5f', '#1a4537', '#8fb5a4', '#a9c2b6', '#f3efe2', '#ff7a59'];
const EMPTY = new Array(SIDE * SIDE).fill('#16332a');
function tiles(out) {
  const n = Math.sqrt(out.length), step = n / SIDE, sum = new Uint32Array(SIDE * SIDE);
  for (let y = 0; y < n; y++) {
    const line = Math.floor(y / step) * SIDE;
    for (let x = 0; x < n; x++) sum[line + Math.floor(x / step)] ^= out[y * n + x];
  }
  return Array.from(sum, (v) => COLOURS[Math.imul(v ^ (v >>> 15), 0x9E3779B9) >>> 29]);
}
function paint(id, colours, from = 0, to = colours.length) {
  const canvas = $(id), g = canvas.getContext('2d'), t = canvas.width / SIDE;
  for (let i = from; i < to; i++) {
    g.fillStyle = colours[i];
    g.fillRect((i % SIDE) * t, Math.floor(i / SIDE) * t, t - 2, t - 2);
  }
}
const calm = matchMedia('(prefers-reduced-motion: reduce)');
// Only between measurements: drawing during one would slow both sides down.
async function replay(gpu, cpu, gpuMs, cpuMs, length) {
  const sides = [['gpu', tiles(gpu), gpuMs], ['cpu', tiles(cpu), cpuMs]], slowest = Math.max(gpuMs, cpuMs);
  for (const [id] of sides) { paint(id, EMPTY); $(`${id}-ms`).textContent = ''; }
  const start = performance.now(), done = [0, 0];
  for (let over = false; !over;) {
    // The timer keeps things moving when the page is hidden, where frames stop.
    await new Promise((ok) => { const t = setTimeout(ok, 200); requestAnimationFrame(() => { clearTimeout(t); ok(); }); });
    const past = calm.matches || document.hidden ? 1 : Math.min(1, (performance.now() - start) / length);
    sides.forEach(([id, colours, ms], i) => {
      const to = Math.min(colours.length, Math.floor(colours.length * past * slowest / ms));
      paint(id, colours, done[i], to);
      if (to === colours.length) $(`${id}-ms`).textContent = time(ms);
      done[i] = to;
    });
    over = past === 1;
  }
}

function bar(ms, slowest, kind) {
  const line = document.createElement('span'), svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const rect = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
  rect.setAttribute('width', `${Math.max(0.5, 100 * ms / slowest)}%`);
  rect.setAttribute('height', '100%');
  rect.setAttribute('class', kind);
  svg.setAttribute('aria-hidden', 'true');
  svg.append(rect);
  line.append(svg, `${kind === 'fast' ? 'GPU' : 'CPU'} ${time(ms)}`);
  return line;
}
function row(c, gpuMs, cpuMs, verdict, bad) {
  const li = document.createElement('li'), cell = (name, ...inside) => {
    const x = document.createElement('div');
    x.className = name;
    x.append(...inside);
    return x;
  };
  const slowest = Math.max(gpuMs, cpuMs);
  li.className = bad ? 'bad' : '';
  li.append(cell('name', c.label), cell('bars', bar(gpuMs, slowest, 'fast'), bar(cpuMs, slowest, 'slow')),
    cell('ratio', `×${(cpuMs / gpuMs).toFixed(1)}`), cell('verdict', verdict));
  $('rows').append(li);
}

async function main() {
  $('rows').replaceChildren();
  $('after').hidden = true;
  result = null;
  if (!navigator.gpu) return ['This browser has no WebGPU. Try a recent Chrome, Edge or Safari.', 'bad'];
  if (!globalThis.crossOriginIsolated) return ['Shared memory is off in this browser, the processor cannot be measured.', 'bad'];
  const adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
  if (!adapter) return ['No usable graphics card.', 'bad'];
  const device = await adapter.requestDevice();
  let trouble = '';
  device.addEventListener('uncapturederror', (e) => { trouble = e.error.message; });
  device.lost.then((e) => { trouble ||= `the graphics card stopped: ${e.message}`; });
  result = { gpu: cardName(adapter), browser: browserName(), cases: [] };
  $('machine').textContent = `${result.gpu}, ${result.browser}, ${threads} CPU threads`;
  await startCpu();
  let wrong = 0, ratio = 0, final;
  const list = cases();
  for (const [i, c] of list.entries()) {
    say(`Measuring ${i + 1} of ${list.length}`);
    $('gpu-hash').textContent = $('cpu-hash').textContent = '';
    await new Promise((ok) => setTimeout(ok, 50)); // lets the text show before the machine gets busy
    const [a, b] = c.make();
    const [gpu, gpuMs] = await runGpu(device, c, a, b);
    if (trouble) throw new Error(trouble);
    const [cpu, cpuMs] = await runCpu(c, a, b);
    const g = hash(gpu), h = hash(cpu), good = EXPECTED[c.name];
    const bad = h !== good || (c.type === 'u32' && g !== good);
    if (bad) wrong++;
    if (c.name === DECIDES) ratio = cpuMs / gpuMs;
    if (c.name === DECIDES || !final) final = [gpu, cpu, gpuMs, cpuMs, g, h];
    const verdict = h !== good ? 'CPU DIFFERENT' : g === good ? 'identical' : c.type === 'u32' ? 'GPU DIFFERENT' : drift(gpu, cpu);
    result.cases.push({ name: c.name, gpu: g, cpu: h, gpu_ms: +gpuMs.toFixed(2), cpu_ms: +cpuMs.toFixed(2) });
    await replay(gpu, cpu, gpuMs, cpuMs, 900);
    $('gpu-hash').textContent = g;
    $('cpu-hash').textContent = h;
    row(c, gpuMs, cpuMs, verdict, bad);
  }
  device.destroy();
  const [gpu, cpu, gpuMs, cpuMs, g, h] = final;
  $('gpu-hash').textContent = g;
  $('cpu-hash').textContent = h;
  await replay(gpu, cpu, gpuMs, cpuMs, 2500);
  if (wrong) return [`${wrong} result(s) differ from the expected ones. That is precisely what we are looking for: please send it.`, 'bad'];
  if (!ratio) return ['Every integer matches.'];
  return [ratio >= 1 ? `Your graphics card runs at ${ratio.toFixed(1)} times the speed of your processor, and every integer matches.`
    : `Here the graphics card is the slower one, at ${ratio.toFixed(1)} times the speed of the processor. Every integer matches.`];
}

$('go').onclick = async () => {
  $('go').disabled = true;
  let end;
  const awake = await navigator.wakeLock?.request('screen').catch(() => null); // a phone would sleep during the run
  try { end = await main(); } catch (e) { end = [`Error: ${e.message}`, 'bad']; }
  awake?.release();
  say(...end);
  if (result?.cases.length) {
    $('payload').textContent = JSON.stringify(result, null, 1);
    $('send').disabled = false;
    $('sent').textContent = '';
    $('after').hidden = false;
  }
  $('go').textContent = 'Run again';
  $('go').disabled = false;
};
$('send').onclick = async () => {
  $('send').disabled = true;
  $('sent').textContent = 'Sending…';
  try {
    const r = await fetch('result', { method: 'POST', body: JSON.stringify(result) });
    if (!r.ok) throw new Error(`refused (${r.status})`);
    $('sent').textContent = 'Sent, thank you. Know someone with another graphics card? Invite them.';
  } catch (e) {
    $('sent').textContent = `Not sent: ${e.message}`;
    $('send').disabled = false;
  }
};
// Whoever has the link can pass it on: same link for everyone.
for (const button of document.querySelectorAll('.invite')) button.onclick = async () => {
  const url = location.origin + location.pathname, where = $(button.closest('main') ? 'sent' : 'invited');
  try {
    if (navigator.share) await navigator.share({ title: document.title, text: 'Lend your graphics card for two minutes?', url });
    else {
      await navigator.clipboard.writeText(url);
      where.textContent = 'Link copied. Paste it to whoever you want to invite.';
    }
  } catch (e) {
    if (e.name !== 'AbortError') where.textContent = 'Copy the address of this page to invite someone.';
  }
};
paint('gpu', EMPTY);
paint('cpu', EMPTY);
$('go').disabled = false;
