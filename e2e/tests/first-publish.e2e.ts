// A new site from its starter: the first own post, a planned one on a phone, and an address that keeps working.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { publishFirst } from '../support/first-publish.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('the first own post on a starter gives a site that visitors can use', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await publishFirst(browser, BIN)).toEqual({
    offered: ['Blog\nPage at /blog/', 'Home\nFront page', 'About\nPage at /about/'],
    ticked: [true, false, false],
    home: 1,
    sample: 0,
    list: 200,
    listed: 1,
    planned: true,
    fits: true,
    off: 404,
    kept: 'our-first-own-post',
    leads: '/blog/another-title/',
  });
});
