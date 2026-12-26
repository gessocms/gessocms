// What a team prepares together: releases, days in the calendar, end dates, and texts that people suggest.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { endInPanel, moveInCalendar, planTogether, pointAsGuest, readTogether, releaseTogether, suggestText } from '../support/releases.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const live = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('several drafts have one review, go online together and come back together', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const seen = await releaseTogether(live(), BIN);
  expect(seen).toMatchObject({ rows: 1, before: [false, false], online: [true, true], back: [false, false] });
  expect(seen.told).toContain('Cora Writer sent this for review');
  expect(seen.told).toContain('needed by May 4');
});

test('something that is planned moves to another day with the mouse and with keys, and back', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await moveInCalendar(live(), BIN)).toEqual({ days: ['14T09:00', '20T09:00', '22T10:30', '20T09:00'], focused: true });
});

test('a day to go offline is chosen and taken back where something is published', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { chosen, after } = await endInPanel(live(), BIN);
  expect([chosen[1], after]).toEqual(['pending', null]);
});

test('a release takes the day it proposes, and its drafts say that they belong to it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await planTogether(live(), BIN)).toEqual({
    reads: 'screen', asProposed: true, refused: 0, middle: true, before: false, alone: true, left: [true, true], end: '2099-05-04',
  });
});

test('a reviewer suggests another text, and hears at once that it was kept', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await suggestText(live(), BIN)).toEqual({ same: true, soon: true, by: 'Suggested by Rita Reader' });
});

test('a guest points at a place of a preview, and the team finds the block', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await pointAsGuest(live(), BIN)).toEqual({ quoted: true, block: 1 });
});

test('a release, the calendar and end dates are readable and named at 390, 768 and 1440 px, in every language', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await readTogether(live(), BIN)).toEqual([]);
});
