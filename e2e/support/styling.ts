// Dark mode, names, block styles, moments and movement, from the editor to the visitor.
import type { Browser, Page } from 'playwright-core';
import { publishAndVisit, withSite } from './parity.ts';

const online = (editor: Page) => editor.locator('.ap-save', { hasText: 'Visitors see it' }).waitFor();

const publishLook = async (editor: Page) => {
  await editor.getByRole('button', { name: 'Publish changes' }).click();
  await online(editor);
};

/** What a visitor sees of the first section, and how many scripts it took. */
const seen = (page: Page) =>
  page.evaluate(() => {
    const paper = getComputedStyle(document.documentElement).backgroundColor;
    const numbers = (css: string) => (css.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
    return {
      dark: numbers(paper).every((part) => part < 64),
      readable: Math.abs(numbers(getComputedStyle(document.querySelector('h1')!).color)[0] - numbers(paper)[0]) > 128,
      scripts: document.scripts.length,
    };
  });

/** Turn dark mode on, first as the device says and then with a switch in the header. */
export function darkMode(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    const visit = async (scheme: 'light' | 'dark', use?: (page: Page) => Promise<unknown>) => {
      const context = await browser.newContext({ colorScheme: scheme, viewport: { width: 1280, height: 800 } });
      try {
        const page = await context.newPage();
        await page.goto(`${base}/`);
        await use?.(page);
        return await seen(page);
      } finally {
        await context.close();
      }
    };
    const decide = async (label: string) => {
      await editor.goto(`${base}/editor/?tab=Themes`);
      await editor.getByRole('combobox', { name: 'Visitors see dark colors' }).selectOption({ label });
      await publishLook(editor);
    };
    await publishAndVisit(site, home);
    const before = await visit('dark');

    await decide('When their device is dark');
    await publishAndVisit(site, home);
    const device = { light: await visit('light'), dark: await visit('dark') };

    await decide('When their device is dark, or they choose it');
    // The whole answer can be read.
    await editor.setViewportSize({ width: 1440, height: 900 });
    const whole = await editor.getByRole('combobox', { name: 'Visitors see dark colors' }).evaluate((select: HTMLSelectElement) => {
      const { font, paddingLeft, paddingRight } = getComputedStyle(select);
      const pen = document.createElement('canvas').getContext('2d')!;
      pen.font = font;
      return pen.measureText(select.selectedOptions[0]!.text).width <= select.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight);
    });
    await editor.goto(`${base}/editor/?tab=Navigation`);
    await editor.getByRole('checkbox', { name: 'Light and dark' }).check();
    await publishLook(editor);
    await publishAndVisit(site, home);
    const chosen = await visit('dark', async (page) => {
      await page.getByRole('group', { name: 'Colors' }).getByRole('button', { name: 'Light', exact: true }).click();
      await page.reload();
      await page.getByRole('button', { name: 'Light', exact: true, pressed: true }).waitFor();
    });
    const { scripts, ...rest } = chosen;
    return { before, device, whole, chosen: { ...rest, withScript: scripts > 0 } };
  });
}

/** Make a block style from a button, rename a color, and change the style for every block with it. */
export function blockStyles(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    const publish = async () => {
      await editor.evaluate(() => (globalThis as { __gesso?: { flushPersist(): unknown } }).__gesso?.flushPersist());
      await publishAndVisit(site, home);
    };
    await editor.setViewportSize({ width: 1440, height: 900 });
    await editor.goto(`${base}/editor/?page=${home.id}#design`);
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    await canvas.getByRole('link', { name: 'See the work' }).click();
    const all = editor.getByRole('button', { name: /^All settings/ });
    if ((await all.getAttribute('aria-expanded')) !== 'true') await all.click();
    await editor.getByRole('combobox', { name: 'Other moments' }).selectOption({ label: 'Pressed' });
    await editor.getByLabel('Opacity').first().fill('0.4');
    await editor.getByRole('button', { name: 'Normal', exact: true }).click();
    await editor.getByRole('button', { name: 'Make a block style from this block' }).click();
    await editor.getByPlaceholder('Such as Card').fill('Call');
    await editor.keyboard.press('Enter');
    await editor.getByRole('button', { name: 'Take “Call” off' }).waitFor();

    await canvas.locator('section').first().click({ position: { x: 5, y: 5 } });
    await editor.locator('.d-more summary', { hasText: 'Movement' }).click();
    await editor.getByRole('combobox', { name: 'Comes into view' }).selectOption({ label: 'rises' });
    await publish();
    const button = visitor.getByRole('link', { name: 'See the work' });
    const lookOf = () => button.evaluate((link) => getComputedStyle(link).borderTopLeftRadius);
    const before = await lookOf();
    await button.hover();
    await visitor.mouse.down();
    const pressed = await button.evaluate((link) => getComputedStyle(link).opacity);
    await visitor.mouse.move(0, 0);
    await visitor.mouse.up();
    const moves = () => visitor.evaluate(() => document.getAnimations().length);
    const moving = await moves();
    await visitor.emulateMedia({ reducedMotion: 'reduce' });
    const still = await moves();
    await visitor.emulateMedia({ reducedMotion: null });
    const page = await visitor.content();

    await editor.goto(`${base}/editor/?tab=Themes`);
    await editor.getByRole('button', { name: 'Rename Accent' }).click();
    await editor.getByLabel('Name of Accent').fill('Brick');
    await editor.keyboard.press('Tab');
    await publishLook(editor);
    await publish();
    const renamed = (await visitor.content()) === page;

    await editor.goto(`${base}/editor/?tab=Themes`);
    await editor.getByRole('tab', { name: 'Block styles' }).click();
    const style = editor.getByRole('button', { name: /^Call/ });
    const count = await style.locator('small').innerText();
    await style.click();
    // The controls above the values stand beside or below each other.
    const over = await editor.locator('.look-when').first().evaluate((row) => {
      const all = [...row.querySelectorAll('button, select')].map((el) => el.getBoundingClientRect()).filter(({ width }) => width);
      return all.some((a, at) => all.slice(at + 1).some((b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1));
    });
    await editor.locator('summary', { hasText: 'Border' }).click();
    await editor.getByLabel('Radius', { exact: true }).fill('12');
    await publishLook(editor);
    await publish();
    return { before, after: await lookOf(), pressed, moving, still, renamed, count: count.trim(), over };
  });
}
