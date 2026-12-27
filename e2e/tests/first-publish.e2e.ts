// A new site from its starter: the first own post, a planned one on a phone, and an address that keeps working.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { openRestaurant, publishFirst } from '../support/first-publish.ts';
import { emptiedDetail, firstMinutes } from '../support/new-site.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('the first own post on a starter gives a site that visitors can use', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await publishFirst(browser, BIN)).toEqual({
    offered: ['Blog\nPage at /blog/', 'Home\nHome page', 'About\nPage at /about/'],
    ticked: [true, false, false],
    home: 1,
    sample: 0,
    list: 200,
    listed: 1,
    planned: true,
    fits: true,
    off: 404,
    kept: 'our-first-own-post',
    leads: '/blog/another-title/',
  });
});

test('a new account and a site for one’s trade ask each thing once and where it is seen', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await firstMinutes(surfaceOf(engine)!.page().context().browser()!, BIN)).toEqual({ rules: [1, 1], near: true, seen: true, reached: [true, true, true, true, true], plain: true });
});

test('an emptied detail puts nothing of the example online', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const asks = ['Put in your phone number first', true, false];
  expect(await emptiedDetail(surfaceOf(engine)!.page().context().browser()!, BIN)).toEqual({ ready: true, asks: [asks, asks], own: 2 });
});

test('a restaurant needs its details and one press, also when only its menu is online', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)!.page().context().browser()!;
  const online = { home: 200, prices: false, broken: [] };
  expect(await openRestaurant(browser, BIN, false)).toEqual({ ...online, before: 'Nobody can see your site yet.', says: 'Put the home page and Book a table online with our suggested words' });
  expect(await openRestaurant(browser, BIN, true)).toEqual({ ...online, before: 'Your home page is not online yet.', says: 'Put the home page and Book a table online with our suggested words' });
});
