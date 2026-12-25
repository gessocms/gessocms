// Whole entries such as a price, what Undo brings back, and what the page editor shows when something does not come.
import type { Browser, Page } from 'playwright-core';
import { all, blockAt, canvasOf, openEditor, saved, siteId, treeOf, wordsOf, type Block } from './hands.ts';
import { call, withSite } from './parity.ts';
import { payload } from './samples.ts';
import { addHere, button } from './screens.ts';

const rest = (page: Page, ms = 300) => page.waitForTimeout(ms);
const listOf = (root: Block, word: string) => all(root).find(({ props }) => props.repeats === word)!;
const named = (entry: Block) => wordsOf(all(entry).find(({ kind }) => kind === 'heading')!);
const names = async (editor: Page) => listOf(await treeOf(editor), 'price').children.map(named);
const chosen = (editor: Page) =>
  editor.evaluate(() => (globalThis as unknown as { __gesso: { store: { getState(): { selection: string | null } } } }).__gesso.store.getState().selection);

/** Choose, copy, move and remove a price, from its edge, from its words and in the list of the page. */
export function wholePrice(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const prices = pages.find(({ slug }) => slug === 'prices')!.id;
    await openEditor(editor, base, prices);
    const steps: Record<string, unknown> = {};
    const bar = canvasOf(editor).getByRole('toolbar');
    const tool = (name: string) => bar.getByRole('button', { name, exact: true });
    const [first, second, ...others] = await names(editor);
    const place = async () => (await names(editor)).map((name) => [first, second, ...others].indexOf(name));
    const cards = listOf(await treeOf(editor), 'price').children;

    // Beside its words is the price itself.
    const box = (await blockAt(editor, cards[1].id).boundingBox())!;
    await editor.mouse.click(box.x + box.width - 5, box.y + box.height - 5);
    await rest(editor);
    steps.edge = (await chosen(editor)) === cards[1].id;
    steps.tools = await bar.getByRole('button').evaluateAll((tools) => tools.map((each) => each.getAttribute('aria-label')));
    await tool('Copy this price').click();
    await rest(editor);
    steps.copied = await place();
    const [one, two] = listOf(await treeOf(editor), 'price').children.slice(1);
    steps.alike = [all(one).length === all(two).length, all(one).filter(({ kind }) => kind === 'image').map(({ props }) => props.src).join() === all(two).filter(({ kind }) => kind === 'image').map(({ props }) => props.src).join()];
    await tool('Remove this price').click();
    await rest(editor);
    steps.removed = await place();

    // From every text in it, too.
    const reached: boolean[] = [];
    for (const words of all(cards[0]).filter(({ kind }) => kind === 'heading' || kind === 'text')) {
      await blockAt(editor, words.id).click();
      await bar.locator('.tools').click();
      await tool('Whole price').click();
      await rest(editor, 150);
      reached.push((await chosen(editor)) === cards[0].id);
      await editor.keyboard.press('Escape');
    }
    steps.texts = [reached.length > 1, reached.every(Boolean)];
    await blockAt(editor, all(cards[0]).find(({ kind }) => kind === 'heading')!.id).click();
    await bar.locator('.tools').click();
    await tool('Whole price').click();
    await tool('Move right').click();
    await rest(editor);
    steps.moved = await place();
    await saved(editor);

    // The list of the page has one line for a price, and in it the same tools.
    const list = editor.locator('.shell .quick');
    if ((await list.locator('.quick-whole').count()) === 0) await list.locator('.quick-part > .quick-row').filter({ hasText: 'price' }).first().click();
    steps.lines = (await list.locator('.quick-whole strong').allInnerTexts()).map((name) => [first, second, ...others].indexOf(name));
    await list.locator('.quick-whole').first().click();
    if ((await list.locator('.quick-whole').first().getAttribute('aria-expanded')) === 'false') await list.locator('.quick-whole').first().click();
    await button(list, 'Remove this price').click();
    await rest(editor);
    steps.fromList = await place();

    // The notice takes back that step. With the next one it goes.
    const undo = editor.locator('.notice').getByRole('button', { name: 'Undo' });
    steps.notice = await undo.count();
    const title = all(await treeOf(editor)).find(({ kind }) => kind === 'heading')!;
    await editor.evaluate((id) => (globalThis as unknown as { __gesso: { store: { apply(patch: object[]): void } } }).__gesso.store.apply([{ op: 'set', id, prop: 'text', value: 'What it costs' }]), title.id);
    await rest(editor);
    steps.later = await undo.count();
    return steps;
  });
}

/** The same with a finger on a phone. */
export function wholePriceByFinger(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, storageState: await editor.context().storageState() });
    await context.route((to) => to.origin !== base, (route) => route.abort());
    try {
      const phone = await context.newPage();
      await openEditor(phone, base, pages.find(({ slug }) => slug === 'prices')!.id);
      const bar = canvasOf(phone).getByRole('toolbar');
      const start = await names(phone);
      const card = listOf(await treeOf(phone), 'price').children[0];
      await blockAt(phone, all(card).find(({ kind }) => kind === 'heading')!.id).tap();
      // Two taps at once are a double tap on the words, which never lands on a tool.
      await rest(phone, 600);
      await bar.locator('.tools').tap();
      await bar.getByRole('button', { name: 'Whole price' }).tap();
      await rest(phone);
      const tools = await bar.getByRole('button').evaluateAll((all) => all.map((each) => {
        const { left, right, height } = each.getBoundingClientRect();
        return left >= 0 && right <= innerWidth && height >= 40;
      }));
      // The words around the price, and not only its own, can still be read.
      const hidden = await canvasOf(phone).locator('#hands').evaluate((host) => {
        const bar = host.shadowRoot!.querySelector('.bar')!.getBoundingClientRect();
        const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        const under: string[] = [];
        while (texts.nextNode()) {
          const range = document.createRange();
          range.selectNodeContents(texts.currentNode);
          if ([...range.getClientRects()].some((r) => r.width && r.left < bar.right && r.right > bar.left && r.top < bar.bottom - 1 && r.bottom > bar.top + 1)) under.push(range.toString());
        }
        return under;
      });
      await bar.getByRole('button', { name: 'Remove this price' }).tap();
      await rest(phone);
      return { hidden, fits: tools.length > 4 && tools.every(Boolean), removed: (await names(phone)).join() === start.slice(1).join() };
    } finally {
      await context.close();
    }
  });
}

/** What the page says of itself and what stands on it. */
type Draft = { name: string; root: Block };

/** An old version comes back, and Undo gives back the page as it was, with its title. What was written since stays. */
export function undoRestore(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const id = pages.find(({ slug }) => slug === 'prices')!.id;
    const read = async () => {
      await saved(editor);
      const { name, root } = await call<Draft>(editor, 'GET', `/api/editor/pages/${id}`);
      const shown = await treeOf(editor);
      return JSON.stringify([name, all(root).map(wordsOf)]) + (JSON.stringify(all(shown).map(wordsOf)) === JSON.stringify(all(root).map(wordsOf)) ? '' : ' (the editor shows something else)');
    };
    const step = async (what: 'undo' | 'redo') => {
      await editor.evaluate((what) => (globalThis as unknown as { __gesso: { store: Record<string, () => void> } }).__gesso.store[what](), what);
      await rest(editor, 700);
    };
    await call(editor, 'POST', `/api/editor/sites/${await siteId(editor)}/pages/${id}/versions`, { name: 'Before' });
    await call(editor, 'PATCH', `/api/editor/pages/${id}`, { title: 'What it costs' });
    await openEditor(editor, base, id);
    const [title, text] = all(await treeOf(editor)).filter(({ kind }) => kind === 'heading' || kind === 'text');
    const write = (id: string, value: string) =>
      editor.evaluate(([id, value]) => (globalThis as unknown as { __gesso: { store: { apply(patch: object[]): void } } }).__gesso.store.apply([{ op: 'set', id, prop: 'text', value }]), [id, value]);
    await write(title.id, 'My own words');
    const mine = await read();
    await editor.locator('.menu-toggle').click();
    await button(editor, 'History').click();
    const history = editor.getByRole('dialog', { name: 'History' });
    await history.getByRole('option').filter({ hasText: 'Before' }).click();
    await button(history, 'Restore this version').click();
    await history.waitFor({ state: 'detached' });
    await rest(editor, 500);
    const old = await read();
    await step('undo');
    const undone = (await read()) === mine;
    await step('redo');
    const redone = (await read()) === old;
    await write(text.id, 'Written afterwards');
    await read();
    await step('undo');
    const own = (await read()) === old;
    await step('undo');
    return { restored: old !== mine && !old.includes('My own words') && !old.includes('What it costs'), undone, redone, own, back: (await read()) === mine };
  });
}

/** Each section of the home page gets one more text, in the column of its first words. */
export function addToSections(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await openEditor(editor, base, pages.find(({ slug }) => !slug)!.id);
    const out: Record<string, unknown>[] = [];
    const rows = editor.locator('.shell .quick-part > .quick-row');
    for (let at = 0; at < await rows.count(); at++) {
      if ((await rows.nth(at).getAttribute('aria-expanded')) !== 'true') await rows.nth(at).click();
      if (!(await editor.locator('.shell .quick-add').count())) continue;
      await editor.locator('.shell .quick-add').click();
      const sheet = editor.locator('.insert-sheet');
      const into = (await sheet.innerText()).includes('It goes into');
      const before = new Set(all(await treeOf(editor)).map(({ id }) => id));
      await sheet.locator('.quick-row').filter({ has: editor.getByText('Text', { exact: true }) }).click();
      await rest(editor);
      const root = await treeOf(editor);
      const added = all(root).find(({ id }) => !before.has(id))!;
      const words = all(root.children[at]).find(({ kind }) => kind === 'heading' || kind === 'text')!;
      const [a, b] = [await blockAt(editor, words.id).boundingBox(), await blockAt(editor, added.id).boundingBox()];
      out.push({ into, under: Math.abs(a!.x - b!.x) < 2 && b!.y > a!.y, list: all(root).some(({ props, children }) => !!props.repeats && children.some(({ id }) => id === added.id)) });
      await editor.keyboard.press('Escape');
      await editor.evaluate(() => (globalThis as unknown as { __gesso: { store: { undo(): void } } }).__gesso.store.undo());
      await rest(editor, 150);
    }
    return out;
  });
}

/** A picture goes up, and the next click is on a text: it closes the question and starts writing there. */
export function writeAfterPicture(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await openEditor(editor, base, pages.find(({ slug }) => !slug)!.id);
    const heading = all(await treeOf(editor)).find(({ kind }) => kind === 'heading')!;
    await (await addHere(editor)).locator('.quick-row').filter({ has: editor.getByText('Picture', { exact: true }) }).click();
    const drawn = await editor.evaluate(() => {
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 40;
      canvas.getContext('2d')!.fillRect(0, 0, 40, 40);
      return canvas.toDataURL('image/png').split(',')[1];
    });
    const file = { ...payload('shop.png', 'image/png', ''), buffer: Buffer.from(drawn, 'base64') };
    await editor.getByRole('dialog', { name: 'Choose a picture' }).getByLabel('Files to upload').setInputFiles(file);
    const words = editor.locator('.describe').getByRole('textbox');
    await words.waitFor();
    await editor.keyboard.type('The shop');
    await blockAt(editor, heading.id).scrollIntoViewIfNeeded();
    await blockAt(editor, heading.id).click({ position: { x: 10, y: 10 } });
    await words.waitFor({ state: 'detached' });
    await editor.keyboard.type('Hello');
    await rest(editor);
    const now = all(await treeOf(editor));
    return { described: now.some(({ kind, props }) => kind === 'image' && props.alt === 'The shop'), written: wordsOf(now.find(({ id }) => id === heading.id)!).includes('Hello') };
  });
}

/** The bar keeps its places, asks once where the page is, and everything that does not load can be asked for again. */
export function steadyFrame(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const id = pages.find(({ slug }) => slug === 'prices')!.id;
    const steps: Record<string, unknown> = {};
    const bar = editor.locator('.topbar');
    const spots = () => bar.locator('.history, .editor-mode, .view-page, .menu-toggle').evaluateAll((all) => all.map((el) => Math.round(el.getBoundingClientRect().left)).join());
    const ends = () => bar.locator('.view-page, .publish').evaluateAll((all) => Math.round(Math.max(...all.map((el) => el.getBoundingClientRect().right))));
    await openEditor(editor, base, id);
    await button(bar, 'Publish').waitFor();
    const waiting = [await spots(), await ends()];
    await call(editor, 'POST', `/api/editor/pages/${id}/publish`);
    let asked = 0;
    const count = (request: { url(): string }) => void (new URL(request.url()).pathname === `/api/editor/pages/${id}/live` && asked++);
    editor.on('request', count);
    await openEditor(editor, base, id);
    await bar.locator('.view-page').waitFor();
    await editor.waitForLoadState('networkidle');
    editor.off('request', count);
    steps.asked = asked;
    steps.steady = JSON.stringify([await spots(), await ends()]) === JSON.stringify(waiting);

    // Every select looks the same, also where a page is built.
    await button(bar, 'Build').click();
    await editor.evaluate((id) => (globalThis as unknown as { __gesso: { store: { select(id: string): void } } }).__gesso.store.select(id), all(await treeOf(editor)).find(({ kind }) => kind === 'heading')!.id);
    await editor.locator('.shell .d select').first().waitFor();
    steps.selects = await editor.locator('select').evaluateAll((all) => all.filter((el) => getComputedStyle(el).appearance !== 'none' || !getComputedStyle(el).backgroundImage.includes('gradient')).map((el) => el.getAttribute('aria-label')));
    await button(bar, 'Edit').click();

    const failing = async (path: RegExp, address: string) => {
      await editor.route((to) => path.test(to.pathname), (route) => route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"internal"}' }));
      await editor.goto(`${base}/editor/?${address}`);
      await editor.getByRole('alert').first().waitFor();
      const said = (await editor.getByRole('alert').allInnerTexts()).map((text) => text.replace(/\s+/g, ' '));
      const waits = await editor.locator('.panel-wait').count();
      await editor.unrouteAll();
      return [said, waits];
    };
    steps.page = await failing(/^\/api\/editor\/pages\/[^/]+$/, `page=${id}`);
    await button(editor, 'Try again').click();
    await blockAt(editor, all((await call<Draft>(editor, 'GET', `/api/editor/pages/${id}`)).root)[1].id).waitFor();
    const { id: posts } = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${await siteId(editor)}/collections`, { name: 'Posts', kit: 'posts', pages: true });
    steps.posts = await failing(new RegExp(`/collections/${posts}$`), `collection=${posts}`);
    steps.calendar = await failing(/^\/api\/editor\/.*(calendar|publishing)/, 'tab=Calendar');
    await editor.goto(`${base}/editor/?collection=01ARZ3NDEKTSV4RRFFQ69G5FAV`);
    steps.gone = (await editor.getByRole('alert').first().innerText()).replace(/\s+/g, ' ');

    // The frame of the last visit stands there before the server has answered.
    await editor.goto(`${base}/editor/`);
    await editor.locator('.home-columns').first().waitFor();
    await editor.waitForLoadState('networkidle');
    let answer = () => {};
    const held = new Promise<void>((done) => (answer = done));
    await editor.route((to) => ['/api/editor/sites', '/api/auth/account'].includes(to.pathname), async (route) => (await held, route.continue()));
    await editor.goto(`${base}/editor/`, { waitUntil: 'commit' });
    await editor.locator('.site-nav a').first().waitFor({ timeout: 10_000 });
    const mark = () => editor.locator('.wordmark').evaluate((el) => `${el.getBoundingClientRect().left},${el.getBoundingClientRect().top}`);
    const early = [await mark(), await editor.locator('.site-nav').innerText()];
    answer();
    await editor.waitForLoadState('networkidle');
    steps.frame = JSON.stringify([await mark(), await editor.locator('.site-nav').innerText()]) === JSON.stringify(early);
    await editor.unrouteAll();
    return steps;
  });
}

/** The ready-made sections, from "Add content" in the list and on the canvas, and the lines of the table that comes with one. */
export function sectionWithTable(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await openEditor(editor, base, pages.find(({ slug }) => slug === 'prices')!.id);
    const sheet = editor.locator('.insert-sheet');
    const sections = editor.getByRole('dialog', { name: 'Add a section' });
    const stays = async () => {
      await sheet.locator('.quick-row').filter({ hasText: 'Add a section' }).click();
      await sections.waitFor();
      // The sheet before it says a moment later that it is closed.
      await rest(editor, 500);
      return [await sections.count(), await sheet.count()];
    };
    if (!(await editor.locator('.shell .quick-add').count())) await editor.locator('.shell .quick-part > .quick-row').first().click();
    await editor.locator('.shell .quick-add').click();
    const fromList = await stays();
    await editor.keyboard.press('Escape');
    await sections.waitFor({ state: 'detached' });

    const bar = canvasOf(editor).getByRole('toolbar');
    /** The tools of a text: they fold up while somebody writes in it. */
    const reach = async (id: string) => {
      await blockAt(editor, id).click();
      await rest(editor, 600);
      if (await bar.locator('.tools').count()) await bar.locator('.tools').click();
      await rest(editor);
    };
    const title = all(await treeOf(editor)).find(({ kind }) => kind === 'heading')!;
    await reach(title.id);
    await bar.getByRole('button', { name: 'Add something below', exact: true }).click();
    await sheet.getByRole('searchbox').fill('table');
    const found = await sheet.locator('.quick-row strong').allInnerTexts();
    await sheet.getByRole('searchbox').fill('');
    const fromCanvas = await stays();
    await look(editor, 'sections');
    await sections.getByRole('searchbox').fill('compare');
    await sections.getByRole('button', { name: /Compare offers/ }).first().click();
    await sections.waitFor({ state: 'detached' });
    await rest(editor);

    const table = async () => all(await treeOf(editor)).find(({ kind }) => kind === 'table')!;
    const lines = async () => (await table()).children.map((line) => line.children.map(wordsOf).join(' | '));
    const before = await lines();
    const cell = (await table()).children[1].children[1];
    await reach(cell.id);
    const tools = await bar.getByRole('button').evaluateAll((tools) => tools.map((each) => each.getAttribute('aria-label')));
    await look(editor, 'cell');
    await bar.getByRole('button', { name: 'Whole line', exact: true }).click();
    await bar.getByRole('button', { name: 'Move down', exact: true }).click();
    await rest(editor);
    const moved = await lines();
    await editor.evaluate(() => (globalThis as unknown as { __gesso: { store: { undo(): void } } }).__gesso.store.undo());
    await editor.keyboard.press('Escape');
    await rest(editor, 600);
    await reach(cell.id);
    await bar.getByRole('button', { name: 'Empty this cell', exact: true }).click();
    await rest(editor);
    const emptied = (await table()).children[1].children.map(wordsOf);
    await saved(editor);
    return {
      fromList, fromCanvas, found: found.includes('Table'), tools,
      moved: moved.join() === [before[0], before[2], before[1], ...before.slice(3)].join(),
      emptied: [emptied.length === (await table()).children[0].children.length, emptied[1]],
    };
  });
}
