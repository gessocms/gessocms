// Pictures side by side, a callout, text that folds out and a button in an article.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { partsOnPage, writeParts } from '../support/parts.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const live = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

const picture = '<li><figure><img></figure></li>';

for (const [width, across] of [[1440, 3], [390, 2]] as const) {
  test(`a gallery, a callout, a fold and a button are written and read at ${width} px`, { timeout: 120_000 }, async ({ app }) => {
    await app.open('/healthz');
    expect(await writeParts(live(), BIN, undefined, width)).toEqual({
      body: '<p>Read this</p><aside data-tone="warning"><p>We close at noon.</p></aside>' +
        '<details><summary>How long does bread keep?</summary><p>Three days.</p></details>' +
        `<p data-button="filled"><a href="https://example.org/order">Order bread</a></p><ul data-gallery="3">${picture.repeat(3)}</ul>`,
      read: { across, fits: true, note: 'We close at noon.', answer: true, leads: 'https://example.org/order', scripts: 0 },
      tools: { clear: true, inside: true },
    });
  });
}

test('the same parts on a page look in the editor as they do online', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { canvas, online, written } = await partsOnPage(live(), BIN);
  expect(canvas).toEqual(online);
  expect(written).toContain('<aside data-tone="note"><p>Bring a bag.</p></aside>');
});
