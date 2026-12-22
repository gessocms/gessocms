import { describe, expect, it } from 'vitest';
import {
  appendById,
  dataValue,
  fieldKey,
  isCollection,
  isItem,
  isSimpleField,
  itemTitle,
  type Collection,
  type Item,
  type ItemData,
} from './api';
import { slugify } from '../../slug';
import { createMockContent } from './mock';

const collection: Collection = {
  id: 'col_posts',
  site_id: 'site_acme',
  name: 'Posts',
  slug: 'posts',
  fields: [{ id: 'fld_title', name: 'Title', key: 'title', type: 'text', required: true, position: 0 }],
};

describe('content guards', () => {
  it('slugify lowers and hyphens', () => {
    expect(slugify('Hello World')).toBe('hello-world');
    expect(slugify('  --Hi--  ')).toBe('hi');
  });

  it('fieldKey lowers and underscores', () => {
    expect(fieldKey('Published on')).toBe('published_on');
    expect(fieldKey('  1Title  ')).toBe('title');
  });

  it('accepts a collection and item payload', () => {
    expect(isCollection(collection)).toBe(true);
    const item: Item = {
      id: 'itm1',
      collection_id: 'col_posts',
      slug: 'hello',
      data: { title: 'Hello' },
      status: 'draft',
      updated_at: 1,
      revision: 1,
    };
    expect(isItem(item)).toBe(true);
    expect(itemTitle(item)).toBe('Hello');
    expect(isSimpleField('text')).toBe(true);
    expect(isSimpleField('richtext')).toBe(false);
  });

  it('merges later pages by id so Load more does not duplicate rows', () => {
    const a = { id: '1', slug: 'a' };
    const b = { id: '2', slug: 'b' };
    const c = { id: '3', slug: 'c' };
    expect(appendById([a, b], [b, c])).toEqual([a, b, c]);
    expect(appendById([a], [a])).toEqual([a]);
  });

  it('reads own fields only', () => {
    expect(dataValue({ title: 'Hello' }, 'title')).toBe('Hello');
    const inherited: ItemData = {};
    Object.setPrototypeOf(inherited, { title: 'nope' });
    expect(dataValue(inherited, 'title')).toBeUndefined();
  });

  it('takes values of every type but no unknown type or shape', () => {
    const item = { id: 'i', collection_id: 'c', slug: 's', data: {}, status: 'draft', updated_at: 1, revision: 1 };
    expect(isItem({ ...item, data: { related: ['a', 'b'], hours: [{ day: 'Mon' }], raw: { n: 1 } } })).toBe(true);
    expect(isItem({ ...item, data: ['a'] })).toBe(false);
    expect(isItem({ ...item, revision: undefined })).toBe(false);
    const typed = (type: string) => ({ ...collection, fields: [{ ...collection.fields[0], type }] });
    expect(isCollection(typed('repeater'))).toBe(true);
    expect(isCollection(typed('nope'))).toBe(false);
  });
});

describe('mock content api', () => {
  it('creates, edits, duplicates and deletes an item', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [],
      collections: [collection],
      items: [],
    });
    const created = await api.createItem('col_posts', 'hello', { title: 'Hello' });
    expect(created.slug).toBe('hello');
    const patched = await api.patchItem(created.id, { base: 1, client: 't', set: { title: 'Hello world' } });
    expect(patched.data.title).toBe('Hello world');
    const copy = await api.duplicateItem(created.id);
    expect(copy.slug).toBe('hello-copy');
    expect(copy.status).toBe('draft');
    await api.deleteItem(created.id);
    expect((await api.listItems('col_posts')).items).toEqual([expect.objectContaining({ slug: 'hello-copy' })]);
  });

  it('creates, edits and removes a field, and strips item data', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [],
      collections: [collection],
      items: [],
    });
    const added = await api.createField('col_posts', { name: 'Summary', type: 'richtext' });
    expect(added.key).toBe('summary');
    expect(added.type).toBe('richtext');
    const renamed = await api.patchField(added.id, { name: 'Excerpt' });
    expect(renamed.name).toBe('Excerpt');
    expect(renamed.key).toBe('summary');
    const item = await api.createItem('col_posts', 'hello', { title: 'Hi', summary: 'x' });
    await expect(api.patchField(added.id, { type: 'number' })).rejects.toMatchObject({
      status: 409,
      message: 'cannot change type or key while items exist',
    });
    await api.deleteField(added.id);
    expect((await api.listItems('col_posts')).items[0].data).toEqual({ title: 'Hi' });
    expect((await api.listCollections('site_acme'))[0].fields.map((f) => f.key)).toEqual(['title']);
    expect(item.slug).toBe('hello');
  });

  it('blocks deleting or renaming title', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [],
      collections: [collection],
      items: [],
    });
    await expect(api.deleteField('fld_title')).rejects.toMatchObject({
      status: 422,
      field: 'key',
      message: 'cannot delete or rename the title field',
    });
    await expect(api.patchField('fld_title', { key: 'headline' })).rejects.toMatchObject({
      status: 422,
      field: 'key',
    });
    await api.createItem('col_posts', 'hello', { title: 'Hi' });
    // Drafts may miss it: it is asked for when they are published.
    const extra = await api.createField('col_posts', { name: 'Subtitle', required: true });
    expect(extra.key).toBe('subtitle');
    await expect(api.patchField('fld_title', { required: false })).rejects.toMatchObject({
      status: 400,
      message: 'the title field must stay required',
    });
  });

  it('renames collections and pages, and trash restores or purges', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [
        { id: 'page_home', site_id: 'site_acme', slug: '', title: 'Home', updated_at: 1 },
        { id: 'page_about', site_id: 'site_acme', slug: 'about', title: 'About', updated_at: 2 },
      ],
      collections: [collection],
      items: [],
    });
    const renamed = await api.patchCollection('col_posts', { name: 'Articles' });
    expect(renamed).toMatchObject({ name: 'Articles', slug: 'posts' });
    await expect(api.patchCollection('col_posts', { slug: 'articles' })).rejects.toMatchObject({
      field: 'slug',
      message: 'cannot be changed',
      status: 422,
    });
    const page = await api.patchPage('page_about', { title: 'Team', slug: 'team' });
    expect(page).toMatchObject({ title: 'Team', slug: 'team' });
    await api.trashPage('page_about');
    expect((await api.listPages('site_acme')).pages.map((p) => p.id)).toEqual(['page_home']);
    expect((await api.listTrashed('site_acme')).pages.map((p) => p.id)).toEqual(['page_about']);
    await api.restorePage('page_about');
    expect((await api.listPages('site_acme')).pages.some((p) => p.id === 'page_about')).toBe(true);
    await api.trashPage('page_about');
    await api.purgePage('page_about');
    expect((await api.listTrashed('site_acme')).pages).toEqual([]);
    await api.deleteCollection('col_posts');
    expect(await api.listCollections('site_acme')).toEqual([]);
  });

  it('surfaces field errors', async () => {
    const api = createMockContent({
      sites: [],
      pages: [],
      collections: [collection],
      items: [],
    });
    await expect(api.createItem('col_posts', 'Hello', { title: 'x' })).rejects.toMatchObject({
      field: 'slug',
      status: 422,
    });
    await expect(api.createItem('col_posts', 'hello', {}, 'published')).rejects.toMatchObject({ field: 'title', status: 422 });
  });

  it('names the slug when a collection or item already exists', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [],
      collections: [collection],
      items: [
        {
          id: 'itm1',
          collection_id: 'col_posts',
          slug: 'hello',
          data: { title: 'Hello' },
          status: 'draft',
          updated_at: 1,
          revision: 1,
        },
      ],
    });
    await expect(api.createCollection('site_acme', 'Posts')).rejects.toMatchObject({
      status: 409,
      message: 'A collection with this slug already exists.',
    });
    await expect(api.createItem('col_posts', 'hello', { title: 'Hi' })).rejects.toMatchObject({
      status: 409,
      message: 'An item with this slug already exists.',
    });
  });

  it('pages items with a cursor and returns the boundary row', async () => {
    const seeded: Item[] = ['a', 'b', 'c'].map((slug, i) => ({
      id: `itm${i}`,
      collection_id: 'col_posts',
      slug,
      data: { title: slug },
      status: 'draft',
      updated_at: 1,
      revision: 1,
    }));
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [],
      collections: [collection],
      items: seeded,
    });
    const first = await api.listItems('col_posts', undefined, 2);
    expect(first.items.map((i) => i.slug)).toEqual(['a', 'b']);
    expect(first.next_after).toBe('b');
    const rest = await api.listItems('col_posts', first.next_after ?? undefined, 2);
    expect(rest.items.map((i) => i.slug)).toEqual(['c']);
    expect(rest.next_after).toBeNull();
  });
});
