import { api } from './api';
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
  const id = new URLSearchParams(search).get('page');
  return id && id.length > 0 ? id : null;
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

export async function openPage(id: string | null, mode: HistoryMode = 'push'): Promise<Page | null> {
  const { store, saveError, flushPersist } = host();
  const cur = store.getState().page;
  if (id && cur?.id === id) {
    syncPageUrl(id, mode === 'push' ? 'replace' : mode);
    return cur;
  }
  const blocked = saveError();
  if (blocked && cur) throw new Error(blocked);
  if (cur) await flushPersist();
  const page = id ? await api.getPage(id) : await api.listPages().then((p) => (p[0] ? api.getPage(p[0].id) : null));
  if (!page) return null;
  showPage(page, mode);
  return page;
}
