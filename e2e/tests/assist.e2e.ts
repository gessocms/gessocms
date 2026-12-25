// The AI of the editor: nothing speaks of it without a key, and with one it helps where people write.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { askAi } from '../support/assist.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a person with a key asks for a post, texts, a page, a summary and a description, and takes each back', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await askAi(browser, BIN)).toEqual({
    silent: true,
    post: '“Open on Sunday” is ready.',
    used: 'This answer took 1,280 tokens, the unit that your provider charges by. 1,280 this month, in one question.',
    body: 'From May we open on Sundays too.\n\nBread\n\nRolls',
    shorter: 'Baked before sunrise.',
    undone: true,
    stopped: 0,
    heard: 1,
    limit: 'The provider takes no more questions for a moment. Wait a minute and try again.',
    refused: 'The model declined to answer this. Nothing was changed. Say it in another way, or choose another model.',
    translated: 'Frisch gebacken.',
    back: true,
    note: 'I made the heading shorter.',
    summary: 'The heading is new. It says “Baked before sunrise” now.',
    told: true,
    // The first page named a section that does not exist. The model heard that, and did better.
    asked: 2,
    discarded: 1,
    picture: 'A green field under a clear sky.',
  });
});
