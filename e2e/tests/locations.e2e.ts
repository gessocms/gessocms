// A chain: head office changes many shops at once, and each shop works on what is its own.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { chainInLanguages, changeForMany, findShop, workForOne } from '../support/locations.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('head office changes all shops at once, sees it before, and takes it back', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await changeForMany(browser(), BIN)).toEqual({
    steps: 6, real: 3, early: false, online: true, back: true, draft: false, phone: true, tried: [true, true], ended: true, errors: [],
  });
});

test('a shop writes on its own page and asks head office, on a phone', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await workForOne(browser(), BIN)).toEqual({ others: 0, cut: [], notice: true, alone: true, waits: true, approved: true, errors: [] });
});

test('the screens for a chain have room for their texts in every language', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await chainInLanguages(browser(), BIN)).toEqual([]);
});

test('a visitor finds the shop in a town', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await findShop(browser(), BIN)).toEqual({ box: true, all: 12, town: ['Harbour Street'], none: [], said: true, again: 12 });
});
