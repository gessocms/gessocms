// The owner adds a language, translates a page beside its original, and visitors read both.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { compareMirrored, publishTranslations, translateSite } from '../support/site-languages.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a site gets another language, and a translated page is found by visitors and search engines', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await translateSite(browser, BIN)).toEqual({
    before: [0, false],
    waits: 1,
    lang: 'pt',
    words: true,
    versions: ['en', 'pt', 'x-default'],
    scripts: 0,
    dialog: 3,
    problems: [],
    errors: [],
  });
});

test('translated pages go online together, with links to their language', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { pages, ...seen } = await publishTranslations(browser, BIN);
  expect(seen).toEqual({
    before: [],
    offered: true,
    after: ['en', 'pt'],
    again: 0,
    went: `${Number(pages) - 1} pages are online.`,
    live: Array(Number(pages)).fill(200),
    chosen: '2 pages chosen',
    stopped: 0,
    errors: [],
  });
});

for (const name of ['local-business', 'every block'] as const) {
  test(`the canvas turns a page around as the published one does: ${name}`, { timeout: 180_000 }, async ({ app }) => {
    await app.open('/healthz');
    const browser = surfaceOf(engine)?.context().browser();
    if (!browser) throw new Error('no live browser');
    const { compared, problems } = await compareMirrored(browser, BIN, name);
    expect(problems).toEqual([]);
    expect(compared).toBeGreaterThan(0);
  });
}
