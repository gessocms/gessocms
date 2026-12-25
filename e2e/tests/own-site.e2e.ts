// What an owner does with a site that began as an example.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { newNumber, putLogo, readableOnPhone, readableWords, tidyFields } from '../support/own-site.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const browserOf = async (app: { open: (path: string) => Promise<unknown> }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('another telephone number goes into its link, and no page keeps the old one unnoticed', { timeout: 120_000 }, async ({ app }) => {
  expect(await newNumber(await browserOf(app), BIN)).toEqual({ named: true, home: ['0201 118 220', 'tel:0201118220'], contact: false });
});

test('a logo stands in the header in place of the name', { timeout: 120_000 }, async ({ app }) => {
  expect(await putLogo(await browserOf(app), BIN)).toEqual({ before: 0, after: [1, 'Home', true, true] });
});

test('the tools on the canvas leave the words readable, and an empty picture is one click away', { timeout: 180_000 }, async ({ app }) => {
  expect(await readableWords(await browserOf(app), BIN)).toEqual({ over: [], enough: true, whole: ['center', true, true], beside: true });
});

test('on a phone the tools leave the words readable too', { timeout: 180_000 }, async ({ app }) => {
  expect(await readableOnPhone(await browserOf(app), BIN)).toEqual({ over: [], enough: true, docked: true });
});

test('what has no page asks for no address, and a name stands clear above its field', { timeout: 120_000 }, async ({ app }) => {
  expect(await tidyFields(await browserOf(app), BIN)).toEqual({ courses: [1, 1], tags: [0, 0], clear: true });
});
