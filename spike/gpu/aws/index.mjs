// The whole server of the GPU trial: hands out the page behind a private link, keeps the results people send.
// A result is one log line, rebuilt field by field: nothing else from the request is kept.
import { createHash, timingSafeEqual } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';

const TYPES = { html: 'text/html; charset=utf-8', js: 'text/javascript; charset=utf-8', css: 'text/css; charset=utf-8', wasm: 'application/wasm' };
const HEADERS = {
  'content-security-policy': "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'; style-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  // Cross-origin isolation: shared memory for the CPU side, and precise timers.
  'cross-origin-opener-policy': 'same-origin',
  'cross-origin-embedder-policy': 'require-corp',
  'cross-origin-resource-policy': 'same-origin',
  'x-content-type-options': 'nosniff',
  'x-robots-tag': 'noindex',
  'referrer-policy': 'no-referrer',
  'cache-control': 'no-store',
};
const site = new URL(process.env.SITE || './site/', import.meta.url);
const FILES = new Map(readdirSync(site).filter((f) => TYPES[f.split('.').pop()]).map((f) => [f, readFileSync(new URL(f, site))]));
const CASES = ['matmul-u32-512', 'matmul-u32-1024', 'matmul-u32-2048', 'matmul-f32-512', 'matmul-f32-1024', 'matmul-f32-2048', 'mix-u32'];

const hex = (x) => typeof x === 'string' && /^[0-9a-f]{16}$/.test(x);
const ms = (x) => typeof x === 'number' && x > 0 && x < 1e7;
export function clean(body) {
  let r;
  try { r = JSON.parse(body); } catch { return null; }
  if (typeof r?.gpu !== 'string' || !/^[\x20-\x7e]{1,200}$/.test(r.gpu)) return null;
  if (typeof r.browser !== 'string' || !/^[A-Za-z ]{1,30}( \d{1,4})?$/.test(r.browser)) return null;
  if (!Array.isArray(r.cases) || !r.cases.length || r.cases.length > CASES.length) return null;
  const cases = [];
  for (const c of r.cases) {
    if (!CASES.includes(c?.name) || !hex(c.gpu) || !hex(c.cpu) || !ms(c.gpu_ms) || !ms(c.cpu_ms)) return null;
    cases.push({ name: c.name, gpu: c.gpu, cpu: c.cpu, gpu_ms: c.gpu_ms, cpu_ms: c.cpu_ms });
  }
  return { gpu: r.gpu, browser: r.browser, cases };
}

const reply = (statusCode, body = '', type = 'text/plain; charset=utf-8') => ({
  statusCode, headers: { ...HEADERS, 'content-type': type }, body: Buffer.from(body).toString('base64'), isBase64Encoded: true,
});

export async function handler(event) {
  const method = event.requestContext.http.method;
  const [, token = '', name, ...rest] = event.rawPath.split('/');
  const known = Buffer.from(process.env.TOKEN_SHA256, 'hex');
  if (rest.length || name === undefined || !timingSafeEqual(createHash('sha256').update(token).digest(), known)) return reply(404, 'Not found');
  if (method === 'POST' && name === 'result') {
    const body = event.body || '';
    if (body.length > 8192) return reply(413);
    const result = clean(event.isBase64Encoded ? Buffer.from(body, 'base64').toString() : body);
    if (!result) return reply(400);
    console.log(`RESULT ${JSON.stringify(result)}`);
    return reply(204);
  }
  const file = name || 'index.html';
  if (method !== 'GET' || !FILES.has(file)) return reply(404, 'Not found');
  return reply(200, FILES.get(file), TYPES[file.split('.').pop()]);
}
