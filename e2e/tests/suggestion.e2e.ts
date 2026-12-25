// What an app suggests, read and decided by a person. Looking at it asks no other computer for anything.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { openAnUnreadDraft, reviewASuggestion } from '../support/suggestion.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a person reads a suggestion, keeps two of three pages and publishes', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { away, ...seen } = await reviewASuggestion(browser, BIN);
  expect(away.map((url) => url.replace(/127\.0\.0\.1:\d+/, 'elsewhere'))).toEqual([
    'https://orders.example.net/shop?from=gesso',
    'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
    'http://elsewhere/pic.png?draft=words+of+a+draft',
  ]);
  expect(seen).toEqual({
    asked: 1,
    clash: true,
    marked: 'Everything we make, fresh each day',
    requests: [],
    loaded: ['/pic.png?draft=words+of+a+draft'],
    wide: 390,
    said: 'What you kept is online.',
    visitors: 1,
    theirs: 'The words of a person',
    replaced: 'The words of the app',
    waits: 0,
  });
});

test('a draft that nobody has read asks no other site for its pictures', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await openAnUnreadDraft(browser, BIN)).toEqual({ note: true, requests: [], asked: ['/rose.png'] });
});
