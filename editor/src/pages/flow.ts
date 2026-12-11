import type { Node, Page } from '../state/types';
import { postCreate, postPublish, postUnpublish } from './api';

export const MAX_TITLE_BYTES = 120;
export const MAX_SLUG_LEN = 64;

/** Wait for pending edits. A sticky save error aborts before `run`. */
export async function publishAfterFlush<T>(
  flush: () => Promise<void>,
  sticky: () => string | null,
  run: () => Promise<T>,
): Promise<T> {
  const blocked = sticky();
  if (blocked) throw new Error(blocked);
  await flush();
  const again = sticky();
  if (again) throw new Error(again);
  return run();
}

export function titleError(title: string): string | null {
  const trimmed = title.trim();
  if (!trimmed) return 'Title is required.';
  if (new TextEncoder().encode(trimmed).length > MAX_TITLE_BYTES) return 'Title is too long.';
  return null;
}

/** Empty is the home page. Anything else must match the server slug rule. */
export function slugError(slug: string): string | null {
  if (slug.length > MAX_SLUG_LEN) return 'Slug is too long.';
  if (slug === '') return null;
  if (slug.startsWith('-') || slug.endsWith('-') || !/^[a-z0-9-]+$/.test(slug)) {
    return 'Use lowercase letters, numbers, and hyphens.';
  }
  return null;
}

export function suggestSlug(title: string): string {
  let slug = title
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  if (slug.length > MAX_SLUG_LEN) slug = slug.slice(0, MAX_SLUG_LEN).replace(/-+$/g, '');
  return slug;
}

export interface PublishDeps {
  role: string;
  page: { id: string; publishedAt?: number | null } | null;
  flush: () => Promise<void>;
  sticky: () => string | null;
  cookie: string;
  post: typeof fetch;
  setPublished: (id: string, at: number | null) => void;
}

/** Publish or unpublish the open page. Viewers and a sticky save error never POST. */
export async function runPublish(deps: PublishDeps): Promise<void> {
  if (deps.role !== 'owner' && deps.role !== 'editor') {
    throw new Error("You don't have permission to do that.");
  }
  const page = deps.page;
  if (!page) throw new Error('Open a page before publishing.');
  const live = page.publishedAt != null;
  await publishAfterFlush(deps.flush, deps.sticky, async () => {
    const at = live
      ? await postUnpublish(page.id, deps.cookie, deps.post)
      : await postPublish(page.id, deps.cookie, deps.post);
    deps.setPublished(page.id, at);
  });
}

export interface CreateDeps {
  hasPage: boolean;
  flush: () => Promise<void>;
  sticky: () => string | null;
  cookie: string;
  post: typeof fetch;
  nodeOk: (v: unknown) => v is Node;
  load: (page: Page) => void;
}

/** Create a page and open it. Pending edits are flushed first when a page is open. */
export async function createAndSwitch(
  input: { title: string; slug: string; siteId?: string },
  deps: CreateDeps,
): Promise<Page> {
  const title = input.title.trim();
  const slug = input.slug.trim();
  const badTitle = titleError(title);
  if (badTitle) throw new Error(badTitle);
  const badSlug = slugError(slug);
  if (badSlug) throw new Error(badSlug);
  if (deps.hasPage) await publishAfterFlush(deps.flush, deps.sticky, async () => {});
  const page = await postCreate(title, slug, input.siteId, deps.cookie, deps.post, deps.nodeOk);
  deps.load(page);
  return page;
}
