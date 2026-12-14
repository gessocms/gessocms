import {
  checkSlug,
  fieldError,
  slugify,
  validateData,
  type Collection,
  type ContentApi,
  type Item,
  type PageRow,
  type Site,
} from './api';

const PAGE = 50;
const MAX_COLLECTIONS = 100;

function mockId(prefix: string, n: { n: number }): string {
  n.n += 1;
  return `${prefix}${n.n}`;
}

function pageSlice<T extends { slug: string }>(rows: T[], after: string | undefined, limit = PAGE): { rows: T[]; next_after: string | null } {
  const start = after ? rows.findIndex((r) => r.slug > after) : 0;
  if (after && start < 0) return { rows: [], next_after: null };
  const slice = rows.slice(start, start + limit);
  return { rows: slice, next_after: slice.length === limit ? slice[slice.length - 1].slug : null };
}

export function createMockContent(seed?: {
  collections: Collection[];
  items: Item[];
  pages: PageRow[];
  sites: Site[];
}): ContentApi {
  const seq = { n: 0 };
  const sites = seed ? seed.sites.map((s) => ({ ...s })) : [];
  const pages = seed ? seed.pages.map((p) => ({ ...p })) : [];
  const collections = seed ? seed.collections.map((c) => ({ ...c, fields: c.fields.map((f) => ({ ...f })) })) : [];
  const items = seed ? seed.items.map((i) => ({ ...i, data: { ...i.data } })) : [];

  return {
    async canEdit() {
      return true;
    },
    async listSites() {
      return sites.map((s) => ({ ...s }));
    },
    async listPages(siteId, after) {
      const listed = pages.filter((p) => p.site_id === siteId).sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0));
      const page = pageSlice(listed, after);
      return { pages: page.rows.map((p) => ({ ...p })), next_after: page.next_after };
    },
    async listCollections(siteId) {
      return collections
        .filter((c) => c.site_id === siteId)
        .map((c) => ({ ...c, fields: c.fields.map((f) => ({ ...f })) }));
    },
    async createCollection(siteId, name, slug) {
      const s = slug ?? slugify(name);
      if (!name.trim()) throw fieldError(422, 'required', 'name');
      checkSlug(s);
      if (collections.filter((c) => c.site_id === siteId).length >= MAX_COLLECTIONS) {
        throw fieldError(422, 'too many', 'name');
      }
      if (collections.some((c) => c.site_id === siteId && c.slug === s)) {
        throw fieldError(409, 'A collection with this slug already exists.', 'slug');
      }
      const collection: Collection = {
        id: mockId('col', seq),
        site_id: siteId,
        name,
        slug: s,
        fields: [{ id: mockId('fld', seq), name: 'Title', key: 'title', type: 'text', required: true, position: 0 }],
      };
      collections.push(collection);
      return { ...collection, fields: collection.fields.map((f) => ({ ...f })) };
    },
    async listItems(collectionId, after, limit) {
      const listed = items
        .filter((i) => i.collection_id === collectionId)
        .sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0));
      const page = pageSlice(listed, after, limit ?? PAGE);
      return { items: page.rows.map((i) => ({ ...i, data: { ...i.data } })), next_after: page.next_after };
    },
    async createItem(collectionId, slug, data, status) {
      const collection = collections.find((c) => c.id === collectionId);
      if (!collection) throw fieldError(404, 'not found', null);
      checkSlug(slug);
      if (items.some((i) => i.collection_id === collectionId && i.slug === slug)) {
        throw fieldError(409, 'An item with this slug already exists.', 'slug');
      }
      validateData(collection.fields, data);
      const item: Item = {
        id: mockId('itm', seq),
        collection_id: collectionId,
        slug,
        data: { ...data },
        status: status ?? 'draft',
        updated_at: Date.now(),
      };
      items.push(item);
      return { ...item, data: { ...item.data } };
    },
    async patchItem(id, body) {
      const item = items.find((i) => i.id === id);
      if (!item) throw fieldError(404, 'not found', null);
      const collection = collections.find((c) => c.id === item.collection_id);
      if (!collection) throw fieldError(404, 'not found', null);
      if (body.slug) {
        checkSlug(body.slug);
        if (items.some((i) => i.collection_id === item.collection_id && i.slug === body.slug && i.id !== id)) {
          throw fieldError(409, 'An item with this slug already exists.', 'slug');
        }
        item.slug = body.slug;
      }
      if (body.status) item.status = body.status;
      if (body.data) item.data = { ...body.data };
      if (body.patch) {
        for (const op of body.patch) {
          if (op.id !== item.id) throw fieldError(422, 'invalid patch', null);
          if (op.op === 'unset') delete item.data[op.prop];
          else if (op.value !== undefined) item.data[op.prop] = op.value;
        }
      }
      validateData(collection.fields, item.data);
      item.updated_at = Date.now();
      return { ...item, data: { ...item.data } };
    },
    async duplicateItem(id) {
      const item = items.find((i) => i.id === id);
      if (!item) throw fieldError(404, 'not found', null);
      const taken = new Set(items.filter((i) => i.collection_id === item.collection_id).map((i) => i.slug));
      let slug = `${item.slug}-copy`;
      let n = 2;
      while (taken.has(slug)) {
        slug = `${item.slug}-copy-${n}`;
        n += 1;
      }
      return this.createItem(item.collection_id, slug, { ...item.data }, 'draft');
    },
    async deleteItem(id) {
      const i = items.findIndex((x) => x.id === id);
      if (i < 0) throw fieldError(404, 'not found', null);
      items.splice(i, 1);
    },
  };
}
