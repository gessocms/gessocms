// Moving a site in from WordPress and from a folder of web pages, and taking an import back.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { moveIn, moveNetwork, moveSheet } from '../support/imports.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('an old site moves in, is seen by visitors, and is taken back', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { old, again, ...seen } = await moveIn(browser, BIN);
  expect(old).toBe('/posts/choosing-oak/');
  expect(again).toContain('Everything in this export is on the site already');
  expect(seen).toEqual({
    found: '3 posts, 1 item in categories, 1 item in authors and 1 page. Nothing has changed on your site yet.',
    before: '404 /posts/',
    list: '200 /posts/',
    titles: ['Cutting a joint', 'Choosing oak'],
    menu: ['Home', 'Posts', 'Our workshop'],
    sitemap: '200 /sitemap.xml',
    about: '200 /workshop/',
    remark: 'Shortcode: old-slider',
    why: ['Half an idea\npublished or scheduled by hand'],
    after: '404 /posts/',
    front: '200 /',
    inside: 'Three bakers',
  });
});

test('a spreadsheet comes in as a person explains it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { shown, ...seen } = await moveSheet(browser, BIN);
  expect(seen).toEqual({ date: 'published', own: 200, nameless: [1, 1, 404], before: 404, together: ['Home\nHome page', 'About\nPage at /about/'], after: 200 });
  expect(shown > 0).toBe(true);
});

test('twelve websites of one brand become one site with locations', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { questions, compared, ...seen } = await moveNetwork(browser, BIN);
  expect(questions).toContain('Braces is not offered (2)');
  expect(questions).toContain('Price of Cleaning');
  expect(seen).toEqual({ old: '/locations/denver/', offered: [false, 11], braces: [true, false], price: true });
  expect(compared > 0).toBe(true);
});
