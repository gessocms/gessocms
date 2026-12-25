// Pages that others start from, on the same site and on another one.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { carryToAnotherSite, startFromOwn } from '../support/templates.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function live() {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
}

test('a page is saved as a template, and another one starts from it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await startFromOwn(live(), BIN)).toEqual({ same: true, left: 0, slug: 'winter' });
});

test('a template file brings pages to another site as drafts, after a look', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await carryToAnotherSite(live(), BIN)).toEqual({
    name: 'flower-shop.gesso.zip',
    // What is shown asks nobody but this server. Each picture has an address there, instead of
    // standing in the preview once for each place that shows it.
    pictures: [true],
    asked: [],
    unchanged: true,
    added: true,
    kept: true,
    online: [404],
    theme: true,
  });
});
