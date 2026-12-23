// Worker of the spike: runs an instrumented module, without imports.
let cache = {};
async function load(url) {
  if (!cache[url]) {
    const bytes = await (await fetch(url)).arrayBuffer();
    cache[url] = await WebAssembly.compile(bytes);
  }
  return cache[url];
}
function hex(u8) { let s = ''; for (const x of u8) s += x.toString(16).padStart(2, '0'); return s; }
async function runOnce(mod, a, b, fuel) {
  const inst = await WebAssembly.instantiate(mod, {});
  const ex = inst.exports;
  if (ex.fuel) ex.fuel.value = 1000n; // out_ptr consumes fuel too
  const ptr = ex.out_ptr();
  if (ex.fuel) ex.fuel.value = BigInt(fuel);
  let outcome = 0, out = new Uint8Array(0);
  try {
    const n = ex.run(0, BigInt(a), BigInt(b));
    out = new Uint8Array(ex.memory.buffer, ptr, n).slice();
  } catch (e) {
    const left = ex.fuel ? ex.fuel.value : 0n;
    outcome = left < 0n ? 1 : 2;
  }
  return { outcome, fuel_left: ex.fuel ? ex.fuel.value.toString() : '0', hex: hex(out) };
}
onmessage = async (ev) => {
  const m = ev.data;
  const mod = await load(m.url);
  if (m.kind === 'once') {
    const t = performance.now();
    const r = await runOnce(mod, m.a, m.b, m.fuel);
    r.wall = (performance.now() - t) / 1000;
    postMessage(r);
  } else if (m.kind === 'loop') {
    // throughput: loop of nucleons, one report per nucleon
    const inst = await WebAssembly.instantiate(mod, {});
    const ex = inst.exports;
    for (let i = 0; i < m.count; i++) {
      if (ex.fuel) ex.fuel.value = BigInt('9000000000000000000');
      const t = performance.now();
      ex.run(0, BigInt(m.a), BigInt(m.b));
      postMessage({ i, t0: performance.timeOrigin + t, dt: performance.now() - t });
    }
    postMessage({ done: true });
  }
};
