// What people come for, and how many clicks, entries and choices it takes them: with a mouse and with the keyboard alone, on a desktop and on a phone.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { work, type Job } from '../support/jobs.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

/** One more action than this and the test fails. Fewer is fine. */
const JOBS: [string, Job, number, unknown][] = [
  // Three entries and one button. The prices of the example stay a draft, and nothing leads there.
  ['a shop goes online with its own phone number, hours and address', 'online', 4, { pages: 2, broken: [], prices: 404, missing: [], madeUp: [] }],
  ['a typo is corrected on a page that is live', 'typo', 5, 'A new first line'],
  ['a typo is corrected from the public address of the page', 'typoThere', 4, 'A new first line'],
  ['a page of one’s own goes online and into the menu', 'page', 7, { text: 1, menu: 1 }],
  ['a post is planned for a day', 'plan', 6, /Summer weddings/],
  ['a page of a starter goes back to what is live', 'starterBack', 2, true],
  ['a page of one’s own goes back to what is live', 'ownBack', 2, true],
  ['an imported page goes back to what is live', 'importedBack', 2, true],
  ['the draft of a post goes back to what is live', 'postBack', 2, true],
  ['the picture of a post is changed', 'picture', 5, true],
  ['a price list gets one more price that looks like the others', 'price', 2, { prices: 4, alike: true }],
];

/** With the keyboard alone the way there counts too: this many keys at most, from the start screen to the published page. */
const KEYS: Record<Job, number> = {
  online: 35, typo: 48, typoThere: 38, page: 46, plan: 58, starterBack: 25, ownBack: 25, importedBack: 25, postBack: 25, picture: 72, price: 45,
};

for (const [name, job, most, result] of JOBS) {
  test(name, { timeout: 180_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    for (const width of [1440, 390]) {
      for (const how of ['mouse', 'keyboard'] as const) {
        const done = await work(browser, BIN, job, how, width);
        if (result instanceof RegExp) expect(done.result as string).toMatch(result);
        else expect(done.result).toEqual(result);
        expect(done.actions).toBeLessThan(most + 1);
        expect(done.keys).toBeLessThan(KEYS[job] + 1);
      }
    }
  });
}
