// What visitors see is always said in words, and there is a way back from it.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { planAhead, planBar, wayBack, withoutDesign } from '../support/trust.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('a page goes online, the old version is put back, and the draft goes back to what is live', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await wayBack(browser(), BIN)).toEqual({
    first: 'Visitors will see it as the home page of your site',
    asked: 0,
    published: 'Look after things',
    back: true,
    // Published, changed, put back.
    versions: 3,
    marked: ['things', 'what you have.'],
    draft: true,
  });
});

test('a date to come plans a post in the time zone of the site', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await planAhead(browser(), BIN)).toEqual({ zone: true, whole: true, at: Date.parse('2099-05-07T00:00:00Z'), listed: true });
});

test('a page with a plan says so in the bar at any width, beside what is saved', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await planBar(browser(), BIN)).toEqual([]);
});

test('an editor without the design still writes, publishes and changes the menu', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await withoutDesign(browser(), BIN)).toEqual({ screens: [[1, 0, 1, 1], [1, 1, 0, 0]], build: 0, kept: true, versions: 1, approved: 'Letters' });
});
