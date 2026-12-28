// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Place, Writing } from '../richtext/inPlace';
import { BLOCK_KINDS, blockOf } from '../blocks/registry';
import { FRAME_HTML } from './frame';

type Message = Record<string, unknown> & { type: string };

const node = (id: string, kind: string, props: object, children: unknown[] = []) => ({ id, kind, props, children, styles: {} });
let title = 'Hello';
let body = '<p>One</p><p>Two</p>';
const tree = () =>
  node('page', 'section', {}, [node('h', 'heading', { text: title }), node('t', 'text', { text: body, rich: true }), node('u', 'text', { text: 'Other', rich: true })]);

let sent: Message[] = [];
const said = (type: string) => sent.filter((m) => m.type === type);
const tell = (data: Message) => window.dispatchEvent(new MessageEvent('message', { data, source: window }));
/** The tree as the editor posts it: what it has heard so far comes with it. */
const draw = (selection: string | null, more: object = {}) =>
  tell({ type: 'gesso:tree', tree: tree(), selection, marks: [], editable: true, bound: { nodes: {}, problems: {} }, plug: '', heard: said('gesso:edit').length + before.edits, picks: said('gesso:select').length + before.picks, echo: false, ...more });
const at = (id: string) => document.querySelector<HTMLElement>(`[data-node-id="${id}"]`)!;
const double = (el: Element) => el.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
const press = (key: string, init: KeyboardEventInit = {}, on: EventTarget = document.body) => {
  const e = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  on.dispatchEvent(e);
  return e;
};
/** The canvas counts for as long as it is open, which is this whole file. */
const before = { edits: 0, picks: 0 };

let place: Place | null = null;
const writing = { show: vi.fn(), busy: vi.fn(() => false), stop: vi.fn() } satisfies Writing;

beforeAll(() => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {} }));
  vi.stubGlobal('CSS', { escape: (id: string) => id });
  vi.stubGlobal('ResizeObserver', class { observe() {} });
  document.hasFocus = () => true;
  Element.prototype.scrollIntoView ??= () => {};
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
  vi.spyOn(window, 'postMessage').mockImplementation(((m: Message) => void sent.push(m)) as typeof window.postMessage);
  const [, html, script] = /<body>([\s\S]*)<script>([\s\S]*)<\/script>/.exec(FRAME_HTML)!;
  document.body.innerHTML = html;
  // Exactly what the frame runs.
  new Function(script)();
  Object.assign(globalThis, {
    gessoWrite: (options: Place) => {
      place = options;
      options.block.setAttribute('contenteditable', 'true');
      return writing;
    },
  });
});
beforeEach(() => {
  tell({ type: 'gesso:tree', tree: null, selection: null, marks: [], editable: true });
  before.edits += said('gesso:edit').length;
  before.picks += said('gesso:select').length;
  sent = [];
  title = 'Hello';
  body = '<p>One</p><p>Two</p>';
  place = null;
  vi.clearAllMocks();
  writing.busy.mockReturnValue(false);
  draw(null);
});

/** Open the formatted text, with the writing editor loaded. */
async function write() {
  double(at('t'));
  // Loaded once for the whole canvas. This document does not load scripts itself.
  document.querySelector<HTMLScriptElement>('script[src$="assets/write.js"]')?.onload?.(new Event('load'));
  await vi.waitFor(() => expect(place).not.toBeNull());
}

describe('a whole entry', () => {
  const picked = () => said('gesso:select').at(-1)?.id;
  const click = (id: string) => {
    for (const type of ['mousedown', 'mouseup', 'click']) at(id).dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true }));
  };
  const page = (direct: boolean) => {
    tell({ type: 'gesso:mode', direct });
    draw(null, {
      tree: node('page', 'page', {}, [node('s', 'section', {}, [node('list', 'container', { repeats: 'price' }, [
        node('card', 'container', {}, [node('name', 'heading', { text: 'Haircut' }), node('box', 'container', {}, [node('cost', 'text', { text: '34' })])]),
      ])])]),
    });
  };
  afterEach(() => void tell({ type: 'gesso:mode', direct: false }));

  it('is what a click beside its words means to somebody who writes', () => {
    page(true);
    click('box');
    expect(picked()).toBe('card');
    click('s');
    expect(picked()).toBe('s');
    click('name');
    expect(picked()).toBe('name');
  });

  it('leaves every box within reach where the page is built', () => {
    page(false);
    click('box');
    expect(picked()).toBe('box');
  });
});

describe('a link around other blocks', () => {
  it('shows its address only until it says that they are its words', () => {
    const page = (props: Record<string, unknown>) => {
      draw(null, { tree: node('page', 'page', {}, [node('card', 'link', { href: '/bread', ...props }, [node('name', 'heading', { text: 'Bread' })])]) });
      return at('card').textContent;
    };
    expect(page({})).toBe('/breadBread');
    expect(page({ label: '' })).toBe('Bread');
  });
});

describe('an entry that waits for its words', () => {
  const card = (id: string, name: string, price: string) => node(id, 'container', {}, [
    node(id + '-name', 'heading', { text: name, optional: true }), node(id + '-price', 'text', { text: price, optional: true })]);
  const prices = (...cards: unknown[]) =>
    draw(null, { tree: node('page', 'section', {}, [node('list', 'container', { repeats: 'price' }, cards), node('after', 'text', { text: 'More' })]) });

  it('says what fits there, also beside another empty one', () => {
    prices(card('a', 'Colour', ''), card('b', '', ''), card('c', 'Cut', '€26'));
    expect(at('b-price').dataset.ghost).toBe('Like “€26”');
    expect(at('a-price').dataset.ghost).toBe('Like “€26”');
    expect(at('b-name').dataset.ghost).toBe('Like “Colour”');
  });

  it('says price on the label of an entry, and not box', () => {
    draw('a', { tree: node('page', 'section', {}, [node('list', 'container', { repeats: 'price' }, [card('a', 'Balayage', '')])]) });
    expect(document.getElementById('sel-label')!.textContent).toBe('price');
  });

  it.each(['Tab', 'Enter'])('goes from the name to the amount with %s, and no further', (key) => {
    prices(card('a', 'Balayage', ''), card('b', 'Cut', '€26'));
    double(at('a-name'));
    expect(at('a-name').isContentEditable || at('a-name').getAttribute('contenteditable')).toBeTruthy();
    getSelection()!.selectAllChildren(at('a-name'));
    getSelection()!.collapseToEnd();
    expect(press(key, {}, at('a-name')).defaultPrevented).toBe(true);
    expect(at('a-price').hasAttribute('contenteditable')).toBe(true);
    expect(said('gesso:select').at(-1)!.id).toBe('a-price');
    press('Escape', {}, at('a-price'));
    // Nothing is empty in the next one.
    double(at('b-name'));
    press(key, {}, at('b-name'));
    expect(at('b-price').hasAttribute('contenteditable')).toBe(false);
    press('Escape', {}, at('b-name'));
  });
});

describe('undo from the canvas', () => {
  it('takes the keys to the history of the page, wherever the focus is', () => {
    expect(press('z', { metaKey: true }).defaultPrevented).toBe(true);
    press('Z', { ctrlKey: true, shiftKey: true });
    press('y', { ctrlKey: true });
    expect(said('gesso:undo').map((m) => m.redo)).toEqual([false, true, true]);
    press('z');
    press('z', { ctrlKey: true, altKey: true });
    expect(said('gesso:undo')).toHaveLength(3);
  });

  it('keeps the browser from undoing on its own, as from its menu', () => {
    double(at('h'));
    const e = new InputEvent('beforeinput', { inputType: 'historyUndo', bubbles: true, cancelable: true });
    at('h').dispatchEvent(e);
    expect(e.defaultPrevented).toBe(true);
    expect(said('gesso:undo')).toHaveLength(1);
  });
});

describe('a page that is sent in part', () => {
  const part = (changed: unknown[], more: object = {}) =>
    draw(null, { tree: undefined, bound: undefined, changed, ...more });

  it('changes what it names and leaves the rest alone', () => {
    const [heading, other] = [at('h'), at('u')];
    part([[[0], node('h', 'heading', { text: 'New' }), true], [[1], node('t', 'text', { text: 'Plain' }), false]]);
    expect([at('h').textContent, at('t').textContent, at('u').textContent]).toEqual(['New', 'Plain', 'Other']);
    expect([at('h'), at('u')]).toEqual([heading, other]);
    part([]);
    expect(at('h').textContent).toBe('New');
  });

  it('keeps the blocks inside of one that has another look', () => {
    draw(null, { tree: node('page', 'section', {}, [node('s', 'section', {}, [node('in', 'text', { text: 'Inside' })])]) });
    part([[[0], { ...node('s', 'section', {}), style: { color: 'red' } }, true]]);
    expect(at('s').style.color).toBe('red');
    expect(at('in').textContent).toBe('Inside');
  });

  it('shows the same values until others come', () => {
    const title = { ...node('b', 'heading', {}), binding: { collection: 'posts', field: '$title' } };
    draw(null, { tree: node('page', 'section', {}, [title]), bound: { nodes: { b: { value: 'First post' } }, problems: {} } });
    const before = at('b').textContent;
    const styled = [[[0], { ...title, style: { color: 'red' } }, true]];
    tell({ type: 'gesso:tree', changed: styled, selection: null, marks: [], editable: true });
    expect(before).not.toBe('{title}');
    expect(at('b').textContent).toBe(before);
  });
});

describe('a list without items', () => {
  const list = (empty?: string) =>
    node('page', 'section', {}, [
      { ...node('l', 'collection-list', {}, [{ ...node('p', 'heading', {}), binding: { collection: 'posts', field: '$title' } }]), binding: { collection: 'posts', list: { empty } } },
    ]);
  const show = (empty: string | undefined, selection: string | null) =>
    draw(selection, { tree: list(empty), bound: { nodes: { l: { rows: [], total: 0 } }, problems: {} } });

  it('reads as it is published until somebody works on it', () => {
    show('Nothing yet', null);
    expect(at('l').querySelector('p')!.textContent).toBe('Nothing yet');
    for (const id of ['l', 'p']) {
      tell({ type: 'gesso:sel', id, picks: before.picks });
      expect(at('p').textContent).toBe('{title}');
      expect(at('l').dataset.note).toContain('visitors read “Nothing yet”');
      tell({ type: 'gesso:sel', id: null, picks: before.picks });
      expect(at('l').textContent).toBe('Nothing yet');
    }
  });

  it('keeps its blocks in view where it says nothing', () => {
    show(undefined, null);
    expect(at('p').textContent).toBe('{title}');
    expect(at('l').dataset.note).toBe('No published item fits this list yet, so it is empty on your site');
  });

  it('says that visitors do not see the section, and leaves it out of the preview', () => {
    const list = { ...node('l', 'collection-list', {}, [{ ...node('p', 'text', {}), binding: { collection: 'posts', field: 'title' } }]), binding: { collection: 'posts', list: { hide_empty: true } } };
    const tree = node('page', 'page', {}, [node('intro', 'section', {}, [node('i', 'text', { text: 'Hi' })]), node('s', 'section', {}, [node('h', 'heading', { text: 'Topics' }), list])]);
    const none = { nodes: { l: { rows: [], total: 0 } }, problems: {} };
    draw(null, { tree, bound: none });
    expect(at('h').textContent).toBe('Topics');
    expect(at('l').dataset.note).toBe('No published item fits this list yet, so visitors do not see this part of the page');
    draw(null, { tree, bound: none, preview: true });
    expect(document.querySelector('[data-node-id=intro]')).toBeTruthy();
    expect(document.querySelector('[data-node-id=s]')).toBe(null);

    const some = { nodes: { l: { rows: [{ p: { text: 'Tea', hidden: false } }], total: 1 } }, problems: {} };
    draw(null, { tree, bound: { ...some, drafts: ['posts'] } });
    expect(at('l').dataset.draft).toBe('Drafts. Visitors do not see this part yet.');
    draw(null, { tree, bound: { ...some, drafts: ['posts'] }, preview: true });
    expect(at('l').dataset.draft).toBe(undefined);
    draw(null, { tree, bound: some });
    expect(at('l').dataset.draft).toBe(undefined);
  });

  it('names the field when it goes through the values of one', () => {
    const tree = node('page', 'section', {}, [{ ...node('l', 'collection-list', {}, [node('p', 'image', {})]), binding: { collection: 'posts', field: 'photos' } }]);
    draw(null, { tree, bound: { nodes: { l: { rows: [], total: 0 } }, problems: {} } });
    expect(at('l').dataset.note).toBe('This item has nothing in “photos”, so it is empty on your site');
  });
});

describe('what an item leads to', () => {
  const list = node('l', 'collection-list', {}, [
    { ...node('t', 'heading', { level: 2 }), binding: { collection: 'posts', field: '$title', props: { href: '$url' } } },
  ]);
  const tree = node('page', 'section', {}, [{ ...list, binding: { collection: 'posts', list: { per_page: 1 } } }]);
  const html = '<nav class="gesso-pages" aria-label="Pages"><ul><li><a href="/page/2/">2</a></li></ul></nav>';
  const rows = [{ t: { text: 'Tea', href: '/posts/tea/', hidden: false } }];

  it('is a link inside its title, and links to more pages below the list', () => {
    draw(null, { tree, bound: { nodes: { l: { rows, total: 2 } }, problems: {}, pager: { node: 'l', html } } });
    const link = at('t').querySelector('a')!;
    expect([at('t').localName, link.textContent, link.getAttribute('href')]).toEqual(['h2', 'Tea', '/posts/tea/']);
    expect(at('l').lastElementChild!.className).toBe('gesso-pages');
    expect(at('l').lastElementChild!.textContent).toBe('2');
  });

  it('is nothing more when there is one page, and no address', () => {
    draw(null, { tree, bound: { nodes: { l: { rows: [{ t: { text: 'Tea', hidden: false } }], total: 1 } }, problems: {} } });
    expect(at('t').innerHTML).toBe('Tea');
    expect(at('l').querySelector('nav')).toBe(null);
  });
});

describe('text that is being typed', () => {
  const type = (text: string) => {
    at('h').textContent = text;
    at('h').dispatchEvent(new InputEvent('input', { bubbles: true }));
  };

  it('stays as typed when the page comes back with it, and changes with an undo', () => {
    double(at('h'));
    type('Hello you');
    title = 'Hello you';
    const words = at('h').firstChild;
    draw('h', { echo: true });
    expect(at('h').firstChild).toBe(words);
    title = 'Hello';
    draw('h');
    expect(at('h').textContent).toBe('Hello');
    // What is typed next goes on from there.
    type('Hello all');
    expect(said('gesso:edit').at(-1)).toMatchObject({ id: 'h', text: 'Hello all' });
  });

  it('is not replaced by a page that was sent before the last letters', () => {
    double(at('h'));
    type('Hello y');
    type('Hello yo');
    title = 'Hello y';
    draw('h', { heard: before.edits + 1 });
    expect(at('h').textContent).toBe('Hello yo');
  });

  it('starts another undo step after a pause and when letters are taken away', () => {
    const now = vi.spyOn(Date, 'now').mockReturnValue(1e6);
    double(at('h'));
    type('Hello y');
    now.mockReturnValue(1e6 + 200);
    type('Hello yo');
    expect(said('gesso:step')).toHaveLength(1);
    now.mockReturnValue(1e6 + 2000);
    type('Hello you');
    expect(said('gesso:step')).toHaveLength(2);
    type('Hello yo');
    expect(said('gesso:step')).toHaveLength(3);
    now.mockRestore();
  });

  it('counts typing over a selection as typing, and a paste as a step', () => {
    double(at('h'));
    const steps = said('gesso:step').length;
    type('T');
    type('Ty');
    type('Typ');
    expect(said('gesso:step')).toHaveLength(steps + 1);
    type('Typ and a long pasted text');
    expect(said('gesso:step')).toHaveLength(steps + 2);
  });
});

describe('Enter in a line', () => {
  const lines = (repeats?: string) => ({
    tree: node('page', 'section', {}, [
      node('card', 'container', repeats ? { repeats: 'price' } : {}, [
        node('cost', 'container', {}, [node('amount', 'text', { text: '$8' }), node('per', 'text', { text: 'a month' })]),
        node('list', 'container', repeats ? { repeats } : {}, [node('one', 'text', { text: 'One' }), node('two', 'text', { text: '' , optional: true })]),
      ]),
    ]),
  });
  const enterAt = (id: string, end = true) => {
    double(at(id));
    getSelection()!.selectAllChildren(at(id));
    if (end) getSelection()!.collapseToEnd();
    else getSelection()!.collapseToStart();
    press('Enter', {}, at(id));
    return said('gesso:act');
  };

  it('asks for the next one in a list of lines, and only at the end of what is written', () => {
    draw(null, lines('line'));
    expect(enterAt('one', false)).toEqual([]);
    expect(at('one').textContent).toBe('One');
    draw('one', lines('line'));
    expect(enterAt('one')).toEqual([{ type: 'gesso:act', what: 'again', id: 'one' }]);
  });

  it('adds nothing after an amount, after an empty line, or in a list that is not marked', () => {
    draw(null, lines('line'));
    expect(enterAt('amount')).toEqual([]);
    expect(at('amount').textContent).toBe('$8');
    press('Escape', {}, at('amount'));
    draw(null, lines('line'));
    expect(enterAt('two')).toEqual([]);
    press('Escape', {}, at('two'));
    draw(null, lines());
    expect(enterAt('one')).toEqual([]);
    press('Escape', {}, at('one'));
  });

  it('keeps what was typed when it is left with Escape', () => {
    draw(null, lines('line'));
    double(at('one'));
    at('one').textContent = 'One more';
    at('one').dispatchEvent(new InputEvent('input', { bubbles: true }));
    press('Escape', {}, at('one'));
    expect(said('gesso:edit').at(-1)).toMatchObject({ id: 'one', text: 'One more' });
  });
});

describe('formatted text on the canvas', () => {
  // First: once they are there, they stay.
  it('says when its tools did not load, and tries again', async () => {
    const script = () => document.querySelector<HTMLScriptElement>('script[src$="assets/write.js"]');
    double(at('t'));
    script()!.onerror?.(new Event('error'));
    await vi.waitFor(() => expect(said('gesso:unwritable')).toHaveLength(1));
    expect(script()).toBeNull();
    double(at('t'));
    expect(script()).not.toBeNull();
  });

  it('is written with the writing editor, in its own place', async () => {
    await write();
    expect(place).toMatchObject({ html: '<p>One</p><p>Two</p>', block: at('t') });
    expect(said('gesso:editing')).toEqual([{ type: 'gesso:editing', id: 't' }]);
    place!.change('<p>One</p><p>Two!</p>', 7);
    expect(said('gesso:edit')).toEqual([{ type: 'gesso:edit', id: 't', text: '<p>One</p><p>Two!</p>', whole: true, n: before.edits + 1 }]);
    body = '<p>One</p><p>Two!</p>';
    draw('t', { echo: true });
    expect(writing.show).not.toHaveBeenCalled();
    // Undo.
    body = '<p>One</p><p>Two</p>';
    draw('t');
    expect(writing.show).toHaveBeenCalledWith('<p>One</p><p>Two</p>');
  });

  it('is left with Escape, and then drawn as it is stored', async () => {
    await write();
    const block = at('t');
    place!.leave();
    expect(writing.stop).toHaveBeenCalled();
    expect(said('gesso:editing').at(-1)).toEqual({ type: 'gesso:editing' });
    expect(at('t')).not.toBe(block);
    expect(at('t').innerHTML).toBe('<p>One</p><p>Two</p>');
  });

  it('is left when another block is picked, but not for a selection from before', async () => {
    await write();
    draw('h', { picks: before.picks });
    expect(writing.stop).not.toHaveBeenCalled();
    tell({ type: 'gesso:sel', id: 'h', picks: before.picks + said('gesso:select').length });
    expect(writing.stop).toHaveBeenCalledOnce();
  });

  it('stays open while a picture is going up', async () => {
    await write();
    writing.busy.mockReturnValue(true);
    draw('h');
    expect(writing.stop).not.toHaveBeenCalled();
    writing.busy.mockReturnValue(false);
    place!.settled();
    await vi.waitFor(() => expect(writing.stop).toHaveBeenCalled());
  });

  it('is left when the page may no longer be changed, and when its block is gone', async () => {
    await write();
    draw('t', { editable: false });
    expect(writing.stop).toHaveBeenCalledOnce();
    draw('t');
    place = null;
    await write();
    tell({ type: 'gesso:tree', tree: node('page', 'section', {}, []), selection: 't', marks: [], editable: true, picks: before.picks + said('gesso:select').length });
    expect(writing.stop).toHaveBeenCalledTimes(2);
  });

  it('gets its pictures and pages from the editor around the canvas', async () => {
    await write();
    const link = place!.ask('link', 'about');
    const file = new File(['x'], 'x.png');
    const up = place!.upload(file);
    const [first, second] = said('gesso:ask');
    expect(first).toMatchObject({ what: 'link', words: 'about' });
    expect(second).toMatchObject({ what: 'upload', file });
    tell({ type: 'gesso:answer', n: second.n, error: 'Too large.' });
    await expect(up).rejects.toThrow('Too large.');
    tell({ type: 'gesso:answer', n: first.n, value: { href: '/about', label: 'About' } });
    await expect(link).resolves.toEqual({ href: '/about', label: 'About' });
  });
});

describe('styles of the site and shared parts', () => {
  const show = (...children: unknown[]) => draw(null, { tree: node('page', 'page', {}, children) });

  it('wears a style by its name, beside the class of formatted text', () => {
    show(node('a', 'text', { text: 'x', look: 'lead' }), node('b', 'button', { label: 'x', look: 'quiet' }), node('c', 'text', { text: '<p>x</p>', rich: true, look: 'lead' }));
    expect(at('a').className).toBe('t-lead');
    expect(at('b').className).toBe('gesso-button b-quiet');
    expect(at('c').className).toBe('gesso-rich t-lead');
  });

  it('shows how a block looks while it is pointed at or focused', () => {
    const style = { 'mobile:hover:color': '#111111', 'focus:color': '#222222', 'hover:color': '#333333', color: '#444444', 'hover:position': 'fixed' };
    show({ ...node('a', 'button', { label: 'x' }), style });
    expect(at('a').getAttribute('style')).toBe('color: rgb(68, 68, 68);');
    const css = document.adoptedStyleSheets.at(-1)!;
    const rules = [...css.cssRules].map((rule) => rule.cssText.replace(/\s+/g, ' '));
    expect(rules).toHaveLength(3);
    expect(rules[0]).toMatch(/\[data-state="?a"?\]:hover.*!important/);
    expect(rules[1]).toContain('480px');
    expect(rules[2]).toContain(':focus-visible');
    // Without such a style nothing is left behind.
    show(node('a', 'button', { label: 'x' }));
    expect(css.cssRules).toHaveLength(0);
  });

  it('wears block styles after the style of its text, whatever the block is', () => {
    const fold = node('f', 'accordion', { text: 'x', classes: 'card' });
    show(node('a', 'text', { text: 'x', look: 'lead', classes: 'card wide' }), node('s', 'section', { classes: 'card' }), node('d', 'divider', { classes: 'thin' }), fold);
    expect(at('a').className).toBe('t-lead c-card c-wide');
    expect(at('s').className).toBe('c-card');
    expect(at('d').className).toBe('c-thin gesso-line');
    expect(at('f').className).toBe('gesso-fold c-card');
  });

  it('shows dark mode only while it is asked for, and the look of a state on the chosen block', () => {
    const style = { color: '#444444', 'dark:color': '#eeeeee', 'mobile:dark:color': '#ffffff', 'active:opacity': '0.5', 'parent-hover:opacity': '0.8', 'enter:opacity': '0' };
    show({ ...node('a', 'button', { label: 'x' }), style }, node('b', 'text', { text: 'x' }));
    expect(at('a').style.color).toBe('rgb(68, 68, 68)');
    const rules = () => [...document.adoptedStyleSheets.at(-1)!.cssRules].map((rule) => rule.cssText.replace(/\s+/g, ' '));
    // Nothing moves while somebody works on the page.
    expect(rules()).toHaveLength(2);
    expect(rules()[0]).toMatch(/^:hover ?> ?\[data-state/);
    tell({ type: 'gesso:shown', dark: true, night: { b: { 'dark:color': '#8b8b8b' } } });
    expect(document.documentElement.dataset.mode).toBe('dark');
    expect([at('a').style.color, at('b').style.color]).toEqual(['rgb(238, 238, 238)', 'rgb(139, 139, 139)']);
    tell({ type: 'gesso:sel', id: 'a', picks: said('gesso:select').length + before.picks });
    tell({ type: 'gesso:shown', state: 'active' });
    expect(document.documentElement.dataset.mode).toBe('light');
    expect([at('a').style.color, at('a').style.opacity, at('b').style.color]).toEqual(['rgb(68, 68, 68)', '0.5', '']);
    tell({ type: 'gesso:shown' });
    expect(at('a').style.opacity).toBe('');
  });

  it('draws the blocks of a part, and a click on them picks the part', () => {
    const part = node('p', 'part', { part: 'call' }, [node('p.s', 'section', {}, [node('p.t', 'heading', { text: 'Call us', level: 2 })])]);
    show(node('h', 'heading', { text: 'Hi' }), part);
    const heading = at('p').querySelector('section > h2')!;
    expect(heading.textContent).toBe('Call us');
    expect(at('p').style.display).toBe('contents');
    expect(document.querySelectorAll('[data-node-id="p.t"]')).toHaveLength(0);
    heading.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    expect(said('gesso:select').at(-1)?.id).toBe('p');
    show(node('h', 'heading', { text: 'Hi' }), node('p', 'part', { part: 'call' }));
    expect(at('p').dataset.empty).toBe('This shared part has nothing to show');
  });

  it('leads from the header to the shared part that it is', () => {
    const before = [{ region: 'header', node: node('top.s', 'section', {}, [node('top.t', 'heading', { text: 'Call us', level: 2 })]) }];
    tell({ type: 'gesso:site', site: { siteId: 's', root: null, before, after: [{ region: 'site-footer', html: '<p id="f">Bye</p>' }], extras: null } });
    show(node('h', 'heading', { text: 'Hi' }));
    const open = document.getElementById('lock-open')!;
    const click = (el: Element) => el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    click(document.querySelector('[data-region="header"] h2')!);
    expect(open.textContent).toBe('Edit the header');
    click(open);
    expect(said('gesso:open').at(-1)).toMatchObject({ region: 'header', part: 'top' });
    // The words of a part are for whoever writes. The menu is not.
    click(document.querySelector('[data-region="site-footer"]')!);
    expect(open.hidden).toBe(true);
    draw(null, { opens: ['site-footer'] });
    click(document.querySelector('[data-region="site-footer"]')!);
    expect(open.hidden).toBe(false);
    click(open);
    expect(said('gesso:open').at(-1)).toMatchObject({ region: 'site-footer', part: '' });
    tell({ type: 'gesso:site', site: { siteId: 's', root: null, before: [], after: [], extras: null } });
  });

  it('has the styles of the site, of rich text and of its galleries in the order of a published page', () => {
    const site = (extras: object | null) => tell({ type: 'gesso:site', site: { siteId: 's', root: null, before: [], after: [], extras } });
    site({ css: '.gesso-icon{color:red}', parts: 'details{color:red}' });
    const found = document.adoptedStyleSheets.map((one) => [...one.cssRules].map((rule) => rule.cssText).join(' '));
    // Between them is the look of rich text, which a test page does not have, and at the end that of the states.
    expect(found).toEqual([expect.stringContaining('.gesso-icon'), '', expect.stringContaining('details'), '']);
    site(null);
  });

  it('leaves out the element of the page around a part with one block, as published', () => {
    show(node('p', 'part', { part: 'call' }, [node('p.s', 'section', {})]));
    expect(at('page').style.display).toBe('contents');
    show(node('p', 'part', { part: 'call' }, [node('p.s', 'section', {}), node('p.t', 'section', {})]));
    expect(at('page').style.display).toBe('');
  });
});

describe('an earlier version', () => {
  const [CAME, WENT, END] = ['\uE000', '\uE001', '\uE002'];
  it('marks the words that came and went, and only when it was asked to', () => {
    title = `Hello ${WENT}old${END}${CAME}new${END} world`;
    body = `<p>One <strong>${CAME}two${END}</strong></p>`;
    draw(null, { editable: false, preview: true, dyed: true });
    expect(at('h').innerHTML).toBe('Hello <del data-dye="">old</del><ins data-dye="">new</ins> world');
    expect(at('t').innerHTML).toBe('<p>One <strong><ins data-dye="">two</ins></strong></p>');
    expect(at('u').querySelector('[data-dye]')).toBeNull();
  });
  it('goes to the first change by itself', () => {
    const top = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      return new DOMRect(0, this.nodeName === 'INS' ? 900 : 0, 10, 10);
    });
    const went = vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
    title = `Hello ${CAME}new${END}`;
    draw(null, { editable: false, preview: true, dyed: true });
    title = 'Hello';
    draw(null, { editable: false, preview: true });
    expect(went.mock.calls).toEqual([[0, 900 - innerHeight / 3]]);
    top.mockRestore();
    went.mockRestore();
  });
  it('leaves a page that is edited alone', () => {
    title = `Hello ${CAME}new${END}`;
    draw(null, { dyed: true });
    expect(at('h').querySelector('ins')).toBeNull();
  });
});

describe('blocks that the server draws', () => {
  const one = (block: object, drawn: object = {}, selection: string | null = null, more: object = {}) =>
    draw(selection, { tree: node('page', 'section', {}, [block]), bound: { nodes: {}, problems: {}, drawn }, ...more });

  it('are the ones of the registry', () => {
    const drawn = BLOCK_KINDS.filter((kind) => blockOf(kind)?.drawn);
    expect(drawn.length).toBeGreaterThan(0);
    for (const kind of drawn) {
      one(node('b', kind, {}), { b: '<i class="own">drawn</i>' });
      expect(at('b').outerHTML.replace(' style=""', ''), kind).toBe('<i class="own" data-node-id="b">drawn</i>');
    }
  });

  it('stand on the canvas as published, with their own style', () => {
    one({ ...node('b', 'icon', { icon: 'phone' }), style: { color: 'red' } }, { b: '<a class="gesso-icon" href="tel:1" aria-label="Call"><svg></svg></a>' });
    expect(at('b').localName).toBe('a');
    expect(at('b').getAttribute('aria-label')).toBe('Call');
    expect(at('b').style.color).toBe('red');
  });

  it('name what is still to be chosen, and only while somebody edits', () => {
    one(node('b', 'form', {}));
    expect(at('b').dataset.empty).toBe('Choose a form');
    one(node('b', 'form', { form: 'x' }));
    expect(at('b').dataset.empty).toBe('form');
    for (const [kind, props, says] of [
      ['audio', {}, 'Choose a recording'],
      ['code', {}, 'Paste your code'],
      ['embed', {}, 'Add the address: map or video'],
      ['embed', { shows: 'booking' }, 'Add the address: Booking calendar'],
      ['embed', { shows: 'film' }, 'Add the address: YouTube or Vimeo'],
    ] as const) {
      one(node('b', kind, props));
      expect(at('b').dataset.empty).toBe(says);
    }
    one(node('b', 'form', {}), {}, null, { preview: true });
    expect(at('b')).toBeNull();
  });

  it('do not play when they are clicked', () => {
    one(node('b', 'video', { src: '/media/a.mp4' }), { b: '<video class="gesso-video" src="/media/a.mp4" controls></video>' });
    expect(at('b').hasAttribute('controls')).toBe(false);
  });
});

describe('text that folds out', () => {
  const fold = () => node('page', 'section', {}, [node('q', 'accordion', { text: 'Do you deliver?', look: 'lead' }, [node('a', 'text', { text: 'Yes.' })])]);
  const show = (selection: string | null, more: object = {}) => draw(selection, { tree: fold(), ...more });

  it('is open while somebody works on it', () => {
    show(null);
    expect(at('q').outerHTML.replaceAll(' style=""', '')).toBe(
      '<details data-node-id="q" class="gesso-fold"><summary data-node-id="q" class="t-lead" data-text="">Do you deliver?</summary><p data-node-id="a" data-text="">Yes.</p></details>',
    );
    for (const id of ['q', 'a']) {
      tell({ type: 'gesso:sel', id, picks: before.picks });
      expect(at('q').hasAttribute('open'), id).toBe(true);
      tell({ type: 'gesso:sel', id: null, picks: before.picks });
      expect(at('q').hasAttribute('open'), id).toBe(false);
    }
    show('a', { preview: true });
    expect(at('q').hasAttribute('open')).toBe(false);
  });

  it('is written in place', () => {
    show('q');
    const line = document.querySelector<HTMLElement>('summary')!;
    double(line);
    expect(line.isContentEditable || line.hasAttribute('contenteditable')).toBe(true);
    line.textContent = 'Do you ship?';
    line.dispatchEvent(new InputEvent('input', { bubbles: true }));
    expect(said('gesso:edit').at(-1)).toMatchObject({ id: 'q', text: 'Do you ship?' });
    expect(document.querySelectorAll('[data-twin]')).toHaveLength(0);
  });
});

describe('a picture that is not chosen yet', () => {
  const click = (id: string) => at(id).dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  const pictures = { tree: node('page', 'section', {}, [node('bare', 'image', {}), node('full', 'image', { src: '/media/a.webp', alt: '' })]) };
  afterEach(() => void tell({ type: 'gesso:mode', direct: false }));

  it('is asked for with the first click while somebody writes', () => {
    tell({ type: 'gesso:mode', direct: true });
    draw(null, pictures);
    click('full');
    expect(said('gesso:act')).toEqual([]);
    click('bare');
    expect(said('gesso:act')).toEqual([{ type: 'gesso:act', what: 'picture', id: 'bare' }]);
  });

  it('is only selected while somebody builds, or may not change it', () => {
    draw(null, pictures);
    click('bare');
    tell({ type: 'gesso:mode', direct: true });
    draw(null, { ...pictures, editable: false });
    click('bare');
    expect(said('gesso:act')).toEqual([]);
  });
});

describe('blocks that give their children a place', () => {
  const line = (id: string, more: object = {}) => ({ ...node(id, 'text', { text: id }), ...more });
  const shown = (block: unknown, selection: string | null = null, more: object = {}) => {
    draw(selection, { tree: node('page', 'section', {}, [block]), ...more });
    const plain = document.querySelector('#page section')!.innerHTML;
    return plain.replace(/ (style|data-node-id|data-text|data-bound)="[^"]*"/g, '');
  };

  it('draws them as the page is published', () => {
    const button = node('b', 'button', { label: 'Go' });
    expect(shown(node('l', 'list', { marks: 'ticks' }, [line('One'), button]))).toBe(
      '<ul class="gesso-list gesso-ticks"><li>One</li><li><button type="button" class="gesso-button">Go</button></li></ul>',
    );
    expect(shown(node('q', 'quote', {}, [line('Good'), line('Ann')]))).toBe('<figure class="gesso-quote"><blockquote>Good</blockquote><figcaption>Ann</figcaption></figure>');
    const rows = [node('x', 'container', {}, [line('What'), line('Price')]), node('y', 'container', {}, [line('Cut'), line('12', { binding: { collection: 'c', field: 'f' } })])];
    expect(shown(node('t', 'table', { text: 'Prices', head: true, side: true }, rows))).toBe(
      '<div class="gesso-sheet"><table><caption>Prices</caption><tbody><tr><th scope="col">What</th><th scope="col">Price</th></tr><tr><th scope="row">Cut</th><td><p>{f}</p></td></tr></tbody></table></div>',
    );
  });

  it('shows the tab somebody works on, else the one that is open from the start', () => {
    const tab = (id: string, open = false) => node(id, 'accordion', { text: id, open }, [line('in-' + id)]);
    const tabs = node('t', 'tabs', {}, [tab('a'), tab('b'), tab('c', true)]);
    const open = () => [...document.querySelectorAll('.gesso-tabs > [open]')].map((el) => el.getAttribute('data-node-id') ?? el.querySelector('summary')!.textContent);
    shown(tabs);
    expect(open()).toEqual(['c']);
    shown(tabs, 'in-b');
    expect(open()).toEqual(['b']);
    shown({ ...tabs, children: tabs.children.slice(0, 2) });
    expect(open()).toEqual(['a']);
  });
});
