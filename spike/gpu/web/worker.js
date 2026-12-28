// One CPU thread of the trial. It picks bands from a shared counter until none is left.
let cpu;
const view = (which, len) => new Uint32Array(cpu.memory.buffer, cpu.pointer(which), len);

onmessage = async ({ data: m }) => {
  if (m.module) {
    cpu = (await WebAssembly.instantiate(m.module)).exports;
  } else if (m.a) {
    cpu.prepare(m.a.length, m.band);
    view(0, m.a.length).set(m.a);
    view(1, m.b.length).set(m.b);
  } else {
    const parts = [], next = new Int32Array(m.next);
    for (let i; (i = Atomics.add(next, 0, 1)) < m.bands;) {
      cpu[m.work](m.n, i);
      parts.push([i, view(2, m.band).slice()]);
    }
    return postMessage(parts);
  }
  postMessage('ready');
};
