import { csrfFromCookie } from '../api/csrf';
import { request, RequestError } from '../api/request';
import type { Setting } from '../blocks/addons';
import { isRecord } from '../state/guards';
import { t } from '../words';

export type Use = 'pages.change' | 'entries.check' | 'entries.import' | 'entries.export' | 'schedule';
export type Every = 'hour' | 'day' | 'week';
export interface Format { id: string; name: string; ending: string }

/** What an add-on says about itself, and what it brings. */
export interface About {
  id: string;
  name: string;
  version: string;
  author: string;
  license: string;
  about: string;
  website?: string | null;
  canUpdate: boolean;
  blocks: { id: string; name: string; about: string; picture?: string }[];
  program?: { uses: Use[]; settings: Setting[]; formats: Format[]; every?: Every | null } | null;
}

export type Settings = Record<string, Setting['start']>;

export interface Installed extends About {
  sha256: string;
  /** Where its file came from, when it was not a file of this computer. */
  source?: string | null;
  installedAt: number;
  earlier: { sha256: string; version: string; installedAt: number }[];
  /** Of its program. */
  state?: { isOn: boolean; allowed: Use[]; settings: Settings; nextRun?: number | null; lastRun?: number | null; problem?: string | null; problemAt?: number | null };
}

/** A file that was checked and waits for a decision. */
export interface Looked extends About {
  file: string;
  size: number;
  replaces?: { version: string; sha256: string; author: string; isNewer: boolean } | null;
}

export interface All { addons: Installed[]; canChange: boolean; canLoad: boolean; canRun: boolean }
export interface Newest { version: string; address: string; sha256: string; isNewer: boolean }
export interface Offer extends Format { addon: string; reads: boolean; writes: boolean }

type Extra = Record<string, string> | undefined;
const site = (id: string) => `/sites/${encodeURIComponent(id)}`;
const one = (siteId: string, id: string) => `${site(siteId)}/addons/${encodeURIComponent(id)}`;
const files = (collection: string, { addon, id }: Offer) => `/collections/${encodeURIComponent(collection)}/addon-files/${encodeURIComponent(addon)}/${encodeURIComponent(id)}`;

/** Send a file as it is. */
async function send<T>(path: string, file: File): Promise<T> {
  const res = await fetch('/api/editor' + path, {
    method: 'POST',
    headers: { 'content-type': 'application/octet-stream', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: file,
  });
  const answer: unknown = await res.json().catch(() => null);
  if (res.ok) return answer as T;
  const message = isRecord(answer) && typeof answer.message === 'string' ? answer.message : t('api.request.that_didnt_work_try_again');
  throw new RequestError(message, res.status);
}

export const list = (siteId: string, signal?: AbortSignal) => request<All>(`${site(siteId)}/addons`, { signal });
export const look = (siteId: string, file: File) => send<Looked>(`${site(siteId)}/addon-file`, file);
export const load = (siteId: string, address: string, sha256: string) => request<Looked>(`${site(siteId)}/addon-file/load`, { method: 'POST', body: { address, sha256 } });
export const install = (siteId: string, file: string, source: string | undefined, headers: Extra) => request<Installed>(`${site(siteId)}/addons`, { method: 'POST', body: { file, source }, headers });
export const newest = (siteId: string, id: string) => request<Newest>(`${one(siteId, id)}/newest`, { method: 'POST', body: {} });
export const goBack = (siteId: string, id: string, sha256: string, headers: Extra) => request<Installed>(`${one(siteId, id)}/version`, { method: 'PUT', body: { sha256 }, headers });
export const remove = (siteId: string, id: string, headers: Extra) => request(one(siteId, id), { method: 'DELETE', headers });
export const decide = (siteId: string, id: string, body: { isOn: boolean; allowed: Use[]; settings: Settings }, headers: Extra) => request<Installed>(`${one(siteId, id)}/program`, { method: 'PUT', body, headers });

/** Where the browser gets the file of an add-on, and a page with one of its blocks. */
export const fileUrl = (siteId: string, id: string) => `/api/editor${one(siteId, id)}/file`;
export const previewUrl = (siteId: string, id: string, block: string) => `/api/editor${one(siteId, id)}/preview/${encodeURIComponent(block)}`;
export const waitingUrl = (siteId: string, file: string, block: string) => `/api/editor${site(siteId)}/addon-file/${file}/${encodeURIComponent(block)}`;

export const offers = (siteId: string, signal: AbortSignal) => request<{ formats: Offer[] }>(`${site(siteId)}/addon-files`, { signal }).then((all) => all.formats);
export const entriesUrl = (collection: string, offer: Offer) => '/api/editor' + files(collection, offer);
export const readEntries = (collection: string, offer: Offer, file: File) => send<{ change: string; entries: number }>(files(collection, offer), file);
export const collections = (siteId: string, signal: AbortSignal) => request<{ collections: { id: string; name: string }[] }>(`${site(siteId)}/collections`, { signal }).then((all) => all.collections);
