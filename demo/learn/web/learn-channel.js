// Channel of the training: a Web Worker that scores variants of the weights (design § 4.9),
// with the tab's own wasm (the bytes checked by the page against the work order).
// The scores are integers: every browser and every computer gives the same ones.
import init, { learn_scores } from './nuclear_tab.js';

let ready = null;
let text = null;
let settings = null;

onmessage = async ({ data: m }) => {
  if (m.wasm) {
    ({ text, settings } = m);
    ready = init({ module_or_path: m.wasm }).catch((e) => postMessage({ error: 'channel: ' + e.message }));
    return;
  }
  await ready;
  const { tag, task, a, b } = m;
  const round = new DataView(task.buffer, task.byteOffset).getUint32(0, true);
  try {
    const output = learn_scores(task.subarray(8), text, settings, round, a, b);
    postMessage({ tag, outcome: 0, output }, [output.buffer]);
  } catch (e) {
    postMessage({ tag, failed: e.message });
  }
};
