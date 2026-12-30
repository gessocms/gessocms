import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import type { MediaItem } from '../media/api';
import type { PageList } from '../panels/content/api';
import { t } from '../words';

/** Something of this site that a link can lead to. */
export interface Target {
  id: string;
  href: string;
  /** What the link says when nothing is selected. */
  label: string;
  title: string;
  note: string;
}

interface Item {
  id: string;
  title: string;
  path: string | null;
  state: 'draft' | 'published' | 'changed';
}

const MAX_FILES = 8;

let site: Promise<string | undefined> | undefined;
const siteId = () => {
  site ??= request<{ sites: { id: string }[] }>('/sites').then(({ sites }) => sites[0]?.id);
  site.catch(() => (site = undefined));
  return site;
};

const named = (title: string, state?: string) => (state === 'draft' ? t('richtext.links.a_draft', { title }) : title);

/** The server takes no longer search, in bytes. Whoever asks compares the rest. */
const cut = (q: string) => new TextDecoder().decode(new TextEncoder().encode(q).subarray(0, 256), { stream: true });

/** The first pages, or for a word the ones that fit it best. `next_after` and `more` say that there are others. */
export async function findPages(q: string): Promise<PageList & { more?: boolean }> {
  const id = await siteId();
  if (!id) return { pages: [], next_after: null };
  return request<PageList>(`/sites/${encodeURIComponent(id)}/pages?${new URLSearchParams({ limit: '200', ...(q && { q: cut(q) }) })}`);
}

/** Posts, products and other items with a page of their own. */
async function findItems(q: string, signal: AbortSignal): Promise<Target[]> {
  const id = await siteId();
  if (!id) return [];
  const { items } = await request<{ items: Item[] }>(`/sites/${encodeURIComponent(id)}/find?${new URLSearchParams({ q, limit: '20' })}`, { signal });
  return items.flatMap(({ id, title, path, state }) =>
    path ? { id, href: path, label: title || path, title: named(title || t('richtext.links.untitled'), state), note: path } : []);
}

/** Files of the library. Only for a word, as the library has its own screen to look around in. */
async function findFiles(q: string, signal: AbortSignal): Promise<Target[]> {
  if (!q) return [];
  const { items } = await request<{ items: MediaItem[] }>('/media?' + new URLSearchParams({ q }), { signal });
  return items.slice(0, MAX_FILES).map(({ id, src, name }) => ({ id, href: src, label: name, title: name, note: src.split('.').pop()!.toUpperCase() }));
}

export interface Found {
  /** What was searched for. The answer to an earlier word must not be taken for this one. */
  q: string;
  /** Null when they could not be searched. */
  items: Target[] | null;
  files: Target[] | null;
}

export function useFound(q: string): Found | undefined {
  const [found, find] = useState<Found>();
  useEffect(() => {
    const abort = new AbortController();
    const timer = setTimeout(async () => {
      const [items, files] = await Promise.all([findItems, findFiles].map((search) => search(q, abort.signal).catch(() => null)));
      if (!abort.signal.aborted) find({ q, items, files });
    }, q ? 150 : 0);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [q]);
  return found;
}
