// Working on pages: what is added, moved to the trash, decided and deleted, and what the editor says about it.
import type { Browser, Frame, Locator, Page } from 'playwright-core';
import { call, publishAndVisit, upload, withSite, type Site } from './parity.ts';
import { addHere, button, focused, join, questions, refusal, type Editor } from './screens.ts';

type Saved = { id: string; root: { id: string; children: { id: string }[] } };

const siteId = async (editor: Page) =>
  (await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id;

const openPage = async (page: Page, base: string, id: string, more = '') => {
  await page.goto(`${base}/editor/?page=${id}${more}`);
  await page.frameLocator('iframe[title="Page canvas"]').locator('#page [data-node-id]').first().waitFor({ state: 'attached' });
};

/** Whether all of an element shows, also inside what scrolls around it. */
const inView = (element: Locator) =>
  element.evaluate(async (el) => {
    const part = await new Promise<number>((done) => {
      const seen = new IntersectionObserver(([entry]) => {
        seen.disconnect();
        done(entry.intersectionRatio);
      });
      seen.observe(el);
    });
    return part > 0.95;
  });

const addBlock = async (editor: Page, kind: string) => {
  await (await addHere(editor)).locator('.quick-row').filter({ has: editor.getByText(kind, { exact: true }) }).click();
};

/** Add blocks to a long page in Edit mode, and a list with something after it. */
export function addInEditMode(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, pages }) => {
    const steps: Record<string, unknown> = { seen: [] };
    const home = pages.find((page) => !page.slug)!;
    for (const width of [1440, 390]) {
      await editor.setViewportSize({ width, height: 844 });
      await openPage(editor, base, home.id);
      if (width < 900) await button(editor, 'List').click();
      await addBlock(editor, 'Heading');
      // The cursor is in the new heading.
      const field = editor.frameLocator('iframe[title="Page canvas"]').locator('#page [contenteditable]');
      await field.waitFor();
      await editor.waitForTimeout(300);
      (steps.seen as boolean[]).push(await inView(field));
    }
    await editor.setViewportSize({ width: 1440, height: 900 });
    const { id } = await call<Saved>(editor, 'POST', '/api/editor/pages', {
      title: 'News',
      slug: 'news',
      site_id: await siteId(editor),
    });
    await openPage(editor, base, id);
    for (const kind of ['List of posts', 'Heading', 'Text']) await addBlock(editor, kind);
    steps.order = await editor.evaluate(async () => {
      type Block = { kind: string; children: Block[] };
      const gesso = (globalThis as unknown as Editor).__gesso;
      await gesso.flushPersist();
      const find = (block: Block): Block => (block.children.some((c) => c.kind === 'collection-list') ? block : find(block.children[0]));
      return find(gesso.store.getState().page!.root as unknown as Block).children.map((block) => block.kind);
    });
    await openPage(editor, base, id, '&review=1');
    steps.warned = await editor.getByRole('dialog').locator('li').filter({ hasText: 'list does not say' }).innerText();
    return steps;
  });
}

/** Add an image that takes a moment to load, and look where the canvas ends up. */
export function addSlowImage(browser: Browser, bin: string): Promise<{ seen: boolean }> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await upload(editor);
    await openPage(editor, base, pages.find((page) => !page.slug)!.id);
    const canvas = editor.frames().find((frame: Frame) => frame.url().includes('canvas.html'))!;
    await editor.context().route('**/media/**', async (route) => {
      await new Promise((done) => setTimeout(done, 500));
      await route.continue();
    });
    await addBlock(editor, 'Picture');
    await button(editor.getByRole('dialog', { name: 'Choose a picture' }), 'photo.png').click();
    const drawn = canvas.locator('#page img[src^="/media/"]').last();
    await drawn.waitFor({ state: 'attached' });
    await drawn.evaluate((el: HTMLImageElement) => el.complete || new Promise((done) => (el.onload = done)));
    await editor.waitForTimeout(300);
    return { seen: await inView(drawn) };
  });
}

/** Move pages to the trash from the page library, and get them out of it. */
export function trashPages(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    for (const page of pages.filter((page) => ['', 'work'].includes(page.slug))) await publishAndVisit(site, page);
    const steps: Record<string, unknown> = {};
    const status = async () => (await visitor.goto(`${base}/work/`))?.status();
    const dialog = editor.getByRole('dialog');
    const notice = editor.getByRole('status');
    const discard = async (page: string) => {
      await editor.getByLabel(`More actions for ${page}`).click();
      await button(editor, 'Move to trash').click();
    };
    await editor.goto(`${base}/editor/?tab=Pages`);
    await discard('Work');
    steps.question = (await dialog.innerText()).replace(/\s+/g, ' ');
    await button(dialog, 'Keep it').click();
    steps.kept = await status();
    await discard('Work');
    await button(dialog, 'Move to trash').click();
    await notice.getByText('“Work” is in the trash.').waitFor();
    steps.gone = await status();
    // Nobody can see a draft, so there is nothing to ask.
    await discard('Studio');
    await notice.getByText('“Studio” is in the trash.').waitFor();

    await button(editor, 'Trash').click();
    const row = (page: string) => editor.getByRole('list', { name: 'Pages in the trash' }).getByRole('listitem').filter({ hasText: page });
    await button(row('Work'), 'Restore').click();
    steps.restored = (await notice.getByText('is back as a draft').innerText()).replace(/\s+/g, ' ');
    steps.stillGone = await status();
    await button(row('Studio'), 'Delete forever').click();
    await button(dialog, 'Keep it in the trash').click();
    await button(row('Studio'), 'Delete forever').click();
    await button(dialog, 'Delete forever').click();
    await editor.getByText('The trash is empty.').waitFor();
    await editor.locator('main').getByRole('button', { name: 'Pages', exact: true }).click();
    await editor.getByLabel('More actions for Work').waitFor();
    steps.left = await editor.getByLabel('More actions for Studio').count();
    return steps;
  });
}

/** Approve a draft, and look at what the reviewer sees then. */
export function approveDraft(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, pages } = site;
    const path = `/api/editor/pages/${pages.find((page) => page.slug === 'studio')!.id}/approval`;
    const { revision } = await call<{ revision: string }>(editor, 'GET', path);
    await call(editor, 'POST', path, { action: 'submit', revision, note: '' });
    const reviewer = await join(browser, site, 'reviewer', 'Rita Reviewer', 390);
    await button(reviewer, 'I’ve saved my key').click();
    await openPage(reviewer, base, pages.find((page) => page.slug === 'studio')!.id, '&review=1');
    // The review stands below the text since it no longer opens a dialog over it.
    const bar = reviewer.getByRole('region', { name: 'Review' });
    await button(bar, 'Approve').click();
    const said = bar.getByText('You approved it.');
    await said.waitFor();
    const left = await bar.getByRole('button').evaluateAll((all) => all.map((el) => el.getAttribute('aria-label') ?? el.textContent));
    const steps = { focused: await focused(said), seen: await inView(said), left, dialogs: await reviewer.getByRole('dialog').count() };
    await reviewer.context().close();
    // Whoever may publish finds it on Home, and Publish leads into the panel.
    await editor.goto(`${base}/editor/?tab=Overview`);
    await editor.getByRole('main').getByRole('link', { name: 'Publish: Studio' }).click();
    await editor.locator('.publish-panel .panel-foot .g-button--primary').waitFor();
    return { ...steps, bars: await editor.getByRole('region', { name: 'Review' }).count() };
  });
}

/** Delete a version, mistype a password, and save after somebody else signed in. */
export function answerRefusals(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const steps: Record<string, unknown> = {};
    const home = pages.find((page) => !page.slug)!;
    await openPage(editor, base, home.id);
    await button(editor, 'Menu').click();
    await button(editor, 'History').click();
    const versions = editor.getByRole('dialog', { name: 'History' });
    await versions.getByLabel('Keep the draft as it is now').fill('Before launch');
    await button(versions, 'Keep this version').click();
    const remove = button(versions, 'Delete this version');
    await remove.click();
    await button(versions, 'Keep it').click();
    await remove.waitFor();
    steps.kept = await remove.count();
    await remove.click();
    await button(versions, 'Delete').click();
    await versions.getByText('Before launch').waitFor({ state: 'detached' });
    await versions.getByRole('button', { name: /close/i }).first().click();

    // Somebody else signs in in another tab of this browser.
    const other = await editor.context().newPage();
    await other.goto(`${base}/healthz`);
    const signIn = (email: string, password: string) => call(other, 'POST', '/api/auth/password/login', { email, password });
    const { token } = await call<{ token: string }>(editor, 'POST', '/api/auth/invites', { role: 'editor' });
    await button(editor, 'Menu').click();
    await button(editor, 'Google and sharing').click();
    const seo = editor.getByRole('dialog');
    const description = seo.locator('textarea').first();
    await description.fill('Written by the owner');
    const themes = await editor.context().newPage();
    await themes.goto(`${base}/editor/?tab=Themes`);
    const ink = themes.getByRole('textbox', { name: 'Text, hex value' });
    await ink.fill('#123456');
    const guest = { token, name: 'Edu Editor', email: 'edu@gesso.test', password: 'e2e-other-password' };
    await call(other, 'POST', '/api/auth/invite/accept', guest);
    const save = async () => {
      const [reply] = await Promise.all([
        editor.waitForResponse((r) => r.url().endsWith('/seo') && r.request().method() === 'PUT'),
        button(seo, 'Save').click(),
      ]);
      return reply.status();
    };
    const refused = await save();
    await seo.getByText('Another account is signed in').waitFor();
    const typed = await description.inputValue();
    const discard = await seo.getByRole('button', { name: /^Discard/ }).count();
    await button(themes, 'Publish changes').click();
    await themes.getByText('Another account is signed in').waitFor();
    const theme = await ink.inputValue();
    await signIn('owner@gesso.test', 'e2e-owner-password');
    steps.other = { refused, typed, discard, theme, again: await save() };
    await themes.close();
    await other.close();

    questions(editor).answers.push(true);
    await editor.goto(`${base}/editor/?tab=Account`);
    await editor.getByRole('button', { name: /^Passkeys/ }).click();
    await button(editor, 'Add passkey').click();
    await editor.getByLabel('Passkey name').fill('Laptop');
    await editor.getByLabel('Current password').fill('not my password');
    await button(editor, 'Add passkey').click();
    steps.password = await refusal(editor.getByLabel('Current password'));
    return steps;
  });
}

/** Link to nowhere, reuse a section, and follow a theme with a color that is lost on it. */
export function setUpLook(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }: Site) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const steps: Record<string, unknown> = {};
    const { answers } = questions(editor);
    await editor.goto(`${base}/editor/?tab=Navigation`);
    await button(editor, 'Add an entry').click();
    const picker = editor.getByRole('dialog', { name: 'Link to a page, an item or a file' });
    await picker.getByRole('button', { name: /home page/ }).waitFor();
    await editor.keyboard.type('home');
    await editor.keyboard.press('ArrowDown');
    await editor.keyboard.press('Enter');
    await picker.waitFor({ state: 'detached' });
    const row = editor.locator('.menu-links > li').last();
    steps.chosen = await row.getByRole('textbox').evaluateAll((inputs) => inputs.map((input) => (input as HTMLInputElement).value));
    await button(editor, 'Add an entry').click();
    await button(editor, 'Type an address').click();
    const link = editor.locator('.menu-links > li').last();
    const [label, address] = [link.getByRole('textbox').first(), link.getByRole('textbox').last()];
    // The cursor goes into the new entry a moment after it is drawn, which would end the typing below.
    await editor.waitForFunction(() => document.activeElement?.closest('.menu-links > li:last-child'));
    await label.fill('Nowhere');
    await address.fill('/nope');
    steps.typing = await link.getByText('No page has the address').count();
    await label.focus();
    steps.nowhere = await link.getByText('No page has the address').innerText();
    await address.fill('/#contact');
    await label.focus();
    steps.home = await link.getByText('No page has the address').waitFor({ state: 'detached', timeout: 5000 }).then(() => 0, () => 1);

    answers.push(true);
    await editor.goto(`${base}/editor/?tab=Components`);
    await button(editor, 'New shared part').click();
    await editor.getByRole('combobox', { name: 'Page', exact: true }).selectOption({ label: 'Home' });
    const section = editor.getByRole('combobox', { name: 'Section', exact: true });
    await section.locator('option').nth(1).waitFor({ state: 'attached' });
    steps.sections = (await section.locator('option').allInnerTexts()).slice(1);
    await section.selectOption({ index: 1 });
    const preview = editor.frameLocator('.part-preview iframe');
    await preview.getByRole('heading').first().waitFor();
    steps.around = await preview.locator('.site-header, .site-footer').count();
    await editor.getByLabel('Name', { exact: true }).fill('Opening');
    await button(editor, 'Create and edit').click();
    await editor.waitForURL(/\?page=/);

    const site = await siteId(editor);
    const page = await call<Saved>(editor, 'POST', '/api/editor/pages', { title: 'Old', slug: 'old', site_id: site });
    const style = { 'background-color': '#fffdf5', color: '#2b2116', 'font-family': 'Georgia' };
    const text = (id: string, text: string, style = {}) => ({ id, kind: 'text', props: { text }, style, children: [] });
    const node = {
      id: '01HSTVD10AAAAAAAAAAAAAAAB1',
      kind: 'section',
      props: {},
      style,
      children: [
        text('01HSTVD10AAAAAAAAAAAAAAAB2', 'In green', { color: '#0a5c36' }),
        text('01HSTVD10AAAAAAAAAAAAAAAB3', 'In the color of the page'),
      ],
    };
    const patch = [
      ...page.root.children.map(({ id }) => ({ op: 'remove', id })),
      { op: 'insert', parent: page.root.id, index: 0, node },
    ];
    await call(editor, 'POST', `/api/editor/sites/${site}/pages/${page.id}/changes`, { patch, keep: true });
    const look = `/api/editor/sites/${site}/appearance`;
    const theme = { font: 'system', ink: '#f2f2f0', paper: '#1b2430', spacing: 0 };
    await call(editor, 'PUT', look, { ...(await call<object>(editor, 'GET', look)), theme });
    await editor.goto(`${base}/editor/?tab=Themes`);
    await editor.getByRole('button', { name: /^Use these colors and fonts on/ }).click();
    steps.lost = await editor.getByText(/^On Old, /).innerText();
    await openPage(editor, base, page.id, '&review=1');
    steps.checklist = await editor.getByRole('dialog').locator('li').filter({ hasText: 'hard to read' }).locator('span').innerText();
    return steps;
  });
}
