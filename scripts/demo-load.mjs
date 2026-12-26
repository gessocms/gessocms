#!/usr/bin/env node
/**
 * Many visitors of the public demo at the same moment.
 *
 *     node scripts/demo-load.mjs http://127.0.0.1:5014 [visitors=200] [name of a docker container] [photo.jpg]
 *
 * Each one does what a person does: opens /demo, presses the button, loads the editor with all files of its first
 * screen, reads the page with the prices, changes a price, publishes, looks at the published page, and stays. Then
 * everybody changes something again while all copies are there. With a photo, every tenth visitor uploads it at the
 * same moment.
 *
 * It says who they are with X-Forwarded-For, so the demo has to be started with `--trusted-proxy` for the address
 * this comes from. Only for a server of your own.
 */
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import http from 'node:http';
import { brotliDecompressSync } from 'node:zlib';

const [, , base = 'http://127.0.0.1:5014', many = '200', container, photo] = process.argv;
const VISITORS = Number(many);
const { hostname, port, host } = new URL(base);
if (!['127.0.0.1', 'localhost', '[::1]'].includes(hostname)) throw new Error('only for a server on this computer');

const times = {};
const failed = {};
let connections = 0;
let again = 0;
let received = 0;

/** What a browser does: a few connections of its own, which stay open. */
function visitor(n) {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 6 });
  // Two people share an address now and then.
  const address = `198.51.${Math.floor(n / 2 / 250)}.${(Math.floor(n / 2) % 250) + 1}`;
  let cookie = '';
  const ask = (step, method, path, body, kind = 'application/json') => new Promise((done) => {
    const began = performance.now();
    const headers = { host, cookie, 'x-forwarded-for': address, 'accept-encoding': 'br', accept: '*/*' };
    if (method !== 'GET') headers['x-csrf-token'] = /gesso_csrf=(\w+)/.exec(cookie)?.[1] ?? '';
    if (body) Object.assign(headers, { 'content-type': kind, 'content-length': Buffer.byteLength(body) });
    const request = http.request({ hostname, port, method, path, agent, headers }, (answer) => {
      const parts = [];
      answer.on('data', (part) => parts.push(part));
      answer.on('end', () => {
        (times[step] ??= []).push(performance.now() - began);
        const whole = Buffer.concat(parts);
        received += whole.length;
        const text = (answer.headers['content-encoding'] === 'br' ? brotliDecompressSync(whole) : whole).toString();
        if (answer.statusCode >= 400) (failed[`${step} ${answer.statusCode}`] ??= []).push(text.slice(0, 200));
        for (const one of answer.headers['set-cookie'] ?? []) cookie += `; ${one.split(';')[0]}`;
        done({ status: answer.statusCode, headers: answer.headers, text });
      });
    });
    request.on('socket', (socket) => { if (!socket.counted) { socket.counted = true; connections++; } });
    request.on('error', (error) => {
      // The server closed a connection that was idle, just as it was used again. A browser asks once more too.
      if (request.reusedSocket && error.code === 'ECONNRESET') {
        again++;
        return ask(step, method, path, body, kind).then(done);
      }
      (failed[`${step} ${error.code ?? error.message}`] ??= []).push(path);
      done({ status: 0, headers: {}, text: '' });
    });
    request.end(body);
  });
  return { ask, end: () => agent.destroy() };
}

const find = (node, wanted) => (wanted(node) ? node : (node.children ?? []).reduce((found, child) => found ?? find(child, wanted), undefined));

/** Everything until the editor stands there. */
async function arrive(who) {
  const began = performance.now();
  await who.ask('door page', 'GET', '/demo');
  const inside = await who.ask('own copy', 'POST', '/demo');
  if (inside.status !== 303) return false;
  who.page = new URL(inside.headers.location, base).searchParams.get('page');
  const editor = await who.ask('editor page', 'GET', inside.headers.location);
  const files = [...editor.text.matchAll(/(?:src|href)="(\/editor\/[^"]+)"/g)].map((m) => m[1]);
  await Promise.all([...files, '/editor/canvas.html', '/editor/assets/canvas.js', '/editor/assets/saves.js', '/editor/assets/inspector.js'].map((file) => who.ask('editor files', 'GET', file)));
  await Promise.all(['/api/auth/me', '/api/editor/sites', `/api/editor/pages/${who.page}`].map((path) => who.ask('read', 'GET', path)));
  (times['door to editor, all of it'] ??= []).push(performance.now() - began);
  return true;
}

async function changePrice(who, price) {
  const { text } = await who.ask('read', 'GET', `/api/editor/pages/${who.page}`);
  if (!text) return;
  const page = JSON.parse(text);
  const node = find(page.root, (one) => typeof one.props?.text === 'string' && /€\d/.test(one.props.text));
  const patch = [{ op: 'set', id: node.id, prop: 'text', value: node.props.text.replace(/€\d+/, `€${price}`) }];
  await who.ask('save a price', 'POST', `/api/editor/sites/${page.siteId}/pages/${who.page}/changes`, JSON.stringify({ keep: true, patch }));
  await who.ask('publish', 'POST', `/api/editor/pages/${who.page}/publish`, '{}');
  const shown = await who.ask('look at the page', 'GET', '/prices/');
  if (!shown.text.includes(`€${price}`)) (failed['the page has another price'] ??= []).push(who.page);
}

const FORM = photo && Buffer.concat([
  Buffer.from('--x\r\nContent-Disposition: form-data; name="file"; filename="photo.jpg"\r\n\r\n'),
  readFileSync(photo),
  Buffer.from('\r\n--x--\r\n'),
]);

const memory = () => {
  if (!container) return '';
  const out = execFileSync('docker', ['stats', '--no-stream', '--format', '{{.MemUsage}} {{.CPUPerc}}', container], { encoding: 'utf8' });
  return out.trim();
};

console.log(JSON.stringify({ date: new Date().toISOString(), node: process.version, visitors: VISITORS, run: randomUUID().slice(0, 8) }));
console.log('memory before', memory());
const all = Array.from({ length: VISITORS }, (_, n) => visitor(n));
let began = performance.now();
const came = await Promise.all(all.map(arrive));
const inside = all.filter((_, n) => came[n]);
console.log(`${inside.length} of ${VISITORS} are in after ${((performance.now() - began) / 1000).toFixed(1)} s`);
console.log('memory with all copies', memory());
began = performance.now();
await Promise.all(inside.map((who, n) => changePrice(who, 100 + n)));
console.log(`everybody changed a price, published and looked after ${((performance.now() - began) / 1000).toFixed(1)} s`);
console.log('memory after that', memory());
// As people do it: not all in the same second.
began = performance.now();
await Promise.all(inside.map(async (who, n) => {
  await new Promise((done) => setTimeout(done, (n / inside.length) * 20_000));
  return changePrice(who, 400 + n);
}));
console.log(`the same again, spread over 20 s, after ${((performance.now() - began) / 1000).toFixed(1)} s`);
console.log('memory at the end', memory());
if (FORM) {
  began = performance.now();
  const some = inside.filter((_, n) => n % 10 === 0);
  // A server that is busy says so, and the editor tries again.
  await Promise.all(some.map(async (who) => {
    for (let tries = 0; tries < 60; tries++) {
      const { status } = await who.ask('photo', 'POST', '/api/editor/media', FORM, 'multipart/form-data; boundary=x');
      if (status !== 503) return;
      await new Promise((done) => setTimeout(done, 1000));
    }
  }));
  console.log(`${some.length} photos of ${(FORM.length / 1048576).toFixed(1)} MiB at once, after ${((performance.now() - began) / 1000).toFixed(1)} s`);
  console.log('memory after the photos', memory());
}
const at = (sorted, part) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))].toFixed(0);
console.log('step | requests | median ms | 95 % ms | slowest ms');
for (const [step, list] of Object.entries(times)) {
  const sorted = list.toSorted((a, b) => a - b);
  console.log(`${step} | ${sorted.length} | ${at(sorted, 0.5)} | ${at(sorted, 0.95)} | ${at(sorted, 1)}`);
}
console.log('connections', connections, 'asked again after a closed one', again, 'KiB for each visitor', Math.round(received / 1024 / inside.length));
console.log('failed', JSON.stringify(Object.fromEntries(Object.entries(failed).map(([step, list]) => [step, [list.length, list[0]]])), null, 1));
all.forEach((who) => who.end());
process.exitCode = Object.keys(failed).length ? 1 : 0;
