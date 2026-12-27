// Working on pages: every action shows what it did, and asks before something is lost.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import {
  addInEditMode,
  addSlowImage,
  answerRefusals,
  approveDraft,
  setUpLook,
  trashPages,
} from '../support/editing.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('a block added in Edit mode is in view, and one after a list is not part of it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { seen, order, warned } = await addInEditMode(browser(), BIN);
  expect(seen).toEqual([true, true]);
  expect(order).toEqual(['heading', 'text', 'collection-list', 'heading', 'text']);
  expect(warned).toContain('1 list does not say what it shows yet');
});

test('a new image is in view once it has loaded', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await addSlowImage(browser(), BIN)).toEqual({ seen: true });
});

test('a live page is moved to the trash after a question, and comes back as a draft', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { question, restored, ...steps } = await trashPages(browser(), BIN);
  expect(question).toContain('Visitors see this page at /work/ now.');
  expect(restored).toContain('is back as a draft. Visitors see it once you publish it.');
  expect(steps).toEqual({ kept: 200, gone: 404, stillGone: 404, left: 0 });
});

test('a reviewer sees what came of the decision', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await approveDraft(browser(), BIN)).toEqual({ focused: true, seen: true, left: ['Close the review'], dialogs: 0, bars: 0 });
});

test('deleting a version asks first, and refused changes say why and keep what was typed', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await answerRefusals(browser(), BIN)).toEqual({
    kept: 1,
    other: { refused: 409, typed: 'Written by the owner', discard: 0, theme: '#123456', again: 200 },
    password: { message: 'That password is not correct.', focused: true },
  });
});

test('links to nowhere and texts that are lost on the theme are named', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const steps = await setUpLook(browser(), BIN);
  expect(steps).toEqual({
    chosen: ['Home', '/'],
    typing: 0,
    nowhere: 'No page has the address /nope, so visitors who follow this link find nothing.',
    home: 0,
    sections: ['Quiet rooms, made to last.', 'Section 2', 'Selected work', 'We take on four projects a year.'],
    around: 0,
    lost: 'On Old, “In green” is hard to read against the color behind.',
    checklist: '“In green” is hard to read against the color behind.',
  });
});
