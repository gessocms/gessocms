import type { Node, Page, Patch } from '../state/types';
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

function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

function isNode(v: unknown): v is Node {
  if (!isRecord(v) || typeof v.id !== 'string' || !Array.isArray(v.children) || !v.children.every(isNode)) {
    return false;
  }
  const props = v.props;
  if (!isRecord(props)) return false;
  switch (v.kind) {
    case 'page':
      return true;
    case 'section':
      return typeof props.padding === 'number';
    case 'heading':
      return typeof props.text === 'string' && (props.level === 1 || props.level === 2 || props.level === 3);
    case 'text':
      return typeof props.text === 'string';
    case 'button':
      return typeof props.label === 'string' && typeof props.href === 'string';
    default:
      return false;
  }
}

function isPage(v: unknown): v is Page {
  return isRecord(v) && typeof v.id === 'string' && typeof v.name === 'string' && isNode(v.root);
}

function isPageSummaryList(v: unknown): v is PageSummary[] {
  return Array.isArray(v) && v.every((x) => isRecord(x) && typeof x.id === 'string' && typeof x.name === 'string');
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
    listPages: () => req('/pages', isPageSummaryList),
    getPage: (id) => req(`/pages/${encodeURIComponent(id)}`, isPage),
    savePatch: (id, patch) =>
      reqVoid(`/pages/${encodeURIComponent(id)}/patch`, { method: 'POST', body: JSON.stringify(patch) }),
  };
}

/** Mock by default in dev; `?api=http` or VITE_API=http switches to the real server. */
export function createClient(): ApiClient {
  const mode = import.meta.env.DEV
    ? (new URLSearchParams(location.search).get('api') ?? import.meta.env.VITE_API ?? 'mock')
    : 'http';
  return import.meta.env.DEV && mode === 'mock' ? createMockClient() : createHttpClient();
}
