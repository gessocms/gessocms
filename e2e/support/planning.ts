// What somebody plans from the list of posts: who wrote a new one, several into one release, and all of it in the calendar.
import type { Browser, Page } from 'playwright-core';
import { drafts } from './releases.ts';
import { button, join } from './screens.ts';
import { call, withSite } from './parity.ts';

type Look = (page: Page, name: string) => Promise<unknown>;
type Item = { data: Record<string, unknown> };

export function planPosts(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const posts = await drafts(site);
    await editor.setViewportSize({ width, height: 900 });
    const [one, two, three] = [await posts.write(editor, 'Market days'), await posts.write(editor, 'New oven'), await posts.write(editor, 'Closed on Monday')];
    await call(editor, 'POST', `/api/editor/items/${three!.id}/publish`, {}).catch(() => undefined);

    // Nobody in the authors has the name of the account yet. The next post begins with it.
    const fresh = async () => {
      await editor.goto(`${base}/editor/?collection=${posts.posts}`);
      await editor.getByText('New post').first().click();
      await editor.locator('.item-body .ProseMirror').waitFor();
    };
    await fresh();
    const add = editor.getByRole('button', { name: /^Add yourself: / });
    await add.waitFor();
    await look(editor, 'author-add');
    await add.click();
    await editor.getByText('What you write next begins with that author.').first().waitFor();
    await look(editor, 'author-added');
    await fresh();
    await editor.getByText('Parity', { exact: true }).nth(1).waitFor();
    const begins = await add.count();
    await look(editor, 'author-begins');

    // Three are ticked, and one of them is online as it is.
    await editor.goto(`${base}/editor/?collection=${posts.posts}`);
    for (const title of ['Market days', 'New oven', 'Closed on Monday']) await editor.getByRole('checkbox', { name: title }).check();
    await editor.locator('.bulk-bar summary, .bulk-bar button[aria-expanded]').last().click();
    await editor.getByRole('button', { name: 'Put in a release' }).click();
    const dialog = editor.getByRole('dialog');
    await dialog.getByLabel('Name of the new release').fill('Spring');
    await look(editor, 'release-ticked');
    await dialog.getByRole('button', { name: 'Put it in' }).click();
    await dialog.locator('[role=status]').waitFor();
    await look(editor, 'release-done');
    const said = await dialog.locator('[role=status]').innerText();
    const release = (await dialog.locator('[role=status] a').first().getAttribute('href'))!.match(/release=([^&]+)/)?.[1];

    // A review with a day, and what is online, on their days of the calendar.
    const now = new Date();
    const day = now.toISOString().slice(0, 10);
    const { revision } = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${one!.id}/approval`);
    await call(editor, 'POST', `/api/editor/items/${one!.id}/approval`, { action: 'submit', revision, note: '', reviewers: [], due_on: day });
    await editor.goto(`${base}/editor/?tab=Calendar`);
    const list = editor.locator('.publishing-day li');
    await list.first().waitFor();
    await look(editor, 'calendar-today');
    const today = (await list.allInnerTexts()).map((text) => text.replace(/\s+/g, ' '));
    const stored = await call<Item>(editor, 'GET', `/api/editor/items/${two!.id}`);
    return { begins, said, release: !!release, today, title: stored.data.title };
  });
}

/** An owner lets one editor read what visitors sent. Until then nothing in the menu of the editor leads there. */
export function letRead(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { site: siteId } = await drafts(site);
    const form = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${siteId}/forms`, { title: 'Contact', fields: [{ label: 'Question', kind: 'text', required: true }] });
    const visitor = await (await browser.newContext()).newPage();
    await visitor.goto(`${base}/forms/${form.id}`);
    await visitor.getByLabel('Question').fill('Are you open on Sunday?');
    await visitor.waitForTimeout(3000);
    await visitor.locator('form button').last().click();
    await visitor.waitForLoadState();
    await visitor.context().close();
    const other = await join(browser, site, 'editor', 'Bea Second', width);
    try {
      await button(other, 'I’ve saved my key').click();
      await editor.setViewportSize({ width, height: 900 });
      const menu = async () => {
        await other.goto(`${base}/editor/`);
        await other.locator('.site-nav a').filter({ hasText: 'Pages' }).first().waitFor({ state: 'attached' });
        return (await other.locator('.site-nav a .nav-label').allTextContents()).includes('Messages');
      };
      const before = await menu();
      await editor.goto(`${base}/editor/?tab=Team`);
      const may = editor.getByRole('checkbox', { name: 'May read form messages: Bea Second' });
      await may.waitFor();
      await may.click();
      await editor.getByText('Bea Second may read form messages from now on.').waitFor();
      await look(editor, 'may-read');
      const after = await menu();
      await other.goto(`${base}/editor/?tab=Forms`);
      await other.getByText('Are you open on Sunday?').first().waitFor();
      await look(other, 'reads-messages');
      return { before, after };
    } finally {
      await other.context().close();
    }
  });
}
