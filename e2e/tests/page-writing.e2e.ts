// Write formatted text on a page in the writing editor, and check that visitors get it with its film.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { writeOnPage } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('formatted text on a page is written in the writing editor and its film plays', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await writeOnPage(browser, BIN)).toEqual({
    card: 'YouTube video\nShown on the published page',
    shown: 'Fish & chips',
    inPlace: 0,
    film: 'Playing',
    list: ['Salt'],
  });
});
