// A second installation to try things out, and drafts on a front end of the site's own.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { agencyAndClient, previewElsewhere, promoteOver } from '../support/two-sites.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a page goes from one installation to the other and back', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { said: _, ...found } = await promoteOver(browser, BIN);
  expect(found).toEqual({
    compared: 1, named: true, brought: 0, after: 'Tried out first', undone: 0, back: true, secret: false,
  });
});

test('a preview link shows a draft on a front end of the site’s own', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await previewElsewhere(browser, BIN)).toEqual({
    shown: 'Own front end: Not out yet', here: true, ended: 'This preview has ended',
  });
});

test('an agency sees how the site of a client is and signs in there', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await agencyAndClient(browser, BIN)).toEqual({
    refused: 'This key may do more than is needed. Make one there with only “Read the menu and redirects”.', before: 0, at: true, role: 'editor', people: 2,
  });
});
