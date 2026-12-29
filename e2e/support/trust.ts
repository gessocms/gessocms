// What the owner of a small site leans on: what visitors see is always in words, and there is a way back from everything.
import type { Browser, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { button, join } from './screens.ts';

const canvasOf = (page: Page) => page.frameLocator('iframe[title="Page canvas"]');
const says = (page: Page, text: string) => page.locator('.edit-status').getByText(text, { exact: true }).waitFor();
const panelOf = (page: Page) => page.locator('dialog.publish-panel');

/** Write over the main heading on the canvas. */
async function rewrite(page: Page, text: string): Promise<void> {
  const heading = canvasOf(page).getByRole('heading', { level: 1 }).first();
  await heading.dblclick();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type(text);
  await page.keyboard.press('Enter');
}

const headline = async ({ base, visitor }: Site) => {
  await visitor.goto(base);
  return visitor.getByRole('heading', { level: 1 }).first().innerText();
};

/** A page goes online, is changed, put back, and brought back to what is live. */
export function wayBack(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = pages.find((page) => !page.slug)!;
    await editor.goto(`${base}/editor/?page=${home.id}`);
    await says(editor, 'Draft');
    await button(editor, 'Publish').click();
    const panel = panelOf(editor);
    const first = (await panel.locator('.panel-effect').innerText()).split('.')[0];
    await button(panel, 'Publish').click();
    await says(editor, 'Live');
    // The bar says so a moment before the panel is gone, which would take the first click.
    await panel.waitFor({ state: 'detached' });
    const before = await headline(site);

    // Nothing new to look at, so a change goes online with one press.
    await rewrite(editor, 'Look after things');
    await says(editor, 'Live. Changes not published');
    await button(editor, 'Publish').click();
    await button(editor, 'Put the old version back online').waitFor();
    const asked = await panel.count();
    const published = await headline(site);
    await button(editor, 'Put the old version back online').click();
    await editor.getByText('The old version is online again.').waitFor();
    await says(editor, 'Live. Changes not published');
    const back = await headline(site);

    // The history shows the page itself, and what was new in it.
    await button(editor, 'Menu').click();
    await button(editor, 'History').click();
    const history = editor.getByRole('dialog', { name: 'History' });
    await history.getByRole('option').first().waitFor();
    const versions = await history.getByRole('option').count();
    await history.getByRole('option').nth(1).click();
    const old = history.frameLocator('iframe').first().getByRole('heading', { level: 1 }).first();
    await old.locator('ins').first().waitFor();
    const marked = [(await old.locator('ins').allInnerTexts()).join(' '), (await old.locator('del').allInnerTexts()).join(' ')];
    await editor.keyboard.press('Escape');

    // Two presses from the bar lead back to what visitors see.
    await button(editor, 'Menu').click();
    await button(editor.locator('.action-list'), 'Back to what is live').click();
    await says(editor, 'Live');
    const draft = await canvasOf(editor).getByRole('heading', { level: 1 }).first().innerText();
    return { first, asked, published, back: back === before, versions, marked, draft: draft === before };
  });
}

/** A date that is still to come plans a post, in the time of the site, and the lists say so. */
export function planAhead(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    // The site is from before it had a time zone of its own.
    await editor.goto(`${base}/editor/?tab=${encodeURIComponent('Site settings')}`);
    await editor.getByLabel('Time zone').selectOption('Asia/Tokyo');
    await button(editor, 'Save changes').click();
    await editor.getByText('Settings saved.').waitFor();

    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title: 'Spring opening' } });
    await editor.goto(`${base}/editor/?item=${id}`);
    await button(editor, 'Change the publication date').click();
    await editor.locator('[data-field="$seo.published_at"] input').fill('2099-05-07T09:00');
    await button(editor, 'Schedule').click();
    const panel = panelOf(editor);
    await panel.getByText('It goes online as it is now.').waitFor();
    const zone = await panel.getByText('Tokyo time').count();
    // Only the content moves: the name of the panel and its buttons stay where they are, without a strip below them.
    const whole = await panel.evaluate((box) => box.scrollHeight <= box.clientHeight);
    await button(panel, 'Schedule').click();
    await editor.locator('.live-card').getByText('It goes online').waitFor();
    const { publish_at } = await call<{ publish_at: string }>(editor, 'GET', `/api/editor/items/${id}/schedule`);

    await editor.goto(`${base}/editor/?collection=${posts}`);
    await editor.getByRole('button', { name: /^Scheduled/ }).click();
    const row = editor.getByRole('grid', { name: /^Posts, 1 row/ });
    await row.getByRole('link', { name: 'Spring opening' }).waitFor();
    const listed = /Scheduled: May 7, 2099, 9:00/.test(await row.innerText());
    return { zone: zone > 0, whole, at: Date.parse(publish_at), listed };
  });
}

/** With a plan the bar has most to say. Tells at which widths a part of it stands over another, or leaves it. */
export function planBar(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
    const { id } = pages.find(({ slug }) => slug === 'about')!;
    const path = `/api/editor/pages/${id}`;
    const seen = async () => (await call<{ seen: string }>(editor, 'GET', `${path}/checks`)).seen;
    await call(editor, 'POST', `${path}/publish`, { seen: await seen() });
    const { revision } = await call<{ revision: number }>(editor, 'GET', `${path}/approval`);
    await call(editor, 'POST', `${path}/schedule`, { publish_at: '2099-12-27T17:39:00.000Z', revision, seen: await seen() });
    await editor.goto(`${base}/editor/?page=${id}`);
    await editor.locator('.edit-status .scheduled').waitFor({ state: 'attached' });
    const wrong: string[] = [];
    for (const width of [390, 761, 768, 900, 1120, 1121, 1280, 1440]) {
      await editor.setViewportSize({ width, height: 900 });
      await editor.waitForTimeout(200);
      const found = await editor.locator('.topbar').evaluate((bar) => {
        const box = (el: Element) => {
          const range = document.createRange();
          range.selectNodeContents(el);
          return range.getBoundingClientRect();
        };
        const at = ['.page-name', '.edit-status', '.save-state', '.history'].flatMap((name) => {
          const el = [...bar.querySelectorAll(name)].find((each) => box(each).width > 0);
          return el ? [{ name, ...box(el).toJSON() } as DOMRect & { name: string }] : [];
        });
        const { bottom } = bar.getBoundingClientRect();
        const over = (a: DOMRect, b: DOMRect) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
        return at.flatMap((a, i) => [
          ...at.slice(i + 1).filter((b) => over(a, b)).map((b) => `${a.name} ${b.name}`),
          ...(a.name !== '.history' && a.bottom > bottom ? [`${a.name} below`] : []),
        ]);
      });
      wrong.push(...found.map((what) => `${width} ${what}`));
    }
    return wrong;
  });
}

/** An editor without the design writes, publishes and changes the menu. An owner gives the rest. */
export function withoutDesign(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor: owner, pages } = site;
    await owner.setViewportSize({ width: 1440, height: 900 });
    const ed = await join(browser, site, 'editor', 'Edda Editor');
    try {
      await button(ed, 'I’ve saved my key').click();
      const entries = async (page: Page) => {
        const nav = page.locator('.site-nav');
        await nav.waitFor();
        return Promise.all(['Pages', 'Menu', 'Design', 'Settings'].map((name) => nav.getByRole('link', { name, exact: true }).count()));
      };
      await owner.goto(`${base}/editor/`);
      const screens = [await entries(owner), await entries(ed)];

      await ed.goto(`${base}/editor/?tab=Navigation`);
      const label = ed.getByLabel('Link label').first();
      await label.fill('Stories');
      await button(ed, 'Publish changes').click();
      await ed.getByText('Ready. Visitors see it once your site is online.').waitFor();
      await ed.goto(`${base}/editor/?tab=Themes`);
      await ed.getByText('This is part of the design').waitFor();
      await ed.goto(`${base}/editor/?page=${pages.find((page) => !page.slug)!.id}`);
      await says(ed, 'Draft');
      const build = await button(ed, 'Build').count();

      // The menu is no part of the look, so there is only the one the site began with.
      await owner.goto(`${base}/editor/?tab=Navigation`);
      await owner.getByLabel('Link label').first().waitFor();
      const kept = (await owner.getByLabel('Link label').first().inputValue()) === 'Stories';
      await button(owner, 'History').click();
      const looks = owner.getByRole('dialog', { name: 'History of the look' });
      await looks.getByRole('option').first().waitFor();
      const versions = await looks.getByRole('option').count();

      // Where changes need an approval, a reviewer is enough for the menu.
      const { sites } = await call<{ sites: { id: string }[] }>(owner, 'GET', '/api/editor/sites');
      const policy = (requireApproval: boolean) => call(owner, 'PUT', `/api/editor/sites/${sites[0].id}/policy`, { requireApproval });
      await policy(true);
      await ed.goto(`${base}/editor/?tab=Navigation`);
      await label.fill('Letters');
      await button(ed, 'Publish changes').click();
      const question = ed.getByRole('dialog', { name: 'Approval required' });
      await button(question, 'Send for review').click();
      await button(ed.getByRole('dialog', { name: 'Sent for review' }), 'Done').click();
      const rita = await join(browser, site, 'reviewer', 'Rita Reviewer');
      try {
        await button(rita, 'I’ve saved my key').click();
        await rita.locator('main').getByText('Change the menu').first().click();
        const request = rita.getByRole('dialog', { name: 'Change the menu' });
        await button(request, 'Approve and apply').click();
        await request.getByText('Approved', { exact: true }).waitFor();
      } finally {
        await rita.context().close();
      }
      await policy(false);
      await owner.goto(`${base}/editor/?tab=Navigation`);
      await owner.getByLabel('Link label').first().waitFor();
      const approved = await owner.getByLabel('Link label').first().inputValue();

      await owner.goto(`${base}/editor/?tab=Team`);
      await owner.locator('.member').getByLabel('May change the design').click();
      await owner.getByText('may change the design from now on').waitFor();
      await ed.goto(`${base}/editor/?page=${pages.find((page) => !page.slug)!.id}`);
      await button(ed, 'Build').waitFor();
      return { screens, build, kept, versions, approved };
    } finally {
      await ed.context().close();
    }
  });
}
