import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { rules, serve } from '../scripts/serve.mjs';
import { read as measured, table } from '../scripts/speed.mjs';
import { home, LANGUAGES, SYSTEMS } from '../src/page.mjs';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const read = (path) => JSON.parse(readFileSync(at(path), 'utf8'));
const site = read('data/site.json'), examples = read('data/examples.json');
/** The start page in English, the page for a wrong address, and both in every language. */
let page, lost, pages;
before(() => {
  execFileSync(process.execPath, [at('scripts/build.mjs')]);
  pages = LANGUAGES.flatMap(({ path }) => ['index.html', '404.html'].map((name) => readFileSync(at(`dist${path}${name}`), 'utf8')));
  [page, lost] = pages;
});

const all = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]);
/** The page as it is with other data. */
const draw = (more = {}, speed = { place: null, systems: [] }) =>
  home({ t: more.t, examples, site: { ...site, ...more }, speed, hash: (name) => name, style: '', wordmark: '', brush: '', picture: (name) => `<img alt="${name}">` });

test('nothing is loaded from another host', () => {
  for (const html of pages) {
    const loaded = [...all(html, /\s(?:src|srcset)="([^"]+)"/g), ...all(html, /<link rel="(?!canonical|alternate)[^"]*" href="([^"]+)"/g)];
    assert.ok(loaded.length > 4);
    for (const address of loaded) assert.match(address, /^\//);
  }
  const rules = readFileSync(at('dist/_headers'), 'utf8');
  // Cloudflare adds its count of visits to the pages that it sends. Nobody else gets in.
  assert.deepEqual([...new Set(all(rules, /(https?:[^\s;]*)/g))], ['https://static.cloudflareinsights.com', 'https://cloudflareinsights.com']);
  assert.match(rules, /default-src 'none'; script-src 'self' https:\/\/static\.cloudflareinsights\.com; style-src 'sha256-/);
  assert.doesNotMatch(rules, /unsafe/);
  // The policy would refuse all of these.
  for (const html of pages) assert.doesNotMatch(html, /\sstyle="|<script>|\son\w+="/);
});

/** Styles of a page that the policy for its address does not name. */
const refused = (path, html) => {
  const [policy] = rules(readFileSync(at('dist/_headers'), 'utf8')).filter((rule) => rule.path.test(path)).flatMap(({ headers }) => headers).filter(([name]) => name === 'Content-Security-Policy').slice(-1);
  const styles = all(html, /<style>([^]*?)<\/style>/g);
  assert.ok(styles.length > 0, path);
  return styles.filter((text) => !policy[1].includes(`'sha256-${createHash('sha256').update(text).digest('base64')}'`));
};

test('a page brings its styles along, and the policy for its address names each of them', () => {
  for (const html of pages) assert.doesNotMatch(html, /rel="stylesheet"/);
  for (const [i, { path }] of LANGUAGES.entries()) {
    assert.deepEqual(refused(path, pages[i * 2]), []);
    assert.deepEqual(refused(`${path}nothing`, pages[i * 2 + 1]), []);
  }
  // A wrong address in an example gets the page of this website for that.
  for (const { id } of examples) assert.deepEqual(refused(`/examples/${id}/nothing`, lost), []);
});

test('every file the page names is there', () => {
  const named = new Set(pages.flatMap((html) => all(html, /(?:src|href|srcset|sizes="[^"]*" )="?(\/[\w./-]+\.\w+)/g).concat(all(html, /(\/assets\/[\w.-]+)/g))));
  assert.ok(named.size > 15);
  for (const path of named) assert.ok(existsSync(at(`dist${path}`)), path);
});

test('every link leads somewhere', () => {
  for (const [i, { path }] of LANGUAGES.entries()) {
    const [html, wrong] = pages.slice(i * 2), ids = new Set(all(html, /\sid="([^"]+)"/g));
    const inside = [...all(html, /href="([^"#]*#[^"]+)"/g), ...all(wrong, /href="(\/[^"#]*#[^"]+)"/g)].filter((to) => !to.startsWith('http'));
    assert.ok(inside.length > 8);
    for (const to of inside) {
      const [where, id] = to.split('#');
      assert.ok((!where || where === path) && ids.has(id), `${path}: ${to}`);
    }
  }
  const linked = all(page, new RegExp(`href="${site.docs}/([^"#]+)/["#]`, 'g'));
  assert.ok(linked.length > 3);
  for (const to of linked) assert.ok(['.md', '/_index.md'].some((end) => existsSync(at(`../docs-site/content/${to}${end}`))), to);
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
  // Said on the first screen, and only of a version that people can get.
  assert.ok(later.indexOf('Version 0.1 is an early one') < later.indexOf('<figure'));
  assert.doesNotMatch(now, /early one/);
  assert.doesNotMatch(later, /comes next|[Nn]o release|from source/);
});

test('the prices of the hosted version say first that it is not open yet', () => {
  for (const t of LANGUAGES) {
    const html = draw({ t }), part = html.slice(html.indexOf('id="pricing"'));
    const soon = part.indexOf(t.cloudSoon.split('.')[0]), price = part.indexOf('class="plans"');
    assert.ok(soon > 0 && soon < price, t.lang);
    // The same numbers everywhere, however a language writes them.
    const numbers = (one) => JSON.stringify([one.plans, one.cloudMore]).match(/\d[\d.,]*/g).map((text) => text.replace(/\D/g, ''));
    assert.deepEqual(numbers(t), numbers(LANGUAGES[0]), t.lang);
  }
});

test('in both positions the page says how to connect an app, what the AI never gets, and what else it needs', () => {
  for (const suggestions of [false, true]) {
    const html = draw({ suggestions });
    assert.equal(html.split(`href="${site.docs}/write/claude/"`).length, 2, `suggestions: ${suggestions}`);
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

test('every example is a finished site from a starter, whose links and files are there', () => {
  assert.ok(examples.length >= 6);
  for (const { id, title } of examples) {
    assert.ok(existsSync(at(`../templates/${id}.json`)), id);
    assert.ok(page.includes(`href="/examples/${id}/"`) && page.includes(title), id);
    const own = readdirSync(at(`dist/examples/${id}`), { recursive: true }).filter((name) => name.endsWith('.html'));
    assert.ok(own.length > 1, `${id} has one page`);
    for (const file of own) {
      const html = readFileSync(at(`dist/examples/${id}/${file}`), 'utf8');
      // The policy of the website holds for them too, and nobody can send a form that nobody reads.
      assert.deepEqual(refused(`/examples/${id}/${file}`, html), [], file);
      assert.doesNotMatch(html, /rel="stylesheet"|\sstyle="|<script|\son\w+="|<form[^>]*\saction=/, file);
      for (const button of all(html, /(<button\b[^>]*type="submit"[^>]*>)/g)) assert.match(button, /disabled/, file);
      assert.match(html, /<p class="gesso-example">An example made with Gesso[^]*<a href="\/#examples">/, file);
      const named = [...all(html, /\s(?:href|src|action)="([^"]*)"/g), ...all(html, /\ssrcset="([^"]*)"/g).flatMap((list) => list.split(', ').map((one) => one.split(' ')[0]))];
      for (const address of named) {
        if (/^(#|tel:|mailto:)/.test(address)) continue;
        const [path] = address.split(/[?#]/);
        assert.ok(path.startsWith('/'), `${id}/${file}: ${address}`);
        assert.ok(existsSync(at(`dist${path}${path.endsWith('/') ? 'index.html' : ''}`)), `${id}/${file}: ${address}`);
      }
    }
  }
});

test('every language says everything, and leads to the others', () => {
  /** The words without their values: names, how many there are of each, and what is a link or stays on one line. */
  const shape = (value) => Array.isArray(value) ? value.map(shape) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([key, one]) => [key, shape(one)]))
    : typeof value === 'string' ? [value.match(/\[.+?\]/g)?.length ?? 0, value.match(/\{.+?\}/g)?.length ?? 0, value !== ''].join() : typeof value;
  for (const t of LANGUAGES) {
    assert.deepEqual(shape(t), shape(LANGUAGES[0]), t.lang);
    for (const more of [{}, { suggestions: false }, { demo: 'https://demo.example/', install: 'https://gessocms.com/install.sh' }]) {
      const html = draw({ ...more, t });
      assert.doesNotMatch(html, /undefined|\[object|NaN|>null/, t.lang);
      assert.ok(html.includes(`<html lang="${t.lang}">`) && html.includes(`<link rel="canonical" href="${site.url}${t.path}">`), t.lang);
      for (const other of LANGUAGES) {
        assert.ok(html.includes(`<link rel="alternate" hreflang="${other.lang}" href="${site.url}${other.path}">`), `${t.lang} to ${other.lang}`);
        assert.ok(html.includes(`<a href="${other.path}" lang="${other.lang}" hreflang="${other.lang}"`), `${t.lang} to ${other.lang}`);
      }
    }
    // One list beside the links and one in the menu of a phone. More languages make it longer, and not the bar.
    assert.equal(draw({ t }).split('<details class="languages">').length, 3, t.lang);
    assert.doesNotMatch(draw({ t }, table(every())), /undefined|NaN/, t.lang);
    // The words of another language in a translation were forgotten there.
    if (t !== LANGUAGES[0]) assert.ok(!Object.entries(t).some(([key, value]) => typeof value === 'string' && value.length > 24 && value === LANGUAGES[0][key]), t.lang);
  }
});

test('the steps to build from the source are those of the README', () => {
  const steps = /<pre[^>]*><code>([^]*?)<\/code>/.exec(draw({ install: null }))[1].replaceAll('&amp;', '&').split('\n');
  const known = readFileSync(at('../README.md'), 'utf8') + readFileSync(at('../docs-site/content/run/install.md'), 'utf8');
  for (const step of steps) assert.ok(known.includes(step), step);
  // They say the same way, and none sends people to another one.
  for (const file of ['../README.md', '../docs-site/content/run/install.md']) {
    const text = readFileSync(at(file), 'utf8');
    for (const step of steps.slice(-3)) assert.ok(text.includes(step), `${file}: ${step}`);
  }
});

test('no page of the docs is linked at an address it had before', () => {
  const moved = Object.keys(JSON.parse(readFileSync(at('../docs-site/static/moved.json'), 'utf8')));
  const html = draw({ demo: 'https://demo.example/', install: 'https://gessocms.com/install.sh' }) + draw({ suggestions: false }) + readFileSync(at('dist/llms.txt'), 'utf8');
  for (const old of moved) assert.ok(!html.includes(site.docs + old), old);
});

/** Three rounds. The middle one of all values counts, so an odd one in one round does not. */
const rounds = ({ website = 1234, api = 2345, memory = 100, date = '2027-01-02T10:00:00Z' } = {}) => [0, 1, 2].map((n) => ({
  date, idle: { memoryMiB: n ? memory : memory && memory * 3 }, editMs: { website: [website, website, n ? website : 9e6], api: [api] },
}));
/** A result as bench/run.mjs writes it. */
const run = (id, { each, ...more } = {}) => ({
  id, result: {
    version: '1.2', quick: false, containers: true, posts: 500, place: { docker: '29' }, plan: { rounds: 3 },
    rounds: rounds(each), machine: { cpu: 'A processor', cores: 4, memoryGiB: 8, system: 'Linux' }, ...more,
  },
});
const COMMIT = '0123456789abcdef0123456789abcdef01234567';
const OWN = { version: 'this checkout', commit: COMMIT, each: { website: 80, api: 30, memory: 7 } };
/** All systems, one of them with other values. */
const every = (id, more) => SYSTEMS.map(([one]) => run(one, {
  ...(one === 'gesso' ? OWN : {}), ...(one === id ? more : {}),
}));

test('as long as the released program was not measured there is no word about speed', () => {
  for (const t of LANGUAGES) {
    const now = draw({ t });
    assert.doesNotMatch(now, /id="speed"|#speed"|class="dark"|<table|undefined/, t.lang);
    assert.ok(!now.includes(t.check), t.lang);
  }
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
  assert.match(websites, /EmDash <small>1\.2<\/small><\/th><td>1\.2 s<\/td>/);
  assert.doesNotMatch(websites, /Payload|Strapi|Directus/);
  assert.match(apis, /<small>01234567<\/small><\/th><td>30 ms<\/td>/);
  assert.match(apis, /Payload <small>1\.2<\/small><\/th><td>2\.3 s<\/td>/);
  assert.doesNotMatch(apis, /WordPress|Ghost|EmDash|Astro/);
  // What the numbers cannot say.
  assert.match(full, /Astro [^<]*nobody can edit it[^<]*not as a rival/);
  assert.match(draw({}, table(every('gesso', { ...OWN, each: { website: 999.6, api: 30 } }))), /<td>1 s<\/td>/);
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
  for (const value of [null, 0, -5, '80']) {
    refused('gesso', { each: { memory: value } }, /gesso\.json: idle\.memoryMiB of round \d is/);
    refused('ghost', { each: { website: value } }, /ghost\.json: editMs\.website of round \d is/);
    refused('strapi', { each: { api: value } }, /strapi\.json: editMs\.api of round \d is/);
  }
  refused('ghost', { rounds: rounds().map(({ idle, ...round }) => round) }, /ghost\.json: idle\.memoryMiB of round 1 is missing/);
  refused('ghost', { rounds: rounds().map((round) => ({ ...round, editMs: { website: [] } })) }, /ghost\.json: editMs\.website of round 1 is missing/);
  refused('ghost', { rounds: rounds().slice(1) }, /ghost\.json: 2 of 3 rounds/);
  refused('ghost', { rounds: undefined }, /ghost\.json: 0 of 3 rounds/);
  refused('gesso', { commit: `${COMMIT} with changes` }, /gesso\.json: commit is .*with changes/);
  refused('gesso', { commit: undefined }, /gesso\.json: commit is missing/);
  refused('ghost', { version: undefined }, /ghost\.json: version is missing/);
  refused('ghost', { each: { date: null } }, /ghost\.json: date of round 1 is null/);
  refused('ghost', { each: { date: '2028-01-02T10:00:00Z' } }, /from 2027-01-02 to 2028-01-02/);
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

test('of a run it takes the results with 500 posts, and the commit of the program', () => {
  const folder = mkdtempSync(join(tmpdir(), 'gesso-website-'));
  try {
    for (const { id, result } of every()) {
      writeFileSync(join(folder, `${id}-500.json`), JSON.stringify(id === 'gesso' ? { ...result, commit: `${COMMIT} with changes`, program: { commit: COMMIT, profile: 'release' } } : result));
      writeFileSync(join(folder, `${id}-10000.json`), JSON.stringify({ ...result, posts: 10_000 }));
    }
    writeFileSync(join(folder, 'save-speed.json'), '{}');
    writeFileSync(join(folder, 'README.md'), '');
    const { place, systems } = table(measured(folder));
    assert.equal(place.posts, 500);
    assert.equal(systems.find((one) => one.system === 'gesso').version, COMMIT.slice(0, 8));
    const lean = every('gesso', { ...OWN, program: { commit: COMMIT, profile: 'LEAN_BUILD=1, as in deploy/lean.toml' } });
    assert.throws(() => table(lean), /gesso\.json: this is not the program that ships/);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test('the systems of the table are those of bench/', () => {
  // Zola (static) does the same as Astro, and wordpress-nginx-cache the same as WordPress with a cache.
  assert.deepEqual([...SYSTEMS.map(([id]) => id), 'static', 'wordpress-nginx-cache'].sort(), readdirSync(at('../bench/systems'), { withFileTypes: true }).filter((one) => one.isDirectory()).map((one) => one.name).sort());
});

test('it is served with its headers, and a wrong address gets the page for that', async () => {
  const server = await serve();
  const base = `http://localhost:${server.address().port}`;
  try {
    const start = await fetch(`${base}/`);
    assert.equal(start.status, 200);
    assert.match(start.headers.get('content-security-policy'), /default-src 'none'/);
    assert.match((await fetch(`${base}/${/src="\/(assets\/page[^"]+)"/.exec(page)[1]}`)).headers.get('cache-control'), /immutable/);
    // The installer of this version, as a text that a browser shows.
    const installer = await fetch(`${base}/install.sh`);
    assert.match(installer.headers.get('content-type'), /^text\/plain/);
    assert.equal(await installer.text(), readFileSync(at('../install.sh'), 'utf8'));
    const wrong = await fetch(`${base}/nothing`);
    assert.equal(wrong.status, 404);
    assert.match(await wrong.text(), /There is nothing here/);
    assert.match(await (await fetch(`${base}/es/nada/aqui`)).text(), /Aquí no hay nada/);
    // Its own policy takes the place of the first one: with both, the browser would refuse its styles.
    const example = (await fetch(`${base}/examples/blog/`)).headers;
    assert.equal(example.get('content-security-policy').split('default-src').length, 2);
    assert.notEqual(example.get('content-security-policy'), start.headers.get('content-security-policy'));
    assert.equal(example.get('x-robots-tag'), null);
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
