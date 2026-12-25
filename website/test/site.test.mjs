import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { serve } from '../scripts/serve.mjs';
import { table } from '../scripts/speed.mjs';
import { home, SYSTEMS } from '../src/page.mjs';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const site = JSON.parse(readFileSync(at('data/site.json'), 'utf8'));
let page, lost;
before(() => {
  execFileSync(process.execPath, [at('scripts/build.mjs')]);
  [page, lost] = ['index.html', '404.html'].map((name) => readFileSync(at(`dist/${name}`), 'utf8'));
});

const all = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]);
/** The page as it is with other data. */
const draw = (more = {}, speed = { place: null, systems: [] }) =>
  home({ site: { ...site, ...more }, speed, hash: (name) => name, wordmark: '', brush: '', picture: (name) => `<img alt="${name}">` });

test('nothing is loaded from another host', () => {
  for (const html of [page, lost]) {
    const loaded = [...all(html, /\s(?:src|srcset)="([^"]+)"/g), ...all(html, /<link rel="(?!canonical)[^"]*" href="([^"]+)"/g)];
    assert.ok(loaded.length > 4);
    for (const address of loaded) assert.match(address, /^\//);
  }
  const rules = readFileSync(at('dist/_headers'), 'utf8');
  assert.doesNotMatch(rules, /https?:/);
  assert.match(rules, /default-src 'none'; script-src 'self'; style-src 'self'/);
  // The policy would refuse both.
  assert.doesNotMatch(page, /<style|\sstyle="|<script>|\son\w+="/);
});

test('every file the page names is there', () => {
  const named = new Set([page, lost].flatMap((html) => all(html, /(?:src|href|srcset|sizes="[^"]*" )="?(\/[\w./-]+\.\w+)/g).concat(all(html, /(\/assets\/[\w.-]+)/g))));
  assert.ok(named.size > 15);
  for (const path of named) assert.ok(existsSync(at(`dist${path}`)), path);
});

test('every link leads somewhere', () => {
  const ids = new Set(all(page, /\sid="([^"]+)"/g));
  for (const to of [...all(page, /href="\/?#([^"]+)"/g), ...all(lost, /href="\/#([^"]+)"/g)]) assert.ok(ids.has(to), `#${to}`);
  for (const to of all(page, new RegExp(`href="${site.docs}/([^"]+)/"`, 'g'))) assert.ok(existsSync(at(`../docs-site/content/${to}.md`)), to);
  for (const to of all(page, new RegExp(`href="${site.repo}/(?:blob|tree)/main/([^"]+)"`, 'g'))) assert.ok(existsSync(at(`../${to}`)), to);
});

test('what does not exist yet is not named', () => {
  const now = draw({ demo: null, install: null, suggestions: false });
  assert.doesNotMatch(now, /Try the demo|install\.sh|curl/);
  assert.match(now, /It suggests <span class="state">In work<\/span>/);
  assert.match(now, /There is no download yet/);
  const later = draw({ demo: 'https://demo.example/', install: 'https://gessocms.com/install.sh', suggestions: true });
  assert.match(later, /<a href="https:\/\/demo\.example\/" class="button plain">Try the demo/);
  assert.match(later, /curl -fsSL https:\/\/gessocms\.com\/install\.sh \| sh/);
  assert.doesNotMatch(later, /In work|in work|no download/);
});

test('the steps to build from the source are those of the README', () => {
  const steps = /<pre[^>]*><code>([^]*?)<\/code>/.exec(draw({ install: null }))[1].replaceAll('&amp;', '&').split('\n');
  const known = readFileSync(at('../README.md'), 'utf8') + readFileSync(at('../docs-site/content/install.md'), 'utf8');
  for (const step of steps) assert.ok(known.includes(step.replace('cargo run --release', 'cargo run')), step);
});

/** A result as bench/run.mjs writes it. */
const run = (id, more = {}) => ({
  id, result: {
    version: '1.2', date: '2027-01-02T10:00:00Z', quick: false, containers: true, posts: 500, place: { docker: '29' }, editMs: { median: 1234 }, idle: { memoryMiB: 100 },
    machine: { cpu: 'A processor', cores: 4, memoryGiB: 8, system: 'Linux' }, ...more,
  },
});

test('the speed table is empty until it has been measured, and then says where', () => {
  assert.equal(draw().match(/Not measured yet/g).length, 2 * SYSTEMS.length);
  const every = SYSTEMS.map(([id]) => run(id, id === 'emdash' ? { editMs: null } : id === 'gesso' ? { version: 'this checkout', commit: '0123456789', editMs: { median: 80 }, idle: { memoryMiB: 7 } } : {}));
  const full = draw({}, table(every));
  assert.doesNotMatch(full, /Not measured yet|undefined|NaN/);
  assert.match(full, /2027-01-02, A processor, 4 cores, 8 GB of memory\. 500 posts\./);
  assert.match(full, /<small>01234567<\/small><\/th><td>80 ms<\/td><td>7\.3 MB<\/td>/);
  assert.match(full, /<td>1\.2 s<\/td><td>105 MB<\/td>/);
  // EmDash has no way to time a change.
  assert.match(full, /EmDash <small>1\.2<\/small><\/th><td>Not measured<\/td>/);
  assert.throws(() => table(every.slice(1)), /gesso.*All systems or none/);
  assert.throws(() => table([...every.slice(1), run('gesso', { quick: true })]), /gesso/);
  assert.throws(() => table([...every.slice(1), run('gesso', { machine: { cpu: 'Another' } })]), /different machines/);
});

test('the systems of the table are those of bench/', () => {
  assert.deepEqual(SYSTEMS.map(([id]) => id).sort(), readdirSync(at('../bench/systems'), { withFileTypes: true }).filter((one) => one.isDirectory()).map((one) => one.name).sort());
});

test('it is served with its headers, and a wrong address gets the page for that', async () => {
  const server = await serve();
  const base = `http://localhost:${server.address().port}`;
  try {
    const start = await fetch(`${base}/`);
    assert.equal(start.status, 200);
    assert.match(start.headers.get('content-security-policy'), /default-src 'none'/);
    assert.match((await fetch(`${base}/${/href="\/(assets\/style[^"]+)"/.exec(page)[1]}`)).headers.get('cache-control'), /immutable/);
    const wrong = await fetch(`${base}/nothing`);
    assert.equal(wrong.status, 404);
    assert.match(await wrong.text(), /There is nothing here/);
    assert.equal((await fetch(`${base}/_headers`)).status, 404);
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
