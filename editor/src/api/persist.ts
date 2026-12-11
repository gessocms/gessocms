import { isRecord } from '../state/guards';
import type { Patch } from '../state/types';

function csrf(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}

let tail: Promise<void> = Promise.resolve();
let lastError: Error | null = null;

export function resetPersist(): void {
  tail = Promise.resolve();
  lastError = null;
}

async function send(siteId: string, pageId: string, patch: Patch, cookie: string): Promise<void> {
  const headers = { 'content-type': 'application/json', 'x-csrf-token': csrf(cookie) };
  const base = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/changes`;
  const rec = await fetch(base, { method: 'POST', headers, body: JSON.stringify({ patch }) });
  if (!rec.ok) throw new Error(`The server answered ${rec.status}.`);
  const data: unknown = await rec.json();
  if (!(isRecord(data) && typeof data.id === 'string')) throw new Error('Unexpected response from the server.');
  const keep = await fetch(`${base}/${encodeURIComponent(data.id)}/keep`, { method: 'POST', headers, body: '{}' });
  if (!keep.ok) throw new Error(`The server answered ${keep.status}.`);
}

export function persistPatch(
  siteId: string,
  pageId: string,
  patch: Patch,
  cookie = typeof document === 'undefined' ? '' : document.cookie,
): Promise<void> {
  const job = tail.then(() => send(siteId, pageId, patch, cookie));
  tail = job.then(
    () => {
      lastError = null;
    },
    (e) => {
      lastError = e instanceof Error ? e : new Error('Could not save the edit.');
    },
  );
  return job;
}

export async function flushPersist(): Promise<void> {
  await tail;
  if (lastError) throw lastError;
}
