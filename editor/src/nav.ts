import type { Saves } from './api/saves';
import type { GessoHost, Permission } from './state';
import type { Page } from './state/types';
import { t } from './words';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('app.nav.no_host'));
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

export async function showPage(page: Page, mode: HistoryMode = 'push'): Promise<void> {
  const h = host();
  await loadSaves(h);
  h.store.load(page);
  syncPageUrl(page.id, mode);
}

/** Editing, undo and saving. A page is never on screen without them, so no edit can go nowhere. */
async function loadSaves(h: GessoHost): Promise<Saves> {
  const url = './saves.js';
  const m: typeof import('./api/saves') = import.meta.env.DEV
    ? await import('./api/saves')
    : await import(/* @vite-ignore */ url);
  return m.startSaves(h);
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

const WRITES: Permission[] = ['edit', 'design', 'publish', 'delete'];

export async function openPage(id: string | null, mode: HistoryMode = 'push'): Promise<Page | null> {
  const h = host();
  const cur = h.store.getState().page;
  if (id && cur?.id === id) {
    syncPageUrl(id, mode === 'push' ? 'replace' : mode);
    return cur;
  }
  if (cur) await h.flushPersist();
  const saves = await loadSaves(h);
  if (id) await saves.recover(id);
  const raw = await loadRaw(id);
  if (raw == null) return null;
  // What head office keeps the same is only there to look at.
  h.all ??= h.permissions;
  h.fixed = (raw as { fixed?: boolean }).fixed;
  h.permissions = h.fixed ? h.all.filter((one) => !WRITES.includes(one)) : h.all;
  if (!h.replacePage(raw)) return null;
  const page = h.store.getState().page;
  if (!page) return null;
  syncPageUrl(page.id, mode);
  return page;
}

if (globalThis.__gesso) host();
