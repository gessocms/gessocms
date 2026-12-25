// A contributor writes on a designed page. Its look stays as it is.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { pasteAndAddEverything, tryEveryTool, writeWithoutDesign } from '../support/design-rights.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('somebody who may not design adds words, and a look is refused without stopping the work', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await writeWithoutDesign(browser, BIN)).toEqual({
    offered: ['Heading', 'Text', 'Formatted text', 'Button', 'Picture', 'Icon', 'Video', 'Dividing line', 'Fold-out text', 'Form', 'Code', 'Recording', 'Add a section'],
    added: true,
    mine: 1,
    refused: 'The server refused this edit: Only people who may change the design can change how this looks: Section “Who writes here”.',
    goesOn: true,
    kept: true,
  });
});

test('no tool on the canvas ends in a refusal for somebody who may not design', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { used, refused } = await tryEveryTool(browser, BIN);
  expect(refused).toEqual([]);
  const wanted = ['Move up', 'Move right', 'Remove', 'Copy this price', 'Remove this price', 'Add another price', 'Add another question', 'Add another detail'];
  expect(wanted.filter((name) => !used[name])).toEqual([]);
});

test('what a writer pastes from another page or adds is never refused afterwards', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { done, refused } = await pasteAndAddEverything(browser, BIN);
  expect(refused).toEqual([]);
  expect(done.pasted).toBeGreaterThan(300);
  // All but a picture, and all sections but the three that list posts.
  expect([done.blocks, done.sections]).toEqual([11, 45]);
});
