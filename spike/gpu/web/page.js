// Browser side of the GPU trial. Same shaders, same inputs, same hash as src/main.rs.
const $ = (id) => document.getElementById(id);
const log = (s) => { $('log').value += s + '\n'; };
const runs = Number(new URLSearchParams(location.search).get('runs')) || 5;
const only = new URLSearchParams(location.search).get('only') || '';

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

// f32 reference: each product and each sum rounded to f32, in k order, as in src/main.rs.
function reference(n, ab, bb) {
  const a = new Float32Array(ab.buffer), b = new Float32Array(bb.buffer), out = new Float32Array(n * n);
  for (let i = 0; i < n; i++) for (let k = 0; k < n; k++) {
    const x = a[i * n + k], line = i * n, from = k * n;
    for (let j = 0; j < n; j++) out[line + j] = Math.fround(out[line + j] + Math.fround(x * b[from + j]));
  }
  return new Uint32Array(out.buffer);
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
  return `${n}/${out.length} differ, max ${ulp} ulp, max abs ${abs.toExponential(2)}`;
}

async function run(device, src, a, b, params, groups) {
  const U = GPUBufferUsage, size = a.byteLength;
  const buffer = (size, usage) => device.createBuffer({ size, usage });
  const ba = buffer(size, U.STORAGE | U.COPY_DST), bb = buffer(size, U.STORAGE | U.COPY_DST);
  const bo = buffer(size, U.STORAGE | U.COPY_SRC), bp = buffer(16, U.UNIFORM | U.COPY_DST);
  const back = buffer(size, U.MAP_READ | U.COPY_DST);
  const pipeline = await device.createComputePipelineAsync({
    layout: 'auto', compute: { module: device.createShaderModule({ code: src }), entryPoint: 'main' },
  });
  const group = device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: [ba, bb, bo, bp].map((buffer, binding) => ({ binding, resource: { buffer } })),
  });
  device.queue.writeBuffer(bp, 0, new Uint32Array(params));
  const times = [];
  let out;
  for (let i = 0; i <= runs; i++) {
    const t = performance.now();
    device.queue.writeBuffer(ba, 0, a);
    device.queue.writeBuffer(bb, 0, b);
    const enc = device.createCommandEncoder(), pass = enc.beginComputePass();
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, group);
    pass.dispatchWorkgroups(...groups);
    pass.end();
    enc.copyBufferToBuffer(bo, 0, back, 0, size);
    device.queue.submit([enc.finish()]);
    await back.mapAsync(GPUMapMode.READ);
    out = new Uint32Array(back.getMappedRange().slice(0));
    back.unmap();
    if (i > 0) times.push(performance.now() - t); // the first run warms up
  }
  for (const x of [ba, bb, bo, bp, back]) x.destroy();
  return [out, times.sort((x, y) => x - y)[times.length >> 1]];
}

function cases() {
  const list = [];
  for (const type of ['u32', 'f32']) for (const n of [512, 1024, 2048]) {
    list.push({ name: `matmul-${type}-${n}`, n, type, src: SHADERS.matmul.replaceAll('__T__', type),
      make: () => (type === 'f32' ? [floats(n * n, 1), floats(n * n, 2)] : [words(n * n, 1), words(n * n, 2)]),
      params: [n, n / 4, 0, 0], groups: [Math.ceil(n / 32), Math.ceil(n / 8)] });
  }
  const len = 1 << 18;
  list.push({ name: 'mix-u32', type: 'u32', src: SHADERS.mix, make: () => [words(len, 3), words(len, 4)],
    params: [len, 2048, 0, 0], groups: [len / 64, 1] });
  return list.filter((c) => c.name.includes(only));
}

async function main() {
  $('log').value = '';
  log(`# browser, median of ${runs}\n# ${navigator.userAgent}`);
  if (!navigator.gpu) return 'No WebGPU in this browser';
  const adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
  if (!adapter) return 'No usable graphics card';
  const i = adapter.info || {};
  log(`## ${[i.vendor, i.architecture, i.device, i.description].filter(Boolean).join(' | ')}`);
  const device = await adapter.requestDevice();
  let trouble = '';
  device.addEventListener('uncapturederror', (e) => { trouble = e.error.message; });
  device.lost.then((e) => { trouble = `device lost: ${e.message}`; });
  let wrong = 0;
  for (const c of cases()) {
    $('state').textContent = c.name;
    const [a, b] = c.make();
    const [out, ms] = await run(device, c.src, a, b, c.params, c.groups);
    if (trouble) throw new Error(trouble);
    const h = hash(out), same = h === EXPECTED[c.name];
    let verdict = same ? 'identical' : 'DIFFERENT';
    if (c.type === 'f32') {
      verdict = same ? 'same bits as the CPU' : 'other bits than the CPU';
      if (!same && c.n <= 1024) verdict += `, ${drift(out, reference(c.n, a, b))}`;
    } else if (!same) wrong++;
    log(`GPU | ${c.name} | ${h} | ${ms.toFixed(1)} ms | ${verdict}`);
    await new Promise((ok) => setTimeout(ok));
  }
  return wrong ? `FAIL: ${wrong} integer results differ` : 'Done: integers identical';
}

$('go').onclick = async () => {
  $('go').disabled = true;
  let end;
  try { end = await main(); } catch (e) { end = `Error: ${e.message}`; }
  log(end);
  $('state').textContent = end;
  $('go').disabled = false;
  $('copy').disabled = false;
};
$('copy').onclick = async () => {
  $('log').select();
  await navigator.clipboard.writeText($('log').value);
  $('state').textContent = 'Copied';
};
