// Everyday work on a starter: links found by words, sections that wait for their list, and notes for a reviewer.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { writeDaily } from '../support/daily.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('words find a page to link to, an empty list shows nothing, and a review can come with a note', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await writeDaily(browser, BIN)).toEqual({
    empty: 0,
    words: 'about',
    body: '<p><a href="/about">Read this</a></p>',
    plain: ['in_review', ''],
    noted: ['in_review', 'Is the date right?'],
  });
});
