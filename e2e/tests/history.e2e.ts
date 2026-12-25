// Any two versions of a page side by side, and single blocks of one.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { someOfAVersion } from '../support/history.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('two versions are compared, and one block comes back without the rest', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await someOfAVersion(browser, BIN)).toEqual({
    // Words from after both are in neither.
    second: 0,
    sides: ['Before', 'After'],
    marks: ['Look after what you have.', 'First title'],
    along: 150,
    offered: 3,
    same: true,
    back: true,
    undone: true,
  });
});
