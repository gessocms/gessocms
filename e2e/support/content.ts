// The content workspace as people use it: a first post, writing that never gets lost, and a long list.
import type { Browser, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { checkScreen } from './screen-check.ts';
import { join } from './screens.ts';

type Item = { id: string; revision: number; slug: string; state: string; title: string; data: Record<string, unknown> };
type Collection = { id: string; name: string; slug: string; fields: { id: string; key: string; type: string }[] };

const button = (page: Page, name: string | RegExp) => page.getByRole('button', { name, exact: true });
const notice = (page: Page, text: string) => page.locator('.notice').getByText(text).waitFor();
const saved = (page: Page) => page.locator('.save-state').getByText('Saved', { exact: true }).waitFor();
const read = (page: Page, id: string) => call<Item>(page, 'GET', `/api/editor/items/${id}`);
const titleOf = (page: Page) => page.locator('.item-title textarea');

async function collectionsOf(page: Page): Promise<Collection[]> {
  const { sites } = await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites');
  return (await call<{ collections: Collection[] }>(page, 'GET', `/api/editor/sites/${sites[0].id}/collections`)).collections;
}

/** Posts with authors and tags, made from the template. */
async function makePosts({ editor }: Site): Promise<Collection> {
  const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
  return call<Collection>(editor, 'POST', `/api/editor/sites/${sites[0].id}/collections`, { name: 'Posts', kit: 'posts', related: true });
}

async function open(page: Page, base: string, id: string): Promise<void> {
  await page.goto(`${base}/editor/?item=${id}`);
  await titleOf(page).waitFor();
}

/** From an empty site to a published post, with the keyboard alone once the collection is there. */
export function firstPost(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }) => {
    await editor.goto(`${base}/editor/`);
    await button(editor, 'Collections').click();
    await button(editor, 'New collection').click();
    await editor.getByRole('button', { name: /^Posts/ }).click();
    await editor.getByText('Also add Authors and Tags').waitFor();
    await button(editor, 'Create collection').click();
    await editor.getByRole('heading', { name: 'No posts yet' }).waitFor();
    const made = (await collectionsOf(editor)).map((c) => c.slug);

    // Somebody who types faster than the writing editor loads loses nothing either.
    await editor.route('**/richtext.js*', async (route) => {
      await new Promise((done) => setTimeout(done, 700));
      await route.continue().catch(() => {});
    });
    await editor.keyboard.press('ControlOrMeta+k');
    await editor.getByRole('dialog', { name: 'Search and commands' }).waitFor();
    await editor.keyboard.type('new post');
    await editor.getByRole('option', { name: 'New post' }).waitFor();
    await editor.keyboard.press('Enter');
    await titleOf(editor).waitFor();
    await editor.keyboard.type('Crème brûlée at home');
    await editor.keyboard.press('Enter');
    await editor.keyboard.type('## You need\n- cream\neggs\n\nStir **slowly**.');
    await saved(editor);
    await editor.waitForURL('**/editor/?item=*');
    const id = new URL(editor.url()).searchParams.get('item')!;
    const written = await read(editor, id);

    // An author that does not exist yet is made without leaving the post.
    const author = editor.getByRole('combobox', { name: 'Author' });
    await author.fill('Ada Smith');
    await editor.getByRole('option', { name: /Ada Smith/ }).click();
    await editor.locator('.item-side').getByText('Ada Smith').first().waitFor();
    await saved(editor);

    await button(editor, 'Publish').click();
    await notice(editor, 'is published. Visitors do not see “Ada Smith” until you publish it too.');
    const live = await read(editor, id);
    await editor.reload();
    await titleOf(editor).waitFor();
    return {
      made,
      slug: written.slug,
      body: written.data.body,
      state: [written.state, live.state],
      author: typeof live.data.author,
      again: await titleOf(editor).inputValue(),
    };
  });
}

/** The page of a post, designed from the menu of the list and published. */
export function designFromList(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor } = site;
    const posts = await makePosts(site);
    await call<Item>(editor, 'POST', `/api/editor/collections/${posts.id}/items`, { status: 'published', data: { title: 'Tides' } });
    await editor.goto(`${base}/editor/?collection=${posts.id}`);
    await editor.getByLabel('More for Posts').click();
    await button(editor, 'Design the post page').click();
    await editor.getByRole('toolbar', { name: 'Preview of the post page' }).waitFor();
    await editor.frameLocator('iframe[title="Page canvas"]').getByRole('heading', { level: 1 }).click();
    await editor.getByLabel('Font size').first().fill('61');
    await editor.keyboard.press('Enter');
    await button(editor, 'Publish').click();
    const review = editor.getByRole('dialog', { name: 'Pre-publish checklist' });
    await review.getByText('Main heading').waitFor();
    const asked = await review.locator('li:has(.attention) strong').allInnerTexts();
    await review.getByRole('button', { name: /^Publish/ }).click();
    const said = (await editor.locator('.live-card', { hasText: 'is published' }).innerText()).split('\n').filter((line) => line.trim().length > 1);
    await visitor.goto(`${base}/blog/tides/`);
    const size = await visitor.getByRole('heading', { level: 1 }).evaluate((el) => getComputedStyle(el).fontSize);
    return { asked, said, size };
  });
}

/** Text survives no network, a closed tab and another person who writes the same. */
export function keepWriting(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor } = site;
    const posts = await makePosts(site);
    const { id } = await call<Item>(editor, 'POST', `/api/editor/collections/${posts.id}/items`, { data: { title: 'Tides' } });
    const edda = await join(browser, site, 'editor', 'Edda Editor');
    try {
      await edda.locator('.dashboard, .recovery-key').first().waitFor();
      await open(editor, base, id);
      await editor.route('**/api/editor/items/**', (route) => (route.request().method() === 'PATCH' ? route.abort() : route.continue()));
      await titleOf(editor).fill('Typed offline');
      await editor.locator('.save-state').getByText('Offline, will retry').waitFor();
      await editor.close();
      const later = await editor.context().newPage();
      await open(later, base, id);
      await saved(later);
      const offline = (await read(later, id)).title;

      // Different fields are combined without a question.
      await open(edda, base, id);
      await edda.getByLabel('Excerpt').fill('By Edda');
      await saved(edda);
      await titleOf(later).fill('Tides of March');
      await saved(later);
      const both = await read(later, id);

      // The same field is a question, and nothing is overwritten before the answer.
      await later.route('**/api/editor/items/**', (route) => (route.request().method() === 'PATCH' ? route.abort() : route.continue()));
      await titleOf(later).fill('Mine');
      await later.locator('.save-state').getByText('Offline, will retry').waitFor();
      await titleOf(edda).fill('Hers');
      await saved(edda);
      await later.unroute('**/api/editor/items/**');
      await button(later, 'Keep mine').waitFor();
      const before = (await read(later, id)).title;
      await button(later, 'Keep mine').click();
      await saved(later);
      return { offline, both: [both.title, both.data.excerpt], before, after: (await read(later, id)).title };
    } finally {
      await edda.context().close();
    }
  });
}

/** A planned post goes live as it is then. An edit by somebody who may not publish stops the plan, with one press to go on. */
export function keepPlan(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor } = site;
    const posts = await makePosts(site);
    const { id } = await call<Item>(editor, 'POST', `/api/editor/collections/${posts.id}/items`, { data: { title: 'Tides' } });
    const plan = () => call<{ publish_at: string; status: string }>(editor, 'GET', `/api/editor/items/${id}/schedule`);
    const { revision } = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${id}/approval`);
    const publish_at = new Date(Math.ceil(Date.now() / 60_000) * 60_000 + 86_400_000).toISOString();
    await call(editor, 'POST', `/api/editor/items/${id}/schedule`, { revision, publish_at });
    const cora = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await open(editor, base, id);
      await editor.locator('.item-note').getByText('with what you change until then').waitFor();
      await titleOf(editor).fill('Tides of March');
      await saved(editor);
      const mine = (await plan()).status;

      await cora.locator('.dashboard, .recovery-key').first().waitFor();
      await open(cora, base, id);
      await titleOf(cora).fill('Tides of April');
      await saved(cora);
      const hers = (await plan()).status;

      await editor.reload();
      await editor.locator('.item-note').getByText('It was edited, so it will not go live').waitFor();
      await button(editor, 'Keep the time').focus();
      await editor.keyboard.press('Enter');
      await editor.locator('.item-note').getByText('with what you change until then').waitFor();
      await editor.locator('.item-note button:focus').waitFor();
      const kept = await plan();
      return { mine, hers, kept: kept.status, same: Date.parse(kept.publish_at) === Date.parse(publish_at) };
    } finally {
      await cora.context().close();
    }
  });
}

/** Three hundred items: found, narrowed, kept as a view, opened with the keyboard and changed together. */
export function longList(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor } = site;
    const posts = await makePosts(site);
    for (let n = 1; n <= 300; n++) {
      const data = { title: `Note ${String(n).padStart(3, '0')}`, excerpt: n % 3 ? 'Plain' : 'Third', featured: n % 50 === 0 };
      await call(editor, 'POST', `/api/editor/collections/${posts.id}/items`, { data });
    }
    await editor.goto(`${base}/editor/?collection=${posts.id}`);
    const grid = editor.getByRole('grid', { name: 'Posts, 300 rows' });
    await grid.getByRole('row').nth(5).waitFor();
    const drawn = await grid.getByRole('row').count();
    await grid.focus();
    await editor.keyboard.press('End');
    await grid.getByRole('link', { name: 'Note 001' }).waitFor();
    // Rows that were never on screen are part of a range.
    await editor.keyboard.press('Shift+Home');
    await editor.locator('.bulk-bar').getByText('300 posts chosen').waitFor();
    await editor.keyboard.press('Escape');

    await editor.keyboard.press('/');
    await editor.keyboard.type('third');
    await editor.getByRole('grid', { name: 'Posts, 100 rows' }).waitFor();
    await button(editor, 'Views').click();
    await button(editor, 'Save this as a view').click();
    await editor.getByLabel('Name', { exact: true }).fill('Every third');
    await button(editor, 'Save view').click();
    await notice(editor, 'is saved.');
    await editor.reload();
    const third = editor.getByRole('grid', { name: 'Posts, 100 rows' });
    await third.waitFor();

    // Open the second row and come back to it.
    await third.focus();
    await editor.keyboard.press('ArrowDown');
    await editor.keyboard.press('Enter');
    await titleOf(editor).waitFor();
    const opened = await titleOf(editor).inputValue();
    const place = await editor.locator('.item-place').innerText();
    await editor.goBack();
    await third.waitFor();

    await editor.getByLabel('Choose all').check();
    await editor.locator('.bulk-bar').getByRole('button', { name: 'Publish', exact: true }).click();
    await editor.getByRole('dialog', { name: /^Publish/ }).locator('.g-button--primary').click();
    await button(editor, 'Back to the list').click();
    await editor.getByRole('group', { name: 'Status' }).getByRole('button', { name: 'Published 100' }).waitFor();
    return { drawn: drawn < 60, opened, place: place.replace(/\s+/g, ' ').trim(), kept: new URL(editor.url()).searchParams.get('q') };
  });
}

/** Add a field, move it with the keyboard, and convert it knowing what is lost. */
export function shapeFields(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor } = site;
    const posts = await makePosts(site);
    await editor.goto(`${base}/editor/?collection=${posts.id}&show=fields`);
    await button(editor, 'Add a field').click();
    await editor.getByRole('dialog').getByRole('button', { name: /^Short text/ }).click();
    await editor.getByRole('dialog').getByLabel('Name', { exact: true }).fill('Length');
    await button(editor, 'Add field').click();
    await notice(editor, 'Length was added.');
    await editor.getByRole('button', { name: /^Move Length/ }).focus();
    await editor.keyboard.press('ArrowUp');
    await editor.getByRole('button', { name: /^Move Length, 7 of 8/ }).waitFor();
    for (const [title, length] of [['One', '12'], ['Two', 'about an hour']]) {
      await call(editor, 'POST', `/api/editor/collections/${posts.id}/items`, { data: { title, length } });
    }
    await editor.locator('.field-open', { hasText: 'Length' }).click();
    await editor.getByRole('dialog').getByLabel(/^Kind/).selectOption('number');
    await button(editor, 'Save field').click();
    const lose = button(editor, 'Convert and lose them');
    await lose.waitFor();
    const warning = await editor.getByRole('dialog').innerText();
    await lose.click();
    await notice(editor, 'Length was saved.');
    const [now] = (await collectionsOf(editor)).filter((c) => c.id === posts.id);
    const { items } = await call<{ items: Item[] }>(editor, 'GET', `/api/editor/collections/${posts.id}/items`);
    return {
      warned: warning.includes('about an hour') || /1 (item|value)/.test(warning),
      order: now.fields.map((f) => f.key).indexOf('length'),
      type: now.fields.find((f) => f.key === 'length')!.type,
      values: items.map((item) => item.data.length ?? null).sort(),
    };
  });
}

/** Every content screen at three widths, for people who may do everything and for those who may only read. */
export function checkContent(browser: Browser, bin: string): Promise<string[]> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor } = site;
    const posts = await makePosts(site);
    const { id } = await call<Item>(editor, 'POST', `/api/editor/collections/${posts.id}/items`, {
      data: { title: 'A title that is long enough to need more than one line on a telephone', body: '<p>Text</p>' },
    });
    const viewer = await join(browser, site, 'viewer', 'Vera Viewer');
    await viewer.locator('.dashboard, .recovery-key').first().waitFor();
    const found: string[] = [];
    try {
      for (const [who, page] of [['owner', editor], ['viewer', viewer]] as const) {
        page.on('pageerror', (error) => found.push(`${who}: ${error.message}`));
        for (const width of [390, 768, 1440]) {
          await page.setViewportSize({ width, height: 900 });
          for (const at of ['tab=Collections', `collection=${posts.id}`, `collection=${posts.id}&show=fields`, `collection=${posts.id}&show=settings`, `item=${id}`]) {
            await page.goto(`${base}/editor/?${at}`);
            await page.locator('h1, .item-title').first().waitFor();
            await page.waitForLoadState('networkidle');
            // The title of an item is its first heading, and can be edited.
            for (const problem of await page.evaluate(checkScreen, { headings: !at.startsWith('item') })) {
              found.push(`${who}, ${at.replace(/=[0-9A-Z]{26}/, '')}, ${width} px: ${problem}`);
            }
          }
        }
      }
    } finally {
      await viewer.context().close();
    }
    return found;
  });
}
