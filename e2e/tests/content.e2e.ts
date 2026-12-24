// The content workspace: collections, their fields, a long list, and writing an item.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { checkContent, designFromList, firstPost, keepPlan, keepWriting, longList, longText, picturesAndDate, shapeFields } from '../support/content.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('a first post goes from an empty site to published', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await firstPost(browser(), BIN)).toEqual({
    made: ['authors', 'posts', 'projects', 'tags'],
    slug: 'creme-brulee-at-home',
    body: '<h2>You need</h2><ul><li>cream</li><li>eggs</li></ul><p>Stir <strong>slowly</strong>.</p>',
    state: ['draft', 'published'],
    author: 'string',
    together: [
      'Ada Smith, Authors',
      'Posts, Page at /blog/',
      'Home, Front page',
      'Studio, Page at /studio/ (left out)',
      'Work, Page at /work/',
    ],
    left: 1,
    found: 1,
    again: 'Crème brûlée at home',
  });
});

test('the page of a post is designed from the list and published', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await designFromList(browser(), BIN)).toEqual({
    // The header leads to a home page that is a draft: visitors get a list of the pages there.
    asked: [],
    said: ['“Post page” is published', 'Every item that uses this template shows it now.'],
    size: '61px',
  });
});

test('pictures are put in order, an old date is kept, and what is fine goes out at once', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await picturesAndDate(browser(), BIN)).toEqual({
    byKey: ['two', 'one', 'three'],
    held: 'Move one.png, 2 of 3',
    byMouse: ['three', 'two', 'one'],
    refused: 'The publication date cannot be in the future. Schedule the item to publish it later.',
    date: '2019-05-04',
    listed: ['Oak chair', 'Ash stool'],
  });
});

test('writing survives no network, a closed tab and another writer', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await keepWriting(browser(), BIN)).toEqual({
    offline: 'Typed offline',
    both: ['Tides of March', 'By Edda'],
    before: 'Hers',
    after: 'Mine',
  });
});

test('a planned post keeps its time through an edit, or gets it back with one press', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await keepPlan(browser(), BIN)).toEqual({ mine: 'pending', hers: 'stale', kept: 'pending', same: true });
});

test('the cursor stays in view in a long text', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await longText(browser(), BIN)).toEqual({ 1440: [true, true], 390: [true, true] });
});

test('a long list is searched, kept as a view, opened with the keyboard and published together', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await longList(browser(), BIN)).toEqual({ drawn: true, ticked: 2, opened: 'Note 297', place: '2 of 100', kept: 'third' });
});

test('a field is added, moved with the keyboard, and converted knowing what is lost', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await shapeFields(browser(), BIN)).toEqual({ warned: true, order: 6, type: 'number', values: [12, null] });
});

test('every content screen is readable and named at 390, 768 and 1440 px', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await checkContent(browser(), BIN)).toEqual([]);
});
