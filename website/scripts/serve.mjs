// Serves dist/ as Cloudflare does, headers included: for a look at it (node scripts/serve.mjs [port]) and for the checks.
import { existsSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const dist = fileURLToPath(new URL('../dist/', import.meta.url));
const TYPES = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.png': 'image/png', '.ico': 'image/x-icon', '.woff2': 'font/woff2', '.txt': 'text/plain; charset=utf-8', '.sh': 'text/plain; charset=utf-8', '.md': 'text/plain; charset=utf-8', '.xml': 'application/xml' };

/** The rules of _headers: a path, maybe with one star, and the headers for it. `! Name` takes away what a rule before it set. */
export function rules(text) {
  const out = [];
  for (const line of text.split('\n')) {
    if (/^\S/.test(line)) out.push({ path: new RegExp(`^${line.trim().split('*').map((part) => part.replace(/[.?+^$()[\]{}|\\]/g, '\\$&')).join('.*')}$`), headers: [] });
    else if (line.trim()) out.at(-1).headers.push(line.trim().split(/:\s*(.*)/s).slice(0, 2));
  }
  return out;
}

/** The path of an address, or one that does not exist if the address is broken. */
function pathOf(address) {
  try {
    return normalize(decodeURIComponent(new URL(address, 'http://localhost').pathname));
  } catch {
    return '/no/such/page';
  }
}

export function serve(port = 0) {
  const all = rules(readFileSync(dist + '_headers', 'utf8'));
  const server = createServer((request, response) => {
    const path = pathOf(request.url);
    const whole = join(dist, path.endsWith('/') ? path + 'index.html' : path);
    // As `html_handling` says: /pricing is the file pricing.html.
    const wanted = !extname(whole) && existsSync(whole + '.html') ? whole + '.html' : whole;
    const found = wanted.startsWith(dist) && path !== '/_headers' && existsSync(wanted) && statSync(wanted).isFile();
    // Like Cloudflare: the page for a wrong address that is nearest to it.
    let near = found ? wanted : join(wanted, '404.html');
    while (!existsSync(near)) near = join(dirname(dirname(near)), '404.html');
    const file = wanted.startsWith(dist) ? near : dist + '404.html';
    const type = TYPES[extname(file)] ?? 'application/octet-stream';
    for (const { path: at, headers } of all) {
      // On localhost there is no https to upgrade to.
      if (at.test(path)) for (const [name, value] of headers) {
        if (name.startsWith('! ')) response.removeHeader(name.slice(2));
        // Two rules with the same header: both values count.
        else response.setHeader(name, [response.getHeader(name), value.replace('; upgrade-insecure-requests', '')].filter(Boolean).join(', '));
      }
    }
    response.setHeader('content-type', type);
    let body = readFileSync(file);
    if (/text|xml/.test(type) && /gzip/.test(request.headers['accept-encoding'] ?? '')) {
      body = gzipSync(body);
      response.setHeader('content-encoding', 'gzip');
    }
    response.writeHead(found ? 200 : 404).end(body);
  });
  return new Promise((done) => server.listen(port, '127.0.0.1', () => done(server)));
}

if (import.meta.main) {
  const server = await serve(Number(process.argv[2] ?? 5012));
  console.log(`http://localhost:${server.address().port}`);
}
