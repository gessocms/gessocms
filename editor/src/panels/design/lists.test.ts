import { beforeAll, describe, expect, it } from 'vitest';
import { findNode, type Node, type Op } from '../../state';
import { createStore } from '../../state/edits';
import { applyPatch } from '../../state/patch';
import { insertOp, makeBlock } from '../../layers/blocks';
import { addresses, bindField, chooseCollection, collectionsFrom, knownCollections, limitItems, listAround, loadCollections, shows, type Collection } from './lists';

const field = (key: string, type: string) => ({ key, name: key, type });
const posts: Collection = {
  slug: 'posts',
  name: 'Posts',
  fields: [field('title', 'text'), field('cover', 'image'), field('body', 'richtext'), field('url', 'text'), field('author', 'ref')],
};
const people: Collection = { slug: 'people', name: 'People', fields: [field('title', 'text'), field('photo', 'image')] };

const node = (kind: Node['kind'], id: string, children: Node[] = [], more = {}): Node =>
  ({ id, kind, props: kind === 'text' ? { text: '' } : {}, children, ...more }) as Node;
const page = () => {
  const list = node('collection-list', 'list', [node('container', 'item', [node('text', 'line'), node('image', 'pic'), node('link', 'more')])]);
  return node('page', 'root', [node('section', 'top', [list, node('text', 'after')])]);
};
const get = (root: Node, id: string) => findNode(root, id)!;

let store: ReturnType<typeof createStore>;
beforeAll(() => {
  store = createStore();
});

describe('collection lists', () => {
  it('reads collections and ignores what it does not know', () => {
    globalThis.__gesso = { isRecord: (v: unknown) => typeof v === 'object' && v !== null && !Array.isArray(v) } as never;
    expect(collectionsFrom({ collections: [{ ...posts, id: 'x' }, { slug: 3 }, null] })).toEqual([posts]);
    expect(collectionsFrom(null)).toEqual([]);
  });

  it('remembers the collections of one site, and nothing for a page without one', async () => {
    expect(knownCollections(undefined)).toBeNull();
    await loadCollections('s1', async () => new Response(JSON.stringify({ collections: [posts] })));
    expect(knownCollections('s1')).toEqual([posts]);
    expect(knownCollections('s2')).toBeNull();
    expect(knownCollections(undefined)).toBeNull();
    await expect(loadCollections('s1', async () => new Response('', { status: 500 }))).rejects.toThrow('500');
  });

  it('offers only the fields a block can show', () => {
    expect(shows('image', posts.fields).map((f) => f.key)).toEqual(['cover']);
    expect(shows('text', posts.fields).map((f) => f.key)).toEqual(['title', 'body', 'url']);
    expect(shows('container', posts.fields)).toEqual([]);
    expect(addresses(posts.fields).map((f) => f.key)).toEqual(['title', 'url']);
  });

  it('finds the list a block repeats in', () => {
    const root = page();
    expect(listAround(root, 'pic')?.id).toBe('list');
    expect(listAround(root, 'after')).toBeNull();
    expect(listAround(root, 'list')).toBeNull();
  });

  it('fills an empty list with a first item and undoes it in one step', () => {
    const list = makeBlock('collection-list', '0'.repeat(26));
    const root = page();
    store.load({ id: 'p', name: 'P', root } as never);
    store.apply([insertOp(root, 'after', list)!]);
    const before = store.getState().page!.root;
    store.apply(chooseCollection(get(before, list.id), posts));
    const made = get(store.getState().page!.root, list.id);
    expect(made.binding).toEqual({ collection: 'posts' });
    expect(made.children[0].children.map((c) => [c.kind, c.binding?.field])).toEqual([
      ['image', 'cover'],
      ['heading', 'title'],
      ['text', 'body'],
    ]);
    store.undo();
    expect(store.getState().page!.root).toEqual(before);
    store.redo();
    expect(get(store.getState().page!.root, list.id)).toEqual(made);
  });

  it('keeps matching fields, the limit and an undo when the collection changes', () => {
    let root = page();
    const run = (ops: Op[]) => (root = applyPatch(root, ops));
    run(chooseCollection(get(root, 'list'), posts));
    run(limitItems(get(root, 'list'), '3'));
    run(bindField(get(root, 'line'), get(root, 'list'), 'field', 'title'));
    run(bindField(get(root, 'pic'), get(root, 'list'), 'field', 'cover'));
    run(bindField(get(root, 'more'), get(root, 'list'), 'href', 'url'));
    expect(get(root, 'more').binding).toEqual({ collection: 'posts', href: 'url' });
    store.load({ id: 'p', name: 'P', root } as never);
    store.apply(chooseCollection(get(root, 'list'), people));
    const next = store.getState().page!.root;
    expect(get(next, 'list').binding).toEqual({ collection: 'people', list: { limit: 3 } });
    expect(get(next, 'line').binding).toEqual({ collection: 'people', field: 'title' });
    expect(get(next, 'pic').binding).toBeUndefined();
    store.undo();
    expect(store.getState().page!.root).toEqual(root);
  });

  it('limits to a whole number from 1 to 1000, and removes the limit when cleared', () => {
    const list = node('collection-list', 'list', [], { binding: { collection: 'posts', list: { limit: 5 } } });
    const limit = (v: string) => (limitItems(list, v)[0] as { binding?: Node['binding'] } | undefined)?.binding?.list;
    expect(limit('2.4')).toEqual({ limit: 2 });
    expect(limit('0')).toEqual({ limit: 1 });
    expect(limit('99999')).toEqual({ limit: 1000 });
    expect(limit('')).toBeUndefined();
    expect(limitItems(list, '5')).toEqual([]);
  });

  it('unbinds a field without losing the bound link', () => {
    const list = node('collection-list', 'list', [], { binding: { collection: 'posts' } });
    const link = node('link', 'more', [], { binding: { collection: 'posts', field: 'title', href: 'url' } });
    expect(bindField(link, list, 'field', '')).toEqual([{ op: 'set_binding', id: 'more', binding: { collection: 'posts', href: 'url' } }]);
    const only = { ...link, binding: { collection: 'posts', field: 'title' } } as Node;
    expect(bindField(only, list, 'field', '')).toEqual([{ op: 'set_binding', id: 'more', binding: null }]);
  });

  it('puts a new list beside the list around the selection, never inside it', () => {
    const list = makeBlock('collection-list');
    expect(insertOp(page(), 'line', list)).toMatchObject({ parent: 'top', index: 1 });
    expect(insertOp(page(), 'top', list)).toMatchObject({ parent: 'top', index: 2 });
  });
});
