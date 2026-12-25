// A site can turn on dark mode at any time, so every starter and every ready-made section has to be readable in it.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { hardToRead } from '../support/dark.ts';
import { engine } from '../support/engine.ts';
import { SITES } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

for (const name of SITES.filter((name) => name !== 'every block')) {
  test(`light and dark are both readable: ${name}`, { timeout: 120_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    const { looked, hard } = await hardToRead(browser, BIN, name);
    expect(hard).toEqual([]);
    expect(looked).toBeGreaterThan(1);
  });
}
