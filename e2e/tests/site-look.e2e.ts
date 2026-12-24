// The theme, header and footer of a site, from the editor to the visitor.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { followTheme, nameTheLook, phoneMenu } from '../support/site-look.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('pages with a look of their own can follow the theme', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { before, after, versions } = await followTheme(browser(), BIN);
  expect(before.length).toBeGreaterThan(1);
  for (const look of before) expect(look).toEqual(['Georgia', 'rgb(72, 40, 17)', 'rgb(255, 248, 238)']);
  for (const look of after) expect(look.slice(1)).toEqual(['rgb(232, 240, 242)', 'rgb(16, 34, 43)']);
  for (const [font] of after) expect(font).not.toBe('Georgia');
  // The look from before was online, so it is in the history without another copy.
  expect(versions).toEqual(['published', 'published']);
});

test('a named color reaches a button while it is pointed at', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { still, pointedAt, scripts, kept } = await nameTheLook(browser(), BIN);
  expect(pointedAt).toBe('rgb(194, 65, 12)');
  expect(still).not.toBe(pointedAt);
  expect(scripts).toBe(0);
  expect(kept).toContain('which is gone');
});

test('the site menu works on a phone without JavaScript', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await phoneMenu(browser(), BIN)).toEqual({
    first: false,
    opened: ['Close', 'Work', 'Studio', 'Contact', 'Book a visit'],
    closed: false,
    followed: ['Work', false],
    lost: [404, 'Home'],
  });
});
