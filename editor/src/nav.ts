import type { Page } from './state/types';

function host() {
  const h = globalThis.__gesso;
  if (!h) throw new Error('no host');
  h.openPage = openPage;
  h.showPage = showPage;
  return h;
}

export type HistoryMode = 'push' | 'replace' | 'none';

export function pageIdFromSearch(search = location.search): string | null {
  return new URLSearchParams(search).get('page') || null;
}

export function syncPageUrl(id: string, mode: HistoryMode): void {
  if (mode === 'none') return;
  const url = new URL(location.href);
  if (url.searchParams.get('page') === id && mode !== 'push') return;
  url.searchParams.set('page', id);
  history[mode === 'replace' ? 'replaceState' : 'pushState'](null, '', url.pathname + url.search + url.hash);
}

export function showPage(page: Page, mode: HistoryMode = 'push'): void {
  host().store.load(page);
  syncPageUrl(page.id, mode);
}

async function loadRaw(id: string | null): Promise<unknown> {
  if (import.meta.env.DEV) {
    const { api } = await import('./api');
    if (id) return api.getPage(id);
    const pages = await api.listPages();
    return pages[0] ? api.getPage(pages[0].id) : null;
  }
  const read = async (pageId: string) => {
    const res = await fetch(`/api/editor/pages/${encodeURIComponent(pageId)}`);
    if (!res.ok) throw new Error(String(res.status));
    return res.json();
  };
  if (id) return read(id);
  const res = await fetch('/api/editor/pages');
  if (!res.ok) throw new Error(String(res.status));
  const body: unknown = await res.json();
  const first =
    body && typeof body === 'object' && 'pages' in body && Array.isArray((body as { pages: { id?: unknown }[] }).pages)
      ? (body as { pages: { id?: unknown }[] }).pages[0]?.id
      : undefined;
  return typeof first === 'string' ? read(first) : null;
}

export async function openPage(id: string | null, mode: HistoryMode = 'push'): Promise<Page | null> {
  const h = host();
  const cur = h.store.getState().page;
  if (id && cur?.id === id) {
    syncPageUrl(id, mode === 'push' ? 'replace' : mode);
    return cur;
  }
  const blocked = h.saveError();
  if (blocked && cur) throw new Error(blocked);
  if (cur) await h.flushPersist();
  const raw = await loadRaw(id);
  if (raw == null) return null;
  if (!h.replacePage(raw)) return null;
  const page = h.store.getState().page;
  if (!page) return null;
  syncPageUrl(page.id, mode);
  return page;
}

if (globalThis.__gesso) host();
