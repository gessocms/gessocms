// Whole blocks on the canvas: one more of them, moving, taking away, copies, pictures and the keyboard.
import type { Browser, FrameLocator, Locator, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { payload } from './samples.ts';
import { addHere, button, join, PASSWORD, type Editor } from './screens.ts';

export type Block = { id: string; kind: string; props: Record<string, unknown>; style?: Record<string, string>; children: Block[] };

export const siteId = async (editor: Page) =>
  (await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id;

/** The page as the editor has it now. */
export const treeOf = (editor: Page) =>
  editor.evaluate(() => (globalThis as unknown as Editor).__gesso.store.getState().page!.root as unknown as Block);
export const saved = (editor: Page) => editor.evaluate(() => (globalThis as unknown as Editor).__gesso.flushPersist());

export const all = (root: Block): Block[] => [root, ...root.children.flatMap(all)];
export const wordsOf = ({ props }: Block) => String(props.text ?? props.label ?? '').replace(/<[^>]*>/g, '');
const holding = (root: Block, words: string, kind?: string) =>
  all(root).filter((block) => all(block).some((each) => wordsOf(each) === words) && (!kind || block.kind === kind)).at(-1)!;

export const canvasOf = (editor: Page): FrameLocator => editor.frameLocator('iframe[title="Page canvas"]');
export const blockAt = (editor: Page, id: string): Locator => canvasOf(editor).locator(`#page [data-node-id="${id}"]`);

export async function openEditor(editor: Page, base: string, id: string, more = ''): Promise<void> {
  await editor.goto(`${base}/editor/?page=${id}${more}`);
  await canvasOf(editor).locator('#page [data-node-id]').first().waitFor({ state: 'attached' });
  await canvasOf(editor).locator('#hands').waitFor({ state: 'attached' });
}

/** Say what the prices and the lines of each are called, as a ready-made section does. */
async function nameEntries(site: Site): Promise<string> {
  const { editor, pages } = site;
  const home = pages.find((page) => !page.slug)!;
  const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`);
  const cards = [holding(root, 'Small', 'container'), holding(root, 'Team', 'container')];
  const plans = all(root).find((block) => block.children.some(({ id }) => id === cards[0].id))!;
  const lists = cards.map((card) => card.children.find((box) => box.kind === 'container' && box.children.length > 2)!);
  const named = (id: string, word: string) => ({ op: 'set', id, prop: 'repeats', value: word });
  await call(editor, 'POST', `/api/editor/sites/${await siteId(editor)}/pages/${home.id}/changes`, {
    keep: true,
    patch: [named(plans.id, 'price'), ...lists.map(({ id }) => named(id, 'line'))],
  });
  return home.id;
}

/** Click into a text and put the cursor behind its last letter, which every system has another key for. */
export async function writeAtEnd(editor: Page, id: string): Promise<void> {
  const el = blockAt(editor, id);
  await el.dblclick({ position: { x: 6, y: 8 } });
  await el.and(canvasOf(editor).locator('[contenteditable]')).evaluate((node) => {
    getSelection()!.selectAllChildren(node);
    getSelection()!.collapseToEnd();
  });
}

const looks = (el: Locator) =>
  el.evaluate((node) => {
    const style = getComputedStyle(node);
    return ['fontSize', 'fontWeight', 'color', 'padding', 'margin', 'borderTop', 'lineHeight', 'display'].map((key) => style[key as 'color']).join('|');
  });

/** One more line with Enter, one more price with its button, and nothing where Enter could only guess. */
export function oneMore(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'product-launch', async (site) => {
    const { base, editor } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = await nameEntries(site);
    await openEditor(editor, base, home);
    const steps: Record<string, unknown> = {};
    const count = async () => all(await treeOf(editor)).length;
    const before = await count();

    // The amount is no list of lines, and neither is the name of a price.
    for (const words of ['$8', 'Team']) {
      const at = all(await treeOf(editor)).find((block) => wordsOf(block) === words)!;
      await writeAtEnd(editor, at.id);
      await editor.keyboard.press('Enter');
      await editor.waitForTimeout(150);
      await editor.keyboard.type('!');
      await editor.waitForTimeout(150);
      steps[words] = [(await count()) - before, wordsOf(all(await treeOf(editor)).find(({ id }) => id === at.id)!)];
      await editor.keyboard.press('Backspace');
      await editor.keyboard.press('Escape');
      await editor.waitForTimeout(150);
    }

    // A line of what a price includes: two actions, and it looks like the one above it.
    const team = holding(await treeOf(editor), 'Team', 'container');
    const lines = team.children.find((box) => box.props.repeats === 'line')!;
    await writeAtEnd(editor, lines.children.at(-1)!.id);
    await editor.keyboard.press('Enter');
    const line = canvasOf(editor).locator(`[data-node-id="${lines.id}"] > [contenteditable]`);
    await line.and(canvasOf(editor).locator(':empty, :has(> br:only-child)')).waitFor();
    if (shots) await editor.screenshot({ path: `${shots}/line.png` });
    await editor.keyboard.type('Support by phone');
    await editor.waitForTimeout(200);
    const now = (await treeOf(editor));
    const list = all(now).find(({ id }) => id === lines.id)!;
    steps.line = [list.children.length - lines.children.length, wordsOf(list.children.at(-1)!)];
    steps.alike = (await looks(blockAt(editor, list.children[1].id))) === (await looks(blockAt(editor, list.children.at(-2)!.id)));
    // An empty line ends the list instead of adding another one.
    await editor.keyboard.press('Enter');
    await editor.waitForTimeout(200);
    await editor.keyboard.press('Enter');
    await editor.waitForTimeout(200);
    steps.empty = all(await treeOf(editor)).find(({ id }) => id === lines.id)!.children.length - lines.children.length;
    await editor.keyboard.press('Escape');

    // Another price, with the button that says so.
    const more = canvasOf(editor).getByRole('button', { name: 'Add another price' }).first();
    // Over a line it offers one more line, and over the rest of the card one more price.
    await blockAt(editor, team.children[0].id).hover();
    if (shots) await editor.screenshot({ path: `${shots}/price-before.png` });
    await more.click();
    await editor.waitForTimeout(300);
    await editor.keyboard.type('Studio');
    await editor.waitForTimeout(200);
    if (shots) await editor.screenshot({ path: `${shots}/price-after.png` });
    const plans = all(await treeOf(editor)).find((block) => block.props.repeats === 'price')!;
    const copy = plans.children.at(-1)!;
    steps.price = [plans.children.length, all(copy).map(wordsOf).filter(Boolean)];

    // Visitors get what is written, and not the words to come.
    await saved(editor);
    const undone = await count();
    await editor.keyboard.press('Escape');
    await canvasOf(editor).locator('#hands .keys').press('ControlOrMeta+z');
    await editor.waitForTimeout(200);
    steps.undo = (await count()) <= undone;
    return steps;
  });
}

/** A photo as a camera would name it. */
export async function photo(editor: Page, name: string, hue: number) {
  const data = await editor.evaluate(async (hue) => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 600, height: 400 });
    const draw = canvas.getContext('2d')!;
    draw.fillStyle = `hsl(${hue} 50% 55%)`;
    draw.fillRect(0, 0, 600, 400);
    return canvas.toDataURL('image/png').split(',')[1];
  }, hue);
  return payload(name, 'image/png', Buffer.from(data, 'base64'));
}

/** Let go of files over an element of the canvas, or paste them. */
const bring = async (el: Locator, how: 'drop' | 'paste', files: Awaited<ReturnType<typeof photo>>[]) =>
  el.evaluate((node, { how, files }) => {
    const held = new DataTransfer();
    for (const { name, type, data } of files) held.items.add(new File([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], name, { type }));
    const more = { bubbles: true, cancelable: true };
    if (how === 'paste') node.dispatchEvent(new ClipboardEvent('paste', { ...more, clipboardData: held }));
    else for (const kind of ['dragover', 'drop']) node.dispatchEvent(new DragEvent(kind, { ...more, dataTransfer: held }));
  }, { how, files: files.map(({ name, mimeType, buffer }) => ({ name, type: mimeType, data: buffer.toString('base64') })) });

/** Choose, drop and paste a picture: it goes up, stands in its place and asks for its description. */
export function placePictures(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = pages.find((page) => !page.slug)!;
    await openEditor(editor, base, home.id);
    const steps: Record<string, unknown> = {};
    const pictures = async () => all(await treeOf(editor)).filter(({ kind }) => kind === 'image');
    const first = (await pictures()).length;

    // Add, choose the block, choose the file: it is on the page.
    await (await addHere(editor)).locator('.quick-row').filter({ has: editor.getByText('Picture', { exact: true }) }).click();
    const chooser = editor.getByRole('dialog', { name: 'Choose a picture' });
    if (shots) await chooser.waitFor(), await editor.waitForTimeout(300), await editor.screenshot({ path: `${shots}/choose.png` });
    steps.buttons = await chooser.getByRole('button', { name: 'Upload', exact: true }).count();
    await chooser.getByLabel('Files to upload').setInputFiles(await photo(editor, 'counter.png', 20));
    const words = editor.locator('.describe').getByRole('textbox');
    await words.waitFor();
    if (shots) await editor.waitForTimeout(300), await editor.screenshot({ path: `${shots}/describe.png` });
    steps.focused = await words.evaluate((el) => el === document.activeElement);
    await editor.keyboard.type('The counter of the shop');
    await editor.keyboard.press('Enter');
    await words.waitFor({ state: 'detached' });
    const now = await pictures();
    const made = now.find(({ props }) => props.alt === 'The counter of the shop')!;
    steps.chosen = [now.length - first, typeof made.props.src];

    // A file from the desktop on that picture takes its place. On a text it goes below.
    await bring(blockAt(editor, made.id), 'drop', [await photo(editor, 'door.png', 200)]);
    await words.waitFor();
    await editor.locator('.describe').getByRole('checkbox', { name: 'Only decoration' }).check();
    steps.disabled = await words.isDisabled();
    await button(editor, 'Done').click();
    await words.waitFor({ state: 'detached' });
    const changed = (await pictures()).find(({ id }) => id === made.id)!;
    steps.dropped = [(await pictures()).length - first, changed.props.src !== made.props.src, changed.props.alt, changed.props.decorative];

    await blockAt(editor, made.id).click();
    await bring(canvasOf(editor).locator('body'), 'paste', [await photo(editor, 'shelf.png', 100)]);
    await words.waitFor();
    await editor.keyboard.press('Escape');
    steps.pasted = ((await pictures()).find(({ id }) => id === made.id)!.props.src) !== changed.props.src;

    // Another kind of file says so and changes nothing.
    await bring(blockAt(editor, made.id), 'drop', [payload('Menu.pdf', 'application/pdf', '%PDF-1.4')]);
    steps.other = await editor.locator('.notice').innerText();

    await saved(editor);
    await call(editor, 'POST', `/api/editor/pages/${home.id}/publish`);
    await visitor.goto(`${base}/`);
    steps.published = await visitor.locator('img').count() > first;
    return steps;
  });
}

/** Move, copy, cut, paste and remove blocks with the pointer and with the keyboard, and take it back. */
export function moveBlocks(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'product-launch', async (site) => {
    const { base, editor } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = await nameEntries(site);
    await openEditor(editor, base, home);
    const steps: Record<string, unknown> = {};
    const keys = canvasOf(editor).locator('#hands .keys');
    const bar = canvasOf(editor).getByRole('toolbar');
    const titles = async () => {
      const box = all(await treeOf(editor)).find((block) => block.children.length === 3 && block.children.every(({ children }) => children.some(({ kind }) => kind === 'heading')))!;
      return box.children.map((card) => wordsOf(card.children.find(({ kind }) => kind === 'heading')!));
    };
    const settle = () => editor.waitForTimeout(200);
    const undo = async () => (await keys.focus(), await editor.keyboard.press('ControlOrMeta+z'), await settle());
    const start = await titles();
    const cards = all(await treeOf(editor)).find((block) => block.children.length === 3 && block.children.every(({ children }) => children.some(({ kind }) => kind === 'heading')))!.children;

    // With the grip, to the other end of its row. The place it goes to shows on the way.
    const pick = (id: string) => editor.evaluate((id) => (globalThis as unknown as { __gesso: { store: { select(id: string): void } } }).__gesso.store.select(id), id);
    await pick(cards[0].id);
    await bar.waitFor();
    await settle();
    const grip = (await bar.locator('.grip').boundingBox())!;
    const last = (await blockAt(editor, cards[2].id).boundingBox())!;
    await editor.mouse.move(grip.x + 8, grip.y + 8);
    await editor.mouse.down();
    await editor.mouse.move(last.x + last.width / 2, last.y + 30, { steps: 8 });
    await editor.mouse.move(last.x + last.width - 20, last.y + 40, { steps: 4 });
    await settle();
    steps.line = await canvasOf(editor).locator('#hands .place').isVisible();
    if (shots) await editor.screenshot({ path: `${shots}/drag.png` });
    await editor.mouse.up();
    await settle();
    steps.dragged = (await titles()).map((title) => start.indexOf(title));
    await undo();
    steps.undone = (await titles()).map((title) => start.indexOf(title));

    // The same with keys: down the page to the block, then in its order.
    await pick(cards[0].id);
    await settle();
    await keys.focus();
    await editor.keyboard.press('Alt+ArrowDown');
    await settle();
    steps.keys = (await titles()).map((title) => start.indexOf(title));
    steps.said = await canvasOf(editor).locator('#hands .said').innerText();
    await editor.keyboard.press('Tab');
    await editor.keyboard.press('ArrowRight');
    steps.toolbar = await bar.locator(':focus').getAttribute('aria-label');
    await editor.keyboard.press('Escape');
    // With the block out of view its tools are too, and Tab still leads on.
    await canvasOf(editor).locator('html').evaluate((html) => html.scrollTo(0, html.scrollHeight));
    await settle();
    await editor.keyboard.press('Tab');
    steps.leaves = await keys.evaluate((el) => (el.getRootNode() as ShadowRoot).activeElement !== el);
    await undo();

    // Copy and paste, then cut.
    await pick(cards[0].id);
    await settle();
    await keys.focus();
    await editor.keyboard.press('ControlOrMeta+c');
    await settle();
    await editor.keyboard.press('ControlOrMeta+v');
    await settle();
    const grid = async () => all(await treeOf(editor)).find(({ children }) => children.some(({ id }) => id === cards[2].id))!;
    const after = await grid();
    steps.pasted = [after.children.length, new Set(all(after).map(({ id }) => id)).size === all(after).length];
    await editor.keyboard.press('ControlOrMeta+x');
    await settle();
    steps.cut = (await grid()).children.length;
    await editor.keyboard.press('Delete');
    await settle();
    steps.removed = (await grid()).children.length;
    await editor.locator('.notice').getByRole('button', { name: 'Undo' }).last().click();
    await settle();
    steps.back = (await grid()).children.length;

    // Somebody who may not change the design keeps the design, and can write one more.
    await saved(editor);
    const writer = await join(browser, site, 'editor', 'Wim Writer', 1440);
    await button(writer, 'I’ve saved my key').click().catch(() => {});
    await openEditor(writer, base, home);
    await writer.evaluate((id) => (globalThis as unknown as { __gesso: { store: { select(id: string): void } } }).__gesso.store.select(id), cards[1].children[0].id);
    await settle();
    const theirs = canvasOf(writer).getByRole('toolbar');
    steps.writer = await theirs.getByRole('button').evaluateAll((all) => all.map((b) => b.getAttribute('aria-label')));
    await writer.context().close();
    return steps;
  });
}

/** From New page to the first words, and on the page only what was written. */
export function startPage(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor } = site;
    const steps: Record<string, unknown> = {};
    await editor.setViewportSize({ width: 1440, height: 900 });
    const make = async (title: string) => {
      await editor.getByLabel('Page title').fill(title);
      await button(editor, 'Create').click();
      await canvasOf(editor).locator('#page [contenteditable]:focus').waitFor();
    };
    // From the first screen, and from the menu of a page that is open.
    await editor.goto(`${base}/editor/?tab=Pages`);
    await button(editor, 'New page').click();
    await make('Opening hours');
    if (shots) await editor.waitForTimeout(300), await editor.screenshot({ path: `${shots}/new-page.png` });
    await editor.keyboard.type('Every day from nine to six.');
    await editor.waitForTimeout(200);
    const id = new URL(editor.url()).searchParams.get('page')!;
    steps.address = new URL(editor.url()).search === `?page=${id}`;
    await saved(editor);
    steps.written = all(await treeOf(editor)).map(wordsOf).filter(Boolean);
    await editor.keyboard.press('Escape');
    await button(editor, 'Menu').click();
    await button(editor, 'New page').click();
    await make('Prices');
    const empty = new URL(editor.url()).searchParams.get('page')!;
    steps.other = empty !== id;
    await editor.keyboard.press('Escape');
    for (const page of [id, empty]) await call(editor, 'POST', `/api/editor/pages/${page}/publish`);
    // A text without words is not on the page.
    steps.visitors = [];
    for (const slug of ['opening-hours', 'prices']) {
      await visitor.goto(`${base}/${slug}/`);
      (steps.visitors as unknown[]).push((await visitor.locator('body').innerText()).includes('nine to six'));
    }
    return steps;
  });
}

/** Click something that is written elsewhere, and get to where that is. */
export function goWhereItIsWritten(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const steps: Record<string, unknown> = {};
    const withPosts = [];
    for (const page of pages) {
      const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${page.id}`);
      if (all(root).some(({ kind }) => kind === 'collection-list')) withPosts.push(page.id);
    }
    await openEditor(editor, base, withPosts[0]);
    const canvas = canvasOf(editor);
    const bar = canvas.getByRole('toolbar');

    // A post in a list: its own words are in the post, whichever one it is.
    const second = canvas.locator('#page [data-item]').nth(1);
    const item = await second.getAttribute('data-item');
    await second.locator('h1, h2, h3, p, a').first().click();
    const open = bar.getByRole('button').first();
    await open.waitFor();
    steps.first = await open.innerText();
    steps.says = await open.getAttribute('title');
    if (shots) await editor.screenshot({ path: `${shots}/post.png` });
    await open.click();
    await editor.locator('.item-title textarea').waitFor();
    steps.post = new URL(editor.url()).searchParams.get('item') === item;

    // The menu of the site.
    await openEditor(editor, base, withPosts[0]);
    await canvas.locator('header').first().click({ position: { x: 5, y: 5 } });
    const menu = canvas.locator('#lock-open');
    steps.menu = await menu.innerText();
    await menu.click();
    await editor.waitForURL('**/editor/?tab=Navigation&at=header');

    // A shared part says how far an edit goes.
    const here = `/api/editor/sites/${await siteId(editor)}`;
    const text = { id: '01HSTVD10AAAAAAAAAAAAAAAC1', kind: 'text', props: { text: 'Main street 4' }, style: {}, children: [] };
    const node = { id: '01HSTVD10AAAAAAAAAAAAAAAC2', kind: 'section', props: {}, style: {}, children: [text] };
    const { id: part } = await call<{ id: string }>(editor, 'POST', `${here}/parts`, { name: 'Address', node });
    const uses = [];
    for (const title of ['Visit', 'Contact us']) {
      const page = await call<{ id: string; root: Block }>(editor, 'POST', '/api/editor/pages', { title, slug: title.toLowerCase().replace(' ', '-') });
      const place = { id: `01HSTVD10AAAAAAAAAAAAAAAD${uses.length}`, kind: 'part', props: { part }, style: {}, children: [] };
      await call(editor, 'POST', `${here}/pages/${page.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: page.root.id, index: 1, node: place }] });
      uses.push(page.id);
    }
    await openEditor(editor, base, uses[0]);
    await canvas.getByText('Main street 4').click();
    await editor.locator('.part-fields .d-note').getByText('Used on 2 pages.').waitFor();
    steps.used = true;
    if (shots) await editor.screenshot({ path: `${shots}/part.png` });
    await bar.getByRole('button', { name: 'Edit the shared part' }).click();
    const reach = editor.locator('.sample-bar');
    await reach.getByText('Changes on 2 pages').waitFor();
    steps.reach = (await reach.innerText()).replace(/\s+/g, ' ');
    if (shots) await editor.waitForTimeout(500), await editor.screenshot({ path: `${shots}/part-page.png` });
    return steps;
  });
}

/** Get from a public page to the same page in the editor, signed out at first. */
export function editFromOutside(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, visitor, pages } = site;
    const steps: Record<string, unknown> = {};
    const home = pages.find((page) => !page.slug)!;
    await editor.setViewportSize({ width: 1440, height: 900 });
    await openEditor(editor, base, home.id);
    await button(editor, 'Publish').click();
    const review = editor.getByRole('dialog', { name: 'Put this page online' });
    await button(review, 'Publish').click();
    const card = editor.locator('.live-card', { hasText: 'Published.' });
    await card.waitFor();
    // The address of the editor stands in Settings. Nobody needs it right after publishing.
    steps.card = (await card.innerText()).includes('/editor');
    if (shots) await card.screenshot({ path: `${shots}/live-card.png` });
    const post = '/blog/the-list-on-the-fridge/';
    // Texts of the example wait until somebody wants them online.
    for (const { id, slug } of (await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${await siteId(editor)}/collections`)).collections) {
      if (slug !== 'posts') continue;
      const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${id}/items`);
      for (const item of items) await call(editor, 'POST', `/api/editor/items/${item.id}/publish`, {});
    }
    const html = await (await fetch(base + post)).text();
    steps.trace = /\/editor|\?edit/.test(html);
    await visitor.goto(base + post);
    const title = await visitor.locator('h1').first().innerText();

    const writer = await join(browser, site, 'editor', 'Edda Editor');
    try {
      await button(writer, 'I\u2019ve saved my key').click();
      await writer.locator('.site-nav').waitFor();
      await writer.context().clearCookies();
      await writer.goto(`${base}${post}?edit`);
      const other = button(writer, 'Use email and password');
      const email = writer.getByLabel('Email');
      await other.or(email).first().waitFor();
      if (await other.isVisible()) await other.click();
      await email.fill('editor@gesso.test');
      await writer.getByLabel('Password', { exact: true }).fill(PASSWORD);
      await button(writer, 'Sign in').click();
      await writer.locator('.item-title textarea').waitFor();
      steps.post = (await writer.locator('.item-title textarea').inputValue()) === title;
      // Signed in, it takes one step.
      await writer.goto(`${base}/?edit`);
      await canvasOf(writer).locator('#page [data-node-id]').first().waitFor();
      steps.home = new URL(writer.url()).search === `?page=${home.id}`;
      await writer.goto(`${base}/nothing-here/?edit`);
      await writer.waitForURL('**/editor/?tab=Pages');
      steps.nothing = true;
    } finally {
      await writer.context().close();
    }

    // The way in that works on every host stands in Settings too.
    await editor.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await editor.goto(`${base}/editor/?tab=Site%20settings`);
    const settings = editor.locator('.editor-address');
    await settings.getByRole('button').click();
    await settings.getByText('Copied').waitFor();
    steps.copied = (await editor.evaluate(() => navigator.clipboard.readText())) === `${base}/editor/`;
    if (shots) await settings.scrollIntoViewIfNeeded(), await editor.screenshot({ path: `${shots}/address.png` });
    return steps;
  });
}

/** What somebody types the moment a block or a section stands on the page takes the place of its sample words. */
export function typeAtOnce(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const contact = pages.find(({ slug }) => slug === 'contact')!.id;
    const typed = 'Is it open on Monday?';
    const written: Record<string, string> = {};
    const add = async (name: string, choose: () => Promise<void>) => {
      await openEditor(editor, base, contact);
      const before = new Set(all(await treeOf(editor)).map(({ id }) => id));
      await choose();
      await editor.frameLocator('.canvas-frame').locator('#page [contenteditable]:focus').waitFor();
      await editor.keyboard.type(typed);
      const now = async () => all(await treeOf(editor)).filter(({ id }) => !before.has(id)).map(wordsOf).find(Boolean) ?? '';
      // The words cross from the window of the canvas.
      for (let tries = 0; tries < 20 && (await now()) !== typed; tries++) await editor.waitForTimeout(50);
      written[name] = await now();
    };
    for (const name of ['Text', 'Heading', 'Button', 'Link', 'Fold-out text', 'Formatted text']) {
      await add(name, async () => {
        await (await addHere(editor)).locator('.quick-row').filter({ has: editor.locator('strong', { hasText: new RegExp(`^${name}$`) }) }).click();
      });
    }
    await add('Questions', async () => {
      await button(editor, 'Add a section').click();
      await editor.getByRole('dialog').getByRole('button', { name: /^Questions/ }).click();
    });
    return Object.entries(written).filter(([, words]) => words !== typed);
  });
}

/** Ctrl or Cmd with Enter leads from the page to the button that puts it online: from a block, and from a text that is being written. */
export function toPublish(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const publish = button(editor, 'Publish');
    const led = async () => {
      await editor.keyboard.press('ControlOrMeta+Enter');
      const there = () => publish.evaluate((el) => el === document.activeElement);
      for (let step = 0; step < 20 && !(await there()); step++) await editor.waitForTimeout(50);
      return there();
    };
    await openEditor(editor, base, pages.find((page) => !page.slug)!.id);
    const heading = all(await treeOf(editor)).find(({ kind }) => kind === 'heading')!;
    await blockAt(editor, heading.id).click();
    const block = await led();
    await writeAtEnd(editor, heading.id);
    const text = await led();
    return { block, text };
  });
}

/**
 * Selects one block after another on two pages, in both modes and at three widths, the narrowest with a finger,
 * and presses in the middle of every tool that shows. Tells which of them something else covers, and how many were tried.
 */
export function hitEveryTool(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor: desk, pages }) => {
    const covered: string[] = [];
    const tried: Record<string, number> = {};
    const phone = await browser.newContext({
      viewport: { width: 390, height: 844 }, hasTouch: true, storageState: await desk.context().storageState(),
      // Firefox knows touch, and no phones.
      ...(browser.browserType().name() === 'firefox' ? {} : { isMobile: true }),
    });
    await phone.route((url) => url.hostname !== 'localhost', (route) => route.abort());
    const hand = await phone.newPage();
    try {
      for (const [width, height] of [[1440, 900], [768, 1024], [390, 844]]) {
        const editor = width === 390 ? hand : desk;
        if (editor === desk) await editor.setViewportSize({ width, height });
        for (const mode of ['edit', 'design']) {
          for (const page of pages.filter(({ slug }) => !slug || slug === 'prices')) {
            await openEditor(editor, base, page.id, `#${mode}`);
            for (const { id, kind } of all(await treeOf(editor)).slice(1)) {
              await editor.evaluate((id) => (globalThis as unknown as { __gesso: { store: { select(id: string): void } } }).__gesso.store.select(id), id);
              await editor.waitForTimeout(80);
              const tools = await canvasOf(editor).locator('#hands').evaluate((host) => {
                const root = host.shadowRoot!;
                // On the edge itself, rounding decides what is there.
                const inside = (at: number, size: number) => at > 1 && at < size - 1;
                return [...root.querySelectorAll('button')].flatMap((tool) => {
                  const box = tool.getBoundingClientRect();
                  const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
                  if (!box.width || getComputedStyle(tool).visibility === 'hidden' || !inside(x, innerWidth) || !inside(y, innerHeight)) return [];
                  const top = document.elementFromPoint(x, y);
                  const hit = top === host ? root.elementFromPoint(x, y)?.closest('button') : top;
                  return [{ name: tool.getAttribute('aria-label') || tool.textContent, hit: hit === tool }];
                });
              });
              const at = `${width} ${mode} ${page.slug || 'home'}`;
              tried[at] = (tried[at] ?? 0) + tools.length;
              for (const { name } of tools.filter(({ hit }) => !hit)) covered.push(`${at} ${kind}: ${name}`);
            }
          }
        }
      }
    } finally {
      await phone.close();
    }
    return { covered, tried };
  });
}

/** A table is filled by clicking one cell after the other, and with Tab. */
export function fillTable(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = pages.find((page) => !page.slug)!;
    const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    let n = 0;
    const fresh = () => `7${String(++n).padStart(25, '0')}`;
    const cell = (text: string) => ({ id: fresh(), kind: 'text', props: { text }, children: [] });
    const row = (n: number) => ({ id: fresh(), kind: 'container', props: {}, children: ['a', 'b', 'c'].map((name) => cell(`${name}${n}`)) });
    const table = { id: fresh(), kind: 'table', props: { repeats: 'row', head: true }, children: [row(1), row(2), row(3)] };
    const patch = [{ op: 'insert', parent: root.id, index: 0, node: { id: fresh(), kind: 'section', props: {}, children: [table] } }];
    await call(editor, 'POST', `/api/editor/sites/${await siteId(editor)}/pages/${home.id}/changes`, { keep: true, patch });
    await openEditor(editor, base, home.id);
    // What was typed reaches the editor with a message.
    const words = async () => (await editor.waitForTimeout(100), all(await treeOf(editor))).find(({ kind }) => kind === 'table')!.children.map(({ children }) => children.map(wordsOf).join(' '));
    const cells = all(await treeOf(editor)).find(({ kind }) => kind === 'table')!.children.flatMap(({ children }) => children.map(({ id }) => id));
    for (const [i, id] of cells.entries()) {
      // As a hand does it: the button is down for a moment, and the tools have the time to move.
      await blockAt(editor, id).click({ delay: 60 });
      await editor.keyboard.press('ControlOrMeta+a');
      await editor.keyboard.type(`v${i}`);
    }
    const clicked = await words();
    await blockAt(editor, cells[7]).click({ delay: 60 });
    for (const keys of ['Tab', 'Shift+Tab', 'Shift+Tab']) await editor.keyboard.press(keys);
    await editor.keyboard.type('<');
    const back = (await words())[2];
    await editor.keyboard.press('Tab');
    await editor.keyboard.press('Tab');
    await editor.keyboard.press('Tab');
    await blockAt(editor, cells[8]).evaluate((el) => new Promise((done) => {
      const wait = () => (document.activeElement !== el && document.activeElement?.closest('[data-node-id]') ? done(0) : setTimeout(wait, 20));
      wait();
    }));
    await editor.keyboard.type('>');
    return { clicked, back, more: (await words()).slice(3) };
  });
}
