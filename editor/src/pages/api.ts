import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';
import type { Done } from '../publish/subject';
import { NEW } from '../state/standing';
import type { Node, Page } from '../state/types';
import { t } from '../words';

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) {
    return Object.assign(new Error(body.message), { code: body.error, field: body.field });
  }
  if (res.status === 401) return new Error(t('pages.api.sign_in_again_to_continue'));
  if (res.status === 403) return new Error(t('pages.api.you_dont_have_permission_to'));
  if (res.status === 409) return new Error(t('pages.api.a_page_with_this_slug'));
  return new Error(t('pages.api.the_server_answered', { status: res.status }));
}

export function headers(cookie: string): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

/** Someone wrote to the draft after the revision on screen, so it was not published. */
export class StaleDraft extends Error {
  constructor(
    message: string,
    /** It was this user, in another tab or panel. */
    readonly you: boolean,
  ) {
    super(message);
  }
}

/** `ok` when visitors see the change; `building` while the server is still at it. */
export type LiveState = 'ok' | 'building' | 'failed' | 'no_site';
export type Outcome = Done;

const outcome = (data: Record<string, unknown>): Outcome => ({
  ...data,
  staticExport: (data.staticExport as LiveState) ?? 'ok',
  error: (data.error as string) ?? null,
  path: (data.path as string) ?? null,
  url: (data.url as string) ?? null,
});

/** Publish the draft. With `revision`, only if the draft is still at that revision. */
export async function postPublish(
  id: string,
  cookie: string,
  post: typeof fetch,
  revision?: number,
  extra?: Record<string, string>,
  also?: string[],
  menu?: boolean,
): Promise<Outcome> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/publish`, {
    method: 'POST',
    headers: { ...headers(cookie), ...extra },
    ...((revision !== undefined || also?.length || menu) && {
      body: JSON.stringify({ revision, with: also?.length ? also : undefined, menu: menu || undefined }),
    }),
  });
  if (res.status === 409) {
    const body: unknown = await res.clone().json().catch(() => null);
    if (isRecord(body) && body.error === 'conflict' && isRecord(body.page) && typeof body.message === 'string') {
      throw new StaleDraft(body.message, isRecord(body.by) && body.by.you === true);
    }
  }
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!(isRecord(data) && typeof data.publishedAt === 'number')) {
    throw new Error(t('pages.api.unexpected_response_from_the_server'));
  }
  return outcome(data);
}

export async function postUnpublish(
  id: string,
  cookie: string,
  post: typeof fetch,
  extra?: Record<string, string>,
): Promise<Outcome> {
  const res = await post(`/api/editor/pages/${encodeURIComponent(id)}/unpublish`, {
    method: 'POST',
    headers: { ...headers(cookie), ...extra },
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json().catch(() => null);
  return outcome(isRecord(data) ? data : {});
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
    throw new Error(t('pages.api.unexpected_response_from_the_server'));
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
  slug: string | undefined,
  siteId: string | undefined,
  cookie: string,
  post: typeof fetch,
  nodeOk: (v: unknown) => v is Node,
  starter?: string,
  layout?: string,
  /** Whose clock a new site uses. */
  timeZone?: string,
): Promise<Page> {
  const body: Record<string, string> = { title };
  if (slug !== undefined) body.slug = slug;
  if (layout) body.layout = layout;
  if (starter) body.starter = starter;
  if (timeZone) body.timeZone = timeZone;
  if (siteId) body.site_id = siteId;
  const res = await post('/api/editor/pages', {
    method: 'POST',
    headers: headers(cookie),
    body: JSON.stringify(body),
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!(isRecord(data) && typeof data.id === 'string' && typeof data.name === 'string')) {
    throw new Error(t('pages.api.unexpected_response_from_the_server'));
  }
  const root = data.root;
  if (!nodeOk(root)) throw new Error(t('pages.api.unexpected_response_from_the_server'));
  if (data.siteId !== undefined && typeof data.siteId !== 'string') {
    throw new Error(t('pages.api.unexpected_response_from_the_server'));
  }
  const page: Page = { id: data.id, name: data.name, root, standing: NEW };
  if (typeof data.siteId === 'string') page.siteId = data.siteId;
  if (typeof data.revision === 'number') page.revision = data.revision;
  return page;
}
