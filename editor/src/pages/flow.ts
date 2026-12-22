import type { Node, Page } from '../state/types';
import {
  patchPage, postCreate, postPublish, postUnpublish, purgePage, restorePage, StaleDraft, trashPage, type Outcome,
} from './api';

export const MAX_TITLE_BYTES = 120;
export const MAX_SLUG_LEN = 64;
const MAX_PATH_LEN = 200;
const MAX_PATH_SLUGS = 6;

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

// Control characters (NUL, newlines, C1), line separators, and bidi overrides.
const BANNED_TITLE = /[\u0000-\u001F\u007F-\u009F\u061C\u200E\u200F\u2028-\u202E\u2066-\u2069]/;

export function titleError(title: string): string | null {
  const trimmed = title.trim();
  if (!trimmed) return 'Title is required.';
  if (BANNED_TITLE.test(trimmed)) return 'Title has characters that are not allowed.';
  if (new TextEncoder().encode(trimmed).length > MAX_TITLE_BYTES) return 'Title is too long.';
  return null;
}

/**
 * Folder names `gesso publish` refuses, plus `index` (the public home URL).
 * Keep this in step with `RESERVED` in `crates/gesso-server/src/publish/mod.rs`.
 */
const RESERVED_SLUGS = new Set([
  'aux',
  'con',
  'nul',
  'prn',
  'com0',
  'com1',
  'com2',
  'com3',
  'com4',
  'com5',
  'com6',
  'com7',
  'com8',
  'com9',
  'lpt0',
  'lpt1',
  'lpt2',
  'lpt3',
  'lpt4',
  'lpt5',
  'lpt6',
  'lpt7',
  'lpt8',
  'lpt9',
  'media',
  'index',
]);

/** One alert for the new-page form: live hint wins over a matching submit error. */
export function pageFormAlert(hint: string | null, error: string): string | null {
  if (hint) return hint;
  return error || null;
}

/** Empty is the home page. Anything else must match the server's rule for a path like `docs/setup`. */
export function slugError(path: string): string | null {
  if (path === '') return null;
  const slugs = path.split('/');
  if (path.length > MAX_PATH_LEN || slugs.some((slug) => slug.length > MAX_SLUG_LEN)) return 'Slug is too long.';
  if (slugs.some((slug) => slug.startsWith('-') || slug.endsWith('-') || !/^[a-z0-9-]+$/.test(slug))) {
    return 'Use lowercase letters, numbers, and hyphens, and “/” between levels.';
  }
  if (slugs.length > MAX_PATH_SLUGS) return 'Use at most six levels.';
  if (slugs.some((slug, i) => RESERVED_SLUGS.has(slug) && (slug !== 'media' || !i))) return 'That slug is reserved.';
  return null;
}

/** First publish, or republish only when the draft is ahead of the live snapshot. */
export function showPublishButton(page: {
  publishedAt?: number | null;
  hasUnpublishedEdits?: boolean;
} | null): boolean {
  if (!page) return false;
  return page.publishedAt == null || !!page.hasUnpublishedEdits;
}

export type PublishAction = 'publish' | 'unpublish';

export interface PublishDeps {
  /** This person may publish. */
  allowed: boolean;
  /** Sent along, for an owner who skips a required approval. */
  headers?: Record<string, string>;
  action: PublishAction;
  page: { id: string; publishedAt?: number | null } | null;
  flush: () => Promise<void>;
  sticky: () => string | null;
  cookie: string;
  post: typeof fetch;
  setPublished: (id: string, at: number | null) => void;
  /** Draft revision on screen. */
  revision?: () => number | undefined;
  /** Load what others changed. Resolves to whether the page on screen stayed the same. */
  pull?: () => Promise<boolean>;
}

/**
 * Publish (including a later draft of a live page) or unpublish.
 * Viewers and a sticky save error never POST.
 */
export async function runPublish(deps: PublishDeps): Promise<Outcome> {
  if (!deps.allowed) {
    throw new Error("You don't have permission to do that.");
  }
  const page = deps.page;
  if (!page) throw new Error('Open a page before publishing.');
  return publishAfterFlush(deps.flush, deps.sticky, async () => {
    if (deps.action === 'unpublish') {
      const offline = await postUnpublish(page.id, deps.cookie, deps.post, deps.headers);
      deps.setPublished(page.id, null);
      return offline;
    }
    const publish = () => postPublish(page.id, deps.cookie, deps.post, deps.revision?.(), deps.headers);
    const { at, ...live } = await publish().catch(async (e: unknown) => {
      if (!(e instanceof StaleDraft) || !deps.pull) throw e;
      const same = await deps.pull();
      // Nothing to look at again after changing, say, the SEO title in this tab.
      if (e.you && same) return publish();
      throw new Error(`${e.message} The latest version is on your canvas now. Check it, then publish again.`);
    });
    deps.setPublished(page.id, at);
    return live;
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
  /** Without a slug the server makes one from the title. */
  input: { title: string; slug?: string; siteId?: string; layout?: string },
  deps: CreateDeps,
): Promise<Page> {
  const title = input.title.trim();
  const slug = input.slug?.trim();
  const badTitle = titleError(title);
  if (badTitle) throw new Error(badTitle);
  const badSlug = slugError(slug ?? '');
  if (badSlug) throw new Error(badSlug);
  if (deps.hasPage) await publishAfterFlush(deps.flush, deps.sticky, async () => {});
  const page = await postCreate(title, slug, input.siteId, deps.cookie, deps.post, deps.nodeOk, undefined, input.layout);
  deps.load(page);
  return page;
}

export interface PageMetaDeps {
  /** This person may make the change. */
  allowed: boolean;
  cookie: string;
  post: typeof fetch;
}

function requireAllowed({ allowed }: PageMetaDeps): void {
  if (!allowed) {
    throw new Error("You don't have permission to do that.");
  }
}

/** Rename and/or re-slug a live page. A published slug change 301s on the next publish. */
export async function runPatchPage(
  id: string,
  input: { title?: string; slug?: string },
  deps: PageMetaDeps,
): Promise<{ id: string; name: string; slug: string }> {
  requireAllowed(deps);
  const body: { title?: string; slug?: string } = {};
  if (input.title !== undefined) {
    const title = input.title.trim();
    const bad = titleError(title);
    if (bad) throw new Error(bad);
    body.title = title;
  }
  if (input.slug !== undefined) {
    const slug = input.slug.trim();
    const bad = slugError(slug);
    if (bad) throw new Error(bad);
    body.slug = slug;
  }
  return patchPage(id, body, deps.cookie, deps.post);
}

export async function runTrashPage(id: string, deps: PageMetaDeps): Promise<void> {
  requireAllowed(deps);
  await trashPage(id, deps.cookie, deps.post);
}

export async function runRestorePage(id: string, deps: PageMetaDeps): Promise<void> {
  requireAllowed(deps);
  await restorePage(id, deps.cookie, deps.post);
}

export async function runPurgePage(id: string, deps: PageMetaDeps): Promise<void> {
  requireAllowed(deps);
  await purgePage(id, deps.cookie, deps.post);
}
