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

/** An agency looks after the site of a client: it sees how that site is, and one of its people signs in there from here. */
export function agencyAndClient(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  const local = ['--allow-local-sso'];
  return withSite(browser, bin, 'blog', (agency) => withSite(browser, bin, 'blog', async (client) => {
    const { editor } = agency;
    await editor.goto(`${agency.base}/editor/?tab=Other%20sites`);
    await editor.getByText('No other site yet').waitFor();
    await look(editor, 'sites-empty');
    await button(editor, 'Add a site').click();
    await editor.getByLabel('Name').fill('Bakery');
    await editor.getByLabel('Address of its editor').fill(`${client.base}/editor/`);
    await editor.getByLabel('API key of that site').fill(await newKey(client.editor));
    await button(editor, 'Add a site').click();
    const refused = await editor.getByText('This key may do more than is needed.').innerText();
    await look(editor, 'sites-refused');
    await editor.getByLabel('API key of that site').fill(await newKey(client.editor, ['site:read']));
    await button(editor, 'Add a site').click();
    const row = editor.getByRole('listitem').filter({ hasText: 'Bakery' });
    await row.getByText('None made there').waitFor();
    await look(editor, 'sites-list');

    await button(row, 'Manage Bakery').click();
    await button(row, 'Turn on one sign-in').click();
    const [issuer, clientId, clientSecret] = await Promise.all(['Issuer', 'Client ID', 'Client secret'].map((name) => row.getByRole('textbox', { name }).inputValue()));
    await look(editor, 'sites-secret');
    await button(row, 'I have saved them there').click();
    await call(client.editor, 'PUT', '/api/auth/sso', { label: 'Agency', issuer, clientId, clientSecret, rules: { create: true, newcomerRole: 'editor' } });
    await button(row, 'Turn it off').waitFor();
    await look(editor, 'sites-manage');
    await button(row, 'Close').click();

    // Somebody of the agency, who does not see it before an owner puts them on the list.
    const { token } = await call<{ token: string }>(editor, 'POST', '/api/auth/invites', { role: 'editor' });
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const eve = await context.newPage();
    await eve.goto(`${agency.base}/editor/`);
    await call(eve, 'POST', '/api/auth/invite/accept', { token, name: 'Eve', email: 'eve@gesso.test', password: 'e2e-agency-password' });
    await eve.goto(`${agency.base}/editor/`);
    await eve.locator('.site-nav').waitFor();
    const before = await eve.locator('.site-nav').getByRole('link', { name: 'Other sites' }).count();
    await editor.reload();
    await button(row, 'Manage Bakery').click();
    await row.getByRole('checkbox', { name: 'Eve' }).check();
    await button(row, 'Save').click();
    await editor.getByText('Saved.').waitFor();

    // In the menu from now on. The way in signs them in at the other site.
    await eve.reload();
    await eve.locator('.site-nav').getByRole('link', { name: 'Other sites' }).click();
    await look(eve, 'sites-eve');
    const opened = context.waitForEvent('page');
    await eve.getByRole('link', { name: 'Open Bakery, opens in a new tab' }).click();
    const there = await opened;
    await there.locator('.site-nav').waitFor();
    const { user } = await call<{ user: { role: string } }>(there, 'GET', '/api/auth/status');
    await look(there, 'sites-there');
    const { users } = await call<{ users: { role: string }[] }>(client.editor, 'GET', '/api/auth/users');
    const at = new URL(there.url()).origin === client.base;
    await context.close();
    return { refused, before, at, role: user.role, people: users.length };
  }, local), local);
}
