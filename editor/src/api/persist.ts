import type { Patch } from '../state/types';

const SAVE_ERR = "Your last change wasn't saved. Reload to continue.";

function csrf(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}

let tail: Promise<void> = Promise.resolve();
let lastError: Error | null = null;
let onErr: (() => void) | undefined;

export function saveError(): string | null {
  return lastError ? SAVE_ERR : null;
}

export function subscribeSaveError(fn: () => void): () => void {
  onErr = fn;
  return () => {
    if (onErr === fn) onErr = undefined;
  };
}

function setError(e: Error | null): void {
  lastError = e;
  onErr?.();
}

export function resetPersist(): void {
  tail = Promise.resolve();
  setError(null);
}

async function send(siteId: string, pageId: string, patch: Patch, cookie: string): Promise<void> {
  const rec = await fetch(
    `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/changes`,
    {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': csrf(cookie) },
      body: JSON.stringify({ patch, keep: true }),
    },
  );
  if (!rec.ok) throw new Error(`The server answered ${rec.status}.`);
}

function follow(work: () => Promise<unknown>, sticky: boolean): Promise<void> {
  const job = tail.then(async () => {
    if (lastError) throw lastError;
    await work();
  });
  tail = job.then(
    () => {},
    (e: unknown) => {
      if (sticky && !lastError) setError(e instanceof Error ? e : new Error('Could not save the edit.'));
    },
  );
  return job;
}

export function persistPatch(
  siteId: string,
  pageId: string,
  patch: Patch,
  cookie = typeof document === 'undefined' ? '' : document.cookie,
): Promise<void> {
  return follow(() => send(siteId, pageId, patch, cookie), true);
}

/** Run after saves already queued. A failure here does not block later edits. */
export function enqueuePersist(work: () => Promise<unknown>): Promise<void> {
  return follow(work, false);
}

export async function flushPersist(): Promise<void> {
  await tail;
  if (lastError) throw lastError;
}
