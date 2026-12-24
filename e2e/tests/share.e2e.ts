// A guest reads a draft behind a link, says something about it, and is shut out when the owner withdraws the link.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { sharePreview } from '../support/share.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a preview link shows one draft to a guest until it is withdrawn', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await sharePreview(browser, BIN)).toEqual({
    asked: 'This preview has a password',
    shown: 'Almost out',
    text: 1,
    elsewhere: 404,
    author: 'Cleo (guest)',
    open: 'Open comments (1)',
    ended: 'This link does not work any more',
    listed: true,
    comments: 0,
  });
});
