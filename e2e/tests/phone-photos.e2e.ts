// A photo of 48 megapixels and one saved as HEIC, uploaded the way somebody does it.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { phonePhotos } from '../support/phone-photos.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('photos of current phones are taken, or the person reads what to do', { timeout: 180_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { accept, kept, corners, heic } = await phonePhotos(browser, BIN);
  expect(accept).toContain('.heic');
  expect(kept).toEqual([3024, 4032, 'image/jpeg']);
  expect(corners).toEqual([false, true, false, false]);
  // Chromium cannot read HEIC. Safari can, and uploads a JPEG.
  expect(heic).toEqual({ said: 'This browser cannot read HEIC photos. Save the photo as JPEG and upload that file, or upload this one in Safari.' });
});
