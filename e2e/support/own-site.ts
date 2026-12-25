// What an owner does with a site that began as an example: another telephone number, a logo, and tools that leave the words readable.
import type { Browser, Page } from 'playwright-core';
import { all, blockAt, canvasOf, openEditor, saved, siteId, treeOf, wordsOf } from './hands.ts';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

const select = (editor: Page, id: string) =>
  editor.evaluate((id) => (globalThis as unknown as { __gesso: { store: { select(id: string): void } } }).__gesso.store.select(id), id);

/** A number that is typed over on the page takes its link along, and the panel names the page that still has the old one. */
export function newNumber(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, visitor, pages }) => {
    const [home, contact] = ['', 'contact'].map((slug) => pages.find((page) => page.slug === slug)!.id);
    for (const { id } of pages) await call(editor, 'POST', `/api/editor/pages/${id}/publish`);
    const steps: Record<string, unknown> = {};
    await editor.setViewportSize({ width: 1440, height: 900 });
    await openEditor(editor, base, home);
    const number = all(await treeOf(editor)).find((block) => wordsOf(block) === '0555 0100')!;
    await blockAt(editor, number.id).click();
    await editor.keyboard.press('ControlOrMeta+a');
    await editor.keyboard.type('0201 118 220');
    await editor.keyboard.press('Escape');
    await saved(editor);
    await button(editor.locator('.topbar'), 'Publish').click();
    const panel = editor.getByRole('dialog').filter({ hasText: 'The same elsewhere' });
    await panel.waitFor();
    steps.named = await panel.getByRole('link', { name: 'Open “Contact”' }).getAttribute('href').then((href) => href?.includes(contact));
    await button(panel, 'Publish').click();
    await panel.waitFor({ state: 'detached' });
    const dials = async (path: string) => {
      await visitor.goto(base + path);
      return visitor.locator('main a[href^="tel:"]').first().evaluate((el) => [el.textContent!.trim(), el.getAttribute('href')]);
    };
    steps.home = await dials('/');

    // One place for the details, also when the site is online.
    await editor.goto(`${base}/editor/?tab=Site%20settings`);
    const phone = editor.getByRole('textbox', { name: /^Phone/ });
    await phone.fill('0201 118 220');
    await button(editor, 'Change them everywhere').click();
    // Asked from here: `waitForFunction` does not wait for a promise, and would go on at once.
    const draft = async () => JSON.stringify(await call(editor, 'GET', `/api/editor/pages/${contact}`));
    for (let i = 0; !(await draft()).includes('0201 118 220'); i++) {
      if (i > 100) throw new Error('the number did not change on the other page');
      await editor.waitForTimeout(100);
    }
    steps.contact = (await draft()).includes('0555 0100');
    return steps;
  });
}

/** The picture of a shop stands in place of its name, on every page and for people who cannot see it. */
export function putLogo(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, visitor, pages }) => {
    await call(editor, 'POST', `/api/editor/pages/${pages.find(({ slug }) => !slug)!.id}/publish`);
    const header = async () => {
      await visitor.goto(`${base}/`);
      return visitor.locator('.site-header').evaluate((el) => {
        const picture = el.querySelector('img');
        return [el.querySelectorAll('img').length, picture?.alt, !!picture?.naturalWidth, picture?.getBoundingClientRect().height! <= 64];
      });
    };
    const steps: Record<string, unknown> = { before: (await header())[0] };
    await editor.goto(`${base}/editor/?tab=Navigation`);
    await button(editor, 'Choose a logo').click();
    const chooser = editor.getByRole('dialog', { name: 'Choose a picture' });
    await chooser.getByRole('button').filter({ has: editor.locator('img') }).first().click();
    await chooser.waitFor({ state: 'detached' });
    await button(editor, 'Publish changes').click();
    await editor.getByText('Not published yet').waitFor({ state: 'detached' });
    steps.after = await header();
    return steps;
  });
}

/** Which tools lie over something to read now, and how many there are. A bar along the edge of the window ends the window. */
function toolsOver(editor: Page) {
  return canvasOf(editor).locator('#hands').evaluate((host) => {
    const words = [...document.querySelectorAll('#page :is([data-node-id], [data-region] a)')].flatMap((el) => {
      // The card that stands for a map has nothing to read under it.
      if (el.querySelector('[data-node-id]') || el.matches('.gesso-embed') || !el.checkVisibility() || !el.textContent) return [];
      const range = document.createRange();
      range.selectNodeContents(el);
      return [...range.getClientRects()].map((r) => ({ r, name: el.textContent!.slice(0, 30) }));
    });
    const tools = [...host.shadowRoot!.querySelectorAll('.bar, .another')].filter((el) => el.getBoundingClientRect().width && getComputedStyle(el).visibility !== 'hidden');
    // Along the whole edge the bar ends the window, as the edge itself does. The words it is about must be above it.
    const docked = tools.filter((el) => Math.abs(el.getBoundingClientRect().bottom - innerHeight) < 1 && el.getBoundingClientRect().width >= innerWidth - 1);
    const id = getComputedStyle(document.getElementById('sel')!).display !== 'none' && document.getElementById('sel')!.getBoundingClientRect();
    return {
      count: tools.length,
      docked: docked.length,
      over: tools.flatMap((el) => {
        const t = el.getBoundingClientRect();
        if (docked.includes(el)) return id && id.bottom > t.top + 1 && id.top > 60 ? [`${el.className} over what it is about`] : [];
        return words.filter(({ r }) => Math.min(t.right, r.right) - Math.max(t.left, r.left) > 3 && Math.min(t.bottom, r.bottom) - Math.max(t.top, r.top) > 3).map(({ name }) => `${el.className} over ${name}`);
      }),
    };
  });
}

/** Selects every block of three pages and tells which tool lies over something to read. */
export function readableWords(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const over: string[] = [];
    let tried = 0;
    for (const page of pages) for (const mode of ['edit', 'design']) {
      await openEditor(editor, base, page.id, `#${mode}`);
      const root = await treeOf(editor);
      // Where somebody builds, the name of a block takes its place too. There it is about whole sections.
      for (const { id, kind } of mode === 'edit' ? all(root).slice(1) : root.children) {
        await select(editor, id);
        await editor.waitForTimeout(120);
        const found = await toolsOver(editor);
        tried += found.count;
        over.push(...found.over.map((line) => `${page.slug || 'home'} ${kind}: ${line}`));
      }
    }

    // An empty picture is asked for with one click, and its description beside it.
    const steps: Record<string, unknown> = { over, enough: tried > 40 };
    await openEditor(editor, base, pages.find(({ slug }) => slug === 'prices')!.id, '#edit');
    const picture = all(await treeOf(editor)).find(({ kind }) => kind === 'image')!;
    await editor.evaluate((id) => {
      const { store } = (globalThis as unknown as { __gesso: { store: { apply(patch: object[]): void } } }).__gesso;
      store.apply(['src', 'alt'].map((prop) => ({ op: 'unset', id, prop })));
    }, picture.id);
    const empty = blockAt(editor, picture.id).and(canvasOf(editor).locator('[data-empty]'));
    // One tinted box with the button in its middle, all of which can be pressed.
    steps.whole = await empty.evaluate((el) => {
      const [box, button] = [getComputedStyle(el), getComputedStyle(el, '::before')];
      return [box.placeItems, box.backgroundColor !== 'rgba(0, 0, 0, 0)', parseFloat(button.width) < el.clientWidth];
    });
    await empty.click({ position: { x: 12, y: 12 } });
    const chooser = editor.getByRole('dialog', { name: 'Choose a picture' });
    await chooser.waitFor();
    await chooser.getByRole('button').filter({ has: editor.locator('img') }).first().click();
    const asked = editor.locator('dialog:has(.describe)');
    await asked.waitFor();
    const [box, there] = [(await asked.boundingBox())!, (await blockAt(editor, picture.id).boundingBox())!];
    steps.beside = box.x >= there.x + there.width || box.x + box.width <= there.x;
    return steps;
  });
}

/** The same on a telephone, where a bar has no room beside the words. */
export function readableOnPhone(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'local-business', async ({ base, editor: desk, pages }) => {
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, storageState: await desk.context().storageState() });
    const editor = await context.newPage();
    const over: string[] = [];
    let [tried, docked] = [0, 0];
    for (const page of pages) {
      await openEditor(editor, base, page.id, '#edit');
      for (const { id, kind } of all(await treeOf(editor)).slice(1)) {
        await select(editor, id);
        await editor.waitForTimeout(120);
        const found = await toolsOver(editor);
        tried += found.count;
        docked += found.docked;
        over.push(...found.over.map((line) => `${page.slug || 'home'} ${kind}: ${line}`));
        if (shots && found.docked === 1 && docked < 4) await editor.screenshot({ path: `${shots}/docked-${docked}.png` });
      }
    }
    await context.close();
    return { over, enough: tried > 40, docked: docked > 0 };
  });
}

/** An item without a page has no address and nothing for search engines, and names stand clear above their fields. */
export function tidyFields(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const site = await siteId(editor);
    const fields = async (route: string | null, slug: string) => {
      const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${site}/collections`, { name: slug, slug, route });
      const item = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${id}/items`, { data: {} });
      await editor.goto(`${base}/editor/?item=${item.id}`);
      const side = editor.locator('.item-side');
      await side.waitFor();
      if (shots) await editor.screenshot({ path: `${shots}/item-${slug}.png` });
      return [await side.getByRole('textbox', { name: 'Address' }).count(), await side.getByText('Google and sharing').count()];
    };
    const steps: Record<string, unknown> = { courses: await fields('courses', 'courses'), tags: await fields(null, 'labels') };

    await openEditor(editor, base, pages.find(({ slug }) => !slug)!.id, '#design');
    await select(editor, (await treeOf(editor)).children[0].id);
    await button(editor, 'Make a shared part').first().click();
    const name = editor.getByRole('dialog', { name: 'Make a shared part' }).getByRole('textbox');
    await name.waitFor();
    if (shots) await editor.screenshot({ path: `${shots}/make-part.png` });
    steps.clear = await name.evaluate((field) => {
      const words = document.createRange();
      words.selectNode(field.closest('label')!.firstChild!);
      return field.getBoundingClientRect().top - words.getBoundingClientRect().bottom >= 6;
    });
    return steps;
  });
}
