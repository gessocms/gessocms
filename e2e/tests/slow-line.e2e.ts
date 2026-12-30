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

test('the editor opens and moves between its screens quickly over a slow line', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const times = await overSlowLine(browser, BIN, 3, false, fastest);
  const slow: string[] = [];
  const atMost = (what: string, found: number, limit: number) => found > limit && slow.push(`${what}: ${found}, at most ${limit}`);
  for (const name of ['post', 'page', 'home'] as const) {
    const { first, again, asked, askedAgain, twice, unused } = times[name];
    atMost(`${name}, first time, ms`, first, 800);
    atMost(`${name}, again, ms`, again, 400);
    // Files and answers, whatever the computer that measures is busy with.
    atMost(`${name}, first time, answers`, asked, 56);
    atMost(`${name}, again, answers`, askedAgain, 16);
    expect([...twice, ...unused]).toEqual([]);
  }
  for (const [name, time] of Object.entries(times.clicks)) atMost(`${name} in the menu, ms`, time, 300);
  expect(slow).toEqual([]);
});
