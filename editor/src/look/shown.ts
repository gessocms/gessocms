import { request } from '../api/request';
import type { Data } from '../pages/Appearance';
import type { Names } from './names';

export type Listed = { id: string; name: string; slug: string };

export const listPages = async (signal: AbortSignal) => (await request<{ pages: Listed[] }>('/dashboard/pages', { signal })).pages;

/** The page to show a look with: the front page, or the first there is. */
export const mainPage = (pages: Listed[]): string | undefined => (pages.find(({ slug }) => !slug || slug === '/') ?? pages[0])?.id;

/** What a look comes to on a page, worked out by the server without storing anything. */
export const tryLook = (siteId: string, look: Data, page: string | undefined, signal: AbortSignal) =>
  request<{ design: Names; canvas?: Record<string, unknown> }>(`/sites/${encodeURIComponent(siteId)}/design/preview`, { method: 'POST', signal, body: { page, look } });
