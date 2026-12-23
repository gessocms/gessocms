/** What this panel can create and fill in. */
export const FIELD_TYPES = ['text', 'richtext', 'number', 'date', 'image', 'ref', 'bool'] as const;
const MORE_TYPES = [
  'longtext', 'datetime', 'select', 'gallery', 'file', 'url', 'email', 'color', 'multiref', 'repeater', 'json',
] as const;
export type FieldType = (typeof FIELD_TYPES)[number] | (typeof MORE_TYPES)[number];
export type ItemStatus = 'draft' | 'published';
export type DataValue = string | number | boolean | null | DataValue[] | { [key: string]: DataValue };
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
  /** Key of the field that names an item. */
  title_field?: string | null;
  singular_name?: string;
  route?: string | null;
  template_page_id?: string | null;
  fields: Field[];
}

export interface Item {
  id: string;
  collection_id: string;
  slug: string;
  /** The draft. */
  data: ItemData;
  /** `published` while visitors see it. */
  status: ItemStatus;
  updated_at: number;
  /** Rises with every change of the draft. */
  revision: number;
  /** What visitors see. */
  live?: { slug: string; data: ItemData; seo: ItemData } | null;
  seo?: ItemData;
}

/** A change of single fields. What others changed in the meantime stays. */
export interface ItemWrite {
  slug?: string;
  set?: ItemData;
  unset?: string[];
  /** Revision that the writer had on screen. */
  base: number;
  client: string;
  /** Account that made the edit. */
  user?: string;
  /** Revision up to which the writer replaces what others changed. */
  accept?: number;
}

export interface FieldError {
  status: number;
  message: string;
  field: string | null;
  /** Set when the change needs somebody's approval first. */
  code?: 'approval_required';
  /** Everything that is wrong, by field. */
  problems?: { field: string; message: string }[];
  /** The item as somebody else left it, and the fields that both changed. */
  theirs?: Item;
  both?: string[];
}

export interface PageList {
  pages: PageRow[];
  next_after: string | null;
}

export interface ItemList {
  items: Item[];
  next_after: string | null;
}

export interface FieldInput {
  name: string;
  key?: string;
  type?: FieldType;
  required?: boolean;
  position?: number;
}

export interface FieldPatch {
  name?: string;
  key?: string;
  type?: FieldType;
  required?: boolean;
  position?: number;
}

export interface PagePatch {
  title?: string;
  slug?: string;
}

export interface CollectionPatch {
  name?: string;
  slug?: string;
}

export interface ContentApi {
  listSites(): Promise<Site[]>;
  listPages(siteId: string, after?: string): Promise<PageList>;
  listTrashed(siteId: string): Promise<PageList>;
  patchPage(id: string, body: PagePatch): Promise<PageRow>;
  trashPage(id: string): Promise<void>;
  /** Null for an item template, which is not in the list of pages. */
  restorePage(id: string): Promise<PageRow | null>;
  purgePage(id: string): Promise<void>;
  listCollections(siteId: string): Promise<Collection[]>;
  createCollection(siteId: string, name: string, slug?: string): Promise<Collection>;
  patchCollection(id: string, body: CollectionPatch): Promise<Collection>;
  deleteCollection(id: string): Promise<void>;
  createField(collectionId: string, body: FieldInput): Promise<Field>;
  patchField(id: string, body: FieldPatch): Promise<Field>;
  deleteField(id: string): Promise<void>;
  listItems(collectionId: string, after?: string, limit?: number): Promise<ItemList>;
  createItem(collectionId: string, slug: string, data: ItemData, status?: ItemStatus): Promise<Item>;
  getItem(id: string): Promise<Item>;
  patchItem(id: string, body: ItemWrite): Promise<Item>;
  /** Put the draft online, as it was at this revision. */
  publishItem(id: string, revision: number): Promise<void>;
  unpublishItem(id: string): Promise<void>;
  duplicateItem(id: string): Promise<Item>;
  deleteItem(id: string): Promise<void>;
}

const STATUSES: readonly ItemStatus[] = ['draft', 'published'];
const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const FIELD_KEY = /^[a-z][a-z0-9_]*$/;
/** As on the server: long enough for a long article. */
const MAX_STRING = 512 * 1024;

export function fieldKey(name: string): string {
  let out = '';
  for (const ch of name) {
    const c = ch.toLowerCase();
    if (c >= 'a' && c <= 'z') out += c;
    else if (c >= '0' && c <= '9') {
      if (out) out += c;
    } else if ((c === ' ' || c === '-' || c === '_') && out && !out.endsWith('_')) out += '_';
    if (out.length >= 64) break;
  }
  return out.replace(/_+$/g, '');
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

/** Later pages can repeat a row already inserted (create/duplicate). Keep the first. */
export function appendById<T extends { id: string }>(rows: T[], extra: T[]): T[] {
  const seen = new Set(rows.map((r) => r.id));
  return [...rows, ...extra.filter((row) => !seen.has(row.id))];
}

export function isFieldType(v: unknown): v is FieldType {
  return [...FIELD_TYPES, ...MORE_TYPES].some((t) => t === v);
}

export function isItemStatus(v: unknown): v is ItemStatus {
  return typeof v === 'string' && STATUSES.some((t) => t === v);
}

/** Any JSON is a value: the server checks it against the type of its field. */
export function isItemData(v: unknown): v is ItemData {
  return isRecord(v);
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
    typeof v.updated_at === 'number' &&
    typeof v.revision === 'number'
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

function pageRowFromEditor(v: unknown): PageRow {
  if (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.slug === 'string' &&
    typeof v.siteId === 'string'
  ) {
    return { id: v.id, site_id: v.siteId, slug: v.slug, title: v.name, updated_at: Date.now() };
  }
  throw fieldError(500, 'invalid response', null);
}

function isCursor(v: unknown): v is string | null {
  return v === null || typeof v === 'string';
}

function isSiteList(v: unknown): v is { sites: Site[] } {
  return isRecord(v) && Array.isArray(v.sites) && v.sites.every(isSite);
}

function isPageList(v: unknown): v is PageList {
  return isRecord(v) && Array.isArray(v.pages) && v.pages.every(isPageRow) && isCursor(v.next_after);
}

function isCollectionList(v: unknown): v is { collections: Collection[] } {
  return isRecord(v) && Array.isArray(v.collections) && v.collections.every(isCollection);
}

function isItemList(v: unknown): v is ItemList {
  return isRecord(v) && Array.isArray(v.items) && v.items.every(isItem) && isCursor(v.next_after);
}

export function dataValue(data: ItemData, key: string): DataValue | undefined {
  return Object.hasOwn(data, key) ? data[key] : undefined;
}

export function titleKey(collection: Collection): string {
  return collection.title_field || 'title';
}

export function itemTitle(item: Item, key = 'title'): string {
  const t = dataValue(item.data, key);
  return typeof t === 'string' && t.trim() ? t : item.slug;
}

export function isSimpleField(t: FieldType): boolean {
  return t === 'text' || t === 'number' || t === 'bool' || t === 'date';
}

export function fieldError(status: number, message: string, field: string | null): FieldError {
  return { status, message, field };
}

export function checkSlug(slug: string): void {
  if (!SLUG.test(slug) || slug.length > 64) throw fieldError(422, 'invalid slug', 'slug');
}

export function checkFieldKey(key: string): void {
  if (!FIELD_KEY.test(key) || key.length > 64) throw fieldError(422, 'invalid key', 'key');
}

export function validateData(fields: Field[], data: ItemData): void {
  for (const key of Object.keys(data)) {
    if (!fields.some((f) => f.key === key)) throw fieldError(422, 'unknown field', key);
  }
  for (const field of fields) {
    const value = dataValue(data, field.key);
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

function csrf(): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
}

function parseError(status: number, data: unknown): FieldError {
  if (isRecord(data) && typeof data.message === 'string') {
    const error = fieldError(status, data.message, typeof data.field === 'string' ? data.field : null);
    if (data.error === 'approval_required') error.code = data.error;
    if (Array.isArray(data.problems)) error.problems = data.problems;
    if (isItem(data.item)) error.theirs = data.item;
    if (Array.isArray(data.overlaps)) error.both = data.overlaps.map((o) => String(o.field));
    return error;
  }
  if (status === 401) return fieldError(status, 'sign in required', null);
  if (status === 403) return fieldError(status, 'not allowed', null);
  return fieldError(status, 'request failed', null);
}

async function sendWith(extra: Record<string, string> | undefined, path: string, init?: RequestInit): Promise<unknown> {
  const res = await fetch('/api/editor' + path, {
    ...init,
    headers: {
      'content-type': 'application/json',
      'x-csrf-token': csrf(),
      ...extra,
      ...init?.headers,
    },
  });
  if (res.status === 204) return null;
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) throw parseError(res.status, data);
  return data;
}

function query(after?: string, limit?: number): string {
  const parts: string[] = [];
  if (after) parts.push('after=' + encodeURIComponent(after));
  if (limit !== undefined) parts.push('limit=' + String(limit));
  return parts.length ? '?' + parts.join('&') : '';
}

/** `extra` headers go with every call, such as an owner's reason to skip an approval. */
export function createHttpContent(extra?: Record<string, string>): ContentApi {
  const send = (path: string, init?: RequestInit) => sendWith(extra, path, init);
  async function req<T>(path: string, guard: (v: unknown) => v is T, init?: RequestInit): Promise<T> {
    const data = await send(path, init);
    if (!guard(data)) throw fieldError(500, 'invalid response', null);
    return data;
  }
  return {
    async listSites() {
      return (await req('/sites', isSiteList)).sites;
    },
    async listPages(siteId, after) {
      return req(`/sites/${encodeURIComponent(siteId)}/pages${query(after)}`, isPageList);
    },
    async listTrashed(siteId) {
      return req(`/sites/${encodeURIComponent(siteId)}/pages/trashed`, isPageList);
    },
    async patchPage(id, body) {
      return pageRowFromEditor(await send(`/pages/${encodeURIComponent(id)}`, { method: 'PATCH', body: JSON.stringify(body) }));
    },
    async trashPage(id) {
      await send(`/pages/${encodeURIComponent(id)}`, { method: 'DELETE' });
    },
    async restorePage(id) {
      const page = await send(`/pages/${encodeURIComponent(id)}/restore`, { method: 'POST', body: '{}' });
      return isRecord(page) && page.kind === 'item_template' ? null : pageRowFromEditor(page);
    },
    async purgePage(id) {
      await send(`/pages/${encodeURIComponent(id)}/permanent`, { method: 'DELETE' });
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
    async patchCollection(id, body) {
      return req(`/collections/${encodeURIComponent(id)}`, isCollection, {
        method: 'PATCH',
        body: JSON.stringify(body),
      });
    },
    async deleteCollection(id) {
      await send(`/collections/${encodeURIComponent(id)}`, { method: 'DELETE' });
    },
    async createField(collectionId, body) {
      return req(`/collections/${encodeURIComponent(collectionId)}/fields`, isField, {
        method: 'POST',
        body: JSON.stringify(body),
      });
    },
    async patchField(id, body) {
      return req(`/fields/${encodeURIComponent(id)}`, isField, {
        method: 'PATCH',
        body: JSON.stringify(body),
      });
    },
    async deleteField(id) {
      await send(`/fields/${encodeURIComponent(id)}`, { method: 'DELETE' });
    },
    async listItems(collectionId, after, limit) {
      return req(`/collections/${encodeURIComponent(collectionId)}/items${query(after, limit)}`, isItemList);
    },
    async createItem(collectionId, slug, data, status) {
      return req(`/collections/${encodeURIComponent(collectionId)}/items`, isItem, {
        method: 'POST',
        body: JSON.stringify({ slug, data, status: status ?? 'draft' }),
      });
    },
    async getItem(id) {
      return req(`/items/${encodeURIComponent(id)}`, isItem);
    },
    async patchItem(id, body) {
      return req(`/items/${encodeURIComponent(id)}`, isItem, {
        method: 'PATCH',
        body: JSON.stringify(body),
      });
    },
    async publishItem(id, revision) {
      await send(`/items/${encodeURIComponent(id)}/publish`, { method: 'POST', body: JSON.stringify({ revision }) });
    },
    async unpublishItem(id) {
      await send(`/items/${encodeURIComponent(id)}/unpublish`, { method: 'POST', body: '{}' });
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
