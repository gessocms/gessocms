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
import { PAGES } from '../src/pages/index.mjs';
import { address, page as below } from '../src/shared.mjs';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const read = (path) => JSON.parse(readFileSync(at(path), 'utf8'));
const site = read('data/site.json'), examples = read('data/examples.json');
/** The start page in English, the page for a wrong address, and both in every language. Then all finished pages by their address. */
let page, lost, pages, finished;
before(() => {
  execFileSync(process.execPath, [at('scripts/build.mjs')]);
  pages = LANGUAGES.flatMap(({ path }) => ['index.html', '404.html'].map((name) => readFileSync(at(`dist${path}${name}`), 'utf8')));
  [page, lost] = pages;
  finished = new Map(LANGUAGES.flatMap((t) => [[t.path, `dist${t.path}index.html`], ...PAGES.map(({ id }) => [address(t, id), `dist${address(t, id)}.html`])]).map(([path, file]) => [path, readFileSync(at(file), 'utf8')]));
});

const all = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]);
/** The start page as it is with other data, or one below it. */
const draw = (more = {}, speed = { place: null, systems: [] }, one) =>
  (one ? (data) => below(one, data) : home)({ t: more.t, examples, pages: PAGES, site: { ...site, ...more }, speed, hash: (name) => name, style: '', wordmark: '', brush: '', picture: (name) => `<img alt="${name}">` });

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
  for (const html of pages) assert.doesNotMatch(html, /\sstyle="|<script>|\son\w+="/i);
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

/** All addresses that the website answers with a page of its own. */
const known = (path) => finished.has(path) || examples.some(({ id }) => path === `/examples/${id}/`) || existsSync(at(`dist${path}`));

test('every link leads somewhere', () => {
  const ids = new Map([...finished].map(([path, html]) => [path, new Set(all(html, /\sid="([^"]+)"/g))]));
  for (const [from, html] of [...finished, ...LANGUAGES.map(({ path }, i) => [`${path}404`, pages[i * 2 + 1]])]) {
    const links = all(html, /\shref="([^"]*)"/g);
    assert.ok(links.length > 20, from);
    for (const to of links) {
      if (/^mailto:/.test(to)) { assert.ok(to.startsWith(`mailto:${site.sales}`), `${from}: ${to}`); continue; }
      if (!/^https?:/.test(to)) {
        const [path, id] = to.split('#');
        assert.ok(!path || known(path), `${from}: ${to}`);
        if (id) assert.ok(path && path !== from ? ids.get(path)?.has(id) : html.includes(` id="${id}"`), `${from}: ${to}`);
        continue;
      }
      if (to.startsWith(site.docs)) {
        const place = to.slice(site.docs.length).split('#')[0].replace(/^\/|\/$/g, '');
        assert.ok(['.md', '/_index.md'].some((end) => existsSync(at(`../docs-site/content/${place || '.'}${end}`))), `${from}: ${to}`);
      }
      const file = /\/(?:blob|tree)\/main\/([^"#]+)/.exec(to.startsWith(site.repo) ? to : '');
      if (file) assert.ok(existsSync(at(`../${file[1]}`)), `${from}: ${to}`);
    }
    // One of each, or a link leads to the wrong one.
    const names = all(html, /\sid="([^"]+)"/g);
    assert.equal(new Set(names).size, names.length, `${from}: an id is there twice`);
  }
});

test('every page is there in every language, says what it is, and is in the list for search engines', () => {
  const map = readFileSync(at('dist/sitemap.xml'), 'utf8'), seen = new Map();
  for (const t of LANGUAGES) for (const id of ['', ...PAGES.map((one) => one.id)]) {
    const path = address(t, id), html = finished.get(path);
    assert.ok(map.includes(`<loc>${site.url}${path}</loc>`), path);
    assert.ok(html.includes(`<html lang="${t.lang}">`) && html.includes(`<link rel="canonical" href="${site.url}${path}">`), path);
    // The choice of a language stays on the page that somebody reads.
    for (const other of LANGUAGES) {
      assert.ok(html.includes(`<link rel="alternate" hreflang="${other.lang}" href="${site.url}${address(other, id)}">`), `${path} to ${other.lang}`);
      assert.ok(html.includes(`<a href="${address(other, id)}" lang="${other.lang}" hreflang="${other.lang}"`), `${path} to ${other.lang}`);
    }
    assert.equal(html.split('<h1').length, 2, `${path}: one main heading`);
    assert.doesNotMatch(html, /undefined|\[object|NaN|>null/, path);
    const [title] = all(html, /<title>([^<]+)<\/title>/g), [description] = all(html, /<meta name="description" content="([^"]+)">/g);
    for (const text of [title, description]) {
      assert.ok(!seen.has(text), `${path} says the same as ${seen.get(text)}: ${text}`);
      seen.set(text, path);
    }
    assert.ok(title.length <= 65 && description.length >= 50 && description.length <= 175, `${path}: a title of ${title.length} and a description of ${description.length} characters`);
    assert.deepEqual(refused(path, html), [], path);
  }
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

test('the playground has its small shop, and leads to the demo first once there is one', () => {
  const one = PAGES.find(({ id }) => id === 'playground'), first = /class="button">([^<]*)<|class="button small publish"/;
  for (const t of LANGUAGES) {
    const now = draw({ t, demo: null }, undefined, one), later = draw({ t, demo: 'https://demo.example/' }, undefined, one), { open, hour } = one.words[t.lang];
    assert.ok(!now.includes(open) && !now.includes(hour) && first.exec(now)[0].includes('publish'), t.lang);
    assert.ok(later.includes(`<a href="https://demo.example/" class="button">${open}</a>`) && later.includes(hour), t.lang);
    assert.equal(first.exec(later)[1], open, t.lang);
    for (const html of [now, later]) assert.match(html, /<div class="model"[^]*src="\/playground\.js"|src="\/playground\.js"[^]*<div class="model"/, t.lang);
  }
  // No other page loads its script.
  for (const [path, html] of finished) assert.equal(html.includes('/assets/playground-'), path.endsWith('/playground'), path);
});

test('the prices are the same in every language, and lead to somebody who answers', () => {
  const numbers = (one) => JSON.stringify([one.plans, one.cloudMore]).match(/\d[\d.,]*/g).map((text) => text.replace(/\D/g, ''));
  for (const t of LANGUAGES) {
    const html = draw({ t }), part = html.slice(html.indexOf('id="pricing"'));
    assert.deepEqual(numbers(t), numbers(LANGUAGES[0]), t.lang);
    // Free first, with the way to install it. All others are written for.
    assert.ok(part.indexOf(`href="${t.path}#install"`) < part.indexOf(`href="mailto:${site.sales}?subject=Gesso%20Cloud:%20Site"`), t.lang);
    assert.equal(part.split(`href="mailto:${site.sales}`).length - 1, t.plans.length, t.lang);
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

test('the installer puts gesso where the second command looks for it', () => {
  assert.match(draw({ install: 'https://gessocms.com/install.sh' }), /\n~\/\.local\/bin\/gesso</);
  assert.match(readFileSync(at('../install.sh'), 'utf8'), /GESSO_INSTALL_DIR:-\$\{HOME\}\/\.local\/bin/);
});

test('the prompt leads an agent to steps that are there, and leaves the decisions to the person', () => {
  const steps = readFileSync(at('dist/start.md'), 'utf8');
  for (const t of LANGUAGES) {
    const prompt = /<p class="prompt" hidden><code>([^<]+)<\/code>/.exec(draw({ t }))[1];
    assert.ok(prompt.includes(`${site.url}/start.md`), t.lang);
  }
  for (const [, path, anchor] of steps.matchAll(/\(https:\/\/docs\.gessocms\.com\/([^)#]*?)\/?(?:#([^)]+))?\)/g)) {
    const text = readFileSync(at(`../docs-site/content/${path}.md`), 'utf8');
    if (anchor) assert.ok([...text.matchAll(/^#+ (.+)$/gm)].some(([, name]) => name.toLowerCase().replaceAll(/[^a-z0-9]+/g, '-') === anchor), `${path}#${anchor}`);
  }
  // What it names is there under that name.
  const tools = readdirSync(at('../crates/gesso-server/src'), { recursive: true }).filter((file) => file.endsWith('.rs')).map((file) => readFileSync(at(`../crates/gesso-server/src/${file}`), 'utf8')).join('\n');
  const named = new Set(steps.match(/`(?:get|read|edit|create|add|find|undo)_[a-z]+`/g));
  assert.equal(named.size, 7);
  for (const name of named) assert.ok(tools.includes(`"${name.slice(1, -1)}"`), name);
  assert.equal(JSON.parse(readFileSync(at('../editor/src/words/en/connect.json'), 'utf8'))['words.suggest_changes'], 'Suggest changes');
  assert.match(steps, /Never ask for their password/);
  assert.match(steps, /You cannot publish/);
  // Its examples are JSON, the ready-made sections are there, and what it says about errors is so.
  const examples = [...steps.matchAll(/```json\n(.*?)```/gs)].map(([, text]) => JSON.parse(text));
  assert.equal(examples.length, 3);
  for (const [, code] of steps.matchAll(/`((?:ref|text)_not_found|changed_since|[a-z]+_(?:field|kind|refused|design|person|down))`/g)) assert.ok(tools.includes(`=> "${code}"`), code);
});

test('programs find every page of the docs, with what it is about', () => {
  const list = readFileSync(at('dist/llms.txt'), 'utf8');
  for (const part of ['write', 'run', 'build']) {
    for (const file of readdirSync(at(`../docs-site/content/${part}`)).filter((name) => name !== '_index.md')) assert.ok(list.includes(`](${site.docs}/${part}/${file.slice(0, -3)}/): `), file);
  }
  assert.doesNotMatch(list, /undefined|NaN/);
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
      assert.doesNotMatch(html, /rel="stylesheet"|\sstyle="|<script|\son\w+="|<form[^>]*\saction=/i, file);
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

/** Sentences that are the same in two languages, so one of them was forgotten. */
const same = (one, other) => typeof one === 'string' ? (one.length > 40 && one === other ? [one] : []) : one && typeof one === 'object' ? Object.keys(one).flatMap((key) => same(one[key], other[key])) : [];

test('every language says everything, and leads to the others', () => {
  /** The words without their values: names, how many there are of each, and what is a link or stays on one line. */
  const shape = (value) => Array.isArray(value) ? value.map(shape) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([key, one]) => [key, shape(one)]))
    : typeof value === 'string' ? [value.match(/\[.+?\]/g)?.length ?? 0, value.match(/\{.+?\}/g)?.length ?? 0, value !== ''].join() : typeof value;
  for (const { id, words } of PAGES) for (const { lang } of LANGUAGES) {
    assert.deepEqual(shape(words[lang]), shape(words.en), `${id} in ${lang}`);
    if (lang !== 'en') assert.ok(!same(words[lang], words.en).length, `${id} in ${lang} says in English: ${same(words[lang], words.en)}`);
  }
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
    // Every page is in the lists at the top, in those of a phone and at the end. Those about leaving another system are in none for now.
    const html = draw({ t }), unlisted = (id) => id === 'migrate' || id.startsWith('compare/');
    for (const { id } of PAGES) assert.equal(html.split(`<a href="${t.path}${id}">`).length >= 4, !unlisted(id), `${id} in ${t.lang}`);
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
  assert.match(full, /id="speed"/);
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
    for (const path of finished.keys()) assert.equal((await fetch(base + path)).status, 200, path);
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
