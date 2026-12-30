import assert from 'node:assert/strict';
import { test } from 'node:test';
import { LANGUAGES } from '../src/shared.mjs';
import { PAGES } from '../src/pages/index.mjs';

const site = { docs: 'https://docs.example', repo: 'https://repo.example', install: 'https://install.example' };
const amounts = (text) => text.replaceAll('&nbsp;', ' ').match(/\$ ?\d+/g)?.map((one) => one.replace(/\D/g, '')) ?? [];

test('a comparison has 8 to 12 rows, both sides about equal, and the same amounts in every language', () => {
  const pages = PAGES.filter(({ id }) => id.startsWith('compare/'));
  assert.equal(pages.length, 4);
  for (const { id, words, main } of pages) {
    const drawn = LANGUAGES.map((t) => main({ site, t, w: words[t.lang] }));
    for (const [i, html] of drawn.entries()) {
      const rows = html.match(/<th scope="row"/g).length;
      assert.ok(rows >= 8 && rows <= 12, `${id}: ${rows} rows`);
      assert.equal(words[LANGUAGES[i].lang].chooseGesso.length, words[LANGUAGES[i].lang].chooseOther.length, id);
      assert.doesNotMatch(html, /USUS|PRICE| nbsp;|&nbsp;nbsp/, id);
      assert.deepEqual(amounts(html), amounts(drawn[0]), `${id} in ${LANGUAGES[i].lang}`);
      // The price of Gesso is the one of the smallest plan.
      assert.ok(html.replaceAll('&nbsp;', ' ').includes(LANGUAGES[i].plans[1][1]), `${id} in ${LANGUAGES[i].lang}`);
    }
  }
});
