// Head office and a location, each a server of its own: one change, a service, a request, and leaving.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { oneBrand } from '../support/brand-network.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a change of head office reaches its location, which keeps what is its own', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { fixed, ...found } = await oneBrand(browser, BIN);
  expect(found).toEqual({
    wrong: [], before: 0, missing: 0, first: true, counted: 2, second: true, ours: true, typed: false, off: true, on: true, keys: true, back: true, alone: true,
  });
  expect(fixed).toContain('Head office keeps this the same at all locations.');
});
