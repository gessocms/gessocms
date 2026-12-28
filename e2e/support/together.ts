// Two people in one article and in one text of a page: what each of them reads, and that nothing they wrote is lost.
import type { Browser, Page } from 'playwright-core';
import { button, join } from './screens.ts';
import { drafts } from './releases.ts';
import { call, withSite } from './parity.ts';

type Look = (page: Page, name: string) => Promise<unknown>;
type Item = { data: { body: string } };

const body = (page: Page) => page.locator('.item-body .ProseMirror').first();
const saved = (page: Page) => page.locator('.save-state').getByText('Saved', { exact: true }).waitFor();

/** The end of a paragraph, reached the way a person does. */
async function write(page: Page, paragraph: number, text: string): Promise<void> {
  await body(page).locator('p').nth(paragraph).click();
  await page.keyboard.press('End');
  await page.keyboard.type(text, { delay: 15 });
}

const reads = (page: Page) => body(page).locator('p').allInnerTexts();
const until = async (page: Page, paragraph: number, text: string) => body(page).locator('p').nth(paragraph).filter({ hasText: text }).waitFor();

/** Two people write in one article: beside each other, in the same paragraph, offline, and in a tab that closes. */
export function writeTogether(browser: Browser, bin: string, look: Look = async () => {}, choice: 'Keep mine' | 'Use theirs' = 'Keep mine', width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const posts = await drafts(site);
    const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts.posts}/items`, {
      data: { title: 'Market days', body: '<p>First.</p><p>Second.</p><p>Third.</p>' },
    });
    const stored = async () => (await call<Item>(editor, 'GET', `/api/editor/items/${id}`)).data.body;
    await editor.setViewportSize({ width, height: 900 });
    const other = await join(browser, site, 'editor', 'Bea Second', width);
    try {
      await button(other, 'I’ve saved my key').click();
      for (const page of [editor, other]) {
        await page.goto(`${base}/editor/?item=${id}`);
        await until(page, 2, 'Third.');
      }

      // One person only puts the cursor somewhere. The other one reads it there before writing.
      await body(other).locator('p').nth(0).click();
      const notice = editor.locator('.item-body').getByText('Bea Second is writing here');
      await notice.first().waitFor();
      await look(editor, 'writes-here');

      // Different paragraphs, at the same time.
      await Promise.all([write(other, 0, ' From Bea.'), write(editor, 2, ' From the owner.')]);
      await Promise.all([until(editor, 0, 'From Bea.'), until(other, 2, 'From the owner.')]);
      await Promise.all([saved(editor), saved(other)]);
      const beside = [await reads(editor), await reads(other)];
      const asked = (await editor.locator('.save-panel').count()) + (await other.locator('.save-panel').count());

      // Without a line, in a tab that closes. The other person goes on in the meantime, also below that paragraph.
      await other.context().setOffline(true);
      await write(other, 0, ' Offline.');
      await other.locator('.save-state').getByText('Offline, will retry').waitFor();
      await other.close();
      await write(editor, 2, ' Meanwhile.');
      await editor.keyboard.press('Enter');
      await editor.keyboard.type('Fourth.', { delay: 15 });
      await saved(editor);
      await other.context().setOffline(false);
      const again = await other.context().newPage();
      await again.goto(`${base}/editor/?item=${id}`);
      await until(again, 0, 'Offline.');
      await until(again, 3, 'Fourth.');
      await until(editor, 0, 'Offline.');
      const back = [await reads(editor), await reads(again)];

      // Now the same paragraph, while the line of one of them is down: a person is asked, and both versions stay.
      await again.context().setOffline(true);
      await write(again, 1, ' Bea says ten.');
      await again.locator('.save-state').getByText('Offline, will retry').waitFor();
      await write(editor, 1, ' The owner says nine.');
      await write(editor, 3, ' And this stays.');
      await saved(editor);
      await again.context().setOffline(false);
      const question = again.locator('.save-panel');
      await question.getByRole('button', { name: choice, exact: true }).waitFor();
      await look(again, `question-${width}`);
      const told = await question.innerText();
      await question.getByRole('button', { name: choice, exact: true }).click();
      await saved(again);
      const chosen = choice === 'Keep mine' ? 'Bea says ten.' : 'The owner says nine.';
      await Promise.all([until(editor, 1, chosen), until(again, 1, chosen), until(again, 3, 'And this stays.')]);
      const after = [await reads(editor), await reads(again)];
      const { versions } = await call<{ versions: { name?: string | null }[] }>(editor, 'GET', `/api/editor/sites/${posts.site}/items/${id}/versions`);
      return { beside, asked, back, told, after, versions, stored: await stored() };
    } finally {
      await other.context().close();
    }
  });
}

/** Both type at once, new paragraphs too. Every word both of them typed is stored, whatever the server is asked meanwhile. */
export function typeAtOnce(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const posts = await drafts(site);
    const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts.posts}/items`, {
      data: { title: 'Market days', body: '<p>First.</p><p>Second.</p><p>Third.</p><p>Fourth.</p>' },
    });
    const other = await join(browser, site, 'editor', 'Bea Second');
    try {
      await button(other, 'I’ve saved my key').click();
      for (const page of [editor, other]) {
        await page.goto(`${base}/editor/?item=${id}`);
        await until(page, 3, 'Fourth.');
      }
      const type = async (page: Page, from: string, name: string) => {
        await body(page).locator('p').filter({ hasText: from }).click();
        await page.keyboard.press('End');
        for (let i = 0; i < 12; i++) {
          await page.keyboard.type(` ${name}${i}`, { delay: 30 });
          if (i % 4 === 3) await page.keyboard.press('Enter');
        }
      };
      await Promise.all([type(editor, 'First.', 'owner'), type(other, 'Third.', 'bea')]);
      await Promise.all([saved(editor), saved(other)]);
      const { data } = await call<Item>(editor, 'GET', `/api/editor/items/${id}`);
      const missing = Array.from({ length: 12 }, (_, i) => [`owner${i}`, `bea${i}`]).flat().filter((word) => !data.body.includes(word));
      return { missing, stored: data.body, asked: (await editor.locator('.save-panel').count()) + (await other.locator('.save-panel').count()) };
    } finally {
      await other.context().close();
    }
  });
}

/** The same in a text of a page: another paragraph joins, the same one asks, and the version not chosen is in the history. */
export function writeOnPage(browser: Browser, bin: string, look: Look = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    const { site: siteId } = await drafts(site);
    const home = pages.find((page) => !page.slug)!;
    const { root } = await call<{ root: { id: string } }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    const id = '01J00000000000000000000T0G';
    const node = { id, kind: 'text', props: { text: '<p>One.</p><p>Two.</p><p>Three.</p>', rich: true }, style: {}, children: [] };
    await call(editor, 'POST', `/api/editor/sites/${siteId}/pages/${home.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node }] });
    const other = await join(browser, site, 'editor', 'Bea Second');
    try {
      await button(other, 'I’ve saved my key').click();
      const text = (page: Page) => page.frameLocator('iframe[title="Page canvas"]').locator(`[data-node-id="${id}"]`);
      const line = (page: Page, n: number) => text(page).locator('p').nth(n);
      const write = async (page: Page, n: number, words: string) => {
        await line(page, n).dblclick();
        await text(page).locator('[contenteditable=true]').or(text(page).and(page.frameLocator('iframe[title="Page canvas"]').locator('[contenteditable=true]'))).first().waitFor();
        await line(page, n).click();
        await page.keyboard.press('End');
        await page.keyboard.type(words, { delay: 15 });
      };
      for (const page of [editor, other]) {
        await page.goto(`${base}/editor/?page=${home.id}`);
        await line(page, 2).filter({ hasText: 'Three.' }).waitFor();
      }
      await write(other, 0, ' From Bea.');
      // The owner only points at the text, and reads who is in it before a word is written.
      await line(editor, 2).click();
      await editor.locator('.people-here').getByText('Bea Second is writing here').waitFor();
      await look(editor, 'page-writes-here');
      await write(editor, 2, ' From the owner.');
      // Bea goes on in the open text, which does not have the words of the owner yet, and then leaves it.
      await other.keyboard.type(' More.', { delay: 15 });
      await saved(other);
      await other.keyboard.press('Escape');
      await line(other, 2).filter({ hasText: 'From the owner.' }).waitFor();
      await editor.keyboard.press('Escape');
      await line(editor, 0).filter({ hasText: 'From Bea. More.' }).waitFor();

      await other.context().setOffline(true);
      await write(other, 1, ' Bea says ten.');
      await other.locator('.save-state').getByText('Offline, will retry').waitFor();
      await write(editor, 1, ' The owner says nine.');
      await saved(editor);
      await other.context().setOffline(false);
      const question = other.locator('.save-panel');
      await button(question, 'Keep mine').waitFor();
      await look(other, 'page-question');
      await button(question, 'Keep mine').click();
      await saved(other);
      await editor.keyboard.press('Escape');
      await line(editor, 1).filter({ hasText: 'Bea says ten.' }).waitFor();
      const { versions } = await call<{ versions: { name?: string | null }[] }>(editor, 'GET', `/api/editor/sites/${siteId}/pages/${home.id}/versions`);
      return { reads: [await text(editor).locator('p').allInnerTexts(), await text(other).locator('p').allInnerTexts()], versions: versions.map((one) => one.name) };
    } finally {
      await other.context().close();
    }
  });
}
