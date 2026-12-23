// Documents, audio and video in the media library, and files that try to run something.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { everyday, filesInText, openHostileFiles, useFiles } from '../support/files.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('files are uploaded, played, captioned and linked from a published page', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const steps = await useFiles(browser(), BIN);
  expect(steps.refused).toHaveLength(1);
  expect(steps.refused[0]).toContain('does not take files of this type');
  expect(steps.language).toEqual(['en', 'English']);
  expect(steps.captions).toEqual(['English', 'showing', 'Welcome to the workshop']);
  expect(steps.sound).toBe(0.5);
  expect(steps.visitor).toEqual([206, '%PDF-', 'application/pdf', 'inline; filename="Menu.pdf"']);
});

test('a video, a recording and a file go into a text from the menu, by drop and by paste, and work without JavaScript', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await filesInText(browser(), BIN)).toEqual({
    saved:
      '<figure><video src="/media/….webm" aria-label="Tour" width="320" height="180"></video></figure>' +
      '<figure><audio src="/media/….wav" aria-label="Bell"></audio></figure><figure><a href="/media/….pdf">Price list</a></figure><p>For 2026</p>',
    film: [320, true],
    name: 'Bell',
    file: 'Price list\nPDF',
    wide: 390,
  });
});

test('no uploaded file runs a script on the site or in the editor', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { taken, refused, ran } = await openHostileFiles(browser(), BIN);
  expect(ran).toEqual([]);
  expect(refused.map((line) => line.split(' ')[0])).toEqual([
    'page.pdf', 'late.pdf', 'page.svg', 'photo.gif', 'sound.mp3', 'film.mp4', 'notes.txt', 'script.js', 'feed.xml',
  ]);
  expect(taken).toContain('both.pdf');
});

test('several posts get a tag, a file is linked and a colleague is named from the keyboard', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await everyday(browser(), BIN)).toEqual({
    tagged: [['Red', 'Slow'], ['Blue', 'Slow']],
    body: '<p>See the <a href="/media/….pdf">prices</a></p>',
    comment: 'Look, @Parity ',
  });
});
