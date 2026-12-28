// Changes that are tried out in one installation go to another one, and a draft is shown by a front end of the site's own.
import { execFile } from 'node:child_process';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { promisify } from 'node:util';
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

const run = promisify(execFile);

const ALL = ['content:read', 'content:write', 'content:publish', 'media:read', 'media:write', 'site:read', 'site:write', 'site:design'];
const newKey = async (editor: Page, scopes = ALL) => (await call<{ key: string }>(editor, 'POST', '/api/editor/api-keys', { name: 'Release', scopes })).key;

export function promoteOver(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', (first) => withSite(browser, bin, 'blog', async (second) => {
    const env = {
      ...process.env,
      GESSO_FROM_URL: first.base, GESSO_FROM_KEY: await newKey(first.editor),
      GESSO_TO_URL: second.base, GESSO_TO_KEY: await newKey(second.editor),
    };
    const gesso = (...args: string[]) => run(bin, ['promote', ...args], { env }).then(
      ({ stdout }) => ({ code: 0, said: stdout }), ({ code, stdout, stderr }) => ({ code: Number(code), said: String(stdout) + String(stderr) }));
    const title = async (base: string) => (await (await fetch(`${base}/api/v1/pages/index`)).json() as { data: { title: string } }).data.title;

    const home = async (editor: Page) => (await call<{ pages: { id: string; slug: string }[] }>(editor, 'GET', '/api/editor/pages')).pages.find(({ slug }) => !slug)!.id;
    for (const { editor } of [first, second]) await call(editor, 'POST', `/api/editor/pages/${await home(editor)}/publish`, {});
    const was = await title(second.base);
    const page = await home(first.editor);
    await call(first.editor, 'PATCH', `/api/editor/pages/${page}`, { title: 'Tried out first' });
    await call(first.editor, 'POST', `/api/editor/pages/${page}/publish`, {});

    const compared = await gesso('pages/index', '--check');
    const brought = await gesso('pages/index', '--yes', '--publish');
    const after = await title(second.base);
    const id = /undo (\S+)/.exec(brought.said)?.[1] ?? '';
    const undone = await gesso('undo', id);
    const secret = [compared, brought, undone].some(({ said }) => said.includes('gso_'));
    return {
      compared: compared.code, named: compared.said.includes('pages/index'), brought: brought.code, after,
      undone: undone.code, back: (await title(second.base)) === was, secret, said: [compared.said, brought.said, undone.said],
    };
  }));
}

/** `look` can take pictures of the screens on the way. */
export function previewElsewhere(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    // The front end: it asks for the draft, and shows it in its own way.
    const front = createServer(async (asked, answer) => {
      const { searchParams } = new URL(asked.url!, 'http://localhost');
      const reply = await fetch(`${base}/api/v1/preview?path=${encodeURIComponent(searchParams.get('path') ?? '')}`, {
        headers: { 'x-gesso-preview': searchParams.get('token') ?? '' },
      });
      const body = await reply.json() as { data?: { item?: { data: { title: string } } } };
      answer.setHeader('content-type', 'text/html');
      answer.end(`<h1>${reply.ok ? `Own front end: ${body.data?.item?.data.title}` : 'This preview has ended'}</h1>`);
    });
    await new Promise<void>((up) => front.listen(0, 'localhost', up));
    const guests = await browser.newContext({ viewport: { width: 390, height: 844 } });
    try {
      const { port } = front.address() as AddressInfo;
      await editor.goto(`${base}/editor/?tab=API%20keys`);
      const address = editor.getByLabel('Address of its preview page');
      await address.fill('http://www.example.com/preview');
      const section = editor.locator('section', { has: address });
      await button(section, 'Save').click();
      await section.getByText('Use an address that begins with https.').waitFor();
      await look(editor, 'front-refused');
      await address.fill(`http://localhost:${port}/preview`);
      await button(section, 'Save').click();
      await section.getByText('Saved. New preview links lead there too.').waitFor();
      await look(editor, 'front-saved');

      const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
      const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
      const posts = collections.find((c) => c.slug === 'posts')!.id;
      const post = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title: 'Not out yet' } });
      await editor.goto(`${base}/editor/?item=${post.id}`);
      await button(editor, 'More for this post').click();
      await button(editor, 'Share a preview').click();
      const dialog = editor.getByRole('dialog', { name: 'Share a preview' });
      await button(editor, 'Create link').click();
      const own = await dialog.getByLabel('On your own website').inputValue();
      const here = await dialog.getByLabel('In Gesso').inputValue();
      await look(editor, 'front-link');

      const guest = await guests.newPage();
      await guest.goto(own);
      const shown = await guest.getByRole('heading', { level: 1 }).innerText();
      await dialog.getByRole('button', { name: /^Withdraw the link/ }).click();
      await dialog.getByRole('group').getByRole('button', { name: 'Withdraw' }).click();
      await dialog.getByText('Link withdrawn').waitFor();
      await guest.goto(own);
      const ended = await guest.getByRole('heading', { level: 1 }).innerText();
      return { shown, here: here.startsWith(`${base}/_preview/`), ended };
    } finally {
      await guests.close();
      front.close();
    }
  });
}
