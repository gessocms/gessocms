// Whole blocks on the canvas: one more of them, moving, taking away, copies, pictures and the keyboard.
import type { Browser, FrameLocator, Locator, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { button, type Editor } from './screens.ts';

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
    await blockAt(editor, team.id).hover();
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
