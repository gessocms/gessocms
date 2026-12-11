import { isNode, isRecord, subtreeIds } from '../state';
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

function isPage(v: unknown): v is Page {
  if (!(isRecord(v) && typeof v.id === 'string' && typeof v.name === 'string' && isNode(v.root))) return false;
  const ids = subtreeIds(v.root);
  return new Set(ids).size === ids.length;
}

function isPageSummaryList(v: unknown): v is PageSummary[] {
  return Array.isArray(v) && v.every((x) => isRecord(x) && typeof x.id === 'string' && typeof x.name === 'string');
}

function isPageListBody(v: unknown): v is { pages: PageSummary[] } {
  return isRecord(v) && isPageSummaryList(v.pages);
}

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
  async function send(path: string, init?: RequestInit): Promise<Response> {
    const res = await fetch(base + path, {
      ...init,
      headers: { 'content-type': 'application/json', ...init?.headers },
    });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res;
  }

  async function req<T>(path: string, guard: (v: unknown) => v is T, init?: RequestInit): Promise<T> {
    const data: unknown = await (await send(path, init)).json();
    if (!guard(data)) throw new Error('invalid response');
    return data;
  }

  async function reqVoid(path: string, init?: RequestInit): Promise<void> {
    await send(path, init);
  }

  return {
    listPages: () => req('/pages', isPageListBody).then((r) => r.pages),
    getPage: (id) => req(`/pages/${encodeURIComponent(id)}`, isPage),
    savePatch: (id, patch) =>
      reqVoid(`/pages/${encodeURIComponent(id)}/patch`, { method: 'POST', body: JSON.stringify(patch) }),
  };
}

/** Mock by default in dev; `?api=http` or VITE_API=http switches to the real server. */
export function useMockApi(): boolean {
  const mode = import.meta.env.DEV
    ? ((typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('api')) ??
      import.meta.env.VITE_API ??
      'mock')
    : 'http';
  return import.meta.env.DEV && mode === 'mock';
}

export function createClient(): ApiClient {
  return useMockApi() ? createMockClient() : createHttpClient();
}
