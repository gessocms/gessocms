import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';
import type { Node, Page } from '../state/types';

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) {
    return Object.assign(new Error(body.message), { code: body.error });
  }
  if (res.status === 401) return new Error('Sign in again to continue.');
  if (res.status === 403) return new Error("You don't have permission to do that.");
  if (res.status === 409) return new Error('A page with this slug already exists.');
  return new Error(`The server answered ${res.status}.`);
}

export function headers(cookie: string): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

export async function postPublish(
  id: string,
  cookie: string,
  post: typeof fetch,
  extra?: Record<string, string>,
): Promise<number> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/publish`, {
    method: 'POST',
    headers: { ...headers(cookie), ...extra },
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!(isRecord(data) && typeof data.publishedAt === 'number')) {
    throw new Error('Unexpected response from the server.');
  }
  return data.publishedAt;
}

export async function postUnpublish(
  id: string,
  cookie: string,
  post: typeof fetch,
  extra?: Record<string, string>,
): Promise<null> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/unpublish`, {
    method: 'POST',
    headers: { ...headers(cookie), ...extra },
  });
  if (!res.ok) throw await failure(res);
  return null;
}

export async function patchPage(
  id: string,
  body: { title?: string; slug?: string },
  cookie: string,
  post: typeof fetch,
): Promise<{ id: string; name: string; slug: string }> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}`, {
    method: 'PATCH',
    headers: headers(cookie),
    body: JSON.stringify(body),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (
    !(
      isRecord(data) &&
      typeof data.id === 'string' &&
      typeof data.name === 'string' &&
      typeof data.slug === 'string'
    )
  ) {
    throw new Error('Unexpected response from the server.');
  }
  return { id: data.id, name: data.name, slug: data.slug };
}

export async function trashPage(id: string, cookie: string, post: typeof fetch): Promise<void> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}`, {
    method: 'DELETE',
    headers: headers(cookie),
  });
  if (!res.ok) throw await failure(res);
}

export async function restorePage(id: string, cookie: string, post: typeof fetch): Promise<void> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/restore`, {
    method: 'POST',
    headers: headers(cookie),
    body: '{}',
  });
  if (!res.ok) throw await failure(res);
}

export async function purgePage(id: string, cookie: string, post: typeof fetch): Promise<void> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/permanent`, {
    method: 'DELETE',
    headers: headers(cookie),
  });
  if (!res.ok) throw await failure(res);
}

export async function postCreate(
  title: string,
  slug: string,
  siteId: string | undefined,
  cookie: string,
  post: typeof fetch,
  nodeOk: (v: unknown) => v is Node,
  starter?: string,
  layout?: string,
): Promise<Page> {
  const body: Record<string, string> = { title, slug };
  if (layout) body.layout = layout;
  if (starter) body.starter = starter;
  if (siteId) body.site_id = siteId;
  const res = await post('/api/editor/pages', {
    method: 'POST',
    headers: headers(cookie),
    body: JSON.stringify(body),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!(isRecord(data) && typeof data.id === 'string' && typeof data.name === 'string')) {
    throw new Error('Unexpected response from the server.');
  }
  const root = data.root;
  if (!nodeOk(root)) throw new Error('Unexpected response from the server.');
  if (data.siteId !== undefined && typeof data.siteId !== 'string') {
    throw new Error('Unexpected response from the server.');
  }
  const page: Page = { id: data.id, name: data.name, root, publishedAt: null };
  if (typeof data.siteId === 'string') page.siteId = data.siteId;
  return page;
}
