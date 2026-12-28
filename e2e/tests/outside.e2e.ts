// Code from other services, let in by an owner. The services are stand-ins: nothing leaves this computer.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { codeFromOutside } from '../support/outside.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a newsletter, comments and a checkout of other services stand on a page, and reach nothing else', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await codeFromOutside(browser, BIN)).toEqual({
    refused: 'Write only the host, such as js.example.com.',
    tried: 'no page, no storage, nothing sent',
    joined: 'email=ada%40example.com',
    comments: 'Comments on bread',
    reached: ['js.news.example.com', 'news.example.com', 'pay.example.com', 'talk.example.com'],
    logged: true, named: true, asBefore: true,
  });
});
