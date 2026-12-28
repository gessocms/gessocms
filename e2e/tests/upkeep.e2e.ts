// The look for a new version, which an owner switches on, and all content of the site in one ZIP.
// On a server of its own, with the binary in GESSO_BIN or target/debug/gesso.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { upkeep } from '../support/upkeep.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN = process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('an owner hears of a new version, and takes all content along', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { before, asked, errors, name, zip } = await upkeep(browser, BIN);
  // Nobody is asked before somebody wants it, and the question says nothing about the site.
  expect(before).toEqual({ on: false, asked: 0 });
  expect(asked.length).toBe(2);
  expect(asked.every((one) => /^GET gesso$/i.test(one))).toBe(true);
  expect(name.endsWith('.zip')).toBe(true);
  for (const file of ['site.json', 'pages.json', 'media.json', 'README.txt', 'pages/']) expect(zip.includes(file)).toBe(true);
  expect(errors).toEqual([]);
});
