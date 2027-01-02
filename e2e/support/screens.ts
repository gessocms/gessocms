// The dashboard as people use it: each screen, and what happens to what they type there.
import type { Browser, Locator, Page } from 'playwright-core';
import { SETTINGS_SCREENS, SITE_SCREENS } from '../../editor/src/pages/tabs.ts';
import { call, publishAndVisit, upload, withSite, type Site } from './parity.ts';
import { inspect } from './axe.ts';
import { checkScreen } from './screen-check.ts';

type Block = { id: string; props: { text?: string }; children: Block[] };
/** The part of the editor's own interface used here. */
export interface Editor {
  __gesso: {
    store: { getState(): { page: { root: Block } | null } };
    applyTextEdit(id: string, text: string): void;
    flushPersist(): Promise<unknown>;
  };
}

const WIDTHS = [390, 768, 1440];
export const PASSWORD = 'e2e-other-password';

/** The sheet of what can be added, from the list beside the page: in the section that is in use, or in the last one. */
export async function addHere(editor: Page): Promise<Locator> {
  const list = editor.locator('.quick');
  const add = list.locator('.quick-add');
  await list.locator('.quick-row, .quick-add').first().waitFor();
  if (!(await add.count())) {
    const used = list.locator('.quick-part[data-used] > .quick-row');
    await ((await used.count()) ? used : list.locator('.quick-part > .quick-row').filter({ hasNotText: 'Shared part' }).last()).click();
  }
  await add.first().click();
  return editor.locator('.insert-sheet');
}
export const button = (within: Page | Locator, name: string) => within.getByRole('button', { name, exact: true });
const entry = (page: Page, name: string) => page.locator('.site-nav').getByRole('link', { name, exact: true });
const title = (page: Page, name: string) => page.getByRole('heading', { level: 1, name, exact: true }).waitFor();
export const focused = (field: Locator) =>
  // Also in the canvas, whose own window remembers what had the focus.
  field.evaluate((el) => (el.getRootNode() as Document | ShadowRoot).activeElement === el && (window === top || document.hasFocus()));

/** The server says something that a screen cannot draw: the menu goes on to the next one, and a reload brings the first back. */
export function brokenScreen(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'blank', async ({ base, editor }) => {
    const wrong = (url: URL) => url.pathname.endsWith('/home');
    await editor.route(wrong, (route) => route.fulfill({ json: { pages: 1 } }));
    await editor.goto(`${base}/editor/`);
    const again = button(editor.locator('main'), 'Try again');
    await again.waitFor();
    const shown = async () => [await editor.locator('main').count(), await editor.locator('main .g-skeleton').count(), await again.count()];
    const broken = await shown();
    await entry(editor, 'Pages').click();
    await title(editor, 'Pages');
    await editor.locator('main .g-skeleton').first().waitFor({ state: 'detached' });
    const next = await shown();
    await editor.unroute(wrong);
    await entry(editor, 'Home').click();
    await editor.locator('.home-columns').waitFor();
    return { broken, next };
  });
}

/** Answers the browser's questions with the next answer in line and keeps what was asked. */
export function questions(page: Page) {
  const asked: string[] = [];
  const answers: boolean[] = [];
  page.on('dialog', async (dialog) => {
    asked.push(dialog.type());
    await (answers.shift() ? dialog.accept() : dialog.dismiss());
  });
  return {
    answers,
    /** What was asked since the last call. */
    asked: () => asked.splice(0),
  };
}

/** What a field that was refused tells: the message that belongs to it, and whether it has the focus. */
export async function refusal(field: Locator): Promise<{ message: string; focused: boolean }> {
  await field.and(field.page().locator('[aria-invalid="true"]')).waitFor();
  const ids = (await field.getAttribute('aria-describedby'))?.split(' ') ?? [];
  const notes = await Promise.all(ids.map((id) => field.page().locator(`[id="${id}"]`).innerText()));
  return { message: notes.join(' '), focused: await focused(field) };
}

/** Invite someone, join as them in a browser of their own, and return their page. */
export async function join(browser: Browser, { base, editor }: Site, role: string, name: string, width = 1440): Promise<Page> {
  const { token } = await call<{ token: string }>(editor, 'POST', '/api/auth/invites', { role });
  const context = await browser.newContext({ viewport: { width, height: 844 } });
  await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
  const page = await context.newPage();
  await page.goto(`${base}/editor/?invite=${token}`);
  await page.getByLabel('Your name').fill(name);
  await page.getByLabel('Email').fill(`${role}@gesso.test`);
  await page.getByLabel('New password').fill(PASSWORD);
  await page.getByLabel('Confirm password').fill(PASSWORD);
  await button(page, 'Create account').click();
  return page;
}

/** Open every screen of the dashboard and the settings at three widths, and list what is wrong. */
export function checkScreens(browser: Browser, bin: string): Promise<{ opened: number; problems: string[] }> {
  return withSite(browser, bin, 'every block', async (site) => {
    const { base, editor, pages } = site;
    await publishAndVisit(site, pages.find((page) => !page.slug)!);
    // With a row that has a menu of its own.
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const id = (from: string) => '01J' + from.repeat(23);
    await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/parts`, {
      name: 'Book now', node: { id: id('A'), kind: 'section', props: {}, children: [{ id: id('B'), kind: 'text', props: { text: 'Book a visit' }, children: [] }] },
    });
    const found = new Map<string, number[]>();
    let errors: string[] = [];
    editor.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
    editor.on('pageerror', (error) => errors.push(error.message));
    const tabs = [...SITE_SCREENS, ...SETTINGS_SCREENS];
    for (const tab of tabs) {
      errors = [];
      for (const width of WIDTHS) {
        await editor.setViewportSize({ width, height: 900 });
        // Each width loads the screen again: some of them read the width once.
        await editor.goto(`${base}/editor/?tab=${encodeURIComponent(tab)}`);
        await editor.locator('h1').first().waitFor();
        await editor.waitForLoadState('networkidle');
        const problems = await inspect(editor, { headings: true });
        const shown = await editor.evaluate(() => [...document.querySelectorAll('[popover]')]
          .filter((menu) => !menu.matches(':popover-open') && getComputedStyle(menu).display !== 'none').length);
        if (shown) problems.push(`${shown} closed menus are displayed`);
        for (const problem of [...problems, ...errors.map((text) => `console: ${text}`)]) {
          const line = `${tab}: ${problem}`;
          found.set(line, [...(found.get(line) ?? []), width]);
        }
        errors = [];
      }
    }
    return { opened: tabs.length, problems: [...found].map(([line, widths]) => `${line} (${widths.join(', ')} px)`) };
  });
}

/** The size of every text on the screen, in the order it is there. Runs inside the page. */
function textSizes(): [string, number][] {
  const out: [string, number][] = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const el = walker.currentNode.parentElement;
    if (!el || !walker.currentNode.textContent?.trim() || el.closest('script, style, noscript, option, svg, [aria-hidden="true"]') || !el.checkVisibility()) continue;
    out.push([`${el.tagName.toLowerCase()}.${el.className} "${el.textContent!.trim().slice(0, 40)}"`, parseFloat(getComputedStyle(el).fontSize)]);
  }
  return out;
}

/** Texts of two elements that are printed over each other. Runs inside the page. */
function printedOver(): string[] {
  const lines: { el: Element; text: string; box: { left: number; right: number; top: number; bottom: number } }[] = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    const el = node.parentElement;
    if (!el || !node.textContent?.trim() || el.closest('script, style, noscript, option, svg, .sr-only') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const around: Element[] = [];
    for (let at: Element | null = el; at && at !== document.body; at = at.parentElement) around.push(at);
    // Bars that stay in place cover what scrolls below them.
    if (around.some((at) => /fixed|sticky/.test(getComputedStyle(at).position))) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    const size = parseFloat(getComputedStyle(el).fontSize);
    for (const rect of range.getClientRects()) {
      // The letters, without the space that a line has above and below them.
      const middle = rect.top + rect.height / 2;
      const box = { left: rect.left, right: rect.right, top: middle - size * 0.4, bottom: middle + size * 0.35 };
      for (const at of around) {
        if (getComputedStyle(at).overflow === 'visible') continue;
        const edge = at.getBoundingClientRect();
        box.left = Math.max(box.left, edge.left);
        box.right = Math.min(box.right, edge.right);
        box.top = Math.max(box.top, edge.top);
        box.bottom = Math.min(box.bottom, edge.bottom);
      }
      if (box.right - box.left > 2 && box.bottom - box.top > 2) lines.push({ el, text: node.textContent.trim().slice(0, 30), box });
    }
  }
  const found = new Set<string>();
  lines.forEach((a, i) => lines.slice(i + 1).forEach((b) => {
    if (a.el === b.el) return;
    const wide = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left);
    const high = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top);
    if (wide > 3 && high > 3) found.add(`"${a.text}" is printed over "${b.text}"`);
  }));
  return [...found];
}

/** Open every screen with the text of the browser at 200 percent, and list what stays small, sticks out sideways or covers other text. */
export function checkLargeText(browser: Browser, bin: string): Promise<{ opened: number; problems: string[] }> {
  return withSite(browser, bin, 'every block', async ({ base, editor }) => {
    const problems = new Set<string>();
    const tabs = [...SITE_SCREENS, ...SETTINGS_SCREENS];
    for (const tab of tabs) {
      for (const width of [390, 1280]) {
        await editor.setViewportSize({ width, height: 900 });
        await editor.goto(`${base}/editor/?tab=${encodeURIComponent(tab)}`);
        await editor.locator('h1').first().waitFor();
        await editor.waitForLoadState('networkidle');
        const before = await editor.evaluate(textSizes);
        await editor.evaluate(() => void (document.documentElement.style.fontSize = '200%'));
        const after = await editor.evaluate(textSizes);
        after.forEach(([text, size], i) => {
          const [same, was] = before[i] ?? [];
          // The title of a screen is a little larger on a wide one already, and has less to grow.
          if (same === text && size < was! * 1.75) problems.add(`${tab} at ${width}: ${text} stays at ${size}px`);
        });
        for (const problem of await editor.evaluate(checkScreen, { headings: false })) {
          if (/too wide/.test(problem)) problems.add(`${tab} at ${width}: ${problem}`);
        }
        for (const problem of await editor.evaluate(printedOver)) problems.add(`${tab} at ${width}: ${problem}`);
      }
    }
    return { opened: tabs.length, problems: [...problems] };
  });
}

/** The page editor on a phone and a page as visitors get it, with the text of the browser at 200 percent. Lists what stays small or covers other text. */
export async function largePage({ base, editor, pages }: Pick<Site, 'base' | 'editor' | 'pages'>): Promise<string[]> {
  const home = pages.find((page) => !page.slug)!.id;
  await call(editor, 'POST', `/api/editor/pages/${home}/publish`);
  await editor.setViewportSize({ width: 390, height: 844 });
  const problems: string[] = [];
  for (const [name, path, there] of [['page editor', `/editor/?page=${home}`, '.topbar'], ['published page', '/', 'h1']] as const) {
    await editor.goto(base + path);
    await editor.locator(there).first().waitFor();
    await editor.waitForLoadState('networkidle');
    const before = await editor.evaluate(textSizes);
    await editor.evaluate(() => void (document.documentElement.style.fontSize = '200%'));
    const after = await editor.evaluate(textSizes);
    after.forEach(([text, size], i) => {
      const [same, was] = before[i] ?? [];
      if (same === text && size < was! * 1.75) problems.push(`${name}: ${text} stays at ${size}px`);
    });
    problems.push(...(await editor.evaluate(printedOver)).map((problem) => `${name}: ${problem}`));
  }
  return problems;
}

export const checkLargePage = (browser: Browser, bin: string): Promise<string[]> => withSite(browser, bin, 'local-business', largePage);

/** Go through the dashboard with the browser's Back and Forward, and leave a half-written setting. */
export function leaveScreens(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const steps: Record<string, unknown> = {};
    await editor.goto(`${base}/editor/`);
    await entry(editor, 'Pages').click();
    await title(editor, 'Pages');
    await entry(editor, 'Media').click();
    await title(editor, 'Media');
    await editor.goBack();
    await title(editor, 'Pages');
    await editor.reload();
    await title(editor, 'Pages');
    await editor.goForward();
    await title(editor, 'Media');

    const { answers, asked } = questions(editor);
    await entry(editor, 'Settings').click();
    const name = editor.getByLabel('Site name');
    await name.fill('Half a name');
    // Dialogs over the form leave it as it is, so closing them asks nothing.
    await editor.locator('.bell').click();
    await editor.getByRole('dialog').waitFor();
    await editor.keyboard.press('Escape');
    await editor.getByRole('dialog').waitFor({ state: 'detached' });
    await editor.locator('.page-search').click();
    await editor.getByRole('dialog').waitFor();
    await editor.keyboard.press('Escape');
    await editor.getByRole('dialog').waitFor({ state: 'detached' });
    steps.dialogs = asked();
    await entry(editor, 'Pages').click();
    steps.byButton = [asked(), await name.inputValue()];
    await editor.goBack();
    await editor.waitForFunction(() => location.search.includes('settings'));
    steps.byBack = [asked(), await name.inputValue()];
    answers.push(true);
    await editor.goBack();
    await title(editor, 'Media');
    steps.agreed = asked();
    await entry(editor, 'Pages').click();
    await title(editor, 'Pages');
    steps.nothingTyped = asked();
    return steps;
  });
}

/** Leave an item by each way out right after typing, and see that nothing is asked and nothing is lost. */
export function leaveItem(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'journal', async ({ base, editor }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const { answers, asked } = questions(editor);
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    await editor.goto(`${base}/editor/?collection=${posts}`);
    const steps: Record<string, unknown> = {};
    const name = editor.locator('.item-title textarea');
    const back = editor.locator('.item-back');
    const open = async (title: string) => {
      await editor.locator('.grid-row').getByRole('link', { name: title, exact: true }).click();
      await name.waitFor();
    };
    await button(editor, 'New post').click();
    await name.waitFor();
    await back.click();
    await name.waitFor({ state: 'detached' });
    steps.nothingTyped = [asked(), await editor.getByText('Untitled').count()];

    await button(editor, 'New post').click();
    await name.fill('Half a post');
    await back.click();
    await open('Half a post');
    steps.byLink = asked();

    await name.fill('Half a change');
    await entry(editor, 'Pages').click();
    await title(editor, 'Pages');
    await editor.goBack();
    await name.waitFor();
    steps.byMenu = [asked(), await name.inputValue()];

    await name.fill('Half a copy');
    await button(editor, 'More for this post').click();
    await button(editor, 'Duplicate').click();
    await editor.locator('.notice').getByText('This is a copy of “Half a copy”').waitFor();
    steps.byDuplicate = [asked(), await name.inputValue()];

    // What is still being uploaded has no place yet, so that is asked.
    let send = () => {};
    const held = new Promise<void>((done) => { send = done; });
    await editor.route('**/api/editor/media', async (route) => {
      if (route.request().method() === 'POST') await held;
      await route.continue().catch(() => {});
    });
    const text = editor.locator('.item-body .ProseMirror').first();
    await text.waitFor();
    const file = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
    await text.evaluate((el, file) => {
      const data = new DataTransfer();
      data.items.add(new File([Uint8Array.from(atob(file), (c) => c.charCodeAt(0))], 'dot.png', { type: 'image/png' }));
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    }, file);
    await editor.waitForTimeout(300);
    await back.click();
    steps.uploading = [asked(), await name.count()];
    answers.push(true);
    await back.click();
    await name.waitFor({ state: 'detached' });
    steps.agreed = asked();
    send();
    return steps;
  });
}

/** Send values the server refuses, and read what each field says about it. */
export function refusedFields(browser: Browser, bin: string): Promise<Record<string, { message: string; focused: boolean }>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }) => {
    const { answers } = questions(editor);
    const open = async (tab: string) => {
      answers.push(true);
      await editor.goto(`${base}/editor/?tab=${encodeURIComponent(tab)}`);
    };
    const out: Record<string, { message: string; focused: boolean }> = {};
    await open('Site settings');
    await editor.getByLabel('Web address of the site').fill('casalume');
    await button(editor, 'Save changes').click();
    out.address = await refusal(editor.getByLabel('Web address of the site'));
    await open('Themes');
    await editor.getByRole('tab', { name: 'Icon and web font' }).click();
    await editor.getByLabel('Address of the font').fill('https://example.com/font.css');
    await button(editor, 'Publish changes').click();
    out.webfont = await refusal(editor.getByLabel('Address of the font'));
    await open('Webhooks');
    await button(editor, 'New webhook').click();
    await editor.getByLabel('Endpoint URL').fill('http://127.0.0.1/hook');
    await editor.locator('form button[type="submit"]').first().click();
    out.webhook = await refusal(editor.getByLabel('Endpoint URL'));
    return out;
  });
}

/** Rename a page, make it the home page and put the earlier one back, all from the page library. */
export function choosePages(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    for (const page of pages) await publishAndVisit(site, page);
    const { answers, asked } = questions(editor);
    const dialog = editor.getByRole('dialog');
    const choose = async (page: string, action: string) => {
      await editor.getByLabel(`More actions for ${page}`).click();
      await button(editor, action).click();
      await dialog.waitFor();
    };
    const send = async () => {
      await dialog.locator('button[type="submit"], .g-button--primary').first().click();
      await dialog.waitFor({ state: 'detached' });
    };
    const addresses = async () => {
      const list = await call<{ pages: { name: string; slug: string }[] }>(editor, 'GET', '/api/editor/pages');
      const known = list.pages.filter((page) => ['Home', 'Projects', 'Studio'].includes(page.name));
      return Object.fromEntries(known.map((page) => [page.name, page.slug]));
    };
    const steps: Record<string, unknown> = {};
    await editor.goto(`${base}/editor/?tab=Pages`);
    await choose('Work', 'Rename or change address');
    const address = dialog.getByRole('textbox', { name: 'Address' });
    await address.fill('studio');
    await dialog.locator('button[type="submit"]').click();
    steps.taken = (await refusal(address)).focused;
    await editor.keyboard.press('Escape');
    steps.escape = [asked(), await address.inputValue()];
    await dialog.getByRole('textbox', { name: 'Title' }).fill('Projects');
    await address.fill('projects');
    await send();
    steps.renamed = await addresses();
    const projects = { ...pages.find((page) => page.slug === 'work')!, slug: 'projects' };
    await publishAndVisit(site, projects);
    await choose('Projects', 'Make home page');
    await send();
    await editor.getByLabel('More actions for Projects').waitFor();
    steps.home = await addresses();
    await choose('Home', 'Make home page');
    await send();
    await editor.getByLabel('More actions for Home').waitFor();
    steps.homeAgain = await addresses();

    await editor.goto(`${base}/editor/?page=${projects.id}`);
    await button(editor, 'Menu').click();
    answers.push(true);
    await button(editor, 'Unpublish').click();
    steps.offline = (await editor.locator('.live-card', { hasText: 'is off the site' }).innerText()).replace(/\s+/g, ' ');
    steps.visitor = (await visitor.goto(`${base}/projects`))?.status();
    return steps;
  });
}

/** A contributor changes a live page and sends it; a reviewer opens it from the inbox. */
export function reviewDraft(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, pages } = site;
    for (const page of pages) await publishAndVisit(site, page);
    const studio = pages.find((page) => page.slug === 'studio')!;
    const steps: Record<string, unknown> = {};

    // The recovery key is on screen once, so all of it has to be readable on a phone.
    const writer = await join(browser, site, 'contributor', 'Cora Writer', 390);
    const saved = button(writer, 'I’ve saved my key');
    await saved.waitFor();
    steps.keyCut = await writer.locator('.recovery-key').evaluate((el) => el.scrollWidth > el.clientWidth);
    await saved.click();
    await writer.setViewportSize({ width: 1440, height: 900 });
    await writer.goto(`${base}/editor/?page=${studio.id}`);
    await writer.waitForFunction(() => (globalThis as unknown as Editor).__gesso.store.getState().page);
    await writer.evaluate(async () => {
      const gesso = (globalThis as unknown as Editor).__gesso;
      const first = (block: Block): Block | undefined => (block.props.text ? block : block.children.map(first).find(Boolean));
      gesso.applyTextEdit(first(gesso.store.getState().page!.root)!.id, 'A new first line');
      await gesso.flushPersist();
    });
    await button(writer, 'Send for review').click();
    const review = writer.locator('.editorial-review');
    await review.locator('textarea').fill('Please look at the first line.');
    await button(review, 'Send for review').click();
    await review.getByText('Waiting for review').waitFor();
    await writer.context().close();

    const reviewer = await join(browser, site, 'reviewer', 'Rita Reviewer');
    await button(reviewer, 'I’ve saved my key').click();
    const row = reviewer.locator('.home .rows li').filter({ hasText: 'Studio' }).first();
    steps.waiting = (await row.innerText()).replace(/\s+/g, ' ');
    await row.getByRole('link').first().click();
    // The review is a bar below the text now. The comparison is one click away from it.
    await reviewer.getByRole('region', { name: 'Review' }).getByText('is now “A new first line”').waitFor();
    await button(reviewer, 'See what changed').click();
    const changes = reviewer.locator('.page-changes');
    // Only the words that differ are marked.
    await changes.locator('ins', { hasText: 'new first line' }).waitFor();
    steps.before = await changes.locator('.change-row').first().locator('div').first().innerText();
    steps.after = await changes.locator('.change-row').first().locator('div').nth(1).innerText();
    await button(changes, 'Show both side by side').click();
    await changes.locator('iframe').nth(1).waitFor();
    const names = await reviewer.locator('dialog[open]').getByRole('button').allInnerTexts();
    steps.notAllowed = names.filter((name) => /publish|schedule|seo/i.test(name));
    await reviewer.context().close();
    return steps;
  });
}

/** Change the alt text of an image in the library, and read the audit log about it. */
export function describeImage(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    await upload(editor);
    const home = pages.find((page) => !page.slug)!;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    for (const value of ['#222222', '#333333']) {
      await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${home.id}/changes`, {
        keep: true,
        patch: [{ op: 'set_style', id: home.id, prop: 'color', value }],
      });
    }
    const { asked } = questions(editor);
    const steps: Record<string, unknown> = {};
    await editor.goto(`${base}/editor/?tab=Media`);
    const library = editor.locator('.asset-library');
    const image = button(library, 'photo.png');
    await image.click();
    const alt = library.getByLabel('Describe the picture of photo.png');
    await alt.fill('A lamp on a desk');
    await entry(editor, 'Pages').click();
    steps.close = [asked(), await alt.inputValue()];
    await button(library, 'Save the name and the description').click();
    await library.getByText('Saved photo.png.').waitFor();
    await entry(editor, 'Pages').click();
    await library.waitFor({ state: 'detached' });
    steps.saved = asked();
    await entry(editor, 'Media').click();
    await image.click();
    steps.kept = await alt.inputValue();

    await editor.goto(`${base}/editor/?tab=Audit%20log`);
    const rows = editor.locator('table tbody tr');
    await rows.filter({ hasText: 'A lamp on a desk' }).waitFor();
    const edits = rows.filter({ has: editor.locator('[title^="change_"]') });
    steps.edits = (await edits.allInnerTexts()).map((row) => /\d+ saves/.exec(row)?.[0]);
    steps.ids = (await rows.allInnerTexts()).filter((row) => /\b[0-9A-HJKMNP-TV-Z]{26}\b/.test(row));
    return steps;
  });
}

/** On a site that asks for approval, close that question on two forms and look at what is left. */
export function giveUpApproval(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const site = `/api/editor/sites/${sites[0].id}`;
    const form = { title: 'Ask us', fields: [{ label: 'Your question', kind: 'textarea', required: true, options: [] }] };
    await call(editor, 'POST', `${site}/forms`, form);
    await call(editor, 'PUT', `${site}/policy`, { requireApproval: true });
    const steps: Record<string, unknown> = {};
    const giveUp = async (save: Locator, field: Locator) => {
      await save.click();
      const question = editor.getByRole('dialog', { name: 'Approval required' });
      await question.waitFor();
      await editor.keyboard.press('Escape');
      await question.waitFor({ state: 'detached' });
      return [await field.inputValue(), await save.isEnabled()];
    };
    await editor.goto(`${base}/editor/?tab=Forms`);
    await editor.locator('.site-forms-row').getByRole('button', { name: /^More/ }).click();
    await editor.locator('.site-forms-row').getByRole('button', { name: 'Settings', exact: true }).click();
    const limit = editor.getByLabel('Most messages');
    await limit.fill('20');
    steps.settings = await giveUp(button(editor, 'Save settings'), limit);
    questions(editor).answers.push(true);
    await button(editor, 'Cancel').click();
    await button(editor, 'New form').click();
    const name = editor.getByLabel('Form name');
    await name.fill('Bookings');
    await editor.getByLabel('Question').fill('Date');
    steps.newForm = await giveUp(button(editor, 'Create form'), name);
    return steps;
  });
}
