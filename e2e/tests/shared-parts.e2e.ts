// A section that is edited once and stands on several pages.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { correctWords, dressPart, shareSection } from '../support/shared-parts.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a shared part changes on every page at once, and a page keeps what it says itself', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await shareSection(browser, BIN)).toEqual({
    names: ['Call us'],
    before: [],
    first: ['Ring us', 'We answer until six.'],
    second: ['Come by', 'We answer until six.'],
    stillPart: false,
    used: 'Used on 2 pages',
    uses: ['the page "Home"', 'the page "Visit", only on the live page'],
  });
});

test('an editor without the design corrects the words around every page, from a page', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await correctWords(browser, BIN)).toBe(1);
});

test('a page chooses the look of a shared part, leaves out what it may, and no part stands in itself', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await dressPart(browser, BIN)).toEqual({
    big: 'Call us 60px',
    usual: 'Call us 24px',
    fields: ['Look\nUsual look\nBig', 'Headline', 'Show button on this page', 'Button: words', 'Button: link', 'Text: words'],
    online: ['Write to us 60px', 1, 0],
    circle: '“Card” shows “Note” already, so it cannot stand in it.',
  });
});
