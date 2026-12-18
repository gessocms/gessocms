// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// The server starts on an empty test database, so this test creates the
// owner through the real first-run passkey flow, imports a fixture zip, and
// opens the imported page in the editor.
import { crc32, deflateSync } from 'node:zlib';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureOwner } from '../support/owner.ts';

const HTML = `<!DOCTYPE html>
<html>
<head><title>Home</title></head>
<body>
  <section>
    <h1>Imported welcome</h1>
    <p>A short paragraph from the export.</p>
  </section>
</body>
</html>`;

/** Uncompressed (store) zip with one file. */
function zipStore(files: { name: string; data: Buffer }[]): Buffer {
  const localChunks: Buffer[] = [];
  const centralChunks: Buffer[] = [];
  let offset = 0;
  for (const file of files) {
    const name = Buffer.from(file.name, 'utf8');
    const crc = crc32(file.data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0, 6);
    local.writeUInt16LE(0, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(file.data.length, 18);
    local.writeUInt32LE(file.data.length, 22);
    local.writeUInt16LE(name.length, 26);
    local.writeUInt16LE(0, 28);
    const localFull = Buffer.concat([local, name, file.data]);
    localChunks.push(localFull);

    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0, 8);
    central.writeUInt16LE(0, 10);
    central.writeUInt16LE(0, 12);
    central.writeUInt16LE(0, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(file.data.length, 20);
    central.writeUInt32LE(file.data.length, 24);
    central.writeUInt16LE(name.length, 28);
    central.writeUInt16LE(0, 30);
    central.writeUInt16LE(0, 32);
    central.writeUInt16LE(0, 34);
    central.writeUInt16LE(0, 36);
    central.writeUInt32LE(0, 38);
    central.writeUInt32LE(offset, 42);
    centralChunks.push(Buffer.concat([central, name]));
    offset += localFull.length;
  }
  const locals = Buffer.concat(localChunks);
  const centrals = Buffer.concat(centralChunks);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(files.length, 8);
  eocd.writeUInt16LE(files.length, 10);
  eocd.writeUInt32LE(centrals.length, 12);
  eocd.writeUInt32LE(locals.length, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([locals, centrals, eocd]);
}

test('import a fixture export and open the imported page in the editor', async ({
  app,
  screen,
  browser,
}) => {
  await ensureOwner(app, screen, 'Import Tester');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');

  // A unique path so this page does not collide with the starter homepage
  // other browser tests create on the shared database.
  const zip = zipStore([{ name: 'imported.html', data: Buffer.from(HTML, 'utf8') }]);
  const b64 = zip.toString('base64');
  const result = await live.page().evaluate(async (zipB64: string) => {
    const binary = atob(zipB64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    const file = new File([bytes], 'site.zip', { type: 'application/zip' });
    const body = new FormData();
    body.set('file', file);
    const csrf = /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
    const res = await fetch('/api/editor/import', {
      method: 'POST',
      headers: { 'x-csrf-token': csrf },
      body,
    });
    return { status: res.status, json: await res.json() };
  }, b64);
  expect(result.status).toBe(200);
  expect(result.json.pages?.[0]?.title).toBe('Home');

  await app.open('/editor/');
  await screen.getByRole('button', 'Pages').tap();
  await browser.locator(`a[href="?page=${result.json.pages[0].id}"]`).click();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Imported welcome')).toBeVisible();
  await expect(browser.locator('iframe[title="Page canvas"]')).toBeVisible();
});

function pngRgb(width: number, height: number): Buffer {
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
  ihdr[8] = 8;
  ihdr[9] = 2;
  const row = Buffer.alloc(1 + width * 3);
  for (let x = 0; x < width; x++) {
    row[1 + x * 3] = 200;
    row[2 + x * 3] = 40;
    row[3 + x * 3] = 40;
  }
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

test('an imported image loads on the editor canvas', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Import Tester');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');

  const html = `<!DOCTYPE html>
<html>
<head><title>Photo page</title></head>
<body>
  <section>
    <h1>Photo page</h1>
    <img src="dot.png" alt="Imported photo">
  </section>
</body>
</html>`;
  const zip = zipStore([
    { name: 'photo.html', data: Buffer.from(html, 'utf8') },
    { name: 'dot.png', data: pngRgb(32, 32) },
  ]);
  const b64 = zip.toString('base64');
  const result = await live.page().evaluate(async (zipB64: string) => {
    const binary = atob(zipB64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    const file = new File([bytes], 'site.zip', { type: 'application/zip' });
    const body = new FormData();
    body.set('file', file);
    const csrf = /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
    const res = await fetch('/api/editor/import', {
      method: 'POST',
      headers: { 'x-csrf-token': csrf },
      body,
    });
    return { status: res.status, json: await res.json() };
  }, b64);
  expect(result.status).toBe(200);

  await app.open('/editor/');
  await screen.getByRole('button', 'Pages').tap();
  await browser.locator(`a[href="?page=${result.json.pages[0].id}"]`).click();
  await screen.getByRole('button', 'Build').tap();
  await screen.getByRole('tab', 'Content').tap();
  await screen.getByRole('button', 'Photo page').tap();
  await expect(screen.getByRole('treeitem', 'heading · Photo page')).toBeVisible();
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('img', 'Imported photo')).toBeVisible();
  await expect
    .poll(async () =>
      live.page().frameLocator('iframe[title="Page canvas"]').locator('img').evaluate((el) => (el as HTMLImageElement).naturalWidth),
    )
    .toBeGreaterThan(0);
});
