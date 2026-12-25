// A section that stands on several pages, and a ready-made one.
import type { Browser, Locator, Page } from 'playwright-core';
import { call, publishAndVisit, withSite } from './parity.ts';
import { button, join, type Editor } from './screens.ts';
import { addSection } from './sections.ts';

type Saved = { id: string; slug: string; root: { id: string; children: Saved['root'][]; kind: string } };

const open = async (editor: Page, base: string, id: string) => {
  await editor.goto(`${base}/editor/?page=${id}`);
  await editor.waitForFunction(() => !!(globalThis as unknown as Editor).__gesso?.store.getState().page);
  await button(editor, 'Build').click();
};
const kept = (editor: Page) => editor.evaluate(() => (globalThis as unknown as Editor).__gesso.flushPersist());

/** Store a section of the home page as a shared part, put it on a second page, and change it once. */
export function shareSection(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = pages.find((page) => !page.slug)!;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    await publishAndVisit(site, home);
    const main = () => visitor.locator('main').innerText();
    const before = await main();

    // A section with a heading and a button, then the same from the list of shared parts.
    await open(editor, base, home.id);
    const add = editor.getByRole('combobox', { name: 'Add block' });
    await addSection(editor, 'Opening');
    await button(editor, 'Make a shared part').click();
    const dialog = editor.getByRole('dialog', { name: 'Make a shared part' });
    await dialog.getByLabel('Name').fill('Call us');
    await button(dialog, 'Make a shared part').click();
    await dialog.waitFor({ state: 'detached' });
    await kept(editor);
    const { parts } = await call<{ parts: { id: string; name: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/parts`);
    const part = { id: parts[0].id, slug: '' };

    const visit = await call<Saved>(editor, 'POST', '/api/editor/pages', { title: 'Visit', slug: 'visit', site_id: sites[0].id });
    await open(editor, base, visit.id);
    await add.selectOption({ label: 'Call us' });
    const words = editor.getByLabel('Heading: words');
    await words.fill('Come by');
    await kept(editor);

    // One edit of the part, seen on both pages. What the second page says itself stays.
    const { root } = await call<Saved>(editor, 'GET', `/api/editor/pages/${part.id}`);
    const text = (kind: string) => root.children[0].children.find((block) => block.kind === kind)!.id;
    const say = (id: string, said: string) => ({ op: 'set', id, prop: 'text', value: said });
    await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${part.id}/changes`, {
      keep: true,
      patch: [say(text('heading'), 'Ring us'), say(text('text'), 'We answer until six.')],
    });
    await call(editor, 'POST', `/api/editor/pages/${part.id}/publish`);
    await publishAndVisit(site, home);
    const first = await main();
    await publishAndVisit(site, { ...visit, title: 'Visit' } as never);
    const second = await main();
    const has = (page: string) => ['Ring us', 'Come by', 'We answer until six.'].filter((said) => page.includes(said));

    // The page can go its own way.
    await open(editor, base, visit.id);
    await editor.getByRole('treeitem', { name: /Call us/ }).click();
    await button(editor, 'Use as a normal section').click();
    await kept(editor);
    const own = await call<Saved>(editor, 'GET', `/api/editor/pages/${visit.id}`);
    const kinds: string[] = [];
    const walk = (block: Saved['root']) => (kinds.push(block.kind), block.children.forEach(walk));
    walk(own.root);
    await editor.goto(`${base}/editor/?tab=Components`);
    const used = await editor.locator('.shared-list summary').innerText();
    await editor.locator('.shared-list summary').click();
    await editor.locator('.shared-list details li').first().waitFor();
    const uses = await editor.locator('.shared-list details li').allInnerTexts();
    return { names: parts.map(({ name }) => name), before: has(before), first: has(first), second: has(second), stillPart: kinds.includes('part'), used, uses };
  });
}

/** Words that stand on top of every page, corrected from one of them by an editor who may not change the design. */
export function correctWords(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor: owner, pages, visitor } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(owner, 'GET', '/api/editor/sites');
    const of = `/api/editor/sites/${sites[0].id}`;
    const part = await call<Saved>(owner, 'POST', `${of}/parts`, { name: 'Opening hours' });
    const { root } = await call<Saved>(owner, 'GET', `/api/editor/pages/${part.id}`);
    const node = { id: '01ARZ3NDEKTSV4RRFFQ69G5FAV', kind: 'text', props: { text: 'Open until six' }, style: {}, children: [] };
    await call(owner, 'POST', `${of}/pages/${part.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node }] });
    await call(owner, 'POST', `/api/editor/pages/${part.id}/publish`);
    const look = await call<object>(owner, 'GET', `${of}/appearance`);
    await call(owner, 'PUT', `${of}/appearance`, { ...look, around: { header: [part.id], footer: [] } });
    const home = pages.find((page) => !page.slug)!;
    await publishAndVisit(site, home);

    const ed = await join(browser, site, 'editor', 'Edda Editor');
    try {
      await button(ed, 'I’ve saved my key').click();
      await ed.goto(`${base}/editor/?page=${home.id}`);
      const canvas = ed.frameLocator('iframe').first();
      await canvas.getByText('Open until six').click();
      await canvas.getByRole('button', { name: 'Edit the header' }).click();
      // The way back to the page is in the address.
      await ed.waitForURL(`**/editor/?page=${part.id}&from=${home.id}#edit`);
      // The page around it shows the part too, as visitors have it.
      const words = canvas.getByText('Open until six').nth(1);
      await words.click();
      await words.press('End');
      await ed.keyboard.type(' and on Sundays');
      await kept(ed);
      // It is online everywhere at once: only these words changed, and they are Edda's.
      await button(ed, 'Publish').click();
      const panel = ed.locator('.publish-panel');
      const sent = ed.locator('.live-card').getByText('Published.');
      await panel.or(sent).first().waitFor();
      if (await panel.count()) await panel.locator('.panel-foot .g-button--primary').click();
      await sent.waitFor();
      await visitor.goto(base + '/');
      return await visitor.getByText('Open until six and on Sundays').count();
    } finally {
      await ed.context().close();
    }
  });
}

const seen = (at: Locator) => at.evaluate((el) => `${el.textContent} ${getComputedStyle(el).fontSize}`);

/** A part inside a part, a second look of it, and what a page may change: named, left out, and put on the page in that look. */
export function dressPart(browser: Browser, bin: string, shots = '') {
  return withSite(browser, bin, 'blank', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const shot = (name: string) => shots && editor.screenshot({ path: `${shots}/${name}.png` });
    const home = pages.find((page) => !page.slug)!;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const of = `/api/editor/sites/${sites[0].id}/parts`;
    const block = (kind: string, props: object, children: object[] = []) => ({ id: kind.padEnd(26, '0').slice(0, 26).toUpperCase().replace(/[^0-9A-Z]/g, '0'), kind, props, children });
    const note = await call<Saved>(editor, 'POST', of, { name: 'Note', node: block('section', {}, [block('text', { text: 'By law' })]) });
    const card = await call<Saved>(editor, 'POST', of, {
      name: 'Card',
      node: block('section', {}, [block('heading', { text: 'Call us', level: 2 }), block('button', { label: 'Ring', href: '/ring' }), block('part', { part: note.id })]),
    });
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    const heading = canvas.locator('#page h2');
    const steps: Record<string, unknown> = {};

    // The second look, and a size that belongs to it alone.
    await open(editor, base, card.id);
    await heading.click();
    const look = editor.getByRole('combobox', { name: 'Look', exact: true });
    await look.selectOption({ label: 'Add a look…' });
    const asked = editor.getByRole('dialog', { name: 'Add a look' });
    await asked.getByLabel('Name').fill('Big');
    await button(asked, 'Add a look').click();
    await editor.getByLabel('Font size', { exact: true }).fill('60');
    await canvas.locator('#page h2[style*="60px"]').waitFor();
    await shot('look');
    steps.big = await seen(heading);
    await look.selectOption({ label: 'Usual look' });
    await editor.waitForTimeout(200);
    steps.usual = await seen(heading);
    // What a page may do with its blocks.
    const rules = editor.locator('details', { hasText: 'On the pages that use it' }).last();
    await rules.getByLabel('Name there').fill('Headline');
    await editor.keyboard.press('Tab');
    await shot('rules');
    await canvas.getByText('Ring', { exact: true }).click();
    await rules.getByLabel('Pages may leave it out').check();
    await kept(editor);

    // On a page.
    await open(editor, base, home.id);
    await editor.getByRole('combobox', { name: 'Add block' }).selectOption({ label: 'Card' });
    await editor.getByRole('combobox', { name: 'Look', exact: true }).selectOption({ label: 'Big' });
    await canvas.locator('#page h2[style*="60px"]').waitFor();
    steps.fields = await editor.locator('.part-fields label').allInnerTexts();
    await editor.getByLabel('Headline', { exact: true }).fill('Write to us');
    await editor.getByLabel('Show button on this page').uncheck();
    await canvas.getByText('Ring', { exact: true }).waitFor({ state: 'detached' });
    await shot('page');
    await kept(editor);
    // From the inside out: a part goes online after what stands in it.
    for (const { id } of [note, card]) await call(editor, 'POST', `/api/editor/pages/${id}/publish`);
    await publishAndVisit(site, home);
    steps.online = [await seen(visitor.locator('main h2')), await visitor.getByText('By law').count(), await visitor.getByText('Ring', { exact: true }).count()];

    // It cannot stand in what stands in it.
    await open(editor, base, note.id);
    await editor.getByRole('combobox', { name: 'Add block' }).selectOption({ label: 'Card' });
    const no = editor.getByText(/cannot stand in it/).first();
    await no.waitFor();
    await shot('circle');
    steps.circle = (await no.innerText()).split('\n')[0];
    return steps;
  });
}
