// Tests: the page and the directory (in-memory store) on one port, with the security
// headers of production (headers.json, also read by the deployment).
//     node local.mjs <site directory> [port]
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { create, memory } from './directory.mjs';

const [site, port = '0'] = process.argv.slice(2);
const config = JSON.parse(await readFile(join(site, 'config.json')));
const { csp } = JSON.parse(await readFile(new URL('./headers.json', import.meta.url)));
const serve = create(memory(), config.source, [config.reaction]);
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json' };

const srv = createServer(async (q, r) => {
  if (q.url === '/api' && q.method === 'POST') {
    let body = '';
    for await (const x of q) body += x;
    const [code, reply] = await serve(body, q.headers['x-sig'] || '');
    return r.writeHead(code, { 'content-type': 'application/json' }).end(JSON.stringify(reply));
  }
  const f = normalize(new URL(q.url, 'http://x').pathname);
  try {
    const o = await readFile(join(site, f === '/' ? 'index.html' : f));
    r.writeHead(200, { 'content-type': TYPES[extname(f)] || (f === '/' ? TYPES['.html'] : 'application/octet-stream'), 'content-security-policy': csp }).end(o);
  } catch {
    r.writeHead(404).end();
  }
});
srv.listen(Number(port), '127.0.0.1', () => console.log(`http://127.0.0.1:${srv.address().port}`));
