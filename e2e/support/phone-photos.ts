// Photos as current phones save them: more pixels than the library keeps, lying on their side, and HEIC.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';

/** A JPEG of 8064 x 6048 whose upper left corner is red, held upright: that corner is the upper right one for whoever looks at it. */
const photo = (page: Page) =>
  page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [8064, 6048];
    const paper = canvas.getContext('2d')!;
    const sky = paper.createLinearGradient(0, 0, 8064, 6048);
    sky.addColorStop(0, '#2b6cb0');
    sky.addColorStop(1, '#9ae6b4');
    paper.fillStyle = sky;
    paper.fillRect(0, 0, 8064, 6048);
    paper.fillStyle = '#e01010';
    paper.fillRect(0, 0, 2016, 1512);
    const file = await new Promise<Blob>((done) => canvas.toBlob((blob) => done(blob!), 'image/jpeg', 0.8));
    const jpeg = new Uint8Array(await file.arrayBuffer());
    const turned = [0xff, 0xe1, 0, 34, 69, 120, 105, 102, 0, 0, 77, 77, 0, 42, 0, 0, 0, 8, 0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0];
    const all = new Uint8Array(jpeg.length + turned.length);
    all.set(jpeg.subarray(0, 2));
    all.set(turned, 2);
    all.set(jpeg.subarray(2), 2 + turned.length);
    let text = '';
    for (let i = 0; i < all.length; i += 32768) text += String.fromCharCode(...all.subarray(i, i + 32768));
    return btoa(text);
  });

interface Kept { name: string; mime: string; width: number; height: number; src: string }

/** Uploads both in `other`, which may be another kind of browser than the one that made the site. */
export function phonePhotos(browser: Browser, bin: string, other: Browser = browser) {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    const large = Buffer.from(await photo(editor), 'base64');
    const context = await other.newContext({ storageState: await editor.context().storageState(), viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    await page.goto(`${base}/editor/?tab=Media`);
    const input = page.locator('.asset-library input[type="file"]').first();
    await input.waitFor({ state: 'attached' });
    const accept = await input.getAttribute('accept');
    const files = async () => (await call<{ items: Kept[] }>(editor, 'GET', '/api/editor/media')).items;
    const named = page.getByRole('list', { name: 'Uploads', exact: true });

    await input.setInputFiles({ name: 'IMG_0048.jpg', mimeType: 'image/jpeg', buffer: large });
    await page.getByLabel('Describe the picture of IMG_0048.jpg').waitFor({ timeout: 60_000 });
    const [kept] = await files();
    const corners = await page.evaluate(async (src) => {
      const img = new Image();
      img.src = src;
      await img.decode();
      const canvas = document.createElement('canvas');
      [canvas.width, canvas.height] = [30, 40];
      const paper = canvas.getContext('2d')!;
      paper.drawImage(img, 0, 0, 30, 40);
      const red = (x: number, y: number) => { const [r, g] = paper.getImageData(x, y, 1, 1).data; return r > 180 && g < 80; };
      return [red(2, 2), red(27, 2), red(2, 37), red(27, 37)];
    }, kept.src);

    await input.setInputFiles({ name: 'IMG_0001.HEIC', mimeType: 'image/heic', buffer: readFileSync(join(import.meta.dirname, 'photos', 'small.heic')) });
    const said = named.getByRole('alert');
    await said.or(page.getByLabel('Describe the picture of IMG_0001.jpg')).first().waitFor();
    const heic = (await files()).find(({ name }) => name.startsWith('IMG_0001'));
    const answer = heic ? { ...heic, said: '' } : { said: await said.innerText() };
    await context.close();
    return { megabytes: large.length / 1e6, accept, kept: [kept.width, kept.height, kept.mime], corners, heic: answer };
  });
}
