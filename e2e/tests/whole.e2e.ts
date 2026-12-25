// Whole entries such as a price, what Undo brings back, and a frame that stays where it is.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { addToSections, sectionWithTable, steadyFrame, undoRestore, wholePrice, wholePriceByFinger, writeAfterPicture } from '../support/whole.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const browserOf = async (app: { open: (path: string) => Promise<unknown> }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('a whole price is chosen, copied, moved and removed, from its edge, its words and the list', { timeout: 120_000 }, async ({ app }) => {
  expect(await wholePrice(await browserOf(app), BIN)).toEqual({
    edge: true,
    tools: ['Drag to move', 'Move left', 'Move right', 'Add another price', 'Copy this price', 'Remove this price'],
    copied: [0, 1, 1, 2],
    alike: [true, true],
    removed: [0, 1, 2],
    texts: [true, true],
    moved: [1, 0, 2],
    lines: [1, 0, 2],
    fromList: [0, 2],
    notice: 1,
    later: 0,
  });
});

test('a finger removes a whole price', { timeout: 120_000 }, async ({ app }) => {
  expect(await wholePriceByFinger(await browserOf(app), BIN)).toEqual({ hidden: [], fits: true, removed: true });
});

test('Undo after an old version came back gives back the page and its title', { timeout: 120_000 }, async ({ app }) => {
  expect(await undoRestore(await browserOf(app), BIN)).toEqual({ restored: true, undone: true, redone: true, own: true, back: true });
});

test('what is added to a section stands under its words', { timeout: 120_000 }, async ({ app }) => {
  const sections = await addToSections(await browserOf(app), BIN);
  expect(sections.length).toBeGreaterThan(2);
  expect(sections.filter(({ into, under, list }) => !into || !under || list)).toEqual([]);
});

test('a ready-made section comes from "Add content" too, and the lines of its table stay whole', { timeout: 120_000 }, async ({ app }) => {
  expect(await sectionWithTable(await browserOf(app), BIN)).toEqual({
    // The sections are open, and the sheet before them is gone.
    fromList: [1, 0],
    fromCanvas: [1, 0],
    found: true,
    tools: ['Whole line', 'Add another line', 'Empty this cell'],
    moved: true,
    emptied: [true, ''],
  });
});

test('the click after a picture reaches the text', { timeout: 120_000 }, async ({ app }) => {
  expect(await writeAfterPicture(await browserOf(app), BIN)).toEqual({ described: true, written: true });
});

test('the frame stays in place, and what does not load can be asked for again', { timeout: 120_000 }, async ({ app }) => {
  expect(await steadyFrame(await browserOf(app), BIN)).toEqual({
    asked: 1,
    steady: true,
    selects: [],
    page: [['This page did not open. Nothing is lost. Try again'], 0],
    posts: [['Your posts did not load. Nothing is lost. Try again'], 0],
    calendar: [['Couldn’t load the calendar. Try again', 'What waits for review did not load. Try again'], 0],
    gone: 'Couldn’t open this content type. It may have been deleted.',
    frame: true,
  });
});
