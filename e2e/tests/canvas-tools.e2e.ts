// The tools of Build on the page: with the pointer, and the same with the keyboard alone.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { canvasKeys, canvasTools } from '../support/canvas-tools.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const browserOf = async (app: { open: (path: string) => Promise<unknown> }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('the menu, a frame around several blocks, handles for sizes and "+" work on the page', { timeout: 120_000 }, async ({ app }) => {
  expect(await canvasTools(await browserOf(app), BIN)).toEqual({
    turned: ['heading', 3, 'Baked at five.'],
    caught: ['title', 'words'],
    sizes: ['30px', '30px'],
    columns: 'minmax(0, 8fr) minmax(0, 4fr)',
    spaces: [true, '40px', '40px'],
    width: '50%',
    stayed: '50%',
    order: ['title', 'words', 'text', 'go', 'row', 'box'],
    page: ['tablet', true],
  });
});

test('all of it works with the keyboard alone, and is said aloud', { timeout: 120_000 }, async ({ app }) => {
  expect(await canvasKeys(await browserOf(app), BIN)).toEqual({
    heard: ['2 blocks are selected', 'It is in a container of its own now.', '75%'],
    chosen: ['title', 'words'],
    wrapped: ['container(title,words)', 'go', 'row', 'box'],
    unwrapped: ['title', 'words', 'go', 'row', 'box'],
    worn: '#a02000',
    first: 'Write in it',
    slider: '27 px',
    space: '27px',
    undone: { padding: '16px' },
    slashed: ['divider'],
    zoom: 0.75,
    twice: ['title', 'words', 'text', 'go', 'row', 'box'],
    removed: ['title', 'words', 'go', 'row', 'box'],
    sum: '32px',
    page: '1180 pixels, Desktop',
  });
});
