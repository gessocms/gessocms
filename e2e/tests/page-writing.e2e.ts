// Write formatted text in its place on the canvas, undo part of it from the keyboard, and check that visitors get it with its film.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { writeOnPage } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('formatted text is written on the canvas, with the undo of the page, and its film plays', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await writeOnPage(browser, BIN)).toEqual({
    typed: 'Salt and sand',
    card: 'YouTube video\nShown on the published page',
    shown: 'Fish & chips',
    film: 'Playing',
    list: ['Salt'],
  });
});
