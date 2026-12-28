// The same server on this machine: node aws/local.mjs [port] [site directory]
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [port = '8137', dir = new URL('../web', import.meta.url).pathname] = process.argv.slice(2);
process.env.SITE = `${pathToFileURL(resolve(dir))}/`;
process.env.TOKEN_SHA256 = createHash('sha256').update('local').digest('hex');
const { handler } = await import('./index.mjs');
const srv = createServer(async (q, r) => {
  const parts = [];
  for await (const x of q) parts.push(x);
  const a = await handler({ rawPath: new URL(q.url, 'http://x').pathname, requestContext: { http: { method: q.method } },
    body: Buffer.concat(parts).toString('base64'), isBase64Encoded: true });
  r.writeHead(a.statusCode, a.headers).end(Buffer.from(a.body, 'base64'));
});
srv.listen(Number(port), '127.0.0.1', () => console.log(`http://127.0.0.1:${srv.address().port}/local/`));
