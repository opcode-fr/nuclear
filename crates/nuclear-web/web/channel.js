// Channel of the browser gluon: a Web Worker that executes nucleons.
//
// Same canonical sequence as nuclear-exec (native, wasmtime), otherwise the fuel
// consumed differs and the pion with it: fuel = fuel_max, in_ptr, out_ptr, copy of
// the input, fuel = fuel_max, run; fuel_used = fuel_max - fuel; a trap with
// fuel < 0 is OutOfFuel, otherwise Trap, with an empty output.
//
// Only possible difference with wasmtime: memory. wasmtime refuses to let it grow
// beyond mem_max, the browser has no way to forbid it; if it goes over, the channel
// returns a failure (no pion, the lease will expire) rather than a pion that the
// native side might not have returned.
'use strict';

const PAGE = 65536;
const OUTPUT_MAX = 64 * 1024; // nuclear_exec::OUTPUT_MAX
const I64_MAX = (1n << 63n) - 1n;
const OK = 0, OUT_OF_FUEL = 1, TRAP = 2;

let module = null;

onmessage = (ev) => {
  const m = ev.data;
  if (m.module) {
    try {
      const mod = new WebAssembly.Module(m.module);
      if (WebAssembly.Module.imports(mod).length !== 0) throw new Error("a module has no imports");
      module = mod;
    } catch (e) {
      postMessage({ error: 'module rejected: ' + e.message });
    }
    return;
  }
  const r = execute(m);
  postMessage(r, r.output ? [r.output.buffer] : []);
};

function execute({ tag, input, a, b, fuelMax, memMax }) {
  const trap = (fuelUsed) => ({ tag, outcome: TRAP, output: new Uint8Array(0), fuelUsed });
  const failed = (reason) => ({ tag, failed: reason });
  const limit = memMax * PAGE;
  const fmax = fuelMax > I64_MAX ? I64_MAX : fuelMax;
  let ex;
  try {
    ex = new WebAssembly.Instance(module, {}).exports;
  } catch {
    return trap(0n);
  }
  const { fuel, memory } = ex;
  if (!(fuel instanceof WebAssembly.Global) || !(memory instanceof WebAssembly.Memory)) return trap(0n);
  // wasmtime rejects the instance if its initial memory exceeds mem_max.
  if (memory.buffer.byteLength > limit) return trap(0n);
  let inPtr, outPtr;
  try {
    fuel.value = fmax;
    inPtr = ex.in_ptr() >>> 0;
    outPtr = ex.out_ptr() >>> 0;
  } catch {
    return trap(0n);
  }
  if (inPtr + input.length > memory.buffer.byteLength) return trap(0n);
  new Uint8Array(memory.buffer, inPtr, input.length).set(input);
  fuel.value = fmax;
  let n, trapped = false;
  try {
    n = ex.run(input.length, a, b) >>> 0;
  } catch {
    trapped = true;
  }
  const rest = fuel.value;
  const fuelUsed = BigInt.asUintN(64, fmax - rest);
  if (memory.buffer.byteLength > limit) return failed('memory beyond mem_max');
  if (trapped) {
    return { tag, outcome: rest < 0n ? OUT_OF_FUEL : TRAP, output: new Uint8Array(0), fuelUsed };
  }
  if (n > OUTPUT_MAX || outPtr + n > memory.buffer.byteLength) return trap(fuelUsed);
  return { tag, outcome: OK, output: new Uint8Array(memory.buffer, outPtr, n).slice(), fuelUsed };
}
