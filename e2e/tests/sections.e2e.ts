// Ready-made sections, the blocks in them, and what a starter made up.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { openShop, placedWell } from '../support/sections.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a shop adds a section and a map, and gets a message through its form', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await openShop(browser, BIN)).toEqual({
    before: ['Still from the example: the phone number, the opening hours and the address.'],
    folds: 3,
    map: 'https://www.google.com/maps?q=Gartenstra%C3%9Fe+12%2C+K%C3%B6ln&output=embed',
    answer: true,
    scripts: 0,
    arrived: true,
  });
});

test('what belongs together stands together, on a phone and on a desktop', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await placedWell(browser, BIN)).toEqual({
    order: true,
    line: [3, true],
    // Only its own headings, and not those of the page around it.
    contents: ['First part', 'Second part', 'Third part'],
    apart: true,
  });
});
