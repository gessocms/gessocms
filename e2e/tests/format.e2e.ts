// Bold words and a link in plain text on a page.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { formatWords } from '../support/format.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const live = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('selected words in a plain text of a page become bold or a link, with the chooser of the articles', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await formatWords(live(), BIN)).toEqual({
    pressed: 'true',
    linked: { text: 'Bread &amp; <b><a href="https://example.org/rolls">rolls</a></b> every morning', rich: true },
    // A heading is bold already.
    heads: 2, bold: 0,
    headed: 'Fresh <a href="/">bread</a>',
  });
});
