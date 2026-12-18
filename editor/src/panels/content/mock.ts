import {
  checkFieldKey,
  checkSlug,
  fieldError,
  fieldKey,
  isFieldType,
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
const MAX_FIELDS = 64;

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
  const trashed: PageRow[] = [];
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
    async listTrashed(siteId) {
      return {
        pages: trashed.filter((p) => p.site_id === siteId).map((p) => ({ ...p })),
        next_after: null,
      };
    },
    async patchPage(id, body) {
      const page = pages.find((p) => p.id === id);
      if (!page) throw fieldError(404, 'not found', null);
      if (body.title !== undefined) {
        if (!body.title.trim()) throw fieldError(422, 'required', 'title');
        page.title = body.title.trim();
      }
      if (body.slug !== undefined) {
        if (pages.some((p) => p.slug === body.slug && p.id !== id)) {
          throw fieldError(409, 'A page with this slug already exists.', 'slug');
        }
        page.slug = body.slug;
      }
      page.updated_at = Date.now();
      return { ...page };
    },
    async trashPage(id) {
      const i = pages.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, 'not found', null);
      trashed.push(pages[i]!);
      pages.splice(i, 1);
    },
    async restorePage(id) {
      const i = trashed.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, 'not found', null);
      const page = trashed[i]!;
      trashed.splice(i, 1);
      pages.push(page);
      return { ...page };
    },
    async purgePage(id) {
      const i = trashed.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, 'not found', null);
      trashed.splice(i, 1);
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
    async patchCollection(id, body) {
      const collection = collections.find((c) => c.id === id);
      if (!collection) throw fieldError(404, 'not found', null);
      if (body.name !== undefined) {
        if (!body.name.trim()) throw fieldError(422, 'required', 'name');
        collection.name = body.name.trim();
      }
      if (body.slug !== undefined) {
        checkSlug(body.slug);
        if (collections.some((c) => c.site_id === collection.site_id && c.slug === body.slug && c.id !== id)) {
          throw fieldError(409, 'A collection with this slug already exists.', 'slug');
        }
        collection.slug = body.slug;
      }
      return { ...collection, fields: collection.fields.map((f) => ({ ...f })) };
    },
    async deleteCollection(id) {
      const i = collections.findIndex((c) => c.id === id);
      if (i < 0) throw fieldError(404, 'not found', null);
      collections.splice(i, 1);
      for (let n = items.length - 1; n >= 0; n--) {
        if (items[n]?.collection_id === id) items.splice(n, 1);
      }
    },
    async createField(collectionId, body) {
      const collection = collections.find((c) => c.id === collectionId);
      if (!collection) throw fieldError(404, 'not found', null);
      if (collection.fields.length >= MAX_FIELDS) throw fieldError(422, 'too many', 'name');
      if (!body.name.trim()) throw fieldError(422, 'required', 'name');
      const key = body.key ?? fieldKey(body.name);
      checkFieldKey(key);
      if (collection.fields.some((f) => f.key === key)) throw fieldError(409, 'conflict', 'key');
      const type = body.type ?? 'text';
      if (!isFieldType(type)) throw fieldError(422, 'invalid type', 'type');
      if (body.required && items.some((i) => i.collection_id === collectionId)) {
        throw fieldError(422, 'cannot add a required field while items exist', 'required');
      }
      if (body.position !== undefined && body.position < 0) throw fieldError(422, 'invalid position', 'position');
      const last = collection.fields[collection.fields.length - 1];
      const field = {
        id: mockId('fld', seq),
        name: body.name,
        key,
        type,
        required: body.required ?? false,
        position: body.position ?? (last ? last.position + 1 : 0),
      };
      collection.fields.push(field);
      return { ...field };
    },
    async patchField(id, body) {
      const collection = collections.find((c) => c.fields.some((f) => f.id === id));
      const field = collection?.fields.find((f) => f.id === id);
      if (!collection || !field) throw fieldError(404, 'not found', null);
      const hasItems = items.some((i) => i.collection_id === collection.id);
      if (field.key === 'title' && body.key !== undefined && body.key !== 'title') {
        throw fieldError(422, 'cannot delete or rename the title field', 'key');
      }
      if (field.key === 'title' && body.required === false) {
        throw fieldError(400, 'the title field must stay required', 'required');
      }
      if (hasItems && ((body.type && body.type !== field.type) || (body.key && body.key !== field.key))) {
        throw fieldError(409, 'cannot change type or key while items exist', null);
      }
      if (body.name !== undefined) {
        if (!body.name.trim()) throw fieldError(422, 'required', 'name');
        field.name = body.name;
      }
      if (body.key !== undefined) {
        checkFieldKey(body.key);
        if (collection.fields.some((f) => f.key === body.key && f.id !== id)) throw fieldError(409, 'conflict', 'key');
        field.key = body.key;
      }
      if (body.type !== undefined) {
        if (!isFieldType(body.type)) throw fieldError(422, 'invalid type', 'type');
        field.type = body.type;
      }
      if (body.required !== undefined) field.required = body.required;
      if (body.position !== undefined) {
        if (body.position < 0) throw fieldError(422, 'invalid position', 'position');
        field.position = body.position;
      }
      if (body.required && hasItems) {
        for (const item of items) {
          if (item.collection_id === collection.id) validateData(collection.fields, item.data);
        }
      }
      return { ...field };
    },
    async deleteField(id) {
      const collection = collections.find((c) => c.fields.some((f) => f.id === id));
      const i = collection?.fields.findIndex((f) => f.id === id) ?? -1;
      if (!collection || i < 0) throw fieldError(404, 'not found', null);
      const key = collection.fields[i].key;
      if (key === 'title') throw fieldError(422, 'cannot delete or rename the title field', 'key');
      collection.fields.splice(i, 1);
      for (const item of items) {
        if (item.collection_id === collection.id) delete item.data[key];
      }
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
