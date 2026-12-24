import { request } from '../api/request';
import type { GessoHost } from '../state';
import type { Page } from '../state/types';
import { t } from '../words';
import type { Subject } from './subject';
import { showing, tell, type Went } from './went';

/** Say what the whole draft was replaced with, and offer the way back until something else is written. */
export function tellReplaced(h: GessoHost, subject: Subject, said: { title: string; line: string }, undoable: boolean): void {
  const { store } = h;
  // Without a step of its own there is nothing to undo, only the page that it is about.
  const now = () => (undoable ? store.lastStep() : store.getState().page?.root);
  const at = now();
  const card: Went = { what: 'draft', subject, said, undo: undoable ? () => store.undo() : undefined };
  tell(card);
  const off = store.subscribe(() => {
    const ours = showing() === card;
    if (ours && now() === at) return;
    off();
    if (ours) tell(undefined);
  });
}

/**
 * Make the draft of the open page what visitors see. What it had stays in the history, and Undo brings it back.
 */
export async function pageBackToLive(h: GessoHost, subject: Subject): Promise<void> {
  const { id } = subject;
  let undoable = false;
  await h.enqueuePersist(async (seen) => {
    const { draft, changeId } = await request<{ draft: Page; changeId: string | null }>(`/pages/${encodeURIComponent(id)}/back-to-live`, { method: 'POST', body: seen });
    const { page } = h.store.getState();
    if (page?.id === id && h.isNode(draft.root)) undoable = h.store.replace({ ...page, ...draft }, changeId ?? undefined);
    return draft;
  });
  tellReplaced(h, subject, { title: t('versions.history.backTitle'), line: t('versions.history.backLine') }, undoable);
}
