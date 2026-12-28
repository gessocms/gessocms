// What an app suggests, read and decided by a person. Looking at it asks no other computer for anything.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { keepTheRules, letAnAppWork } from '../support/app-path.ts';
import { engine } from '../support/engine.ts';
import { reviewALook } from '../support/suggestion-look.ts';
import { decideOnParts, openAnUnreadDraft, reviewAColleague, reviewASuggestion } from '../support/suggestion.ts';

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

test('one change of a page is kept without the other, taken back, and found again in the activity', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await decideOnParts(browser, BIN)).toEqual({
    kept: true,
    readable: [true, true],
    focus: true,
    back: true,
    again: true,
    told: 'Parity kept a suggestion by Claude on Prices · Show the suggestion',
    requests: [],
  });
});

test('a draft that nobody has read asks no other site for its pictures', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await openAnUnreadDraft(browser, BIN)).toEqual({ note: true, video: [0, 'https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ'], requests: [], asked: ['/rose.png'] });
});

test('a colleague reads the draft above the bar with who asks, what changes and where it leads', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await reviewAColleague(browser, BIN)).toEqual({
    phone: { over: 0, dialogs: 0, wide: 390 },
    leads: ['https://orders.flowers.test/March'],
    needs: 'Write what should change.',
    told: true,
    desk: { over: 0, dialogs: 0 },
    online: 1,
    after: 0,
  });
});

test('an app suggests through the server, a person keeps it, and only then the app publishes it', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await letAnAppWork(browser, BIN)).toEqual({
    tools: 10,
    found: true,
    early: true,
    quiet: true,
    atOnce: 1,
    wide: 390,
    looked: [],
    heard: true,
    loaded: ['/tulips.png?q=words+of+a+draft'],
    between: { menu: false, old: true, page: '404' },
    unseen: true,
    said: true,
    landed: '/workshops/',
    shown: true,
    scripts: 0,
    away: [],
  });
});

test('an app gets past no approval, and changes no design for somebody who may not', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await keepTheRules(browser, BIN)).toEqual({
    design: 'needs_design',
    before: 1,
    publish: 'needs_person: /prices needs an approval before it goes online, and has none',
    waits: true,
    price: true,
  });
});

test('a person sees dark mode, tables, tabs and looks in a suggestion, and takes it back around their own words', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { says, ...seen } = await reviewALook(browser, BIN);
  for (const words of ['dark mode', '#ffd9a0', '€4', '€5', 'We close at', 'Look of the shared part\n\nNight', '#7fd6b4']) expect(says).toContain(words);
  expect(seen).toEqual({
    open: [true, true],
    light: 'rgb(51, 51, 51)',
    dark: 'rgb(255, 217, 160)',
    wide: 390,
    away: [],
    left: { theirs: true, price: true, dark: false, look: false, design: false },
  });
});
