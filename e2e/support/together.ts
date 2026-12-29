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

/** The parts of the bar of a post that lie on each other, and what is wider than its place. */
const covered = (page: Page) => page.evaluate(() => {
  const parts = [...document.querySelectorAll<HTMLElement>('.item-back, .item-saves > *, .item-actions > :not(.publish-split), .publish-split > *')]
    .filter((one) => one.checkVisibility() && !one.matches('.sr-only, .save-panel, .menu'));
  const found: string[] = [];
  parts.forEach((one, i) => {
    const a = one.getBoundingClientRect();
    if (a.right > innerWidth || a.left < 0) found.push(`${one.className} is outside`);
    for (const next of parts.slice(i + 1)) {
      const b = next.getBoundingClientRect();
      if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1) found.push(`${one.className} on ${next.className}`);
    }
  });
  const state = document.querySelector<HTMLElement>('.item-saves .save-state');
  if (state && state.scrollWidth > state.clientWidth + 1) found.push(`${state.innerText} is cut`);
  return found;
});

/** On a phone: both change one paragraph, one keeps their own words, and the other hears of it at once and takes theirs back. */
export function bringBack(browser: Browser, bin: string, look: Look = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const posts = await drafts(site);
    const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts.posts}/items`, {
      data: { title: 'Market days', body: '<p>First.</p><p>Second.</p>' },
    });
    await editor.setViewportSize({ width: 390, height: 844 });
    const other = await join(browser, site, 'editor', 'Bea Second');
    try {
      await button(other, 'I’ve saved my key').click();
      for (const page of [editor, other]) {
        await page.goto(`${base}/editor/?item=${id}`);
        await until(page, 1, 'Second.');
      }
      await editor.locator('.people').waitFor({ state: 'attached' });
      const bar = [await covered(editor)];
      const menu = editor.locator('.item-actions [aria-haspopup]').first();
      await menu.click();
      const here = await editor.locator('.menu-title').innerText();
      await editor.keyboard.press('Escape');

      await editor.context().setOffline(true);
      await write(editor, 1, ' The owner says nine.');
      await editor.locator('.save-state').getByText('Offline, will retry').waitFor();
      bar.push(await covered(editor));
      await editor.context().setOffline(false);
      await saved(editor);
      await until(other, 1, 'The owner says nine.');
      await other.context().setOffline(true);
      await write(other, 0, ' Bea says ten.');
      await other.locator('.save-state').getByText('Offline, will retry').waitFor();
      await write(editor, 0, ' The owner says one.');
      await saved(editor);
      await other.context().setOffline(false);
      await button(other.locator('.save-panel'), 'Keep mine').click();
      await saved(other);

      const note = editor.locator('.save-panel.is-note');
      await note.waitFor();
      bar.push(await covered(editor));
      await look(editor, 'not-kept');
      const told = await note.innerText();
      await button(note, 'Bring mine back').click();
      await until(editor, 0, 'The owner says one.');
      await until(other, 0, 'The owner says one.');
      // Bea decided, and hears that those words are out again.
      const heard = await other.locator('.save-panel.is-note h2').innerText();
      const { versions } = await call<{ versions: { name?: string | null; decided_by?: string }[] }>(editor, 'GET', `/api/editor/sites/${posts.site}/items/${id}/versions`);
      return { bar, here, told, heard, reads: await reads(editor), decided: versions.filter((one) => one.decided_by).map((one) => one.decided_by) };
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

/** A review that goes back and forth while both have the post open, and a plan whose time comes. Nobody loads a page again. */
export function followReview(browser: Browser, bin: string, look: Look = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await button(writer, 'I’ve saved my key').click();
      const { id } = await write(writer, 'Market days');
      await editor.setViewportSize({ width: 1440, height: 900 });
      for (const page of [writer, editor]) {
        await page.goto(`${base}/editor/?item=${id}`);
        await body(page).getByText('Read this').waitFor();
      }
      const line = (page: Page) => page.locator('.item-note[role=status]');
      const main = (page: Page) => page.locator('.publish-split button').first();
      const bar = editor.locator('.review-bar');
      const ask = async (note: string) => {
        await main(editor).click();
        await bar.locator('textarea').fill(note);
        await button(bar, 'Ask for changes').click();
        await line(writer).filter({ hasText: note }).waitFor({ timeout: 5000 });
      };

      await button(writer, 'Send for review').click();
      await line(editor).filter({ hasText: 'Cora Writer' }).waitFor({ timeout: 5000 });
      await main(editor).click();
      await button(bar, 'Ask for changes').click();
      await bar.locator('.field-error').waitFor();
      // What is wrong is said below the ring around the field, not in it.
      const clear = await bar.locator('textarea').evaluate((field) => {
        const { outlineWidth, outlineOffset } = getComputedStyle(field);
        return field.parentElement!.querySelector('.field-error')!.getBoundingClientRect().top - field.getBoundingClientRect().bottom > parseFloat(outlineWidth) + parseFloat(outlineOffset);
      });
      await button(bar, 'Close the review').click();
      await ask('Say on which days.');
      await look(writer, 'review-asked');
      const told = [await line(writer).innerText(), await main(writer).innerText()];

      await body(writer).click();
      await writer.keyboard.press('ControlOrMeta+End');
      await writer.keyboard.type(' on Fridays', { delay: 15 });
      await button(writer, 'Send for review').click();
      // The next round begins in the same place, without closing what was said in the first one.
      await bar.getByText('Cora Writer asks you to look at this.').waitFor({ timeout: 5000 });
      await button(bar, 'See what changed').click();
      const panel = editor.getByRole('dialog');
      await panel.locator('.changes-asked').waitFor();
      await look(editor, 'review-second');
      const second = [await panel.locator('[role=tab][aria-selected=true]').innerText(), await panel.locator('.changes-asked').innerText(), await panel.locator('ins').first().innerText()];
      await button(panel, 'Close').click();
      await button(bar, 'Close the review').click();

      // It is planned, and its time comes while both look on.
      const { revision } = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${id}/approval`);
      await call(editor, 'POST', `/api/editor/items/${id}/approval`, { action: 'approve', revision, note: '' });
      const at = new Date(Date.now() + 4000).toISOString();
      const now = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${id}/approval`);
      const { seen } = await call<{ seen: string }>(editor, 'GET', `/api/editor/items/${id}/checks`);
      await call(editor, 'POST', `/api/editor/items/${id}/schedule`, { publish_at: at, revision: now.revision, seen });
      const planned = writer.locator('.item-note').filter({ hasText: 'goes online' });
      await planned.waitFor({ timeout: 4000 });
      await planned.waitFor({ state: 'detached', timeout: 20_000 });
      await writer.locator('.publish-split a').waitFor();
      return { clear, told, second, online: await writer.locator('.publish-split').innerText() };
    } finally {
      await writer.context().close();
    }
  });
}

/** A post that changes after its approval, on a site that asks for none: what its owner can do with it. */
export function publishAfterReview(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await button(writer, 'I’ve saved my key').click();
      const { id } = await write(writer, 'Market days');
      const act = async (page: Page, action: string) => {
        const { revision } = await call<{ revision: string }>(page, 'GET', `/api/editor/items/${id}/approval`);
        await call(page, 'POST', `/api/editor/items/${id}/approval`, { action, revision, note: '' });
      };
      await act(writer, 'submit');
      await act(editor, 'approve');
      await writer.goto(`${base}/editor/?item=${id}`);
      await body(writer).getByText('Read this').click();
      await writer.keyboard.press('ControlOrMeta+End');
      await writer.keyboard.type(' on Fridays', { delay: 15 });
      const split = (page: Page) => page.locator('.publish-split');
      await button(split(writer), 'Send for review').waitFor();
      await editor.setViewportSize({ width, height: 900 });
      await editor.goto(`${base}/editor/?item=${id}`);
      const go = split(editor).locator('button').first();
      await go.waitFor();
      const seen = { button: await go.innerText(), note: await editor.locator('.item-note').first().innerText() };
      await look(editor, `after-review-${width}`);
      await go.click();
      const panel = editor.getByRole('dialog');
      await panel.locator('.editorial-review').waitFor();
      await look(editor, `after-review-panel-${width}`);
      await button(panel, 'Publish').click();
      await split(editor).getByRole('link', { name: 'View' }).waitFor();
      return seen;
    } finally {
      await writer.context().close();
    }
  });
}

/** A planned post that somebody goes on writing: it says so, takes the new version for the same time, and names what came later. */
export function writeAfterPlan(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const { id } = await write(editor, 'Market days');
    const plan = async (publish_at: string) => {
      const { revision } = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${id}/approval`);
      const { seen } = await call<{ seen: string }>(editor, 'GET', `/api/editor/items/${id}/checks`);
      await call(editor, 'POST', `/api/editor/items/${id}/schedule`, { publish_at, revision, seen });
    };
    await plan('2099-05-04T09:00:00Z');
    await editor.setViewportSize({ width, height: 900 });
    await editor.goto(`${base}/editor/?item=${id}`);
    const banner = editor.locator('.item-note').filter({ hasText: 'It goes online' });
    const use = button(banner, 'Use this version at the planned time');
    await banner.waitFor();
    const before = [await use.count(), await banner.and(editor.locator('.is-warning')).count()];
    const more = async (text: string) => {
      await body(editor).click();
      await editor.keyboard.press('ControlOrMeta+End');
      await editor.keyboard.type(text, { delay: 15 });
      await saved(editor);
    };
    await more(' on Fridays');
    await use.waitFor();
    await look(editor, `plan-behind-${width}`);
    const warned = await banner.and(editor.locator('.is-warning')).innerText();
    await use.click();
    await use.waitFor({ state: 'detached' });
    const { current, publish_at } = await call<{ current: boolean; publish_at: string }>(editor, 'GET', `/api/editor/items/${id}/schedule`);

    // What comes after that is named once it is online.
    await plan(new Date(Date.now() + 5000).toISOString());
    await more(' at nine');
    await banner.waitFor({ state: 'detached', timeout: 20_000 });
    await editor.goto(`${base}/editor/`);
    const note = editor.getByText('What you changed after that is not online yet.').first();
    await note.waitFor();
    await look(editor, `plan-home-${width}`);
    return { before, warned, current, publish_at, named: await note.count() };
  });
}
