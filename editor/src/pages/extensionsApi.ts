import { isCatalog, isExtensionItem, type Catalog, type ExtensionItem } from './marketplace';

export interface FieldError {
  status: number;
  message: string;
  field: string | null;
}

export interface ExtensionsApi {
  list(siteId: string): Promise<Catalog>;
  install(siteId: string, id: string): Promise<ExtensionItem>;
  uninstall(siteId: string, id: string): Promise<void>;
  enable(siteId: string, id: string, on: boolean): Promise<ExtensionItem>;
  saveConfig(siteId: string, id: string, config: Record<string, unknown>): Promise<ExtensionItem>;
  listSites(): Promise<{ id: string }[]>;
}

function fieldError(status: number, message: string, field: string | null): FieldError {
  return { status, message, field };
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

function parseError(status: number, data: unknown): FieldError {
  if (isRecord(data) && typeof data.message === 'string') {
    return fieldError(status, data.message, typeof data.field === 'string' ? data.field : null);
  }
  if (status === 401) return fieldError(status, 'sign in required', null);
  if (status === 403) return fieldError(status, 'not allowed', null);
  return fieldError(status, 'request failed', null);
}

function csrf(): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
}

export function mutateHeaders(): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrf() };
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

export function createHttpExtensions(): ExtensionsApi {
  return {
    async listSites() {
      const data: unknown = await send('/sites');
      if (!isRecord(data) || !Array.isArray(data.sites)) throw fieldError(500, 'invalid response', null);
      return data.sites.filter((s): s is { id: string } => isRecord(s) && typeof s.id === 'string');
    },
    async list(siteId) {
      const data = await send(`/sites/${encodeURIComponent(siteId)}/extensions`);
      if (!isCatalog(data)) throw fieldError(500, 'invalid response', null);
      return data;
    },
    async install(siteId, id) {
      const data = await send(`/sites/${encodeURIComponent(siteId)}/extensions/${encodeURIComponent(id)}/install`, {
        method: 'POST',
        body: '{}',
      });
      if (!isExtensionItem(data)) throw fieldError(500, 'invalid response', null);
      return data;
    },
    async uninstall(siteId, id) {
      await send(`/sites/${encodeURIComponent(siteId)}/extensions/${encodeURIComponent(id)}/uninstall`, {
        method: 'POST',
        body: '{}',
      });
    },
    async enable(siteId, id, on) {
      const action = on ? 'enable' : 'disable';
      const data = await send(`/sites/${encodeURIComponent(siteId)}/extensions/${encodeURIComponent(id)}/${action}`, {
        method: 'POST',
        body: '{}',
      });
      if (!isExtensionItem(data)) throw fieldError(500, 'invalid response', null);
      return data;
    },
    async saveConfig(siteId, id, config) {
      const data = await send(`/sites/${encodeURIComponent(siteId)}/extensions/${encodeURIComponent(id)}/config`, {
        method: 'PUT',
        body: JSON.stringify({ config }),
      });
      if (!isExtensionItem(data)) throw fieldError(500, 'invalid response', null);
      return data;
    },
  };
}

export function replaceItem(list: ExtensionItem[], item: ExtensionItem): ExtensionItem[] {
  const i = list.findIndex((e) => e.id === item.id);
  if (i < 0) return list;
  const next = list.slice();
  next[i] = item;
  return next;
}

export function markUninstalled(list: ExtensionItem[], id: string): ExtensionItem[] {
  return list.map((e) =>
    e.id === id ? { ...e, installed: false, enabled: false, config: { ...e.defaultConfig } } : e,
  );
}
