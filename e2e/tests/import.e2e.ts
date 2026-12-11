// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// The server starts on an empty in-memory database, so this test creates the
// owner through the real first-run passkey flow, imports a fixture zip, and
// opens the imported page in the editor.
import { crc32 } from 'node:zlib';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';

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
  await app.open('/editor/');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const cdp = await live.context().newCDPSession(live.page());
  await cdp.send('WebAuthn.enable');
  await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });

  await expect(screen.getByRole('heading', 'Create the owner account')).toBeVisible();
  await screen.getByLabel('Your name').fill('Import Tester');
  await screen.getByRole('button', 'Create passkey').tap();

  const zip = zipStore([{ name: 'index.html', data: Buffer.from(HTML, 'utf8') }]);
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
  await expect(screen.getByRole('treeitem', 'heading · Imported welcome')).toBeVisible();
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  await expect(frame.getByRole('heading', 'Imported welcome')).toBeVisible();
});
