// Design the page of an item: preview it with other items, connect and disconnect a field, and list the other items.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { designItems } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('the page of a note is designed with real notes', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await designItems(browser, BIN)).toEqual({
    date: 'December 1, 2026',
    kept: 'December 1, 2026',
    all: ['Alpha', 'Beta'],
    others: ['Beta'],
  });
});
