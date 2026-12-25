// The tools of Build on the page itself: with the pointer, and the same with the keyboard alone.
import type { Browser, Page } from 'playwright-core';
import { withSite } from './parity.ts';
import { join } from 'node:path';
import { button, type Editor } from './screens.ts';

type Block = { id: string; kind: string; props: Record<string, unknown>; style?: Record<string, string>; children: Block[] };
type State = { page: { root: Block }; selection: string | null; also?: string[]; device: string; wide?: number | null; zoom?: number | null; scale: number };

export const stateOf = (editor: Page) => editor.evaluate(() => (globalThis as unknown as Editor).__gesso.store.getState() as unknown) as Promise<State>;
const flat = (at: Block): Block[] => [at, ...at.children.flatMap(flat)];

const ID = Object.fromEntries(['sec', 'title', 'words', 'go', 'row', 'left', 'right', 'box', 'in'].map((name, i) => [name, '01J' + '0'.repeat(22) + 'ABCDEFGHJ'[i]]));

/** A page of its own with a row and a stack, open in Build. */
async function build(editor: Page, base: string): Promise<void> {
  const root = (kind: string, id: string, props: object, children: object[] = [], style: object = {}) => ({ id: ID[id], kind, props, style, children });
  await editor.evaluate(async (tree) => {
    const { store, flushPersist } = (globalThis as unknown as Editor).__gesso as unknown as { store: { apply(patch: object[]): void; getState(): { page: { root: { id: string; children: { id: string }[] } } } }; flushPersist(): Promise<void> };
    const { root } = store.getState().page;
    store.apply([...root.children.map(({ id }) => ({ op: 'remove', id })), { op: 'insert', parent: root.id, index: 0, node: tree }]);
    await flushPersist();
  }, root('section', 'sec', {}, [
    root('heading', 'title', { text: 'Bread', level: 2 }), root('text', 'words', { text: 'Baked at five.' }), root('button', 'go', { label: 'Order', href: '/order' }),
    root('container', 'row', {}, [root('text', 'left', { text: 'Rye' }), root('text', 'right', { text: 'Spelt' })], { display: 'grid', 'grid-template-columns': '1fr 1fr', gap: '24px' }),
    root('container', 'box', {}, [root('text', 'in', { text: 'Open from six.' })], { padding: '16px' }),
  ], { padding: '40px', display: 'flex', 'flex-direction': 'column', gap: '16px' }));
  await button(editor, 'Build').click();
  await editor.locator('.bench').waitFor();
}

export function canvasTools(browser: Browser, bin: string, shots?: string) {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await editor.goto(`${base}/editor/?page=${pages.find((page) => !page.slug)!.id}`);
    await editor.waitForFunction(() => !!(globalThis as unknown as Editor).__gesso?.store.getState().page);
    await build(editor, base);
    const see = async (name: string) => shots && void (await editor.screenshot({ path: join(shots, `${name}.png`) }));
    const frame = editor.frameLocator('.canvas-frame');
    const block = (id: string) => frame.locator(`[data-node-id="${ID[id]}"]`);
    const kinds = async () => flat((await stateOf(editor)).page.root.children[0]!).map(({ kind }) => kind);
    const find = async (id: string) => flat((await stateOf(editor)).page.root).find((each) => each.id === ID[id]);
    await block('title').click();
    await frame.locator('.grip[role=slider]').first().waitFor();
    await see('selected');

    // The menu of a block.
    await block('words').click({ button: 'right' });
    const menu = editor.getByRole('menu', { name: 'What to do with this block' });
    await menu.waitFor();
    await see('menu');
    await menu.getByRole('menuitem', { name: 'Turn it into' }).click();
    await see('turn');
    await editor.getByRole('menuitemradio', { name: 'Heading 3' }).click();
    const turned = (await find('words'))!;
    await editor.keyboard.press('ControlOrMeta+z');

    // A frame around two of them, then both at once.
    const [a, b] = [(await block('title').boundingBox())!, (await block('words').boundingBox())!];
    await editor.mouse.move(a.x - 8, a.y + 4);
    await editor.mouse.down();
    await editor.mouse.move(a.x + 60, b.y + b.height - 6, { steps: 6 });
    await see('marquee');
    await editor.mouse.up();
    await editor.waitForFunction(() => (globalThis as unknown as Editor).__gesso.store.getState().also?.length === 1);
    await see('several');
    await editor.keyboard.press('ControlOrMeta+g');
    await editor.waitForTimeout(300);
    const wrapped = (await kinds()).slice(0, 4);
    await see('wrapped');
    await editor.keyboard.press('ControlOrMeta+Shift+g');
    await editor.waitForTimeout(300);
    const unwrapped = (await kinds()).slice(0, 3);

    // The line between two columns.
    await block('row').click({ position: { x: 3, y: 3 } });
    await see('row');
    const line = frame.getByRole('slider', { name: 'Line between column 1 and 2' });
    const at = (await line.boundingBox())!;
    await editor.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await editor.mouse.down();
    await editor.mouse.move(at.x + at.width / 2 + 130, at.y + at.height / 2, { steps: 5 });
    await see('columns');
    await editor.mouse.up();
    await editor.waitForTimeout(300);
    const cols = (await find('row'))!.style!['grid-template-columns'];

    // The keys.
    await editor.keyboard.press('?');
    await editor.getByRole('dialog', { name: 'Keys' }).waitFor();
    await see('keys');
    await editor.keyboard.press('Escape');
    await editor.keyboard.press('ControlOrMeta+k');
    await editor.getByRole('combobox', { name: /Search/ }).waitFor();
    await see('palette');
    await editor.keyboard.type('ruler');
    await see('palette-ruler');
    await editor.keyboard.press('Enter');
    await editor.waitForTimeout(300);
    await see('rulers');
    await editor.keyboard.press('/');
    await editor.getByRole('searchbox', { name: 'Search what to add' }).waitFor();
    await editor.keyboard.type('quo');
    await see('add');
    await editor.keyboard.press('Escape');
    return { turned, wrapped, unwrapped, cols };
  });
}
