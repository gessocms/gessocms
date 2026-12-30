// The tools of Build on the page itself: with the pointer, and the same with the keyboard alone.
import type { Browser, Locator, Page } from 'playwright-core';
import { withSite } from './parity.ts';
import { join } from 'node:path';
import { button, type Editor } from './screens.ts';

type Block = { id: string; kind: string; props: Record<string, unknown>; style?: Record<string, string>; children: Block[] };
type State = { page: { root: Block }; selection: string | null; also?: string[]; device: string; wide?: number | null; zoom?: number | null; scale: number };

export const stateOf = (editor: Page) => editor.evaluate(() => (globalThis as unknown as Editor).__gesso.store.getState() as unknown) as Promise<State>;
const flat = (at: Block): Block[] => [at, ...at.children.flatMap(flat)];

const ID = Object.fromEntries(['sec', 'title', 'words', 'go', 'row', 'left', 'right', 'box', 'in'].map((name, i) => [name, '01J' + '0'.repeat(22) + 'ABCDEFGHJ'[i]]));

/** A page of its own with a row and a stack, open in Build. */
async function build(editor: Page): Promise<void> {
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
  // The page hears of it a moment later. Until then a click writes in a block instead of choosing it.
  await editor.frameLocator('.canvas-frame').locator('body:not(.direct)').waitFor();
}

async function onPage<T>(browser: Browser, bin: string, shots: string | undefined, run: (page: ReturnType<typeof handsOn>) => Promise<T>) {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await editor.goto(`${base}/editor/?page=${pages.find((page) => !page.slug)!.id}`);
    await editor.waitForFunction(() => !!(globalThis as unknown as Editor).__gesso?.store.getState().page);
    await build(editor);
    const problems: string[] = [];
    editor.on('console', (line) => void (line.type() === 'error' && problems.push(line.text())));
    editor.on('pageerror', (error) => void problems.push(String(error)));
    try {
      return await run(handsOn(editor, shots));
    } catch (cause) {
      // The runner only has a picture of its own page.
      await editor.screenshot({ path: join(import.meta.dirname, '../.e2e/server/results/canvas-tools-failure.png') }).catch(() => {});
      const { page: _, ...state } = await stateOf(editor);
      const inside = await editor.frameLocator('.canvas-frame').locator('body').evaluate((body) => ({ look: body.className, writes: document.activeElement?.outerHTML.slice(0, 200) }));
      throw new Error(`${String(cause)}\n${JSON.stringify({ at: editor.url(), state, inside, problems })}`.slice(0, 4000));
    }
  });
}

function handsOn(editor: Page, shots?: string) {
  const frame = editor.frameLocator('.canvas-frame');
  const block = (id: string) => frame.locator(`[data-node-id="${ID[id]}"]`);
  const all = async () => flat((await stateOf(editor)).page.root);
  const find = async (id: string) => (await all()).find((each) => each.id === ID[id])!;
  const names = new Map(Object.entries(ID).map(([name, id]) => [id, name]));
  return {
    editor, frame, block, find,
    see: async (name: string) => shots && void (await editor.screenshot({ path: join(shots, `${name}.png`) })),
    /** The blocks of the section, by the names above. What is new says its kind. */
    order: async () => (await find('sec')).children.map((each) => names.get(each.id) ?? (each.children.length ? `${each.kind}(${each.children.map(({ id, kind }) => names.get(id) ?? kind)})` : each.kind)),
    chosen: async () => {
      const { selection, also = [] } = await stateOf(editor);
      return [selection!, ...also].map((id) => names.get(id) ?? '?');
    },
    /** Wait until the page says so. */
    until: async (what: (state: State) => boolean) => {
      for (let i = 0; i < 100; i++) {
        if (what(await stateOf(editor))) return;
        await editor.waitForTimeout(50);
      }
      throw new Error(`It did not happen: ${what}`);
    },
    drag: async (from: { x: number; y: number }, to: { x: number; y: number }, between?: () => Promise<unknown>) => {
      await editor.mouse.move(from.x, from.y);
      await editor.mouse.down();
      await editor.mouse.move(to.x, to.y, { steps: 6 });
      await between?.();
      await editor.mouse.up();
    },
  };
}
/** Where it is. A block that is just being drawn again has no place for a moment. */
const placeOf = async (el: Locator) => {
  for (let i = 0; i < 100; i++) {
    await el.waitFor();
    const box = await el.boundingBox();
    if (box) return box;
    await el.page().waitForTimeout(20);
  }
  throw new Error('It has no place on the page');
};
const middle = async (el: Locator) => {
  const { x, y, width, height } = await placeOf(el);
  return { x: x + width / 2, y: y + height / 2 };
};

/** With the pointer: the menu, a frame around several, handles for spaces, columns and widths, and "+". */
export function canvasTools(browser: Browser, bin: string, shots?: string) {
  return onPage(browser, bin, shots, async ({ editor, frame, block, find, see, order, chosen, until, drag }) => {
    const out: Record<string, unknown> = {};
    await block('title').click();
    await frame.locator('.grip[role=slider]').first().waitFor();
    await see('selected');

    // The menu of a block.
    await block('words').click({ button: 'right' });
    await editor.getByRole('menu', { name: 'What to do with this block' }).waitFor();
    await see('menu');
    await editor.getByRole('menuitem', { name: 'Turn it into' }).click();
    await editor.getByRole('menuitemradio', { name: 'Heading 3' }).click();
    const { kind, props } = await find('words');
    out.turned = [kind, props.level, props.text];

    // A frame around two of them. What is chosen for one goes to both.
    const [a, b] = [await placeOf(block('title')), await placeOf(block('words'))];
    await drag({ x: a.x - 8, y: a.y + 4 }, { x: a.x + 60, y: b.y + b.height - 6 }, () => see('marquee'));
    await until((state) => state.also?.length === 1);
    out.caught = (await chosen()).sort();
    await editor.getByRole('textbox', { name: 'Font size' }).fill('30');
    await see('several');
    out.sizes = [(await find('title')).style!['font-size'], (await find('words')).style!['font-size']];
    // One more with Shift, then without it again.
    await block('go').click({ modifiers: ['Shift'] });
    await until((state) => state.also?.length === 2);
    await block('go').click({ modifiers: ['Shift'] });
    await until((state) => state.also?.length === 1);

    // The line between two columns, in twelfths.
    await block('row').click({ position: { x: 3, y: 3 } });
    const line = await middle(frame.getByRole('slider', { name: 'Line between column 1 and 2' }));
    await drag(line, { x: line.x + 130, y: line.y }, () => see('columns'));
    await until((state) => JSON.stringify(state.page.root).includes('8fr'));
    out.columns = (await find('row')).style!['grid-template-columns'];

    // A space, and a width that stops at a half.
    await block('sec').click({ position: { x: 3, y: 3 } });
    const above = await middle(frame.getByRole('slider', { name: 'Space inside, above' }));
    await drag(above, { x: above.x, y: above.y + 13 }, () => see('padding'));
    await until((state) => !!JSON.stringify(state.page.root).includes('padding-top'));
    const { style } = await find('sec');
    out.spaces = [style!['padding-top'] !== '40px', style!['padding-left'], style!['padding-bottom']];
    await block('box').click({ position: { x: 3, y: 3 } });
    const edge = await middle(frame.getByRole('slider', { name: 'Width' }));
    const whole = await placeOf(block('box'));
    await drag(edge, { x: whole.x + whole.width / 2 + 2, y: edge.y }, () => see('width'));
    await until((state) => JSON.stringify(state.page.root).includes('"width"'));
    out.width = (await find('box')).style!.width;
    // Escape leaves it as it was.
    const now = await middle(frame.getByRole('slider', { name: 'Width' }));
    await drag(now, { x: now.x + 90, y: now.y }, () => editor.keyboard.press('Escape'));
    out.stayed = (await find('box')).style!.width;

    // "+" between two blocks.
    const go = await placeOf(block('go'));
    await editor.mouse.move(go.x + 6, go.y + 2);
    await frame.getByRole('button', { name: 'Add something here' }).click();
    await see('add');
    await editor.getByRole('button', { name: /^Text / }).first().click();
    await editor.waitForTimeout(200);
    out.order = await order();

    // The edge of the page.
    const side = await middle(editor.getByRole('slider', { name: 'Width of the page' }));
    await drag(side, { x: side.x - 200, y: side.y }, () => see('narrow'));
    const { device, wide } = await stateOf(editor);
    out.page = [device, wide! < 768 && wide! > 480];
    return out;
  });
}

/** The same without a pointer, and what is said about it. */
export function canvasKeys(browser: Browser, bin: string, shots?: string) {
  return onPage(browser, bin, shots, async ({ editor, frame, find, see, order, chosen, until }) => {
    const out: Record<string, unknown> = {};
    const press = async (...keys: string[]) => {
      for (const key of keys) await editor.keyboard.press(key), await editor.waitForTimeout(120);
    };
    const said = () => editor.locator('.slot-canvas > .sr-only[role=status]').innerText();
    const heard: string[] = (out.heard = []);
    await frame.locator('.keys').focus();
    await editor.waitForTimeout(150);
    await press('ArrowDown', 'Shift+ArrowDown');
    await until((state) => state.also?.length === 1);
    heard.push(await said());
    out.chosen = await chosen();
    await press('ControlOrMeta+g');
    heard.push(await said());
    out.wrapped = await order();
    await press('ControlOrMeta+Shift+g');
    out.unwrapped = await order();

    // Its look, on another block.
    await press('ArrowUp');
    await editor.evaluate((id) => {
      const { store } = (globalThis as unknown as Editor).__gesso as unknown as { store: { select(id: string): void; apply(patch: object[]): void } };
      store.apply([{ op: 'set_style', id, prop: 'color', value: '#a02000' }]);
      store.select(id);
    }, ID.title);
    await press('ControlOrMeta+Alt+KeyC', 'ArrowDown', 'ControlOrMeta+Alt+KeyV');
    out.worn = (await find('words')).style!.color;

    // The menu, with the arrows.
    await press('Shift+F10');
    await editor.getByRole('menu').waitFor();
    await see('menu');
    out.first = await editor.evaluate(() => document.activeElement?.firstChild?.textContent);
    await press('Escape');

    // A handle is a slider. One run of keys is one step to undo.
    await editor.evaluate((id) => (globalThis as unknown as Editor).__gesso.store.select(id), ID.box);
    await frame.getByRole('slider', { name: 'Space inside, above' }).focus();
    await press('Shift+ArrowUp', 'ArrowUp');
    out.slider = await frame.getByRole('slider', { name: 'Space inside, above' }).getAttribute('aria-valuetext');
    await editor.waitForTimeout(700);
    out.space = (await find('box')).style!['padding-top'];
    await press('ControlOrMeta+z');
    out.undone = (await find('box')).style;

    // "/" in a text that says nothing yet.
    await editor.evaluate((id) => {
      const { store } = (globalThis as unknown as Editor).__gesso as unknown as { store: { apply(patch: object[]): void } };
      store.apply([{ op: 'set', id, prop: 'text', value: '' }]);
    }, ID.in);
    await editor.evaluate((id) => (globalThis as unknown as { __gesso: { write(id: string): void } }).__gesso.write(id), ID.in);
    await editor.waitForTimeout(300);
    await press('/');
    const field = editor.getByRole('searchbox', { name: 'Search what to add' });
    await field.waitFor();
    await editor.keyboard.type('divid');
    await see('slash');
    await press('Enter');
    await editor.waitForTimeout(200);
    out.slashed = (await find('box')).children.map(({ kind }) => kind);

    // The keys in one place, and every action by its name.
    await frame.locator('.keys').focus();
    await press('?');
    await editor.getByRole('dialog', { name: 'Keys' }).waitFor();
    await see('keys');
    await press('Escape', 'ControlOrMeta+k');
    const search = editor.getByRole('combobox', { name: /^Search/ });
    await search.waitFor();
    await see('palette');
    await editor.keyboard.type('ruler');
    await press('Enter');
    await until((state) => !!(state as unknown as { rulers?: boolean }).rulers);
    await editor.waitForTimeout(200);
    await see('rulers');
    await press('+');
    out.zoom = (await stateOf(editor)).zoom;
    heard.push(await said());
    await see('larger');
    await press('0');

    // From a panel: the row of a layer has the keys of its block. A field counts.
    await editor.locator(`[data-layer-id="${ID.words}"]`).focus();
    await editor.evaluate((id) => (globalThis as unknown as Editor).__gesso.store.select(id), ID.words);
    await press('ControlOrMeta+d');
    out.twice = await order();
    await press('Delete');
    out.removed = await order();
    const size = editor.getByRole('textbox', { name: 'Font size' });
    await size.fill('24+8');
    await press('Enter');
    out.sum = (await find((await chosen())[0]!)).style!['font-size'];
    const width = editor.getByRole('slider', { name: 'Width of the page' });
    await width.focus();
    await press('Shift+ArrowLeft');
    out.page = await width.getAttribute('aria-valuetext');
    return out;
  });
}
