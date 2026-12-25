// Pages that others start from: saved on the same site, and as a file that goes to another one.
import { readFile } from 'node:fs/promises';
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

export type Shot = (page: Page, name: string) => Promise<unknown>;
type Listed = { pages: { id: string; title: string; slug: string }[] };

const siteOf = async (editor: Page) => (await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id;
const listed = async (editor: Page) => (await call<Listed>(editor, 'GET', `/api/editor/sites/${await siteOf(editor)}/pages`)).pages;
const kinds = async (editor: Page, id: string) => {
  type Block = { kind: string; style?: unknown; children: Block[] };
  const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${id}`);
  const flat = (block: Block): unknown[] => [[block.kind, block.style], ...block.children.flatMap(flat)];
  return JSON.stringify(flat(root));
};

/** Save a page from its menu, begin another one with it, and take the template away. */
export function startFromOwn(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const first = pages.find((page) => page.slug)!;
    await editor.goto(`${base}/editor/?tab=Pages`);
    const card = editor.locator('.page-card', { has: editor.locator(`a[href*="${first.id}"]`) });
    await card.getByRole('button', { name: /^More actions/ }).click();
    await button(card, 'Save as template').click();
    const save = editor.getByRole('dialog', { name: 'Save as template' });
    await save.getByLabel('Name of the template').fill('Our usual page');
    await shot(editor, 'template-save');
    await button(save, 'Save').click();
    await editor.getByText('“Our usual page” is a template now').waitFor();

    await editor.getByRole('button', { name: 'New page' }).first().click();
    const create = editor.getByRole('dialog', { name: 'New page' });
    await create.getByLabel('Page title').fill('Winter');
    await create.getByRole('radio', { name: 'Our usual page' }).check({ force: true });
    await shot(editor, 'template-new-page');
    await button(create, 'Create').click();
    await editor.waitForURL(/page=/);
    const made = new URL(editor.url()).searchParams.get('page')!;
    const same = (await kinds(editor, made)) === (await kinds(editor, first.id));

    await editor.goto(`${base}/editor/?tab=Templates`);
    const mine = editor.locator('.saved-templates');
    await mine.getByText('Our usual page').waitFor();
    await mine.scrollIntoViewIfNeeded();
    await shot(editor, 'template-list');
    await mine.getByRole('button', { name: /^More/ }).click();
    await button(mine, 'Delete').click();
    await button(editor.getByRole('dialog', { name: 'Delete this template?' }), 'Delete').click();
    await mine.locator('li').waitFor({ state: 'detached' });
    const { templates } = await call<{ templates: unknown[] }>(editor, 'GET', `/api/editor/sites/${await siteOf(editor)}/page-templates`);
    return { same, left: templates.length, slug: (await listed(editor)).find(({ id }) => id === made)?.slug };
  });
}

/** One site makes a file. Another one looks at it, and takes it over with its look. */
export async function carryToAnotherSite(browser: Browser, bin: string, shot: Shot = async () => {}) {
  const from = await withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.goto(`${base}/editor/?tab=Templates`);
    await editor.getByRole('button', { name: 'Make a template file' }).click();
    const make = editor.getByRole('dialog', { name: 'Make a template file' });
    await make.getByLabel('Name', { exact: true }).fill('Flower shop');
    await make.getByLabel('Who made it').fill('Rosa');
    await shot(editor, 'template-make');
    await button(make, 'Continue').click();
    await make.getByText('This is in the file').waitFor();
    await shot(editor, 'template-contents');
    const [download] = await Promise.all([editor.waitForEvent('download'), make.getByRole('link', { name: 'Download' }).click()]);
    return { name: download.suggestedFilename(), bytes: await readFile(await download.path()), pages: pages.length, titles: (await listed(editor)).map(({ title }) => title).sort() };
  });
  return withSite(browser, bin, 'blank', async ({ base, editor }) => {
    const before = await listed(editor);
    const asked: string[] = [];
    editor.on('request', (request) => { if (!request.url().startsWith(base) && !request.url().startsWith('data:')) asked.push(request.url()); });
    await editor.goto(`${base}/editor/?tab=Templates`);
    await editor.getByRole('button', { name: 'Use a template file' }).click();
    const use = editor.getByRole('dialog', { name: 'Use a template file' });
    const choose = (name: string, buffer: Buffer) => use.locator('input[type=file]').setInputFiles({ name, mimeType: 'application/zip', buffer });
    await choose('holiday.zip', Buffer.from('not a zip at all'));
    await use.getByText('This is not a template file.').waitFor();
    await choose(from.name, from.bytes);
    await use.getByText('by Rosa').waitFor();
    const shown = use.frameLocator('iframe');
    await shown.locator('h1').first().waitFor();
    // A picture comes from this server, and is there: a file that does not load has no width.
    const pictures = await shown.locator('img').evaluateAll((all, base) => Promise.all((all as HTMLImageElement[]).map(async (img) => {
      img.loading = 'eager';
      await img.decode().catch(() => {});
      return img.src.startsWith(`${base}/`) && img.naturalWidth > 0;
    })), base);
    await shot(editor, 'template-look');
    const unchanged = (await listed(editor)).length === before.length;
    await use.getByLabel('Also use its colors and fonts').check();
    await shown.locator('h1').first().waitFor();
    await shot(editor, 'template-look-own');
    await button(use, 'Add to the site').click();
    await use.getByText('with your drafts now').waitFor();
    await shot(editor, 'template-added');
    await use.getByRole('link', { name: 'See the pages' }).click();
    await editor.locator('.page-card').nth(from.pages - 1).waitFor();
    const after = await listed(editor);
    const added = after.filter(({ id }) => !before.some((old) => old.id === id));
    const online = await Promise.all(added.map(async ({ slug }) => (await fetch(`${base}/${slug}/`)).status));
    const theme = (await call<{ theme?: { font?: string } }>(editor, 'GET', `/api/editor/sites/${await siteOf(editor)}/appearance`)).theme;
    return {
      name: from.name, pictures: [...new Set(pictures)], unchanged, asked,
      added: JSON.stringify(added.map(({ title }) => title).sort()) === JSON.stringify(from.titles),
      kept: before.every((page) => after.some((now) => JSON.stringify(now) === JSON.stringify(page))),
      online: [...new Set(online)], theme: !!theme,
    };
  });
}
