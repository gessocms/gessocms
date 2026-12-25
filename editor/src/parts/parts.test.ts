import { describe, expect, it } from 'vitest';
import type { Node } from '../state/types';
import { toPart, toSections, type PartNode } from './ops';
import { ownFields, withOwn } from './own';
import { partIds, withParts, type SharedPart } from './parts';

const heading = (id: string, text: string): Node => ({ id, kind: 'heading', props: { text, level: 2 }, children: [] });
const blocks: Node[] = [
  {
    id: 's', kind: 'section', props: {}, style: { padding: '40px' }, children: [
      heading('t', 'Call us'),
      { id: 'b', kind: 'button', props: { label: 'Call', href: '/call' }, children: [] },
      { id: 'i', kind: 'image', props: { src: '/a.png', alt: 'A phone' }, children: [] },
      { id: 'x', kind: 'text', props: { text: '' }, binding: { collection: 'posts', field: 'title' }, children: [] },
    ],
  },
];
const call: SharedPart = { id: 'call', name: 'Call', revision: 1, updatedAt: 1, publishedAt: 1, standing: { public: true, pending: 'none', goesLiveAt: null, review: null, unreadBy: null }, blocks };
const use = (id: string, own?: PartNode['props']['own']): PartNode => ({ id, kind: 'part', props: { part: 'call', ...(own && { own }) }, children: [] });
const page = (...children: Node[]): Node => ({ id: 'p', kind: 'page', props: {}, children });

describe('shared parts on a page', () => {
  it('draws the blocks with the words of the page', () => {
    const root = page(heading('h', 'Hi'), use('one', { t: { text: 'Book' }, b: { text: 'Write', href: '/write' } }), use('two'));
    const drawn = withParts(root, { call });
    expect(drawn.children[0]).toBe(root.children[0]);
    const [, one, two] = drawn.children;
    expect(one.children[0].children[0]).toMatchObject({ id: 'one.t', props: { text: 'Book' } });
    // A button keeps its words in another property.
    expect(one.children[0].children[1].props).toEqual({ label: 'Write', href: '/write' });
    expect(two.children[0].children[0]).toMatchObject({ id: 'two.t', props: { text: 'Call us' } });
    expect(withParts(page(heading('h', 'Hi')), {})).toEqual(page(heading('h', 'Hi')));
    expect(partIds(root)).toEqual(['call']);
  });

  it('offers what may differ, and forgets it when it is cleared', () => {
    const fields = ownFields(blocks);
    expect(fields.map(({ id, key, shared }) => [id, key, shared])).toEqual([
      ['t', 'text', 'Call us'],
      ['b', 'text', 'Call'],
      ['b', 'href', '/call'],
      ['i', 'src', '/a.png'],
      ['i', 'alt', 'A phone'],
    ]);
    const own = withOwn(withOwn({}, fields[1], 'Write'), fields[2], '/write');
    expect(own).toEqual({ b: { text: 'Write', href: '/write' } });
    expect(withOwn(withOwn(own, fields[1], ''), fields[2], '')).toEqual({});
  });

  it('wears the look that a page chose, and keeps to what the part leaves to it', () => {
    const [section] = blocks;
    const title = { ...heading('t', 'Call us'), props: { text: 'Call us', level: 2, shared: { name: 'Headline' } } } as Node;
    const small = { ...heading('n', 'By law'), props: { text: 'By law', level: 3, shared: { fixed: true } } } as Node;
    const inner = { ...heading('in.t', 'Open'), props: { text: 'Open', level: 3, shared: { hideable: true } } } as Node;
    const usual = [{ ...section, children: [title, small, inner] } as Node];
    const part = { ...call, blocks: undefined, variants: [{ id: 'dark', name: 'Dark' }], looks: { dark: [{ ...usual[0], style: { color: 'white' } } as Node] } };
    const own = { t: { text: 'Book' }, n: { text: 'No' }, 'in.t': { hidden: true as const } };
    const dark: PartNode = { ...use('one', own), props: { part: 'call', variant: 'dark', own } };
    expect(partIds(page(dark, use('two')))).toEqual(['call:dark', 'call']);
    const [drawn] = withParts(page(dark), { call: part }).children[0].children;
    expect(drawn.style).toEqual({ color: 'white' });
    expect(drawn.children.map(({ id, props }) => [id, (props as { text: string }).text])).toEqual([['one.t', 'Book'], ['one.n', 'By law']]);
    // One that this page leaves out can come back, and what is the same everywhere is not offered.
    expect(ownFields(usual, own).map(({ id, key, name }) => [id, key, name])).toEqual([['t', 'text', 'Headline'], ['in.t', 'hidden', undefined]]);
    expect(ownFields(usual).map(({ key }) => key)).toEqual(['text', 'hidden', 'text']);
    expect(withOwn(own, { id: 'in.t', key: 'hidden' }, '')).toEqual({ t: { text: 'Book' }, n: { text: 'No' } });
    // As a normal section it says nothing about pages any more.
    const { patch } = toSections(page(dark), dark, part);
    expect(JSON.stringify(patch)).not.toContain('shared');
    expect(patch).toHaveLength(2);
  });

  it('takes the place of a section, and gives it back as one', () => {
    const root = page(heading('h', 'Hi'), blocks[0], heading('e', 'Bye'));
    const made = toPart(root, 's', 'call');
    expect(made.patch).toMatchObject([
      { op: 'remove', id: 's' },
      { op: 'insert', parent: 'p', index: 1, node: { id: made.id, kind: 'part', props: { part: 'call' } } },
    ]);
    const node = use('one', { t: { text: 'Book' } });
    const { patch, id } = toSections(page(heading('h', 'Hi'), node), node, call);
    expect(patch).toHaveLength(2);
    const insert = patch[1];
    if (insert.op !== 'insert') throw new Error('no insert');
    expect(insert).toMatchObject({ parent: 'p', index: 1, node: { kind: 'section', style: { padding: '40px' } } });
    expect(insert.node.id).toBe(id);
    expect(insert.node.children[0].props).toEqual({ text: 'Book', level: 2 });
    // Its blocks are new ones, so the part can be used again beside it.
    expect(insert.node.children.map((each) => each.id)).not.toContain('t');
  });
});
