// What the Themes and Navigation screens change on the pages visitors get.
import type { Browser, Locator, Page } from 'playwright-core';
import { call, publishAndVisit, withSite } from './parity.ts';

const OWN_LOOK = { 'font-family': 'Georgia, serif', color: '#482811', 'background-color': '#fff8ee' };

/** Font, text color and background around the first heading. */
function lookOf(page: Page) {
  return page.evaluate(() => {
    const heading = getComputedStyle(document.querySelector('h1')!);
    let box: Element | null = document.querySelector('h1');
    while (box && getComputedStyle(box).backgroundColor === 'rgba(0, 0, 0, 0)') box = box.parentElement;
    return [heading.fontFamily.split(',')[0], heading.color, box ? getComputedStyle(box).backgroundColor : 'none'];
  });
}

const saved = (editor: Page) => editor.locator('.ap-save', { hasText: 'Visitors see it' }).waitFor();

/**
 * Give every page a font and colors of its own, then make them follow a new theme in Themes.
 * Returns how each page looks to a visitor before and after.
 */
export function followTheme(browser: Browser, bin: string): Promise<{ before: string[][]; after: string[][]; versions: string[] }> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    for (const page of pages) {
      const patch = Object.entries(OWN_LOOK).map(([prop, value]) => ({ op: 'set_style', id: page.id, prop, value }));
      await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${page.id}/changes`, { keep: true, patch });
    }
    const publish = async () => {
      const looks: string[][] = [];
      for (const page of pages) {
        await publishAndVisit(site, page);
        looks.push(await lookOf(visitor));
      }
      return looks;
    };
    const before = await publish();
    await editor.goto(`${base}/editor/?tab=Themes`);
    await editor.getByRole('combobox', { name: 'Font', exact: true }).selectOption({ label: 'Geometric sans' });
    await editor.getByLabel('Text color, hex value').fill('#e8f0f2');
    await editor.getByLabel('Paper color, hex value').fill('#10222b');
    await editor.getByRole('button', { name: 'Publish changes' }).click();
    await saved(editor);
    await editor.getByRole('button', { name: `Use the theme on ${pages.length} pages` }).click();
    await editor.getByText(`${pages.length} pages now follow the theme.`).waitFor();
    const after = await publish();
    const { versions } = await call<{ versions: { kind: string }[] }>(
      editor,
      'GET',
      `/api/editor/sites/${sites[0].id}/pages/${pages[0].id}/versions`,
    );
    return { before, after, versions: versions.map((version) => version.kind) };
  });
}

/**
 * Change the header and footer in Navigation, then use the menu on a phone without JavaScript.
 * Returns what the visitor saw at each step.
 */
export function phoneMenu(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, pages } = site;
    for (const page of pages) await publishAndVisit(site, page);
    await editor.goto(`${base}/editor/?tab=Navigation`);
    await editor.getByLabel('Header button label').fill('Book a visit');
    await editor.getByLabel('Header button destination', { exact: true }).fill('/studio');
    await editor.getByLabel('Footer text').fill('Open on weekdays.');
    await editor.getByRole('button', { name: 'Publish changes' }).click();
    await saved(editor);
    const context = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 390, height: 844 } });
    try {
      const phone = await context.newPage();
      const footer: Locator = phone.locator('.site-footer', { hasText: 'Open on weekdays.' });
      for (let i = 0; !(await footer.count()); i++) {
        if (i > 50) throw new Error('the footer was not published');
        await phone.goto(`${base}/`);
        await phone.waitForTimeout(100);
      }
      const menu = phone.getByRole('navigation', { name: 'Menu' });
      const steps: Record<string, unknown> = { first: await menu.isVisible() };
      await phone.getByRole('link', { name: 'Menu', exact: true }).press('Enter');
      steps.opened = await menu.getByRole('link').allTextContents();
      await menu.getByRole('link', { name: 'Close' }).click();
      steps.closed = await menu.isVisible();
      await phone.getByRole('link', { name: 'Menu', exact: true }).click();
      await menu.getByRole('link', { name: 'Work' }).click();
      await phone.waitForURL(/\/work\/?$/);
      steps.followed = [await phone.locator('h1').innerText(), await menu.isVisible()];
      const lost = await phone.goto(`${base}/no-such-page`);
      steps.lost = [lost?.status(), await phone.locator('.site-name').innerText()];
      return steps;
    } finally {
      await context.close();
    }
  });
}
