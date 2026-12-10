export type Role = 'owner' | 'editor' | 'viewer';
export type FieldType = 'text' | 'richtext' | 'number' | 'date' | 'image' | 'ref' | 'bool';
export type ItemStatus = 'draft' | 'published';
export type DataValue = string | number | boolean | null;
export type ItemData = Record<string, DataValue>;

export interface Site {
  id: string;
  name: string;
  domain: string;
  created_at: number;
}

export interface PageRow {
  id: string;
  site_id: string;
  slug: string;
  title: string;
  updated_at: number;
}

export interface Field {
  id: string;
  name: string;
  key: string;
  type: FieldType;
  required: boolean;
  position: number;
}

export interface Collection {
  id: string;
  site_id: string;
  name: string;
  slug: string;
  fields: Field[];
}

export interface Item {
  id: string;
  collection_id: string;
  slug: string;
  data: ItemData;
  status: ItemStatus;
  updated_at: number;
}

export interface FieldError {
  status: number;
  message: string;
  field: string | null;
}

export interface ContentApi {
  canEdit(): Promise<boolean>;
  listSites(): Promise<Site[]>;
  listPages(siteId: string): Promise<PageRow[]>;
  listCollections(siteId: string): Promise<Collection[]>;
  createCollection(siteId: string, name: string, slug?: string): Promise<Collection>;
  listItems(collectionId: string): Promise<Item[]>;
  createItem(collectionId: string, slug: string, data: ItemData, status?: ItemStatus): Promise<Item>;
  patchItem(
    id: string,
    body: { slug?: string; status?: ItemStatus; data?: ItemData; patch?: PatchOp[] },
  ): Promise<Item>;
  duplicateItem(id: string): Promise<Item>;
  deleteItem(id: string): Promise<void>;
}

export interface PatchOp {
  op: 'set' | 'unset';
  id: string;
  prop: string;
  value?: DataValue;
}

const FIELD_TYPES: readonly FieldType[] = ['text', 'richtext', 'number', 'date', 'image', 'ref', 'bool'];
const STATUSES: readonly ItemStatus[] = ['draft', 'published'];
const ROLES: readonly Role[] = ['owner', 'editor', 'viewer'];
const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const MAX_STRING = 32 * 1024;

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

export function slugify(name: string): string {
  let out = '';
  for (const ch of name) {
    const c = ch.toLowerCase();
    if ((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9')) out += c;
    else if ((c === ' ' || c === '-' || c === '_') && out && !out.endsWith('-')) out += '-';
    if (out.length >= 64) break;
  }
  return out.replace(/-+$/g, '');
}

export function isFieldType(v: unknown): v is FieldType {
  return typeof v === 'string' && FIELD_TYPES.some((t) => t === v);
}

export function isItemStatus(v: unknown): v is ItemStatus {
  return typeof v === 'string' && STATUSES.some((t) => t === v);
}

export function isDataValue(v: unknown): v is DataValue {
  return v === null || typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean';
}

export function isItemData(v: unknown): v is ItemData {
  return isRecord(v) && Object.values(v).every(isDataValue);
}

export function isField(v: unknown): v is Field {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.key === 'string' &&
    isFieldType(v.type) &&
    typeof v.required === 'boolean' &&
    typeof v.position === 'number'
  );
}

export function isCollection(v: unknown): v is Collection {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.site_id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.slug === 'string' &&
    Array.isArray(v.fields) &&
    v.fields.every(isField)
  );
}

export function isItem(v: unknown): v is Item {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.collection_id === 'string' &&
    typeof v.slug === 'string' &&
    isItemData(v.data) &&
    isItemStatus(v.status) &&
    typeof v.updated_at === 'number'
  );
}

function isSite(v: unknown): v is Site {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.domain === 'string' &&
    typeof v.created_at === 'number'
  );
}

function isPageRow(v: unknown): v is PageRow {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.site_id === 'string' &&
    typeof v.slug === 'string' &&
    typeof v.title === 'string' &&
    typeof v.updated_at === 'number'
  );
}

function isSiteList(v: unknown): v is { sites: Site[] } {
  return isRecord(v) && Array.isArray(v.sites) && v.sites.every(isSite);
}

function isPageList(v: unknown): v is { pages: PageRow[] } {
  return isRecord(v) && Array.isArray(v.pages) && v.pages.every(isPageRow);
}

function isCollectionList(v: unknown): v is { collections: Collection[] } {
  return isRecord(v) && Array.isArray(v.collections) && v.collections.every(isCollection);
}

function isItemList(v: unknown): v is { items: Item[] } {
  return isRecord(v) && Array.isArray(v.items) && v.items.every(isItem);
}

export function itemTitle(item: Item): string {
  const t = item.data.title;
  return typeof t === 'string' && t.trim() ? t : item.slug;
}

export function isSimpleField(t: FieldType): boolean {
  return t === 'text' || t === 'number' || t === 'bool' || t === 'date';
}

function csrf(): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
}

function useMock(): boolean {
  if (!import.meta.env.DEV) return false;
  const mode =
    (typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('api')) ??
    import.meta.env.VITE_API ??
    'mock';
  return mode === 'mock';
}

function fieldError(status: number, message: string, field: string | null): FieldError {
  return { status, message, field };
}

function parseError(status: number, data: unknown): FieldError {
  if (isRecord(data) && typeof data.message === 'string') {
    return fieldError(status, data.message, typeof data.field === 'string' ? data.field : null);
  }
  if (status === 401) return fieldError(status, 'sign in required', null);
  if (status === 403) return fieldError(status, 'not allowed', null);
  return fieldError(status, 'request failed', null);
}

async function send(path: string, init?: RequestInit): Promise<unknown> {
  const res = await fetch('/api/editor' + path, {
    ...init,
    headers: {
      'content-type': 'application/json',
      'x-csrf-token': csrf(),
      ...init?.headers,
    },
  });
  if (res.status === 204) return null;
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) throw parseError(res.status, data);
  return data;
}

async function req<T>(path: string, guard: (v: unknown) => v is T, init?: RequestInit): Promise<T> {
  const data = await send(path, init);
  if (!guard(data)) throw fieldError(500, 'invalid response', null);
  return data;
}

export function createHttpContent(): ContentApi {
  return {
    async canEdit() {
      const res = await fetch('/api/auth/status');
      const data: unknown = await res.json().catch(() => null);
      if (!isRecord(data) || !isRecord(data.user)) return false;
      const role = data.user.role;
      return typeof role === 'string' && ROLES.some((r) => r === role) && role !== 'viewer';
    },
    async listSites() {
      return (await req('/sites', isSiteList)).sites;
    },
    async listPages(siteId) {
      return (await req(`/sites/${encodeURIComponent(siteId)}/pages`, isPageList)).pages;
    },
    async listCollections(siteId) {
      return (await req(`/sites/${encodeURIComponent(siteId)}/collections`, isCollectionList)).collections;
    },
    async createCollection(siteId, name, slug) {
      return req(`/sites/${encodeURIComponent(siteId)}/collections`, isCollection, {
        method: 'POST',
        body: JSON.stringify(slug ? { name, slug } : { name }),
      });
    },
    async listItems(collectionId) {
      return (await req(`/collections/${encodeURIComponent(collectionId)}/items`, isItemList)).items;
    },
    async createItem(collectionId, slug, data, status) {
      return req(`/collections/${encodeURIComponent(collectionId)}/items`, isItem, {
        method: 'POST',
        body: JSON.stringify({ slug, data, status: status ?? 'draft' }),
      });
    },
    async patchItem(id, body) {
      return req(`/items/${encodeURIComponent(id)}`, isItem, {
        method: 'PATCH',
        body: JSON.stringify(body),
      });
    },
    async duplicateItem(id) {
      return req(`/items/${encodeURIComponent(id)}/duplicate`, isItem, {
        method: 'POST',
        body: '{}',
      });
    },
    async deleteItem(id) {
      await send(`/items/${encodeURIComponent(id)}`, { method: 'DELETE' });
    },
  };
}

function mockId(prefix: string, n: { n: number }): string {
  n.n += 1;
  return `${prefix}${n.n}`;
}

function checkSlug(slug: string): void {
  if (!SLUG.test(slug) || slug.length > 64) throw fieldError(422, 'invalid slug', 'slug');
}

function validateData(fields: Field[], data: ItemData): void {
  for (const key of Object.keys(data)) {
    if (!fields.some((f) => f.key === key)) throw fieldError(422, 'unknown field', key);
  }
  for (const field of fields) {
    const value = data[field.key];
    if (value === undefined || value === null) {
      if (field.required) throw fieldError(422, 'required', field.key);
      continue;
    }
    const ok =
      (field.type === 'text' || field.type === 'richtext') && typeof value === 'string'
        ? value.length <= MAX_STRING
        : field.type === 'number'
          ? typeof value === 'number'
          : field.type === 'bool'
            ? typeof value === 'boolean'
            : field.type === 'date'
              ? typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value)
              : typeof value === 'string';
    if (!ok) throw fieldError(422, 'invalid value', field.key);
  }
}

export function createMockContent(seed?: { collections: Collection[]; items: Item[]; pages: PageRow[]; sites: Site[] }): ContentApi {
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
    async listPages(siteId) {
      return pages.filter((p) => p.site_id === siteId).map((p) => ({ ...p }));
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
      if (collections.some((c) => c.site_id === siteId && c.slug === s)) throw fieldError(409, 'conflict', 'slug');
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
    async listItems(collectionId) {
      return items
        .filter((i) => i.collection_id === collectionId)
        .sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0))
        .map((i) => ({ ...i, data: { ...i.data } }));
    },
    async createItem(collectionId, slug, data, status) {
      const collection = collections.find((c) => c.id === collectionId);
      if (!collection) throw fieldError(404, 'not found', null);
      checkSlug(slug);
      if (items.some((i) => i.collection_id === collectionId && i.slug === slug)) throw fieldError(409, 'conflict', 'slug');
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
          throw fieldError(409, 'conflict', 'slug');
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

export function createContent(seed?: Parameters<typeof createMockContent>[0]): ContentApi {
  return useMock() ? createMockContent(seed) : createHttpContent();
}
