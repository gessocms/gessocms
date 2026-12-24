// What people come for, and how many clicks, entries and choices it takes them: once with a mouse, once with the keyboard alone.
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
  ['an example goes online with one’s own mail address in it', 'online', 3, { own: true, madeUp: false }],
  ['a typo is corrected on a page that is live', 'typo', 5, 'A new first line'],
  ['a page of one’s own goes online and into the menu', 'page', 9, { text: 1, menu: 1 }],
  ['a post is planned for a day', 'plan', 6, /Summer weddings/],
  ['a page of a starter goes back to what is live', 'starterBack', 2, true],
  ['a page of one’s own goes back to what is live', 'ownBack', 2, true],
  ['an imported page goes back to what is live', 'importedBack', 2, true],
  ['the draft of a post goes back to what is live', 'postBack', 2, true],
  ['the picture of a post is changed', 'picture', 5, true],
];

for (const [name, job, most, result] of JOBS) {
  test(name, { timeout: 120_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    for (const how of ['mouse', 'keyboard'] as const) {
      const done = await work(browser, BIN, job, how);
      if (result instanceof RegExp) expect(done.result as string).toMatch(result);
      else expect(done.result).toEqual(result);
      expect(done.actions).toBeLessThan(most + 1);
    }
  });
}
