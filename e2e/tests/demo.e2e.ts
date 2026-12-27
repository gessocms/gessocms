// The public demo: whoever opens the link changes a price in a copy of their own.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { tryTheDemo } from '../support/demo.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

for (const [width, height] of [[1440, 900], [768, 1024], [390, 844]]) {
  test(`a visitor of the demo changes a price, ${width} px wide`, { timeout: 90_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    expect(await tryTheDemo(browser, BIN, width, height)).toEqual({
      ends: true, install: true, sight: true, published: 1, seen: 0,
      sent: '/demo?again', outside: [], errors: [],
    });
  });
}
