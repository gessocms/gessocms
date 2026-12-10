import type { Page, Patch } from '../state/types';
import { fixturePages } from './fixtures';

export interface PageSummary {
  id: string;
  name: string;
}

export interface ApiClient {
  listPages(): Promise<PageSummary[]>;
  getPage(id: string): Promise<Page>;
  savePatch(pageId: string, patch: Patch): Promise<void>;
}

const clone = <T,>(v: T): T => structuredClone(v);

export function createMockClient(): ApiClient {
  return {
    async listPages() {
      return fixturePages.map(({ id, name }) => ({ id, name }));
    },
    async getPage(id) {
      const p = fixturePages.find((x) => x.id === id);
      if (!p) throw new Error(`page ${id} not found`);
      return clone(p);
    },
    async savePatch() {},
  };
}

export function createHttpClient(base = '/api/editor'): ApiClient {
  async function req<T>(path: string, init?: RequestInit): Promise<T> {
    const res = await fetch(base + path, {
      ...init,
      headers: { 'content-type': 'application/json', ...init?.headers },
    });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res.status === 204 ? (undefined as T) : ((await res.json()) as T);
  }
  return {
    listPages: () => req('/pages'),
    getPage: (id) => req(`/pages/${encodeURIComponent(id)}`),
    savePatch: (id, patch) =>
      req(`/pages/${encodeURIComponent(id)}/patch`, { method: 'POST', body: JSON.stringify(patch) }),
  };
}

/** Mock by default in dev; `?api=http` or VITE_API=http switches to the real server. */
export function createClient(): ApiClient {
  const mode =
    new URLSearchParams(location.search).get('api') ??
    (import.meta.env.VITE_API as string | undefined) ??
    (import.meta.env.DEV ? 'mock' : 'http');
  return mode === 'mock' ? createMockClient() : createHttpClient();
}
