import { describe, expect, it } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { cssOk } from '../canvas/css';
import { findNode, type Node } from '../state';
import { createStore } from '../state/edits';
import { applyPatch } from '../state/patch';
import { BLOCK_KINDS } from '../blocks/registry';
import { clipUtf8, insertOp, makeBlock, newNodeId, removeOp } from './blocks';

const fresh = () => structuredClone(fixturePage.root);

describe('newNodeId', () => {
  it('returns 26 Crockford characters', () => {
    const id = newNodeId();
    expect(id).toMatch(/^[0-9A-HJKMNP-TV-Z]{26}$/);
    expect(newNodeId()).not.toBe(id);
  });
});

describe('clipUtf8', () => {
  it('keeps text within 32 KiB of UTF-8 and does not split a character', () => {
    expect(clipUtf8('ok')).toBe('ok');
    const exact = 'é'.repeat(16 * 1024);
    expect(new TextEncoder().encode(exact).length).toBe(32 * 1024);
    expect(clipUtf8(exact)).toBe(exact);
    const over = exact + 'é';
    const clipped = clipUtf8(over);
    expect(clipped).toBe(exact);
    expect(new TextEncoder().encode(clipped).length).toBe(32 * 1024);
  });
});

describe('insertOp / removeOp', () => {
  it('inserts a heading after the selection and remove undoes it through the store', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    const node = makeBlock('heading', 'NEWHEADINGBLOCK00000000001');
    const op = insertOp(s.getState().page!.root, 'hero-title', node);
    expect(op).toEqual({
      op: 'insert',
      parent: 'hero',
      index: 1,
      node: { ...node, style: { margin: 'var(--site-space-m) 0 var(--site-space-m) 0' } },
    });
    s.apply([op!]);
    expect(findNode(s.getState().page!.root, node.id)?.kind).toBe('heading');
    s.apply([removeOp(s.getState().page!.root, node.id)!]);
    expect(findNode(s.getState().page!.root, node.id)).toBeUndefined();
    s.undo();
    expect(findNode(s.getState().page!.root, node.id)?.kind).toBe('heading');
    s.redo();
    expect(findNode(s.getState().page!.root, node.id)).toBeUndefined();
  });

  it('inserts inside a selected container and at the page end', () => {
    const root = fresh();
    const a = makeBlock('text', 'NEWTEXTBLOCK00000000000001');
    const inside = insertOp(root, 'hero', a);
    expect(inside).toMatchObject({ op: 'insert', parent: 'hero', index: 3 });
    const b = makeBlock('section', 'NEWSECTIONBLOCK00000000001');
    const end = insertOp(root, null, b);
    expect(end).toMatchObject({ op: 'insert', parent: 'root', index: 2 });
    for (const at of ['hero', 'hero-title']) expect(insertOp(root, at, b)).toMatchObject({ parent: 'root', index: 1 });
    const p = makeBlock('text', 'NEWTEXTBLOCK00000000000002');
    expect(insertOp(root, null, p)).toMatchObject({ op: 'insert', parent: 'footer', index: 1 });
    expect(insertOp(root, 'root', p)).toMatchObject({ op: 'insert', parent: 'footer', index: 1 });
    expect(removeOp(root, 'root')).toBeNull();
  });

  it('goes after a selected list when asked to, and not into it', () => {
    const list = makeBlock('collection-list', 'L'.repeat(26));
    const last = makeBlock('text', 'T'.repeat(26));
    const box = { id: 'box', kind: 'section' as const, props: {}, children: [list, last] };
    const root = { id: 'root', kind: 'page' as const, props: {}, children: [box] };
    const node = makeBlock('heading');
    expect(insertOp(root, list.id, node)).toMatchObject({ parent: list.id, index: 0 });
    expect(insertOp(root, list.id, node, true)).toMatchObject({ parent: 'box', index: 1 });
    expect(insertOp(root, last.id, node, true)).toMatchObject({ parent: 'box', index: 2 });
  });

  it('stays in a selected section, in the box that has its words', () => {
    const text = makeBlock('text', 'T'.repeat(26));
    const inner = { id: 'inner', kind: 'container' as const, props: {}, children: [text] };
    const box = { id: 'box', kind: 'section' as const, props: {}, children: [inner] };
    const root = { id: 'root', kind: 'page' as const, props: {}, children: [box] };
    expect(insertOp(root, 'box', makeBlock('heading'), true)).toMatchObject({ parent: 'inner', index: 1 });
    expect(insertOp(root, 'inner', makeBlock('heading'), true)).toMatchObject({ parent: 'box', index: 1 });
  });

  it('goes under the first words of a section, never beside them or into its list', () => {
    const box = (id: string, children: Node[], style = {}, props = {}) => ({ id, kind: 'container', props, style, children }) as unknown as Node;
    const words = (id: string, kind: 'heading' | 'text' = 'heading') => makeBlock(kind, id);
    const row = { display: 'flex' }, grid = { display: 'grid', 'grid-template-columns': 'repeat(2, minmax(0, 1fr))' }, column = { display: 'flex', 'flex-direction': 'column' };
    const into = (style: object, ...children: Node[]) => {
      const section = { ...box('s', children, style), kind: 'section' } as Node;
      const root = { id: 'root', kind: 'page', props: {}, children: [section] } as unknown as Node;
      const [chosen, end] = [insertOp(root, 's', makeBlock('text'), true), insertOp(root, null, makeBlock('text'))];
      expect([end?.parent, end?.index]).toEqual([chosen?.parent, chosen?.index]);
      return [chosen?.parent, chosen?.index];
    };
    const list = () => box('list', [box('card', [words('name')], column)], column, { repeats: 'price' });
    expect(into(row, box('words', [words('h')], column), makeBlock('button', 'b'))).toEqual(['words', 1]);
    expect(into(grid, makeBlock('image', 'i'), box('words', [words('h'), words('t', 'text')], column))).toEqual(['words', 2]);
    expect(into(column, words('h'), list())).toEqual(['s', 2]);
    expect(into({}, box('words', [words('h')]), list())).toEqual(['words', 1]);
    expect(into({}, list())).toEqual(['s', 1]);
    // Beside a price stands a price. What is none comes after them all.
    const root = { id: 'root', kind: 'page', props: {}, children: [{ ...box('s', [words('h'), list()], column), kind: 'section' }] } as unknown as Node;
    expect(insertOp(root, 'card', makeBlock('text'), true)).toMatchObject({ parent: 's', index: 2 });
    expect(insertOp(root, 'card', makeBlock('container'), true)).toMatchObject({ parent: 'list', index: 1 });
  });

  it('wraps a block in a section when the page has no section', () => {
    const root = { id: 'root', kind: 'page' as const, props: {}, children: [] };
    const node = makeBlock('text', 'NEWTEXTBLOCK00000000000003');
    const op = insertOp(root, null, node);
    expect(op).toMatchObject({ op: 'insert', parent: 'root', index: 0 });
    expect(op?.op === 'insert' && op.node.kind).toBe('section');
    expect(op?.op === 'insert' && op.node.children).toEqual([node]);
  });

  it('leaves room around a new block where its parent leaves none', () => {
    const text = makeBlock('text', 'T'.repeat(26));
    const margin = (style: Record<string, string>, kind: 'button' | 'image' | 'link' | 'text' | 'section', at: string) => {
      const box = { id: 'box', kind: 'section' as const, props: {}, style, children: [text, { ...text, id: 'last' }] };
      const root = { id: 'root', kind: 'page' as const, props: {}, children: [box] };
      return insertOp(root, at, makeBlock(kind))?.node.style?.margin;
    };
    expect(margin({}, 'button', 'last')).toBe('var(--site-space-m) 12px 0 0');
    expect(margin({}, 'image', text.id)).toBe('var(--site-space-m) 0 var(--site-space-m) 0');
    expect(margin({ display: 'flex' }, 'image', 'last')).toBe('0 0 0 var(--site-space-m)');
    expect(margin({ display: 'flex', 'flex-direction': 'column' }, 'image', 'last')).toBe('var(--site-space-m) 0 0 0');
    expect(margin({ display: 'flex', gap: '8px' }, 'button', 'last')).toBeUndefined();
    // Text as far from its neighbours as everything else, and not by the rules of the browser.
    expect(margin({}, 'text', 'last')).toBe('var(--site-space-m) 0 0 0');
    expect(margin({ gap: '8px' }, 'text', 'last')).toBe('0');
    // It brings its own.
    expect(margin({}, 'section', 'last')).toBeUndefined();
  });

  it('makes no section for somebody who may not change the design', () => {
    const root = { id: 'root', kind: 'page' as const, props: {}, children: [] };
    const text = makeBlock('text');
    expect(insertOp(root, null, text)?.node.kind).toBe('section');
    expect(insertOp(root, null, text, false, true)).toEqual({ op: 'insert', parent: 'root', index: 0, node: { ...text, style: { margin: '0' } } });
  });

  it('applyPatch insert then remove is identity', () => {
    const root = fresh();
    const node = makeBlock('button', 'NEWBUTTONBLOCK000000000001');
    const next = applyPatch(root, [insertOp(root, 'footer-text', node)!]);
    expect(findNode(next, node.id)?.props).toMatchObject({ label: 'Button' });
    expect(applyPatch(next, [removeOp(next, node.id)!])).toEqual(root);
  });
});

describe('makeBlock', () => {
  it('gives every block a style the server publishes, and no made-up address', () => {
    for (const kind of BLOCK_KINDS.filter((each) => each !== 'part' && each !== 'addon')) {
      const node = makeBlock(kind);
      const root = { id: 'root', kind: 'page' as const, props: {}, children: [] };
      expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node }])).not.toThrow();
      for (const [key, value] of Object.entries(node.style ?? {})) expect(cssOk(key, value), key).toBe(true);
    }
    expect(makeBlock('embed').props).toEqual({});
    expect(makeBlock('button').style).toMatchObject({ display: 'inline-block' });
  });
});
