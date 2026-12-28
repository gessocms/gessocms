// The frame of the workspace: the menu of each role, old addresses, the first run, and the screens of a working day.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { checkDays, firstRun, largeLetters, measureFrame, menus, oldAddresses } from '../support/frame.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('the menu holds what a role can use, and messages once there is a form', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await menus(browser(), BIN)).toEqual({
    withoutForm: ['Home', 'Posts', 'Pages', 'Media', 'Design', 'Settings', 'Parity'],
    owner: ['Home', 'Posts', 'Pages', 'Media', 'Messages', 'Design', 'Settings', 'Parity'],
    editor: ['Home', 'Posts', 'Pages', 'Media', 'Menu', 'Ada'],
    contributor: ['Home', 'Posts', 'Pages', 'Media', 'Ada'],
    reviewer: ['Home', 'Posts', 'Pages', 'Ada'],
    viewer: ['Home', 'Posts', 'Pages', 'Ada'],
  });
});

test('every old address leads to where the screen is now', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { Overview, Inbox, gone, ...others } = await oldAddresses(browser(), BIN);
  for (const [title, entry] of [Overview, Inbox, gone]) {
    expect(title).toMatch(/^Good (morning|afternoon|evening)/);
    expect(entry).toBe('Home');
  }
  expect(others).toEqual({
    Plugins: ['Add-ons', 'Settings'],
    Marketplace: ['Add-ons', 'Settings'],
    Integrations: ['Content API', 'Settings'],
    Themes: ['Colors and fonts', 'Design'],
    Navigation: ['Menu and footer', 'Design'],
    Templates: ['Layouts', 'Design'],
    Components: ['Shared parts', 'Design'],
    Collections: ['Content types', 'Design'],
    Forms: ['Messages', ''],
    Webhooks: ['Webhooks', 'Settings'],
    Mail: ['Mail', 'Settings'],
    'Audit log': ['Audit log', 'Settings'],
    Backups: ['Backups', 'Settings'],
    Team: ['People', 'Settings'],
    Calendar: ['Calendar', 'Posts'],
    Analytics: ['Statistics', 'Home'],
    'a list': ['Posts', 'Posts'],
    'a post': ['How to stop a chair from wobbling', 'Posts'],
  });
});

test('a new server leads to a site with the next step on it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await firstRun(browser(), BIN)).toEqual({
    shown: ['text', 0],
    rule: false,
    example: [],
    reach: true,
    reachAtTop: true,
    home: 'Home',
  });
});

test('the screens of a working day are readable and named at 390, 768 and 1440 px, light and dark', { timeout: 300_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { opened, problems } = await checkDays(browser(), BIN);
  expect(opened).toBeGreaterThan(50);
  expect(problems).toEqual([]);
});

test('every screen has its title at the same place and one of two widths', { timeout: 300_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { titles, wrong } = await measureFrame(browser(), BIN);
  expect(wrong).toEqual([]);
  for (const places of Object.values(titles)) expect(places).toHaveLength(1);
});

test('letters twice as large cut no name and no column', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await largeLetters(browser(), BIN)).toEqual([]);
});
