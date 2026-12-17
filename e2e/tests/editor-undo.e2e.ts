// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// Seeds a page through the import API (the established way to get a stored
// page on an empty test database), then exercises undo/redo and named
// version save/restore against the real editor.
import { crc32 } from 'node:zlib';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureOwner } from '../support/owner.ts';

const HTML = `<!DOCTYPE html>
<html>
<head><title>Home</title></head>
<body>
  <section>
    <h1>Make something quiet.</h1>
  </section>
</body>
</html>`;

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

test('edit, undo, redo, save, compare and restore a named version', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Undo Tester');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');

  const zip = zipStore([{ name: 'undo.html', data: Buffer.from(HTML, 'utf8') }]);
  const b64 = zip.toString('base64');
  const imported = await live.page().evaluate(async (zipB64: string) => {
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
  expect(imported.status).toBe(200);
  const pageId = imported.json.pages?.[0]?.id as string;
  expect(pageId).toBeTruthy();

  await app.open(`/editor/?page=${encodeURIComponent(pageId)}#design`);
  const heading = screen.getByRole('treeitem', 'heading · Make something quiet.');
  await expect(heading).toBeVisible();
  await expect(browser.locator('iframe[title="Page canvas"]')).toBeVisible();
  await heading.tap();

  const size = screen.getByRole('textbox', 'Font size');
  await expect(size).toHaveValue('');
  await size.fill('32');
  await expect(size).toHaveValue('32');

  await screen.getByRole('button', 'Undo').tap();
  await expect(size).toHaveValue('');
  await screen.getByRole('button', 'Redo').tap();
  await expect(size).toHaveValue('32');

  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Versions').tap();
  const dialog = screen.getByRole('dialog', 'Versions');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Version name').fill('Before the type change');
  await screen.getByRole('button', 'Save version').tap();
  await expect(screen.getByRole('button', 'Restore')).toBeVisible();
  await expect(dialog).toContainText('Before the type change');

  await screen.getByRole('button', 'Close versions').tap();
  await app.open(`/editor/?page=${encodeURIComponent(pageId)}#design`);
  const headingAfterReload = screen.getByRole('treeitem', 'heading · Make something quiet.');
  await expect(headingAfterReload).toBeVisible();
  await headingAfterReload.tap();
  const sizeAfterReload = screen.getByRole('textbox', 'Font size');
  await expect(sizeAfterReload).toHaveValue('32');

  await sizeAfterReload.fill('48');
  await expect(sizeAfterReload).toHaveValue('48');

  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Versions').tap();
  const compare = screen.getByRole('button', 'Compare');
  await compare.tap();
  await expect(dialog).toContainText('1 edited');
  for (const [title, fontSize] of [['Saved version preview', '32px'], ['Current draft preview', '48px']]) {
    const previewHeading = live.page().frameLocator(`iframe[title="${title}"]`)
      .getByRole('heading', { name: 'Make something quiet.' });
    await previewHeading.waitFor({ state: 'visible' });
    expect(await previewHeading.evaluate((element) => getComputedStyle(element).fontSize)).toBe(fontSize);
  }
  await compare.tap();
  await expect(browser.locator('iframe[title="Saved version preview"]')).not.toBeVisible();
  await screen.getByRole('button', 'Restore').tap();
  await expect(dialog).not.toBeVisible();
  await headingAfterReload.tap();
  await expect(sizeAfterReload).toHaveValue('32');
});
