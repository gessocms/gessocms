// "Head office should approve it first": what has no draft can be sent for review as well.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { askForAnEnd, askHeadOffice } from '../support/approval.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('a change for many locations goes to head office, comes back once, and is approved', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await askHeadOffice(browser(), BIN)).toEqual({ same: true, early: true, needsNote: true, kept: 'from €987', online: true, first: true, errors: [] });
});

test('somebody who only writes asks for the day a post goes offline', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await askForAnEnd(browser(), BIN)).toEqual({ before: null, day: true, after: 'pending', at: '2099-05' });
});
