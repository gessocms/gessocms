import { beforeAll, describe, expect, it } from 'vitest';
import { findNode, type Node, type Op } from '../../state';
import { createStore } from '../../state/edits';
import { applyPatch } from '../../state/patch';
import { insertOp, makeBlock } from '../../layers/blocks';
import { partSource, scopesAt } from './bind';
import { collectionsFrom, knownCollections, loadCollections, type Collection } from './collections';
import { people, posts, tags } from './fixtures';
import { applyLayout, LAYOUTS } from './layouts';
import {
  chooseSource, comparesCurrent, comparisons, count, filterColumns, filterValue, listSource, listSources,
  pagedList, scopeOf, setList, sortColumns,
} from './lists';

const all = [posts, people, tags];

const node = (kind: Node['kind'], id: string, children: Node[] = [], more = {}): Node =>
  ({ id, kind, props: kind === 'text' ? { text: '' } : {}, children, ...more }) as Node;
const page = () => {
  const list = node('collection-list', 'list', [node('container', 'item', [node('text', 'line'), node('image', 'pic'), node('link', 'more')])]);
  return node('page', 'root', [node('section', 'top', [list, node('text', 'after')])]);
};
const get = (root: Node, id: string) => findNode(root, id)!;
const flat = (n: Node): Node[] => [n, ...n.children.flatMap(flat)];

let store: ReturnType<typeof createStore>;
beforeAll(() => {
  store = createStore();
  globalThis.__gesso = { isRecord: (v: unknown) => typeof v === 'object' && v !== null && !Array.isArray(v) } as never;
});

describe('collections', () => {
  const raw = {
    id: 'c-posts', slug: 'posts', name: 'Posts', singular_name: 'Post', route: 'blog', template_page_id: 't', title_field: 'title', items: 3,
    fields: posts.fields.map((f) => ({ ...f, id: 'f', required: false })),
  };

  it('are read, and what is not known is ignored', () => {
    expect(collectionsFrom({ collections: [raw, { slug: 3 }, null] })).toEqual([posts]);
    expect(collectionsFrom(null)).toEqual([]);
  });

  it('are remembered for one site, and nothing for a page without one', async () => {
    expect(knownCollections(undefined)).toBeNull();
    await loadCollections('s1', async () => new Response(JSON.stringify({ collections: [raw] })));
    expect(knownCollections('s1')).toEqual([posts]);
    expect(knownCollections('s2')).toBeNull();
    expect(knownCollections(undefined)).toBeNull();
    await expect(loadCollections('s1', async () => new Response('', { status: 500 }))).rejects.toThrow('500');
  });
});

describe('what a list repeats', () => {
  it('is a collection, and inside another item a field with several values', () => {
    expect(listSources([], all, false).collections.map((s) => s.value)).toEqual(['posts', 'people', 'tags']);
    const inPost = listSources([{ collection: posts, listed: true }], all, true);
    expect(inPost.collections).toEqual([]);
    expect(inPost.fields.map((s) => s.value)).toEqual(['posts.tags', 'posts.photos', 'posts.steps']);
    // On an item template a whole collection is fine as well.
    expect(listSources([{ collection: posts, listed: false }], all, false).collections).toHaveLength(3);
  });

  it('gives its blocks the items a reference points at', () => {
    expect(scopeOf('posts.tags', all)?.collection).toBe(tags);
    expect(scopeOf('posts.steps', all)).toMatchObject({ collection: posts, row: { key: 'steps' } });
    expect(scopeOf('gone', all)).toBeUndefined();
  });

  it('fills an empty list with a first layout and undoes it in one step', () => {
    const list = makeBlock('collection-list', '0'.repeat(26));
    store.load({ id: 'p', name: 'P', root: page() } as never);
    store.apply([insertOp(store.getState().page!.root, 'after', list)!]);
    const before = store.getState().page!.root;
    store.apply(chooseSource(get(before, list.id), 'posts', all));
    const made = get(store.getState().page!.root, list.id);
    expect(listSource(made)).toBe('posts');
    const shown = flat(made).flatMap((n) => partSource(n, n.kind === 'image' ? 'image' : 'text') ?? []);
    expect(shown).toEqual(['cover', 'day', '$title', 'summary']);
    store.undo();
    expect(store.getState().page!.root).toEqual(before);
    store.redo();
    expect(get(store.getState().page!.root, list.id)).toEqual(made);
  });

  it('keeps the fields that both collections have, and the limit', () => {
    let root = page();
    const run = (ops: Op[]) => (root = applyPatch(root, ops));
    run([
      { op: 'set_binding', id: 'list', binding: { collection: 'posts', list: { limit: 3, sort: [{ field: 'day', dir: 'desc' }] } } },
      { op: 'set_binding', id: 'line', binding: { collection: 'posts', field: 'title' } },
      { op: 'set_binding', id: 'pic', binding: { collection: 'posts', field: 'cover', props: { alt: '$title' } } },
      { op: 'set_binding', id: 'more', binding: { collection: 'posts', field: 'summary', href: '$url' } },
    ]);
    store.load({ id: 'p', name: 'P', root } as never);
    store.apply(chooseSource(get(root, 'list'), 'people', all));
    const next = store.getState().page!.root;
    expect(get(next, 'list').binding).toEqual({ collection: 'people', list: { limit: 3 } });
    expect(get(next, 'line').binding).toEqual({ collection: 'people', field: '$title' });
    expect(get(next, 'pic').binding).toEqual({ collection: 'people', props: { alt: '$title' } });
    expect(get(next, 'more').binding).toEqual({ collection: 'people', props: { href: '$url' } });
    store.undo();
    expect(store.getState().page!.root).toEqual(root);
  });
});

describe('ready-made layouts', () => {
  const list = () => makeBlock('collection-list', 'L'.repeat(26));

  it('show fields the collection has, whatever it is', () => {
    for (const value of ['posts', 'people', 'tags', 'posts.tags', 'posts.photos', 'posts.steps']) {
      const scope = scopeOf(value, all)!;
      const [slug, key] = value.split('.');
      for (const { id } of LAYOUTS) {
        const binding = { collection: slug, ...(key && { field: key }) };
        const root = node('page', 'root', [{ ...list(), binding } as Node]);
        const made = applyPatch(root, applyLayout(root.children[0], scope, id)).children[0];
        expect(made.children.length, value + ' ' + id).toBeGreaterThan(0);
        const bound = flat(made).slice(1).flatMap((n) => (n.binding ? [n.binding] : []));
        expect(bound.length, value + ' ' + id).toBeGreaterThan(0);
        for (const b of bound) expect(b.collection).toBe(scope.collection.slug);
      }
    }
  });

  it('replace one another without leaving anything behind', () => {
    const scope = scopeOf('posts', all)!;
    const root = node('page', 'root', [{ ...list(), binding: { collection: 'posts' }, style: { 'max-width': '900px' } } as Node]);
    const lay = (tree: Node, id: 'cards' | 'links') => applyPatch(tree, applyLayout(tree.children[0], scope, id));
    const links = lay(root, 'links').children[0];
    const again = lay(lay(root, 'cards'), 'links').children[0];
    expect(again.style).toEqual(links.style);
    expect(again.style?.['max-width']).toBe('900px');
    expect(again.children.map((c) => [c.kind, c.binding])).toEqual(links.children.map((c) => [c.kind, c.binding]));
  });

  it('link to the item only when its collection has pages', () => {
    const links = (scope: Collection) =>
      flat(applyPatch(node('page', 'r', [list()]), applyLayout(list(), { collection: scope, listed: true }, 'links'))).flatMap((n) => partSource(n, 'href') ?? []);
    expect(links(posts)).toEqual(['$url']);
    expect(links(people)).toEqual(['site']);
    expect(links(tags)).toEqual([]);
  });
});

describe('settings of a list', () => {
  const list = node('collection-list', 'list', [], { binding: { collection: 'posts', list: { limit: 5 } } });
  const after = (ops: Op[]) => (ops[0] as { binding?: Node['binding'] } | undefined)?.binding;

  it('are added and removed one by one', () => {
    expect(after(setList(list, { empty: 'None' }))?.list).toEqual({ limit: 5, empty: 'None' });
    expect(after(setList(list, { limit: undefined }))).toEqual({ collection: 'posts' });
    expect(after(setList(list, { sort: [], filter: [], empty: '', offset: 2 }))?.list).toEqual({ limit: 5, offset: 2 });
    expect(setList(list, { limit: 5 })).toEqual([]);
  });

  it('count in whole numbers between their ends', () => {
    expect([count('2.4', 1, 1000), count('0', 1, 1000), count('99999', 1, 1000), count('', 1, 1000)]).toEqual([2, 1, 1000, undefined]);
  });

  it('offer comparisons that suit the field, and store values of its type', () => {
    const columns = filterColumns(posts);
    const by = (source: string) => columns.find((c) => c.source === source)!;
    expect(filterValue(by('views'), 'gte', '12')).toEqual({ field: 'views', op: 'gte', value: 12 });
    expect(filterValue(by('hot'), 'eq', 'false')).toEqual({ field: 'hot', op: 'eq', value: false });
    expect(filterValue(by('summary'), 'contains', '')).toBeUndefined();
    expect(filterValue(by('summary'), 'empty', '')).toEqual({ field: 'summary', op: 'empty' });
    expect(comparisons('cover')).toHaveLength(2);
    expect(sortColumns(posts).map((c) => c.source)).toEqual(['$title', '$published_at', '$updated_at', '$position', 'summary', 'day', 'author', 'hot', 'views']);
  });

  it('compare with the shown item only on a template of what the field points at', () => {
    const columns = filterColumns(posts);
    const can = (source: string, collectionId?: string) => comparesCurrent(columns.find((c) => c.source === source)!, { collectionId }, all);
    expect([can('author', 'c-people'), can('author', 'c-posts'), can('$slug', 'c-posts'), can('tags', 'c-tags'), can('author')]).toEqual([true, false, true, true, false]);
  });

  it('show the items next to the one on the page without pages of their own', () => {
    const paged = node('collection-list', 'paged', [], { binding: { collection: 'posts', list: { per_page: 5, offset: 1, limit: 2 } } });
    expect(setList(paged, { near: true, offset: undefined, per_page: undefined })).toEqual([
      { op: 'set_binding', id: 'paged', binding: { collection: 'posts', list: { limit: 2, near: true } } },
    ]);
  });

  it('find the one list that is split over pages', () => {
    const paged = node('collection-list', 'paged', [], { binding: { collection: 'posts', list: { per_page: 5 } } });
    expect(pagedList(node('page', 'root', [list, node('section', 's', [paged])]))?.id).toBe('paged');
    expect(pagedList(page())).toBeUndefined();
  });
});

it('puts a new list beside the list around the selection, never inside it', () => {
  const list = makeBlock('collection-list');
  expect(insertOp(page(), 'line', list)).toMatchObject({ parent: 'top', index: 1 });
  expect(insertOp(page(), 'top', list)).toMatchObject({ parent: 'top', index: 2 });
});

it('reads the items around a block, the nearest first', () => {
  const inner = node('collection-list', 'inner', [node('text', 'tag')], { binding: { collection: 'posts', field: 'tags' } });
  const outer = node('collection-list', 'outer', [inner], { binding: { collection: 'posts' } });
  const root = node('page', 'root', [outer, node('text', 'own')]);
  const slugs = (id: string, collectionId?: string) => scopesAt({ root, collectionId }, id, all).map((s) => s.collection.slug + (s.listed ? '' : ' (page)'));
  expect(slugs('tag', 'c-people')).toEqual(['tags', 'posts', 'people (page)']);
  expect(slugs('tag', 'c-posts')).toEqual(['tags', 'posts']);
  expect(slugs('own', 'c-posts')).toEqual(['posts (page)']);
  expect(slugs('own')).toEqual([]);
});
