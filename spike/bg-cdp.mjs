// Spike 2, Chromium without Playwright (Playwright forces visibilityState=visible on all its tabs).
// Chromium started by hand with --remote-debugging-port, driven over raw CDP (Node's native WebSocket).
// Usage: node bg-cdp.mjs <port> <url_base> <fg_s> <bg_s> [--freeze]
const [port, base, fgS, bgS] = process.argv.slice(2);
const freeze = process.argv.includes('--freeze');
const sleep = (s) => new Promise((r) => setTimeout(r, s * 1000));
const j = async (path, method = 'GET') => (await fetch(`http://127.0.0.1:${port}${path}`, { method })).json();

function cdp(wsUrl) {
  const ws = new WebSocket(wsUrl);
  let id = 0; const pend = new Map();
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id && pend.has(m.id)) { pend.get(m.id)(m); pend.delete(m.id); } };
  const ready = new Promise((r) => (ws.onopen = r));
  const send = async (method, params = {}) => { await ready; const i = ++id; ws.send(JSON.stringify({ id: i, method, params })); return new Promise((r) => pend.set(i, r)); };
  const ev = async (expr) => (await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true })).result.result.value;
  return { send, ev, close: () => ws.close() };
}

const A = 100000, B = 100004;
const tabs = await j('/json/list');
const pa = cdp(tabs.find((t) => t.type === 'page').webSocketDebuggerUrl);
await pa.send('Page.navigate', { url: `${base}/index.html` });
await sleep(2);
await pa.ev(`startLoop('sink.wasm', ${A}, ${B}, 10000000)`);
const tStart = Date.now() / 1000;
await sleep(+fgS);
const tSwitch = Date.now() / 1000;
await j(`/json/new?${base}/index.html`, 'PUT'); // new tab in the foreground
await sleep(3);
const visAfter = await pa.ev('document.visibilityState');
await sleep(+bgS - 3);
const tEnd = Date.now() / 1000;
let frozen = null;
if (freeze) {
  // lifecycle freeze (what Chrome does to a resource-hungry hidden tab in Energy Saver mode)
  await pa.send('Page.setWebLifecycleState', { state: 'frozen' });
  await sleep(30);
  await pa.send('Page.setWebLifecycleState', { state: 'active' });
  await sleep(5);
}
const samples = await pa.ev('samples');
const ticks = await pa.ev('ticks');
const vis = await pa.ev('vis');
const win = (t0, t1) => { const s = samples.filter((x) => 'dt' in x && x.t0 / 1000 >= t0 && x.t0 / 1000 < t1); return [+(s.length / (t1 - t0)).toFixed(3), s.length ? +(s.reduce((a, x) => a + x.dt, 0) / s.length).toFixed(1) : 0]; };
const tick = (t0, t1) => +(ticks.filter((t) => t / 1000 >= t0 && t / 1000 < t1).length / (t1 - t0) * 60).toFixed(1);
const res = {
  browser: (await j('/json/version')).Browser, visAfter, vis,
  fg: win(tStart + 5, tSwitch), bg_first_60s: win(tSwitch + 3, tSwitch + 63),
  bg_after_5min: +bgS > 330 ? win(tSwitch + 300, tEnd) : null,
  page_timer_per_min_fg: tick(tStart + 5, tSwitch),
  page_timer_per_min_bg_after_5min: +bgS > 330 ? tick(tSwitch + 300, tEnd) : null,
  series_per_30s: [],
};
if (freeze) { res.frozen_30s = win(tEnd + 1, tEnd + 29); res.after_unfreeze = win(tEnd + 31, tEnd + 35); }
for (let t = tStart; t + 30 < Date.now() / 1000; t += 30) res.series_per_30s.push(win(t, t + 30)[0]);
console.log(JSON.stringify(res));
(await import('node:fs')).writeFileSync(process.env.DUMP || '/dev/null', JSON.stringify({ tStart, tSwitch, tEnd, samples, ticks }));
pa.close();
process.exit(0);
