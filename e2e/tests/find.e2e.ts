// One phone number in three spellings, words with accents and a phrase in Japanese, found from Search.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { findTexts } from '../support/find.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a number and words are found in every text, and lead to their place', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await findTexts(browser, BIN)).toEqual({
    number: ['About: 555-01-00', 'Where we are: 555) 0100', 'Winter: 5550100'],
    words: ['Winter: Crème brû'],
    japanese: ['東京店: 営業時間'],
    nothing: [],
    said: 'Nothing found for “zeppelin”',
    address: ['item'],
    media: true,
    block: true,
  });
});
