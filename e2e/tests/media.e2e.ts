// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// The server starts on an empty test database, so this test creates the
// owner through the real first-run passkey flow. Chromium's virtual
// authenticator (CDP `WebAuthn.*`) stands in for the user's device.
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

/** A valid, wide-enough RGB PNG so the server generates resized variants. */
function pngFile(width: number, height: number, name = 'red-door.png'): string {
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
  const file = join(mkdtempSync(join(tmpdir(), 'gesso-e2e-')), name);
  writeFileSync(file, png);
  return file;
}

test('filter unused images and replace a saved draft image from the media library', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Media Tester');

  // Signed in: open the picker (loads assets/media.js on demand).
  await screen.getByRole('button', 'Media').tap();
  const picker = screen.getByRole('dialog', 'Media library');
  await expect(picker).toBeVisible();

  await browser.locator('input[type="file"]').setInputFiles(pngFile(1200, 600));
  await screen.getByLabel('Describe the picture of red-door.png').fill('A red door');
  await screen.getByRole('button', 'Save the name and the description').tap();
  await expect(picker).toContainText('Saved red-door.png.');

  // Listed, shown through its 480px variant, with the right name.
  await expect(picker).toContainText('red-door.png');
  const thumb = browser.locator('.media-grid img[alt="A red door"]');
  await expect(thumb).toHaveAttribute('src', /^\/media\/[0-9a-f]{64}-480\.png$/);
  await expect(thumb).toHaveAttribute('alt', 'A red door');
  const replacementFile = pngFile(1000, 500, 'replacement.png');
  const replacementHash = createHash('sha256').update(readFileSync(replacementFile)).digest('hex');
  await browser.locator('input[type="file"]').setInputFiles(replacementFile);
  await screen.getByLabel('Describe the picture of replacement.png').fill('Replacement image');
  await screen.getByRole('button', 'Save the name and the description').tap();
  await expect(picker).toContainText('Saved replacement.png.');
  const replacement = browser.locator('.media-grid button[aria-label="replacement.png"]');
  await expect(replacement).toBeVisible();
  await screen.getByLabel('Search files').fill('door');
  await browser.locator('select[aria-label="File format"]').selectOption({ label: 'JPEG' });
  await browser.locator('.asset-empty:has-text("No files match")').waitFor();
  await screen.getByRole('button', 'Clear filters').tap();
  await thumb.click();
  await expect(browser.locator('.asset-details')).toContainText('1200 × 600');
  await screen.getByRole('button', 'Close media library').tap();

  await browser.locator('button[aria-label="New page"]').click();
  await screen.getByLabel('Page title').fill('Gallery');
  await screen.getByLabel('Page slug').fill('gallery-qa');
  await screen.getByRole('button', 'Create').tap();
  await browser.locator('.quick-add').click();
  await browser.locator('.insert-sheet button:has-text("Picture")').click();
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

  await screen.getByRole('button', 'Unused only').tap();
  await expect(replacement).toBeVisible();
  await expect(thumb).toBeHidden();
  await screen.getByRole('button', 'Unused only').tap();
  await thumb.click();
  await screen.getByRole('button', 'Replace in drafts').tap();
  await replacement.click();
  await screen.getByRole('button', 'Cancel replacement').tap();
  await expect(browser.locator('.asset-details')).toContainText('red-door.png');
  await screen.getByRole('button', 'Replace in drafts').tap();
  await replacement.click();
  await screen.getByRole('button', 'Confirm replacement').tap();
  await expect(picker).toContainText('across 1 draft.');
  // The way back from the replacement still shows the old image, so it does not count as unused.
  await browser.locator('.asset-usage:has-text("Also in saved versions of 1 page")').waitFor();
  await screen.getByRole('button', 'Unused only').tap();
  await expect(thumb).toBeHidden();
  await expect(replacement).toBeHidden();
  await screen.getByRole('button', 'Close media library').tap();
  await expect(image).toHaveAttribute('src', '/media/' + replacementHash + '.png');
});
