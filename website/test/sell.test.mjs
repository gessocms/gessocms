// The pages /pricing and /showcase, without building the website, as another test does that at the same time.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { LANGUAGES } from '../src/page.mjs';
import { sides } from '../src/pages/pricing.mjs';
import { PAGES } from '../src/pages/index.mjs';

const read = (path) => JSON.parse(readFileSync(new URL(`../data/${path}`, import.meta.url), 'utf8'));
const find = (id) => PAGES.find((one) => one.id === id);
const draw = (id, t, more = {}) => find(id).main({ t, w: find(id).words[t.lang], site: read('site.json'), examples: read('examples.json'), pages: PAGES, picture: (name, alt) => `<img src="${name}" alt="${alt}">`, ...more });

test('the table of the plans says what the cards say, in every language', () => {
  const digits = (cells) => cells.map((text) => (text.match(/\d[\d.,]*/g) ?? []).map((one) => one.replace(/\D/g, '')).join(' '));
  for (const t of LANGUAGES) {
    const table = sides({ t, w: find('pricing').words[t.lang] });
    assert.ok(table.every((row) => row.length === t.plans.length + 1), t.lang);
    const [price, , websites, people, space, messages, locations, , , , backups, help] = table.map(([, ...cells]) => digits(cells));
    assert.deepEqual([price, websites, people, space, messages, locations, backups, help], [
      ['', '29', '69', '179 10 99 5 12 10', '', '699'], ['', '1', '1', '10', '', ''], ['', '3', '10', '25', '', ''], ['', '10', '50', '200', '', ''],
      ['', '1000', '10000', '', '', ''], ['', '', '10', '', '', ''], ['', '30', '90', '', '', ''], ['', '2', '1', '', '', '1'],
    ], t.lang);
    // The numbers that the table takes from a sentence are the ones that it means.
    const [, site, pro, studio] = t.plans.map(([, , , brings]) => digits(brings));
    assert.deepEqual([site.slice(1, 4), site[5], pro.slice(1, 3), pro[5], studio[1]], [['3', '10', '1000'], '30', ['10 50 10000', '10'], '90', '25 200'], t.lang);
  }
});

test('a price stays on one line, and no half of a sign is left in it', () => {
  for (const t of LANGUAGES) {
    const html = draw('pricing', t), [price] = sides({ t, w: find('pricing').words[t.lang] });
    assert.doesNotMatch(html, /(?<!&)nbsp;|&amp;nbsp;/, t.lang);
    assert.ok(price.every((text) => !/\$ \d/.test(text)), t.lang);
    assert.ok(/<h1[^>]*>[^]*?\$\u00a0?29[^]*?<\/h1>/.test(html), t.lang);
  }
});

test('no price is written down on a page: they come from the plans', () => {
  for (const id of ['pricing', 'features', 'small-business', 'teams', 'agencies', 'franchise', 'enterprise', 'showcase']) {
    assert.doesNotMatch(readFileSync(new URL(`../src/words/pages/${id}.mjs`, import.meta.url), 'utf8').replaceAll('${', ''), /\$/, id);
  }
});

test('websites of others stand before the examples, and without any there is no word about them', () => {
  const sites = [{ id: 'bakery', title: 'Corner Bakery', url: 'https://bakery.example/', about: { en: 'Bread.', 'pt-BR': 'Pão.', es: 'Pan.' } }];
  for (const t of LANGUAGES) {
    const { sent } = find('showcase').words[t.lang];
    const without = draw('showcase', t, { sites: [] }), html = draw('showcase', t, { sites });
    assert.ok(!without.includes(sent.lead) && !without.includes('id="sites"'), t.lang);
    assert.ok(html.includes(sent.lead) && html.includes(sites[0].about[t.lang]), t.lang);
    assert.ok(html.indexOf('https://bakery.example/') > 0 && html.indexOf('https://bakery.example/') < html.indexOf('id="examples"'), t.lang);
    assert.doesNotMatch(html, /undefined/, t.lang);
  }
  for (const { id, title, url, about } of read('showcase.json')) {
    assert.ok(title && url.startsWith('https://') && LANGUAGES.every(({ lang }) => about[lang]), id);
    for (const size of ['', '-small']) assert.ok(existsSync(new URL(`../pictures/site-${id}${size}.webp`, import.meta.url)), id);
  }
});

test('the form that the showcase names is there', () => {
  const [, name] = /^name: (.+)$/m.exec(readFileSync(new URL('../../.github/ISSUE_TEMPLATE/website.yml', import.meta.url), 'utf8'));
  for (const t of LANGUAGES) assert.ok(draw('showcase', t).includes(`“${name}”`), t.lang);
});
