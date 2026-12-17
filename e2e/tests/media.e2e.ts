// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// The server starts on an empty test database, so this test creates the
// owner through the real first-run passkey flow. Chromium's virtual
// authenticator (CDP `WebAuthn.*`) stands in for the user's device.
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

/** A valid, wide-enough RGB PNG so the server generates resized variants. */
function pngFile(width: number, height: number): string {
  const chunk = (type: string, data: Buffer): Buffer => {
    const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([len, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const row = Buffer.alloc(1 + width * 3); // filter byte 0, then pixels
  for (let x = 0; x < width; x++) {
    row[1 + x * 3] = x % 256;
    row[2 + x * 3] = 90;
    row[3 + x * 3] = 160;
  }
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  const png = Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
  const file = join(mkdtempSync(join(tmpdir(), 'gesso-e2e-')), 'red-door.png');
  writeFileSync(file, png);
  return file;
}

test('upload an image in the media picker and see it listed', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Media Tester');

  // Signed in: open the picker (loads assets/media.js on demand).
  await screen.getByRole('button', 'Media').tap();
  const picker = screen.getByRole('dialog', 'Media library');
  await expect(picker).toBeVisible();

  await browser.locator('input[type="file"]').setInputFiles(pngFile(1200, 600));
  await screen.getByLabel('Alt text').fill('A red door');
  await screen.getByRole('button', 'Upload').tap();

  // Listed, shown through its 480px variant, with the right name.
  await expect(picker).toContainText('red-door.png');
  const thumb = browser.locator('.media-grid img[alt="A red door"]');
  await expect(thumb).toHaveAttribute('src', /^\/media\/[0-9a-f]{64}-480\.png$/);
  await expect(thumb).toHaveAttribute('alt', 'A red door');
  await screen.getByLabel('Search images').fill('door');
  await browser.locator('select[aria-label="Image format"]').selectOption({ label: 'JPEG' });
  await browser.locator('.asset-empty:has-text("No images match")').waitFor();
  await screen.getByRole('button', 'Clear image filters').tap();
  await thumb.click();
  await expect(browser.locator('.asset-details')).toContainText('1200 × 600');
  await screen.getByRole('button', 'Close media library').tap();

  await browser.locator('button[aria-label="New page"]').click();
  await screen.getByLabel('Page title').fill('Gallery');
  await screen.getByLabel('Page slug').fill('gallery-qa');
  await screen.getByRole('button', 'Create').tap();
  await browser.locator('.quick-add').click();
  await browser.locator('.insert-sheet button:has-text("Image")').click();
  await thumb.click();
  const image = browser.frameLocator('iframe[title="Page canvas"]').getByRole('img', 'A red door');
  await expect(image).toBeVisible();
  await screen.getByRole('button', 'Dashboard').tap();
  await screen.getByRole('button', 'Pages').tap();
  await browser.locator('.page-card:has-text("gallery-qa") a').click();
  await expect(image).toBeVisible();
  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Media').tap();
  await thumb.click();
  await browser.locator('.asset-usage a:has-text("Gallery")').waitFor();
  await browser.locator('.asset-usage small:text-is("Draft only")').waitFor();
});
