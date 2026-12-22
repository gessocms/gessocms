// Media library client. Everything the server says is `unknown` until a guard
// vouches for it; there are no casts. This file is part of the on-demand
// `assets/media.js` entry, never the initial bundle.

import { RequestError } from '../api/request';
import { isMediaKind, KINDS, type MediaKind } from './formats';

export type { MediaKind } from './formats';

export interface MediaVariant {
  src: string;
  width: number;
  height: number;
}

/** One language of a video's captions. */
export interface MediaCaption {
  mediaId: string;
  src: string;
  language: string;
  label: string;
  default: boolean;
}

export interface MediaItem {
  id: string;
  kind: MediaKind;
  mime: string;
  bytes: number;
  name: string;
  alt: string;
  /** 0 when the file has no picture. */
  width: number;
  height: number;
  /** Of a video or a recording, when the file says so. */
  durationMs: number | null;
  /** The file as it was uploaded. */
  src: string;
  variants: MediaVariant[];
  captions: MediaCaption[];
  createdAt: number;
}

/** The largest file of each kind, in bytes. */
export type MediaLimits = Record<MediaKind, number>;

export interface MediaPage {
  items: MediaItem[];
  /** Pass as `before` to get the next page; `null` on the last one. */
  next: string | null;
  limits: MediaLimits;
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
/** Only same-origin media URLs are ever put in an <img>, a player or a frame. */
const isMediaUrl = (v: unknown): v is string => typeof v === 'string' && /^\/media\/[0-9a-f]{64}(-\d+)?\.[a-z0-9]+$/.test(v);

export function isMediaVariant(v: unknown): v is MediaVariant {
  return isRecord(v) && isMediaUrl(v.src) && isNum(v.width) && isNum(v.height);
}

const isMediaCaption = (v: unknown): v is MediaCaption =>
  isRecord(v) && typeof v.mediaId === 'string' && isMediaUrl(v.src) && typeof v.language === 'string' &&
  typeof v.label === 'string' && typeof v.default === 'boolean';

export function isMediaItem(v: unknown): v is MediaItem {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    isMediaKind(v.kind) &&
    typeof v.mime === 'string' &&
    isNum(v.bytes) &&
    typeof v.name === 'string' &&
    typeof v.alt === 'string' &&
    isNum(v.width) &&
    isNum(v.height) &&
    isMediaUrl(v.src) &&
    Array.isArray(v.variants) &&
    v.variants.every(isMediaVariant) &&
    (v.durationMs === null || isNum(v.durationMs)) &&
    Array.isArray(v.captions) &&
    v.captions.every(isMediaCaption) &&
    isNum(v.createdAt)
  );
}

export function isMediaPage(v: unknown): v is MediaPage {
  return (
    isRecord(v) &&
    Array.isArray(v.items) &&
    v.items.every(isMediaItem) &&
    isRecord(v.limits) &&
    KINDS.every((kind) => isRecord(v.limits) && isNum(v.limits[kind])) &&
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
    415: 'The library does not take files of this type.',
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
    if (isRecord(body) && body.error === 'approval_required') {
      throw new RequestError(typeof body.message === 'string' ? body.message : '', 409, body.error);
    }
    const pages =
      isRecord(body) && Array.isArray(body.pages) ? body.pages.filter(isMediaUsage) : [];
    throw new MediaInUseError(pages, isRecord(body) && typeof body.message === 'string' ? body.message : undefined);
  }
  throw await failure(res);
}

export async function listMedia(
  { before, q, kind, mime, unused, signal }: {
    before?: string; q?: string; kind?: MediaKind; mime?: string; unused?: boolean; signal?: AbortSignal;
  } = {},
  get: Fetch = fetch,
): Promise<MediaPage> {
  const params = new URLSearchParams();
  if (before) params.set('before', before);
  if (q) params.set('q', q);
  if (kind) params.set('kind', kind);
  if (mime) params.set('mime', mime);
  if (unused) params.set('unused', 'true');
  const res = await get('/api/editor/media' + (params.size ? '?' + params : ''), { signal });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isMediaPage(data)) throw new Error('Unexpected response from the server.');
  return data;
}

/** One file, for a field that knows only its id. Null when it is gone. */
export async function getMedia(id: string, signal?: AbortSignal, get: Fetch = fetch): Promise<MediaItem | null> {
  const res = await get('/api/editor/media/' + encodeURIComponent(id), { signal });
  if (res.status === 404) return null;
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isMediaItem(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export interface Upload {
  signal?: AbortSignal;
  /** How much has left this computer, from 0 to 1. */
  onProgress?: (part: number) => void;
}

type Send = (body: FormData, headers: Record<string, string>, upload: Upload) => Promise<Response>;

/** fetch() does not say how far an upload is. */
const send: Send = (body, headers, { signal, onProgress }) =>
  new Promise((resolve, reject) => {
    const aborted = () => reject(new DOMException('Cancelled', 'AbortError'));
    if (signal?.aborted) return aborted();
    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/editor/media');
    for (const [name, value] of Object.entries(headers)) xhr.setRequestHeader(name, value);
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress?.(event.loaded / event.total);
    // A status outside this range is no answer that a Response can hold.
    xhr.onload = () => resolve(new Response(xhr.status === 204 ? null : xhr.responseText, { status: Math.max(200, xhr.status) }));
    xhr.onerror = () => reject(new Error('The connection was lost. Check it and try again.'));
    xhr.onabort = aborted;
    signal?.addEventListener('abort', () => xhr.abort(), { once: true });
    xhr.send(body);
  });

export async function uploadMedia(
  file: File,
  alt: string,
  upload: Upload = {},
  cookie: string = document.cookie,
  post: Send = send,
): Promise<MediaItem> {
  const body = new FormData();
  body.set('file', file, file.name);
  if (alt) body.set('alt', alt);
  const res = await post(body, { 'x-csrf-token': csrfFromCookie(cookie) }, upload);
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isMediaItem(data)) throw new Error('Unexpected response from the server.');
  return data;
}

/** What can change about a file after the upload. Left out: stays as it is. */
export interface MediaChange {
  alt?: string;
  name?: string;
  captions?: { mediaId: string; language: string; label: string; default: boolean }[];
}

/** Change what is said about a file. `extra` are an owner's headers for going ahead without a review. */
export async function describeMedia(
  id: string,
  change: MediaChange,
  extra?: Record<string, string>,
  send: Fetch = fetch,
): Promise<MediaItem> {
  const res = await send('/api/editor/media/' + encodeURIComponent(id), {
    method: 'PATCH',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie), ...extra },
    body: JSON.stringify(change),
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
