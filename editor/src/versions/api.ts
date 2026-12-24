import { csrfFromCookie } from '../api/csrf';
import type { Seen } from '../api/queue';
import { isRecord } from '../state/guards';
import { t } from '../words';

export interface VersionSummary {
  id: string;
  name: string;
  createdAt: number;
  /** Unknown when the account is gone. */
  author: string | null;
}

export const MAX_VERSION_NAME_BYTES = 120;

export function versionNameTooLong(name: string): boolean {
  return new TextEncoder().encode(name).length > MAX_VERSION_NAME_BYTES;
}

type VersionRow = { id: string; name: string; created_at: number; author?: unknown };

function isVersion(v: unknown): v is VersionRow {
  return isRecord(v) && typeof v.id === 'string' && typeof v.name === 'string' && typeof v.created_at === 'number';
}

function toSummary(v: VersionRow): VersionSummary {
  return { id: v.id, name: v.name, createdAt: v.created_at, author: typeof v.author === 'string' ? v.author : null };
}

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string') {
    const hint = body.error === 'conflict' && body.page ? t('versions.api.the_latest_version_is_on') : '';
    return new Error(body.message + hint);
  }
  const byStatus: Record<number, string> = {
    401: t('versions.api.sign_in_again_to_continue'),
    403: t('versions.api.you_dont_have_permission_to'),
  };
  return new Error(byStatus[res.status] ?? t('versions.api.the_server_answered', { status: res.status }));
}

function headers(cookie: string): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

export function versionsUrl(siteId: string, pageId: string): string {
  return `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/versions`;
}

export async function listVersions(siteId: string, pageId: string, get: typeof fetch = fetch): Promise<VersionSummary[]> {
  const res = await get(versionsUrl(siteId, pageId));
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!(isRecord(data) && Array.isArray(data.versions) && data.versions.every(isVersion))) {
    throw new Error(t('versions.api.unexpected_response_from_the_server'));
  }
  return data.versions.map(toSummary);
}

export async function saveVersion(
  siteId: string,
  pageId: string,
  name: string,
  cookie: string = document.cookie,
  post: typeof fetch = fetch,
): Promise<VersionSummary> {
  const res = await post(versionsUrl(siteId, pageId), {
    method: 'POST',
    headers: headers(cookie),
    body: JSON.stringify({ name }),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isVersion(data)) throw new Error(t('versions.api.unexpected_response_from_the_server'));
  return toSummary(data);
}

export async function getVersionRoot(
  siteId: string,
  pageId: string,
  versionId: string,
  signal: AbortSignal,
  get: typeof fetch = fetch,
): Promise<unknown> {
  const res = await get(`${versionsUrl(siteId, pageId)}/${encodeURIComponent(versionId)}`, { signal });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isRecord(data) || !isRecord(data.root)) throw new Error(t('versions.api.unexpected_response_from_the_server'));
  return data.root;
}

export interface RestoredPage {
  id: string;
  name: string;
  siteId: string;
  root: unknown;
}

export async function restoreVersion(
  siteId: string,
  pageId: string,
  versionId: string,
  seen: Seen = {},
  cookie: string = document.cookie,
  post: typeof fetch = fetch,
): Promise<RestoredPage> {
  const res = await post(`${versionsUrl(siteId, pageId)}/${encodeURIComponent(versionId)}/restore`, {
    method: 'POST',
    headers: headers(cookie),
    body: JSON.stringify({ base: seen.base, client: seen.client, user: seen.user }),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (
    !(
      isRecord(data) &&
      typeof data.id === 'string' &&
      typeof data.name === 'string' &&
      typeof data.siteId === 'string' &&
      isRecord(data.root)
    )
  ) {
    throw new Error(t('versions.api.unexpected_response_from_the_server'));
  }
  return { ...data, id: data.id, name: data.name, siteId: data.siteId, root: data.root };
}

export async function deleteVersion(
  siteId: string,
  pageId: string,
  versionId: string,
  cookie: string = document.cookie,
  del: typeof fetch = fetch,
): Promise<void> {
  const res = await del(`${versionsUrl(siteId, pageId)}/${encodeURIComponent(versionId)}`, {
    method: 'DELETE',
    headers: headers(cookie),
  });
  if (!res.ok) throw await failure(res);
}
