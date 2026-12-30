// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import type { Node } from '../state/types';

vi.stubGlobal('CSSStyleSheet', class { replaceSync() {} });
const { cellBeside, gapAt, hands, inOrder, repeating } = await import('./hands');
const { plainWords } = await import('../layers/clip');

afterEach(() => void vi.restoreAllMocks());

const node = (id: string, kind: string, props: object = {}, children: Node[] = []) => ({ id, kind, props, style: {}, children }) as unknown as Node;
const rect = (left: number, top: number, width: number, height: number) => ({ left, top, right: left + width, bottom: top + height });

it('goes through the page from top to bottom, and past a shared part', () => {
  const page = node('page', 'page', {}, [node('a', 'section', {}, [node('b', 'heading')]), node('part', 'part', {}, [node('part.x', 'text')]), node('c', 'text')]);
  expect(inOrder(page).map(({ id }) => id)).toEqual(['a', 'b', 'part', 'c']);
});

it('finds every box that names its entries, and which of them are in another', () => {
  const lines = node('lines', 'container', { repeats: 'line' }, [node('l', 'text')]);
  const page = node('page', 'page', {}, [node('plans', 'container', { repeats: 'price' }, [node('card', 'container', {}, [lines])]), node('none', 'container', { repeats: 'photo' })]);
  expect(repeating(page).map(({ box, outer }) => [box.id, outer])).toEqual([['plans', true], ['lines', false]]);
});

it('shows a gap where the pointer is, in a column and in a row that wraps', () => {
  const column = [rect(0, 0, 300, 40), rect(0, 60, 300, 40), rect(0, 120, 300, 40)];
  expect(gapAt(column, 50, 70)).toMatchObject({ index: 1, line: { y: 48.5, width: 300 } });
  expect(gapAt(column, 50, 95)!.index).toBe(2);
  expect(gapAt(column, 50, 900)!.index).toBe(3);
  const grid = [rect(0, 0, 100, 80), rect(120, 0, 100, 80), rect(0, 100, 100, 80)];
  expect(gapAt(grid, 130, 40)).toMatchObject({ index: 1, line: { x: 108.5, height: 80 } });
  expect(gapAt(grid, 215, 40)!.index).toBe(2);
  expect(gapAt([], 0, 0)).toBeNull();
});

it('gives other programs the words without their tags', () => {
  const card = node('card', 'container', {}, [node('h', 'heading', { text: 'Flour &amp; <em>salt</em>' }), node('b', 'button', { label: 'Order' }), node('i', 'image', { alt: 'x' })]);
  expect(plainWords(card)).toBe('Flour & salt\nOrder');
});

it('goes from cell to cell with Tab, and to one more row after the last', () => {
  const row = (id: string) => node(id, 'container', {}, [node(id + '1', 'text'), node(id + '2', 'container', {}, [node(id + '2i', 'image'), node(id + '2t', 'text')]), node(id + '3', 'image')]);
  const page = node('page', 'page', {}, [node('t', 'table', { repeats: 'row' }, [row('a'), row('b')]), node('c', 'text')]);
  const from = (id: string, step: 1 | -1) => { const to = cellBeside(page, id, step); return to && (to.cell?.id ?? to.row?.id ?? 'nowhere'); };
  expect(['a1', 'a2t', 'b1', 'b2t'].map((id) => from(id, 1))).toEqual(['a2t', 'b1', 'b2t', 'b']);
  expect(['b2t', 'b1', 'a2t', 'a1'].map((id) => from(id, -1))).toEqual(['b1', 'a2t', 'a1', 'nowhere']);
  expect([from('c', 1), from('t', 1), from('a', 1)]).toEqual([null, null, null]);
});

it('has other tools the moment somebody goes from Build to Edit', () => {
  // The sheet is a stand-in, which a shadow root of jsdom does not take.
  Object.defineProperty(ShadowRoot.prototype, 'adoptedStyleSheets', { configurable: true, set() {} });
  vi.stubGlobal('matchMedia', () => ({ matches: false }));
  Element.prototype.checkVisibility ??= () => true;
  const page = document.body.appendChild(document.createElement('div'));
  const ui = document.body.appendChild(document.createElement('div'));
  const title = page.appendChild(document.createElement('h1'));
  const tree = node('page', 'page', {}, [node('h', 'heading', { text: 'Hello' }), node('t', 'text', { text: 'More' })]);
  let direct = false;
  const at = { left: 10, top: 100, right: 210, bottom: 140, width: 200, height: 40 };
  const made = hands({
    page, ui, now: () => ({ tree, id: 'h', direct, writing: '', editable: true, design: true, ai: false }),
    find: () => title, at: () => null, box: () => title, framed: () => at, from: () => null, pick() {}, write() {}, send() {},
  } as unknown as Parameters<typeof hands>[0]);
  const names = () => [...ui.querySelectorAll('*')].flatMap((el) => [...(el.shadowRoot ?? el).querySelectorAll('.bar button')]).map((b) => b.getAttribute('aria-label') ?? b.textContent);
  made.changed();
  made.paint();
  expect(names()).toContain('Duplicate');
  direct = true;
  made.paint();
  expect(names()).not.toContain('Duplicate');
  expect(names()).toContain('Remove');
});

/** The tools on a page of lists, with the words of each entry. jsdom has no layout, so `top` says where a block is. */
function lists(entries: number, chosen = 'a-1', phone = false) {
  Object.defineProperty(ShadowRoot.prototype, 'adoptedStyleSheets', { configurable: true, set() {} });
  // With a finger every list has its button.
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  Element.prototype.checkVisibility ??= () => true;
  document.body.innerHTML = '';
  document.body.style.paddingBottom = '';
  const page = document.body.appendChild(document.createElement('div'));
  const ui = document.body.appendChild(document.createElement('div'));
  const count = { finds: 0, rects: 0 };
  const top = new Map<string, number>();
  let tall = 0;
  // On the phone somebody selected a long text.
  const high = (id: string) => (phone && id === chosen ? 640 : 40);
  const show = (n: Node, into: Element) => {
    const el = into.appendChild(document.createElement('div'));
    el.setAttribute('data-node-id', n.id);
    if (!n.children.length) top.set(n.id, (tall += 50)), (tall += high(n.id) - 40);
    n.children.forEach((child) => show(child, el));
  };
  const list = (name: string) => node(name, 'container', { repeats: 'dish' }, Array.from({ length: entries }, (_, i) => node(`${name}-${i}`, 'text', { text: 'Soup' })));
  const tree = node('page', 'page', {}, ['a', 'b', 'c'].map(list));
  tree.children.forEach((n) => (show(n, page), (tall += 100)));
  const rect = (el: Element) => {
    const id = (el.isConnected && el.getAttribute('data-node-id')) || '';
    const [first, last] = top.has(id) ? [id, id] : [`${id}-0`, `${id}-${entries - 1}`];
    return top.has(first) ? new DOMRect(10, top.get(first)! - scrollY, phone ? 370 : 200, top.get(last)! - top.get(first)! + high(last)) : new DOMRect(0, 0, 0, 0);
  };
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockReturnValue(100);
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(30);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (page.contains(this)) return count.rects++, rect(this);
    const [x, y] = ((this as HTMLElement).style.transform.match(/-?[\d.]+(?=px)/g) ?? [0, 0]).map(Number);
    return new DOMRect(x, y, 100, 30);
  });
  vi.stubGlobal('innerHeight', phone ? 740 : 20_000);
  vi.stubGlobal('scrollY', 0);
  vi.stubGlobal('scrollBy', (_: number, y: number) => vi.stubGlobal('scrollY', scrollY + y));
  vi.stubGlobal('innerWidth', phone ? 390 : 1200);
  vi.spyOn(document.documentElement, 'clientWidth', 'get').mockReturnValue(phone ? 390 : 1200);
  const made = hands({
    page, ui, now: () => ({ tree, id: chosen, direct: true, writing: '', editable: true, design: false, ai: false }),
    find: (id: string) => (count.finds++, page.querySelector(`[data-node-id="${id}"]`)),
    at: () => null, box: rect, framed: rect, from: () => null, pick() {}, write() {}, send() {},
  } as unknown as Parameters<typeof hands>[0]);
  made.changed();
  made.paint();
  const tools = ui.querySelector('#hands')!.shadowRoot!;
  return { made, page, top, count, bar: tools.querySelector<HTMLElement>('.bar')!, buttons: () => [...tools.querySelectorAll<HTMLElement>('.another')].map((b) => (b.hidden ? '' : b.style.transform)) };
}

it('looks through the page once for each step of the scrollbar, however many blocks and lists it has', () => {
  const steps = [5, 50].map((entries) => {
    const { made, count } = lists(entries);
    Object.assign(count, { finds: 0, rects: 0 });
    made.paint();
    return { finds: count.finds, blocks: entries * 3, rects: count.rects };
  });
  expect(steps[1].finds).toBe(steps[0].finds);
  expect(steps[1].finds).toBeLessThan(8);
  // Each text is measured once, and not for every list again. What is left is the same on every page.
  expect(steps[1].rects - steps[1].blocks).toBe(steps[0].rects - steps[0].blocks);
});

it('finds a text again that the page has drawn anew', () => {
  const { made, page, top, buttons } = lists(3);
  const before = buttons();
  expect(before[0]).not.toBe('');
  // Something to read comes where the button of the first list stands. Only the page itself knows of it.
  const old = page.querySelector('[data-node-id="b-0"]')!;
  old.replaceWith(old.cloneNode(true));
  top.set('b-0', top.get('a-2')! + 45);
  made.paint();
  expect(buttons()[0]).not.toBe(before[0]);
});

it('places the buttons of the lists by where the page is once the tools along the edge have moved it', () => {
  const { made, bar, buttons } = lists(4, 'c-1', true);
  expect(bar.classList).toContain('docked');
  expect(scrollY).toBeGreaterThan(0);
  const first = buttons();
  made.paint();
  expect(first).toEqual(buttons());
  expect(first.join('')).not.toBe('');
});
