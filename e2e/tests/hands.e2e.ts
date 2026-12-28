// Whole blocks on the canvas: one more of them, pictures in one step, moving, copying and taking away.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { editFromOutside, fillTable, goWhereItIsWritten, hitEveryTool, moveBlocks, oneMore, placePictures, startPage, toPublish, typeAtOnce } from '../support/hands.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const browserOf = async (app: { open: (path: string) => Promise<unknown> }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('Enter adds a line where there are lines, and a button adds a price', { timeout: 120_000 }, async ({ app }) => {
  expect(await oneMore(await browserOf(app), BIN)).toEqual({
    $8: [0, '$8!'],
    Team: [0, 'Team!'],
    line: [1, 'Support by phone'],
    alike: true,
    empty: 2,
    price: [3, ['Studio']],
    undo: true,
  });
});

test('a picture goes up, stands in its place and gets its description in one step', { timeout: 120_000 }, async ({ app }) => {
  const steps = await placePictures(await browserOf(app), BIN);
  expect(steps).toMatchObject({
    buttons: 0,
    focused: true,
    chosen: [1, 'string'],
    disabled: true,
    dropped: [1, true, '', true],
    pasted: true,
    published: true,
  });
  expect(steps.other).toContain('Only pictures can be put on the page this way.');
});

test('blocks move, copy and go with the pointer and with the keyboard', { timeout: 120_000 }, async ({ app }) => {
  expect(await moveBlocks(await browserOf(app), BIN)).toEqual({
    line: true,
    dragged: [1, 2, 0],
    undone: [0, 1, 2],
    keys: [1, 0, 2],
    // Three of a kind have a name of their own, which people hear and see.
    said: 'Feature, “One shared page”. 2 of 3',
    toolbar: 'Move right',
    leaves: true,
    pasted: [4, true],
    cut: 3,
    removed: 2,
    back: 3,
    writer: ['Whole feature', 'Drag to move', 'Move down', 'Add something below', 'Remove'],
  });
});

test('a new page opens with the cursor in an empty text, which visitors do not get', { timeout: 120_000 }, async ({ app }) => {
  expect(await startPage(await browserOf(app), BIN)).toEqual({
    address: true,
    written: ['Opening hours', 'Every day from nine to six.'],
    other: true,
    visitors: [true, false],
  });
});

test('the first letter typed into a new block or section is kept', { timeout: 120_000 }, async ({ app }) => {
  expect(await typeAtOnce(await browserOf(app), BIN)).toEqual([]);
});

test('a click on what is written elsewhere leads there', { timeout: 120_000 }, async ({ app }) => {
  expect(await goWhereItIsWritten(await browserOf(app), BIN)).toEqual({
    first: 'Open this post',
    says: 'Open this post. What you see here comes from each post.',
    post: true,
    menu: 'Edit the menu',
    used: true,
    reach: 'Shared part Changes on 2 pages Contact us, Visit',
  });
});

test('?edit behind an address leads to that page in the editor, after signing in', { timeout: 120_000 }, async ({ app }) => {
  expect(await editFromOutside(await browserOf(app), BIN)).toEqual({
    card: false,
    trace: false,
    post: true,
    home: true,
    nothing: true,
    copied: true,
  });
});

test('no tool on the canvas covers another, on any block and at any width', { timeout: 180_000 }, async ({ app }) => {
  const { covered, tried } = await hitEveryTool(await browserOf(app), BIN);
  expect(covered).toEqual([]);
  // Three widths, two modes and two pages, each with tools of its own.
  expect(Object.keys(tried).length).toBe(12);
  expect(Object.entries(tried).filter(([, tools]) => tools < 100)).toEqual([]);
});

test('one key leads from the page to the button that puts it online', { timeout: 120_000 }, async ({ app }) => {
  expect(await toPublish(await browserOf(app), BIN)).toEqual({ block: true, text: true });
});

test('a table is filled by clicking its cells and with Tab, and nothing typed is lost', { timeout: 120_000 }, async ({ app }) => {
  expect(await fillTable(await browserOf(app), BIN)).toEqual({
    clicked: ['v0 v1 v2', 'v3 v4 v5', 'v6 v7 v8'],
    back: 'v6< v7 v8',
    more: [expect.stringContaining('>')],
  });
});
