// What the editor shows is what visitors get: every starter and the page of an item, published and on the canvas, at phone,
// tablet and desktop width. Boxes may differ by 1px. Colours and type may not differ at all.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { compareSite, compareStyles, compareTemplate, SITES } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

for (const name of SITES) {
  test(`the canvas matches the published site: ${name}`, { timeout: 120_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    const { compared, problems } = await compareSite(browser, BIN, name);
    expect(problems).toEqual([]);
    expect(compared).toBeGreaterThan(0);
  });
}

test('the canvas shows effects, block styles and dark mode as visitors get them', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { compared, problems } = await compareStyles(browser, BIN);
  expect(problems).toEqual([]);
  expect(compared).toBeGreaterThan(0);
});

test('the canvas of an item template matches the pages of its items', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { compared, problems } = await compareTemplate(browser, BIN);
  expect(problems).toEqual([]);
  expect(compared).toBeGreaterThan(0);
});
