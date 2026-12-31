// How long the editor takes over a network with 40 ms and 20 Mbit/s. On localhost everything is quick,
// so a screen that asks for one thing after the other shows only here.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { fastest, overSlowLine } from '../support/slow-line.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

/** Other tests keep this computer busy meanwhile. A time counts when it is too long each time. */
const TRIES = 3;

test('the editor opens and moves between its screens quickly over a slow line', { timeout: 300_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  let slow: string[] = [];
  for (let nth = 1; nth <= TRIES; nth++) {
    const times = await overSlowLine(browser, BIN, 3, false, fastest);
    slow = [];
    const many: string[] = [];
    const atMost = (list: string[], what: string, found: number, limit: number) =>
      found > limit && list.push(`${what}: ${found}, at most ${limit}`);
    for (const name of ['post', 'page', 'home'] as const) {
      const { first, again, asked, askedAgain, twice, unused } = times[name];
      atMost(slow, `${name}, first time, ms`, first, 800);
      atMost(slow, `${name}, again, ms`, again, 400);
      // Files and answers, whatever the computer that measures is busy with.
      atMost(many, `${name}, first time, answers`, asked, 56);
      atMost(many, `${name}, again, answers`, askedAgain, 16);
      expect([...twice, ...unused]).toEqual([]);
    }
    for (const [name, time] of Object.entries(times.clicks)) atMost(slow, `${name} in the menu, ms`, time, 300);
    expect(many).toEqual([]);
    if (!slow.length) return;
    console.log(`too slow, time ${nth} of ${TRIES}:`, slow.join('; '));
  }
  expect(slow).toEqual([]);
});
