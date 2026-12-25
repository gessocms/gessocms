import { csrfFromCookie } from '../api/csrf';
import { request, RequestError } from '../api/request';
import { sendForm, type Upload } from '../api/upload';
import { isRecord } from '../state/guards';
import { t } from '../words';

export type Left = 'picture_elsewhere' | 'picture_missing' | 'picture_large' | 'file' | 'embed' | 'link' | 'form' | 'part'
  | 'style' | 'logo' | 'menu' | 'font' | 'extra' | 'entries' | 'addon';
export interface Note { left: Left; what: string; count: number }
export interface Named { name: string; slug?: string }

/** What a template file holds, and what is not in it. */
export interface Contents {
  template: { name: string; about: string; author: string; licence: string };
  pages: Named[];
  parts: Named[];
  collections: Named[];
  forms: string[];
  pictures: number;
  entries: number;
  look: boolean;
  /** Bytes. */
  size: number;
  notes: Note[];
}

/** A file that was checked and waits to be used. */
export interface Looked extends Contents {
  file: string;
  /** Hosts, mail addresses and phone numbers. */
  leads_to: string[];
  /** Services that show something of theirs on its pages. */
  shows: string[];
}

export interface Ask {
  name: string;
  about: string;
  author: string;
  licence: string;
  /** Ids. All pages without any. */
  pages: string[];
  look: boolean;
  entries: boolean;
}

const asked = ({ pages, look, entries, ...label }: Ask) => {
  const words = Object.entries(label).filter(([, text]) => text.trim());
  return '?' + new URLSearchParams([...words, ...(pages.length ? [['pages', pages.join(',')]] : []), ['look', String(look)], ['entries', String(entries)]]);
};
const files = (siteId: string) => `/sites/${encodeURIComponent(siteId)}/template-file`;

export const contentsOf = (siteId: string, ask: Ask) => request<Contents>(files(siteId) + '/contents' + asked(ask));
/** Where the browser gets the file. */
export const downloadUrl = (siteId: string, ask: Ask) => '/api/editor' + files(siteId) + asked(ask);

export async function lookAt(siteId: string, file: File, upload: Upload = {}): Promise<Looked> {
  const body = new FormData();
  body.set('file', file, file.name);
  const res = await sendForm(files(siteId), body, { 'x-csrf-token': csrfFromCookie(document.cookie) }, upload);
  const answer: unknown = await res.json().catch(() => null);
  if (res.ok && isRecord(answer) && typeof answer.file === 'string') return answer as unknown as Looked;
  const text = (key: string) => (isRecord(answer) && typeof answer[key] === 'string' ? answer[key] : '');
  throw new RequestError(text('message') || t('pages.templatesApi.failed'), res.status, text('error'), text('field'));
}

export const previewUrl = (siteId: string, file: string, at: number, look: boolean) =>
  `/api/editor${files(siteId)}/${encodeURIComponent(file)}/pages/${at}?look=${look}`;
export const useFile = (siteId: string, file: string, look: boolean, headers?: Record<string, string>) =>
  request<{ pages: { id: string }[] }>(`${files(siteId)}/${encodeURIComponent(file)}`, { method: 'POST', body: { look }, headers });
