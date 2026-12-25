// Needs the editor embedded in the server: run `npm run build` in editor/ first.
// The server must be started with `--ai-test-base-url http://127.0.0.1:48741`
// (see e2e.config.ts). This file serves that loopback mock.
import { createServer, type Server } from 'node:http';
import { crc32 } from 'node:zlib';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureWorkspace } from '../support/workspace.ts';

const HTML = `<!DOCTYPE html>
<html>
<head><title>Home</title></head>
<body>
  <section>
    <h1>Make something quiet.</h1>
  </section>
</body>
</html>`;

const MOCK_PORT = 48741;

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

function mockProvider(): Promise<Server> {
  const server = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on('data', (chunk: Buffer) => chunks.push(chunk));
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8');
      // The outline that the model reads: the address of the page, and `[ref] h1 "..."`.
      const page = /The page:\\n(\S+) /.exec(raw)?.[1] ?? '';
      const heading = /\[(\w+)\] h1 /.exec(raw)?.[1] ?? '';
      const said = /Say: ([^"\\]+)/.exec(raw)?.[1]?.trim() ?? 'Updated';
      const content = JSON.stringify({ edits: [{ at: `${page}#${heading}`, do: 'set', value: said }] });
      const body = JSON.stringify({ choices: [{ message: { content } }] });
      res.writeHead(200, {
        'content-type': 'application/json',
        'content-length': Buffer.byteLength(body),
        connection: 'close',
      });
      res.end(body);
    });
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(MOCK_PORT, '127.0.0.1', () => resolve(server));
  });
}

test('prompt previews a change, Keep applies it, and Discard drops the next one', async ({ app, screen, browser }) => {
  const mock = await mockProvider();
  try {
    await ensureWorkspace(app, screen, 'AI Tester');
    const live = surfaceOf(engine);
    if (!live) throw new Error('no live browser surface');

    const zip = zipStore([{ name: 'ai.html', data: Buffer.from(HTML, 'utf8') }]);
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
    }, zip.toString('base64'));
    expect(imported.status).toBe(200);
    const pageId = imported.json.pages?.[0]?.id as string;
    expect(pageId).toBeTruthy();

    await app.open(`/editor/?page=${encodeURIComponent(pageId)}#ai`);
    await expect(screen.getByRole('tab', 'AI')).toBeVisible();
    await screen.getByLabel('API key').fill('gesso-test-key-1234');
    await screen.getByRole('button', 'Save key').tap();
    await expect(browser.locator('.ai-hint')).toHaveText(/ends in 1234/);

    const frame = browser.frameLocator('iframe[title="Page canvas"]');
    await screen.getByLabel('Ask AI').fill('Say: Kept heading');
    await screen.getByRole('button', 'Send').tap();
    // Until somebody decides, the page has both: what goes is crossed out, what comes is marked.
    // Before, only the new words stood there, and nobody saw what they replaced.
    await expect(frame.locator('#page h1 del')).toHaveText('Make something quiet.');
    await expect(frame.locator('#page h1 ins')).toHaveText('Kept heading');
    await expect(frame.locator('[data-proposed]')).toBeVisible();
    await expect(browser.locator('.ai-count')).toHaveText('1 change');
    await expect(screen.getByRole('treeitem', 'heading · Make something quiet.')).toBeVisible();

    await browser.locator('.ai-proposal').getByRole('button', 'Keep').tap();
    await expect(screen.getByRole('treeitem', 'heading · Kept heading')).toBeVisible();
    await expect(frame.getByRole('heading', 'Kept heading')).toBeVisible();
    await expect(frame.locator('[data-proposed]')).not.toBeVisible();

    await screen.getByLabel('Ask AI').fill('Say: Discarded heading');
    await screen.getByRole('button', 'Send').tap();
    await expect(frame.locator('#page h1 ins')).toHaveText('Discarded');
    await expect(browser.locator('.change-rows ins')).toHaveText('Discarded');
    await expect(screen.getByRole('treeitem', 'heading · Kept heading')).toBeVisible();
    await browser.locator('.ai-proposal').getByRole('button', 'Discard').tap();
    await expect(frame.locator('#page h1 ins')).not.toBeVisible();
    await expect(frame.getByRole('heading', 'Kept heading')).toBeVisible();
    await expect(screen.getByRole('treeitem', 'heading · Kept heading')).toBeVisible();
  } finally {
    await new Promise<void>((resolve, reject) => mock.close((err) => (err ? reject(err) : resolve())));
  }
});
