import { describe, expect, it } from 'vitest';
import type { Binding, Node } from '../state/types';
import { boundTree, canPlug, listsAround } from './bound';
import { mainSource, sourceName } from './names';

const node = (id: string, kind: Node['kind'], binding?: Binding, children: Node[] = [], props: object = {}) =>
  ({ id, kind, props, children, ...(binding && { binding }) }) as Node;

const posts = (field?: string): Binding => ({ collection: 'posts', ...(field && { field }) });
const page = () =>
  node('page', 'page', undefined, [
    node('intro', 'text', undefined, [], { text: 'Hello' }),
    node('list', 'collection-list', posts(), [
      node('card', 'container', undefined, [
        node('title', 'heading', posts('$title'), [], { text: 'Unused', level: 2, format: 'date:long' }),
        node('fixed', 'text', undefined, [], { text: 'Read on' }),
      ]),
    ]),
    node('open', 'collection-list', undefined, [node('loose', 'text')]),
  ]);

describe('what is asked about bindings', () => {
  it('has only the bound nodes, so typing elsewhere asks nothing', () => {
    const before = JSON.stringify(boundTree(page()));
    const typed = page();
    (typed.children[0].props as { text: string }).text = 'Hello there';
    (typed.children[1].children[0].children[0].props as { text: string }).text = 'Other';
    expect(JSON.stringify(boundTree(typed))).toBe(before);
    expect(before).not.toContain('intro');
    expect(before).toContain('"format":"date:long"');
  });

  it('keeps the blocks inside a bound one, which then shows without a value', () => {
    const link = node('link', 'link', posts('$title'), [node('icon', 'image')]);
    expect(boundTree(node('page', 'page', undefined, [link]))?.children[0].children).toHaveLength(1);
  });

  it('is nothing on a page without bindings', () => {
    expect(boundTree(node('page', 'page', undefined, [node('a', 'text')]))).toBeNull();
    // The server draws an icon, wherever it is.
    expect(boundTree(node('page', 'page', undefined, [node('a', 'icon'), node('b', 'text')]))?.children.map((c) => c.id)).toEqual(['a']);
  });
});

it('asks with the headings while something lists them', () => {
  const words = [node('h', 'heading', undefined, [], { text: 'Hours', level: 2 }), node('r', 'text', undefined, [], { text: '<h2>In it</h2>', rich: true }), node('p', 'text', undefined, [], { text: 'x' })];
  expect(boundTree(node('page', 'page', undefined, words))).toBeNull();
  const tree = boundTree(node('page', 'page', undefined, [...words, node('c', 'contents')]))!;
  expect(tree.children.map(({ id, props }) => [id, props.text])).toEqual([['h', 'Hours'], ['r', '<h2>In it</h2>'], ['c', undefined]]);
});

describe('where a block can show a field', () => {
  it('is in a list with a collection, or on an item template', () => {
    const root = page();
    const can = (kind: 'page' | 'item_template', id: string) => {
      const find = (n: Node): Node | undefined => (n.id === id ? n : n.children.map(find).find(Boolean));
      return canPlug({ root, kind }, find(root)!);
    };
    expect(can('page', 'title')).toBe(true);
    expect(can('page', 'fixed')).toBe(true);
    expect(can('page', 'intro')).toBe(false);
    expect(can('page', 'loose')).toBe(false);
    expect(can('page', 'card')).toBe(false);
    expect(can('item_template', 'intro')).toBe(true);
  });

  it('finds the lists around a block, the nearest last', () => {
    const inner = node('inner', 'collection-list', posts('tags'), [node('tag', 'text')]);
    const root = node('page', 'page', undefined, [node('outer', 'collection-list', posts(), [inner])]);
    expect(listsAround(root, 'tag').map((n) => n.id)).toEqual(['outer', 'inner']);
    expect(listsAround(root, 'outer')).toEqual([]);
  });
});

describe('names', () => {
  it('read like words', () => {
    expect(['cover_image', '$title', '$url', 'author.$title', 'author.job_title'].map(sourceName)).toEqual([
      'cover image', 'title', 'address', 'author title', 'author job title',
    ]);
  });

  it('come from the part that shows first', () => {
    const props = { src: 'cover', alt: '$title', href: '$url' };
    expect(mainSource(node('a', 'image', { collection: 'posts', props }))).toBe('cover');
    expect(mainSource(node('a', 'link', { collection: 'posts', props: { href: '$url', label: '$title' } }))).toBe('$title');
    expect(mainSource(node('a', 'link', { collection: 'posts', href: 'link' }))).toBe('link');
    expect(mainSource(node('a', 'text'))).toBe('');
  });
});
