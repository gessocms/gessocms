import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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
  // A page of the docs, or an address that leads on to one.
  const docs = readdirSync(at('../docs-site/content'), { recursive: true }).filter((name) => name.endsWith('.md'));
  const known = new Set(docs.flatMap((name) => {
    const [, aliases = ''] = /^aliases = \[([^\]]*)\]/m.exec(readFileSync(at(`../docs-site/content/${name}`), 'utf8')) ?? [];
    return [name.replace(/(\/_?index)?\.md$/, ''), ...all(aliases, /"\/?([^"]*?)\/?"/g)];
  }));
  for (const to of all(page, new RegExp(`href="${site.docs}/([^"]+)/"`, 'g'))) assert.ok(known.has(to), to);
  for (const to of all(page, new RegExp(`href="${site.repo}/(?:blob|tree)/main/([^"]+)"`, 'g'))) assert.ok(existsSync(at(`../${to}`)), to);
});

test('what does not exist yet is not named', () => {
  const now = draw({ demo: null, install: null, suggestions: false });
  assert.doesNotMatch(now, /Try the demo|install\.sh|curl|>Install( Gesso)?</);
  // Said on the first screen already, and before the commands.
  assert.ok(now.indexOf('No release yet') < now.indexOf('<figure'));
  assert.ok(now.indexOf('There is no release to install yet') < now.indexOf('git clone'));
  assert.match(now, /Suggesting changes comes next/);
  assert.doesNotMatch(now, /Ask Claude or ChatGPT/);
  const later = draw({ demo: 'https://demo.example/', install: 'https://gessocms.com/install.sh', suggestions: true });
  assert.match(later, /<a href="https:\/\/demo\.example\/" class="button plain">Try the demo/);
  assert.match(later, /curl -fsSL https:\/\/gessocms\.com\/install\.sh \| sh/);
  assert.match(later, />Install Gesso</);
  assert.doesNotMatch(later, /comes next|[Nn]o release|from source/);
});

test('in both positions the page says how to connect an app, what the AI never gets, and what else it needs', () => {
  for (const suggestions of [false, true]) {
    const html = draw({ suggestions });
    assert.equal(html.split(`href="${site.docs}/ai-apps/"`).length, 2, `suggestions: ${suggestions}`);
    assert.match(html, /never gets<\/dt><dd>Messages from your visitors, passwords/);
    assert.match(html, /access key from an AI provider/);
  }
});

test('an installer on this website is the file that it serves', () => {
  if (site.install) assert.equal(site.install, `${site.url}/install.sh`);
  assert.match(readFileSync(at('../install.sh'), 'utf8'), /there is no release yet\. Build from source/);
});

test('what was only tried with stand-ins and examples says so, until it was tried for real', () => {
  const now = draw({ appsTried: false, movesTried: false });
  assert.match(now, /not with Claude or ChatGPT themselves/);
  assert.match(now, /example sites that we wrote ourselves/);
  assert.doesNotMatch(draw({ appsTried: true, movesTried: true }), /Not tried yet|example sites/);
});

test('the installer puts gesso where the second command looks for it', () => {
  assert.match(draw({ install: 'https://gessocms.com/install.sh' }), /\n~\/\.local\/bin\/gesso</);
  assert.match(readFileSync(at('../install.sh'), 'utf8'), /GESSO_INSTALL_DIR:-\$\{HOME\}\/\.local\/bin/);
});

test('the starters it names are there', () => {
  const text = draw();
  for (const [words, file] of [['a local shop', 'local-business'], ['a restaurant', 'restaurant'], ['a blog', 'blog'], ['a portfolio', 'portfolio']]) {
    assert.ok(text.includes(words) && existsSync(at(`../templates/${file}.json`)), file);
  }
});

test('the steps to build from the source are those of the README', () => {
  const steps = /<pre[^>]*><code>([^]*?)<\/code>/.exec(draw({ install: null }))[1].replaceAll('&amp;', '&').split('\n');
  const known = readFileSync(at('../README.md'), 'utf8') + readFileSync(at('../docs-site/content/install.md'), 'utf8');
  for (const step of steps) assert.ok(known.includes(step.replace('cargo run --release', 'cargo run')), step);
});

/** A result as bench/run.mjs writes it. */
const run = (id, more = {}) => ({
  id, result: {
    version: '1.2', date: '2027-01-02T10:00:00Z', quick: false, containers: true, posts: 500, place: { docker: '29' }, idle: { memoryMiB: 100 },
    editMs: { website: { median: 1234 }, api: { median: 2345 } }, machine: { cpu: 'A processor', cores: 4, memoryGiB: 8, system: 'Linux' }, ...more,
  },
});
const COMMIT = '0123456789abcdef0123456789abcdef01234567';
const OWN = { version: 'this checkout', commit: COMMIT, editMs: { website: { median: 80 }, api: { median: 30 } }, idle: { memoryMiB: 7 } };
/** All systems, one of them with other values. */
const every = (id, more) => SYSTEMS.map(([one, , api]) => run(one, {
  ...(one === 'emdash' ? { editMs: null } : one === 'gesso' ? OWN : api ? { editMs: { api: { median: 2345 } } } : {}), ...(one === id ? more : {}),
}));

test('before anything was measured it says so, and shows no table', () => {
  const now = draw();
  assert.match(now, /Nothing has been measured yet/);
  assert.match(now, /<dt>Results<\/dt><dd>Not measured yet\.</);
  assert.doesNotMatch(now, /<table|Every system (runs|ran)|>Speed</);
  // Each system that will be compared has its name there.
  for (const [, name] of SYSTEMS) if (name !== 'WordPress with a cache') assert.ok(now.includes(name), name);
});

test('the speed tables say where they come from, and do not mix websites with APIs', () => {
  const full = draw({}, table(every()));
  assert.doesNotMatch(full, /[Nn]othing has been measured|undefined|NaN|null/);
  assert.match(full, /Every system ran on the same computer/);
  assert.match(full, />Speed</);
  assert.match(full, /2027-01-02\. A processor, 4 cores, 8 GB of memory, of which each system may use 2 cores and 2 GB\. 500 posts\./);
  const [websites, apis] = full.match(/<table>[^]*?<\/table>/g);
  assert.match(websites, /<small>01234567<\/small><\/th><td>80 ms<\/td><td>7\.3 MB<\/td>/);
  assert.match(websites, /WordPress <small>1\.2<\/small><\/th><td>1\.2 s<\/td><td>105 MB<\/td>/);
  assert.match(websites, /EmDash <small>1\.2<\/small><\/th><td>Not measured<\/td>/);
  assert.doesNotMatch(websites, /Payload|Strapi|Directus/);
  assert.match(apis, /<small>01234567<\/small><\/th><td>30 ms<\/td>/);
  assert.match(apis, /Payload <small>1\.2<\/small><\/th><td>2\.3 s<\/td>/);
  assert.doesNotMatch(apis, /WordPress|Ghost|EmDash|Zola/);
  // What the numbers cannot say.
  assert.match(full, /Zola [^<]*a lower limit/);
  assert.match(full, /EmDash is missing because/);
  assert.match(draw({}, table(every('gesso', { ...OWN, editMs: { website: { median: 999.6 }, api: { median: 30 } } }))), /<td>1 s<\/td>/);
});

test('each system gets the two cores and 2 GB that the page names', () => {
  const units = { m: 1, g: 1024 };
  for (const [id] of SYSTEMS) {
    const file = readFileSync(at(`../bench/systems/${id}/compose.yml`), 'utf8');
    for (const cores of all(file, /cpuset: "(.*)"/g)) assert.equal(cores, '0,1', id);
    const limits = [...file.matchAll(/mem_limit: (\d+)([mg])/g)].map(([, size, unit]) => size * units[unit]);
    assert.ok(limits.reduce((sum, one) => sum + one, 0) <= 2048, id);
  }
});

test('a broken or incomplete measurement is refused, with its file and field', () => {
  assert.throws(() => table(every().slice(1)), /gesso.*All systems or none/);
  const refused = (id, more, why) => assert.throws(() => table(every(id, more)), why, JSON.stringify(more));
  refused('gesso', { quick: true }, /gesso.*All systems or none/);
  refused('ghost', { machine: { cpu: 'Another' } }, /different machines/);
  for (const value of [null, 0, -5, undefined, '80']) {
    refused('gesso', { idle: { memoryMiB: value } }, /gesso\.json: idle\.memoryMiB is/);
    refused('ghost', { editMs: { website: { median: value } } }, /ghost\.json: editMs\.website\.median is/);
    refused('strapi', { editMs: { api: { median: value } } }, /strapi\.json: editMs\.api\.median is/);
  }
  refused('ghost', { idle: undefined }, /ghost\.json: idle\.memoryMiB is missing/);
  refused('ghost', { editMs: null }, /ghost\.json: editMs\.website\.median is missing/);
  refused('gesso', { commit: `${COMMIT} with changes` }, /gesso\.json: commit is .*with changes/);
  refused('gesso', { commit: undefined }, /gesso\.json: commit is missing/);
  refused('ghost', { version: undefined }, /ghost\.json: version is missing/);
  refused('ghost', { date: undefined }, /ghost\.json: date is missing/);
  refused('ghost', { date: '2028-01-02T10:00:00Z' }, /from 2027-01-02 to 2028-01-02/);
});

test('started through a link to its folder, a script still does its work', () => {
  const folder = mkdtempSync(join(tmpdir(), 'gesso-website-'));
  try {
    symlinkSync(at('.'), join(folder, 'website'));
    const { status, stderr } = spawnSync(process.execPath, [join(folder, 'website/scripts/speed.mjs'), join(folder, 'nothing')], { encoding: 'utf8' });
    assert.equal(status, 1);
    assert.match(stderr, /There are no results in/);
  } finally {
    rmSync(folder, { recursive: true });
  }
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
    // The installer of this version, as a text that a browser shows.
    const installer = await fetch(`${base}/install.sh`);
    assert.match(installer.headers.get('content-type'), /^text\/plain/);
    assert.equal(await installer.text(), readFileSync(at('../install.sh'), 'utf8'));
    const wrong = await fetch(`${base}/nothing`);
    assert.equal(wrong.status, 404);
    assert.match(await wrong.text(), /There is nothing here/);
    assert.equal((await fetch(`${base}/_headers`)).status, 404);
    // Addresses that are none. `fetch` would repair the second one.
    assert.equal((await fetch(`${base}/%`)).status, 404);
    const answer = await new Promise((done, fail) => {
      const socket = connect(server.address().port, 'localhost', () => socket.write('GET // HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n'));
      socket.once('data', (data) => done(String(data))).once('error', fail);
    });
    assert.match(answer, /^HTTP\/1\.1 404/);
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
