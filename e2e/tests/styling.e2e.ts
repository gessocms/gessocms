// Dark mode, block styles, moments and movement, from the editor to the visitor.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { blockStyles, darkMode } from '../support/styling.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('visitors get dark mode from their device, or choose it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { before, device, chosen, whole } = await darkMode(browser(), BIN);
  expect(before).toEqual({ dark: false, readable: true, scripts: 0 });
  expect(device.light).toEqual({ dark: false, readable: true, scripts: 0 });
  expect(device.dark).toEqual({ dark: true, readable: true, scripts: 0 });
  expect(whole).toBe(true);
  // The device is dark, the visitor chose light, and that holds on the next visit.
  expect(chosen).toEqual({ dark: false, readable: true, withScript: true });
});

test('a block style, a moment and a movement reach visitors', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { before, after, pressed, moving, still, renamed, count, over } = await blockStyles(browser(), BIN);
  expect(before).toBe('0px');
  expect(after).toBe('12px');
  expect(pressed).toBe('0.4');
  expect(moving).toBe(1);
  expect(still).toBe(0);
  expect(renamed).toBe(true);
  expect(count).toBe('1×');
  expect(over).toBe(false);
});
