// Pictures side by side, a callout, text that folds out and a button: written in an article, and read by a visitor.
import type { Browser, Page } from 'playwright-core';
import { drafts } from './releases.ts';
import { button } from './screens.ts';
import { call, publishAndVisit, withSite } from './parity.ts';

type Look = (page: Page, name: string) => Promise<unknown>;

const photo = (page: Page, colour: string) =>
  page.evaluate(async (colour) => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 900, height: 500 });
    const draw = canvas.getContext('2d')!;
    draw.fillStyle = colour;
    draw.fillRect(0, 0, 900, 500);
    const form = new FormData();
    form.append('file', await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), 'image/png')), `photo-${colour.slice(1)}.png`);
    const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
    await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form });
  }, colour);

export function writeParts(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, visitor } = site;
    const posts = await drafts(site);
    for (const colour of ['#b45309', '#15803d', '#1d4ed8']) await photo(editor, colour);
    const { id } = await posts.write(editor, 'Our bakery');
    await editor.setViewportSize({ width, height: 900 });
    await editor.goto(`${base}/editor/?collection=${posts.posts}&item=${id}`);
    const text = editor.locator('.item-body .ProseMirror');
    await text.click();
    await editor.keyboard.press('ControlOrMeta+End');
    const type = (words: string) => editor.keyboard.type(words);
    const press = (key: string) => editor.keyboard.press(key);

    await type('\n/callout');
    await look(editor, `parts-menu-${width}`);
    await press('Enter');
    await type('We close at noon.');
    await editor.getByRole('button', { name: /^What the callout is for/ }).click();
    await look(editor, `parts-callout-${width}`);
    await editor.getByRole('menuitemradio', { name: 'Warning' }).click();
    // An empty line at the end of a callout or a fold leads out of it.
    await type('\n\n/fold');
    await press('Enter');
    await type('How long does bread keep?\nThree days.\n\n/button');
    await press('Enter');
    await editor.getByLabel('Text to show').waitFor();
    await look(editor, `parts-button-${width}`);
    await editor.getByLabel('Link to').fill('example.org/order');
    await editor.getByLabel('Text to show').fill('Order bread');
    await button(editor, 'Add button').click();
    await press('ControlOrMeta+End');
    await type('/gallery');
    await press('Enter');
    const asked = editor.getByRole('dialog');
    await asked.waitFor();
    const photos = asked.getByRole('button', { name: /photo/ });
    for (let i = 0; i < 3; i++) await photos.nth(i).click();
    await look(editor, `parts-choose-${width}`);
    await button(asked, 'Done').click();
    await text.locator('[data-gallery] img').nth(2).waitFor();
    await text.locator('[data-gallery] img').first().click();
    await look(editor, `parts-gallery-${width}`);
    // Its tools are wider than one picture of three: under it, and over the text only.
    const tools = await editor.evaluate(() => {
      const [bar, picture, words] = ['.rt-tools', '[data-gallery] img', '.item-body .ProseMirror'].map((one) => document.querySelector(one)!.getBoundingClientRect());
      return { clear: bar!.top >= picture!.bottom || bar!.bottom <= picture!.top, inside: bar!.left >= (innerWidth < 600 ? 8 : words!.left - 1) };
    });

    await editor.locator('.save-state').getByText('Saved', { exact: true }).waitFor();
    const { data } = await call<{ data: { body: string } }>(editor, 'GET', `/api/editor/items/${id}`);
    await call(editor, 'POST', `/api/editor/items/${id}/publish`, {});
    await visitor.setViewportSize({ width, height: 900 });
    for (let i = 0; (await visitor.goto(`${base}/blog/our-bakery/`))?.status() !== 200; i++) {
      if (i > 50) throw new Error('the post was not published');
      await visitor.waitForTimeout(100);
    }
    await visitor.locator('summary').click();
    await look(visitor, `parts-read-${width}`);
    const across = await visitor.locator('[data-gallery]').evaluate((el) => getComputedStyle(el).gridTemplateColumns.split(' ').length);
    const read = {
      across,
      fits: await visitor.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
      note: await visitor.getByRole('note').innerText(),
      answer: await visitor.getByText('Three days.').isVisible(),
      leads: await visitor.getByRole('link', { name: 'Order bread' }).getAttribute('href'),
      scripts: await visitor.locator('script[src]').count(),
    };
    return { body: data.body.replace(/<img [^>]*>/g, '<img>'), read, tools };
  });
}

/** The same on a page: written in place, and measured there and online. */
export function partsOnPage(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blank', async (site) => {
    const { base, editor, visitor, pages } = site;
    const { site: siteId } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites').then(({ sites }) => ({ site: sites[0]!.id }));
    for (const colour of ['#b45309', '#15803d', '#1d4ed8']) await photo(editor, colour);
    const { items } = await call<{ items: { src: string }[] }>(editor, 'GET', '/api/editor/media');
    const home = pages.find((page) => !page.slug)!;
    const { root } = await call<{ root: { id: string } }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    const id = '01J00000000000000000000T0P';
    const html = '<p>Our bread</p><details><summary>How long does it keep?</summary><p>Three days.</p></details>' +
      '<p data-button="outline"><a href="https://example.org/order">Order</a></p>' +
      `<ul data-gallery="2">${items.map(({ src }) => `<li><figure><img src="${src}" alt=""></figure></li>`).join('')}</ul>`;
    await call(editor, 'POST', `/api/editor/sites/${siteId}/pages/${home.id}/changes`, {
      keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node: { id, kind: 'text', props: { text: html, rich: true }, style: {}, children: [] } }],
    });
    await editor.setViewportSize({ width, height: 1000 });
    await editor.goto(`${base}/editor/?page=${home.id}`);
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    // The words begin where they were clicked: at their end.
    await canvas.getByText('Our bread').dblclick({ position: { x: 200, y: 10 } });
    const text = canvas.getByRole('textbox', { name: 'Text of this block' });
    await text.waitFor();
    await editor.keyboard.type('\n/callout');
    await editor.keyboard.press('Enter');
    await editor.keyboard.type('Bring a bag.');
    await look(editor, `parts-page-${width}`);
    await text.locator('[data-gallery] img').first().click();
    await look(editor, `parts-page-gallery-${width}`);
    await editor.keyboard.press('Escape');
    await editor.keyboard.press('Escape');
    await text.waitFor({ state: 'detached' });
    await editor.locator('.save-state[data-state=saved]').waitFor({ state: 'attached' });
    await editor.waitForTimeout(600);
    const styles = (el: Element) =>
      ['[data-tone]', 'details', '[data-button] > a', '[data-gallery]'].map((one) => {
        const { display, padding, borderRadius, backgroundColor, color } = getComputedStyle(el.querySelector(one)!);
        return { one, display, padding, borderRadius, backgroundColor, color };
      });
    const drawn = await canvas.locator('.gesso-rich').first().evaluate(styles);
    await look(editor, `parts-page-left-${width}`);
    const now = await call<{ root: { children: { id: string; props: { text: string } }[] } }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    await publishAndVisit(site, home);
    const online = await visitor.locator('.gesso-rich').first().evaluate(styles);
    return { canvas: drawn, online, written: now.root.children.find((one) => one.id === id)!.props.text };
  });
}
