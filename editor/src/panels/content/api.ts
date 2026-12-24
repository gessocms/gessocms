import { t } from '../../words';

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

export interface Collection {
  id: string;
  site_id: string;
  name: string;
  slug: string;
  /** Items outside the trash. */
  items?: number;
}

export interface FieldError {
  status: number;
  message: string;
  field: string | null;
  /** Set when the change needs somebody's approval first. */
  code?: 'approval_required';
}

export interface PageList {
  pages: PageRow[];
  next_after: string | null;
}

export interface PagePatch {
  title?: string;
  slug?: string;
}

export interface ContentApi {
  listSites(): Promise<Site[]>;
  listPages(siteId: string, after?: string): Promise<PageList>;
  listTrashed(siteId: string): Promise<PageList>;
  patchPage(id: string, body: PagePatch): Promise<PageRow>;
  trashPage(id: string, plan?: string): Promise<void>;
  /** Null for an item template, which is not in the list of pages. */
  restorePage(id: string): Promise<PageRow | null>;
  purgePage(id: string): Promise<void>;
  listCollections(siteId: string): Promise<Collection[]>;
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

/** Later pages can repeat a row already inserted (create/duplicate). Keep the first. */
export function appendById<T extends { id: string }>(rows: T[], extra: T[]): T[] {
  const seen = new Set(rows.map((r) => r.id));
  return [...rows, ...extra.filter((row) => !seen.has(row.id))];
}

export function isCollection(v: unknown): v is Collection {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.site_id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.slug === 'string'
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
  throw fieldError(500, t('panels.content.api.invalid_response'), null);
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

export function fieldError(status: number, message: string, field: string | null): FieldError {
  return { status, message, field };
}

function csrf(): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
}

function parseError(status: number, data: unknown): FieldError {
  if (isRecord(data) && typeof data.message === 'string') {
    const error = fieldError(status, data.message, typeof data.field === 'string' ? data.field : null);
    if (data.error === 'approval_required') error.code = data.error;
    return error;
  }
  if (status === 401) return fieldError(status, t('panels.content.api.sign_in_required'), null);
  if (status === 403) return fieldError(status, t('panels.content.api.not_allowed'), null);
  return fieldError(status, t('panels.content.api.request_failed'), null);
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
    if (!guard(data)) throw fieldError(500, t('panels.content.api.invalid_response'), null);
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
    async trashPage(id, plan) {
      await send(`/pages/${encodeURIComponent(id)}${plan ? '?plan=' + encodeURIComponent(plan) : ''}`, { method: 'DELETE' });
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
  };
}
