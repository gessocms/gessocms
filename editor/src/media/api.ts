// Media library client. Everything the server says is `unknown` until a guard
// vouches for it; there are no casts. This file is part of the on-demand
// `assets/media.js` entry, never the initial bundle.

import { RequestError } from '../api/request';

export interface MediaVariant {
  src: string;
  width: number;
  height: number;
}

export interface MediaItem {
  id: string;
  mime: string;
  bytes: number;
  name: string;
  alt: string;
  width: number;
  height: number;
  /** The full-size file. */
  src: string;
  variants: MediaVariant[];
  createdAt: number;
}

export interface MediaPage {
  items: MediaItem[];
  /** Pass as `before` to get the next page; `null` on the last one. */
  next: string | null;
}

/** What the picker hands back; shaped like the renderer's `ImageAsset`. */
export interface PickedImage {
  src: string;
  alt: string;
  width: number;
  height: number;
  variants: { src: string; width: number }[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
const isNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
/** Only same-origin media URLs are ever put in an <img>. */
const isMediaUrl = (v: unknown): v is string => typeof v === 'string' && /^\/media\/[0-9a-f]{64}(-\d+)?\.[a-z]+$/.test(v);

export function isMediaVariant(v: unknown): v is MediaVariant {
  return isRecord(v) && isMediaUrl(v.src) && isNum(v.width) && isNum(v.height);
}

export function isMediaItem(v: unknown): v is MediaItem {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.mime === 'string' &&
    isNum(v.bytes) &&
    typeof v.name === 'string' &&
    typeof v.alt === 'string' &&
    isNum(v.width) &&
    isNum(v.height) &&
    isMediaUrl(v.src) &&
    Array.isArray(v.variants) &&
    v.variants.every(isMediaVariant) &&
    isNum(v.createdAt)
  );
}

export function isMediaPage(v: unknown): v is MediaPage {
  return (
    isRecord(v) &&
    Array.isArray(v.items) &&
    v.items.every(isMediaItem) &&
    (v.next === null || typeof v.next === 'string')
  );
}

/** The 480px variant when there is one (small images only have the original). */
export function thumbnail(item: MediaItem): string {
  return item.variants.find((v) => v.width === 480)?.src ?? item.src;
}

export function toPicked(item: MediaItem): PickedImage {
  return {
    src: item.src,
    alt: item.alt,
    width: item.width,
    height: item.height,
    variants: item.variants.map(({ src, width }) => ({ src, width })),
  };
}

export function csrfFromCookie(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}

type Fetch = typeof fetch;

/** The server's JSON error message, else a plain sentence for the status. */
async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string') return new Error(body.message);
  const byStatus: Record<number, string> = {
    401: 'Sign in again to continue.',
    403: "You don't have permission to do that.",
    409: 'This file is still used on a page.',
    413: 'That file is too large.',
    415: 'Only JPEG, PNG, WebP, GIF and SVG images are accepted.',
  };
  return new Error(byStatus[res.status] ?? `The server answered ${res.status}.`);
}

/** A page or an item that shows a file. */
export interface MediaUsage {
  id: string;
  title: string;
}

function isMediaUsage(v: unknown): v is MediaUsage {
  return isRecord(v) && typeof v.id === 'string' && typeof v.title === 'string';
}

export class MediaInUseError extends Error {
  pages: MediaUsage[];
  /** `reason` is a sentence of the server that names the places. */
  constructor(pages: MediaUsage[], reason = 'This file is still in use.') {
    super(reason + ' Delete it anyway?');
    this.pages = pages;
  }
}

export async function deleteMedia(
  id: string,
  cookie: string = document.cookie,
  del: Fetch = fetch,
  force = false,
  extra?: Record<string, string>,
): Promise<void> {
  const q = force ? '?force=1' : '';
  const res = await del(`/api/editor/media/${encodeURIComponent(id)}${q}`, {
    method: 'DELETE',
    headers: { 'x-csrf-token': csrfFromCookie(cookie), ...extra },
  });
  if (res.status === 204) return;
  if (res.status === 409) {
    const body: unknown = await res.json().catch(() => null);
    if (isRecord(body) && (body.error === 'approval_required' || body.error === 'other_account')) {
      throw new RequestError(typeof body.message === 'string' ? body.message : '', 409, body.error);
    }
    const pages =
      isRecord(body) && Array.isArray(body.pages) ? body.pages.filter(isMediaUsage) : [];
    throw new MediaInUseError(pages, isRecord(body) && typeof body.message === 'string' ? body.message : undefined);
  }
  throw await failure(res);
}

export async function listMedia(
  { before, q, mime, unused, signal }: { before?: string; q?: string; mime?: string; unused?: boolean; signal?: AbortSignal } = {},
  get: Fetch = fetch,
): Promise<MediaPage> {
  const params = new URLSearchParams();
  if (before) params.set('before', before);
  if (q) params.set('q', q);
  if (mime) params.set('mime', mime);
  if (unused) params.set('unused', 'true');
  const res = await get('/api/editor/media' + (params.size ? '?' + params : ''), { signal });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isMediaPage(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function uploadMedia(
  file: File,
  alt: string,
  cookie: string = document.cookie,
  post: Fetch = fetch,
): Promise<MediaItem> {
  const body = new FormData();
  body.set('file', file, file.name);
  if (alt) body.set('alt', alt);
  const res = await post('/api/editor/media', {
    method: 'POST',
    headers: { 'x-csrf-token': csrfFromCookie(cookie) },
    body,
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isMediaItem(data)) throw new Error('Unexpected response from the server.');
  return data;
}

/** Change the words that describe an image. `extra` are an owner's headers for going ahead without a review. */
export async function describeMedia(
  id: string,
  alt: string,
  extra?: Record<string, string>,
  send: Fetch = fetch,
): Promise<MediaItem> {
  const res = await send('/api/editor/media/' + encodeURIComponent(id), {
    method: 'PATCH',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie), ...extra },
    body: JSON.stringify({ alt }),
  });
  if (!res.ok) {
    const body: unknown = await res.clone().json().catch(() => null);
    const text = (key: string) => (isRecord(body) && typeof body[key] === 'string' ? body[key] : '');
    throw new RequestError(text('message') || (await failure(res)).message, res.status, text('error'), text('field'));
  }
  const data: unknown = await res.json();
  if (!isMediaItem(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function replaceDraftMedia(id: string, replacementId: string) {
  const res = await fetch('/api/editor/media/' + encodeURIComponent(id) + '/replace', {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-csrf-token': csrfFromCookie(document.cookie),
    },
    body: JSON.stringify({ replacementId }),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isRecord(data) || !isNum(data.pagesUpdated) || !isNum(data.itemsUpdated) || !isNum(data.referencesUpdated) ||
    !Array.isArray(data.pageIds) || !data.pageIds.every((id) => typeof id === 'string')) {
    throw new Error('Unexpected response from the server.');
  }
  return {
    draftsUpdated: data.pagesUpdated + data.itemsUpdated,
    referencesUpdated: data.referencesUpdated,
    pageIds: data.pageIds,
  };
}
