// An AI app is connected through the browser, asks about the site, and is disconnected.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { connectAnApp } from '../support/connect.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a person connects an AI app, sees it in the list and disconnects it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { title, ...seen } = await connectAnApp(browser, BIN);
  expect(title).toContain('Connect Test App to ');
  expect(seen).toEqual({
    sent: true,
    // Look, suggest, and publish what people kept: there are tools for each of them now.
    levels: 3,
    denied: 'access_denied',
    stayed: true,
    mistake: 'unsupported_response_type',
    replace: false,
    offered: true,
    keyAfter: 401,
    asked: true,
    secondAfter: 401,
    state: true,
    overview: true,
    listed: 'Test App',
    after: 401,
    withKey: 200,
    shownAgain: 0,
    keyListed: 1,
  });
});
