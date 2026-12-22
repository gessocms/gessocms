// Build a collection list in the editor, undo and redo it, and check that visitors get it.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { buildList } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a list built in the editor survives undo and shows its items to visitors', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { canvas, undone, published } = await buildList(browser, BIN);
  const before = ['Written slowly.', 'Write back', 'hello@example.com'];
  expect(canvas).toEqual([...before, 'Alpha', 'Alpha']);
  expect(undone).toEqual(before);
  expect(published).toEqual(canvas);
});
