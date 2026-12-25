import { request } from '../api/request';

/** A page that somebody saved to start others from. */
export interface Saved {
  id: string;
  name: string;
  created_at: number;
}

const saved = (site: string) => `/sites/${encodeURIComponent(site)}/page-templates`;

export const listSaved = (siteId: string, signal?: AbortSignal) =>
  request<{ templates: Saved[] }>(saved(siteId), { signal }).then(({ templates }) => templates);
export const savePage = (siteId: string, page: string, name: string) =>
  request<Saved>(saved(siteId), { method: 'POST', body: { page, name } });
export const deleteSaved = (siteId: string, id: string) =>
  request<void>(`${saved(siteId)}/${encodeURIComponent(id)}`, { method: 'DELETE' });
