import { request } from '../api/request';
import type { Change, ChangeKind } from '../pages/approvals';

let site: Promise<string | undefined> | undefined;

/** A change of a file, for somebody else to approve. The library also opens where no page is, and does not know the site there. */
export async function asked(kind: ChangeKind, targetId: string, change?: unknown, sent?: () => void): Promise<Change | null> {
  const here = globalThis.__gesso?.store.getState().page?.siteId;
  site ??= here ? undefined : request<{ sites: { id: string }[] }>('/sites').then(({ sites }) => sites[0]?.id).catch(() => (site = undefined));
  const siteId = here ?? (await site);
  return siteId ? { siteId, kind, targetId, change, sent } : null;
}
