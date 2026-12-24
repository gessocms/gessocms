import { request } from '../api/request';
import type { GessoHost } from '../state';
import type { Page } from '../state/types';

/** Make the draft of the open page what visitors see. What it had stays in the history, and in Undo as far as it fits. */
export async function pageBackToLive(h: GessoHost, id: string): Promise<void> {
  await h.enqueuePersist(async (seen) => {
    const { draft } = await request<{ draft: Page }>(`/pages/${encodeURIComponent(id)}/back-to-live`, { method: 'POST', body: seen });
    const { page } = h.store.getState();
    if (page?.id === id && h.isNode(draft.root)) h.store.refresh({ ...page, ...draft });
    return draft;
  });
}
