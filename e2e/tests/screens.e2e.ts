// The dashboard and settings screens: readable at every width, and nothing typed there gets lost.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { brokenScreen, checkLargePage, checkLargeText, checkScreens, choosePages, describeImage, giveUpApproval, leaveItem, leaveScreens, refusedFields, reviewDraft } from '../support/screens.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('every dashboard and settings screen is readable and named at 390, 768 and 1440 px', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { opened, problems } = await checkScreens(browser(), BIN);
  expect(opened).toBeGreaterThan(20);
  expect(problems).toEqual([]);
});

test('every screen can be read with the text of the browser at 200 percent', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { opened, problems } = await checkLargeText(browser(), BIN);
  expect(opened).toBeGreaterThan(20);
  expect(problems).toEqual([]);
});

test('the page editor and a page of visitors follow the text size of the browser', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await checkLargePage(browser(), BIN)).toEqual([]);
});

test('a screen that breaks says so and leaves the next one alone', { timeout: 60_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await brokenScreen(browser(), BIN)).toEqual({ broken: [1, 0, 1], next: [1, 0, 0] });
});

test('Back and Forward go through the screens and ask before typed input is lost', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await leaveScreens(browser(), BIN)).toEqual({
    dialogs: [],
    byButton: [['confirm'], 'Half a name'],
    byBack: [['confirm'], 'Half a name'],
    agreed: ['confirm'],
    nothingTyped: [],
  });
});

test('what is typed in a collection item is kept, whichever way somebody leaves it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await leaveItem(browser(), BIN)).toEqual({
    nothingTyped: [[], 0],
    byLink: [],
    byMenu: [[], 'Half a change'],
    byDuplicate: [[], 'Half a copy'],
    uploading: [['confirm'], 1],
    agreed: ['confirm'],
  });
});

test('a refused value is explained at its field, which gets the focus', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { address, webfont, webhook } = await refusedFields(browser(), BIN);
  expect(address.message).toContain('has no ending such as .com');
  expect(webfont.message).toContain('Google Fonts');
  expect(webhook.message).toContain('https');
  expect([address.focused, webfont.focused, webhook.focused]).toEqual([true, true, true]);
});

test('a page is renamed and becomes the home page from the page library', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { offline, ...steps } = await choosePages(browser(), BIN);
  expect(steps).toEqual({
    taken: true,
    escape: [['confirm'], 'studio'],
    renamed: { Home: '', Projects: 'projects', Studio: 'studio' },
    home: { Home: 'home', Projects: '', Studio: 'studio' },
    homeAgain: { Home: '', Projects: 'projects', Studio: 'studio' },
    visitor: 404,
  });
  expect(offline).toContain('“Projects” is off the site');
});

test('a reviewer sees what a draft changes on the live page', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { waiting, before, after, ...steps } = await reviewDraft(browser(), BIN);
  expect(steps).toEqual({ keyCut: false, notAllowed: [] });
  expect(waiting).toContain('Cora Writer');
  expect(before).toContain('Visitors see now');
  expect(before).not.toContain('A new first line');
  expect(after).toContain('A new first line');
});

test('alt text is edited in the media library and the audit log says so', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await describeImage(browser(), BIN)).toEqual({
    close: [['confirm'], 'A lamp on a desk'],
    saved: [],
    kept: 'A lamp on a desk',
    edits: ['2 saves'],
    ids: [],
  });
});

test('a form stays usable when the question about an approval is closed', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await giveUpApproval(browser(), BIN)).toEqual({ settings: ['20', true], newForm: ['Bookings', true] });
});
