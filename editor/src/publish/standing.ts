import type { Standing } from '../state/types';
import { states } from '../words/states';
import { plannedText } from './siteZone';

export type { Standing } from '../state/types';

/** The one sentence that every screen shows. */
export function stateLine({ public: live, pending, goesLiveAt }: Standing): string {
  const when = goesLiveAt ? plannedText(goesLiveAt) : '';
  if (!live) return pending === 'planned' ? states.planned(when) : states.draft;
  if (pending === 'planned') return `${states.live}. ${states.changesPlanned(when)}`;
  return pending === 'changes' ? `${states.live}. ${states.changes}` : states.live;
}

/** What stands beside the sentence, never instead of it. */
export function besideIt({ review, unreadBy }: Standing): string[] {
  return [...(review ? [states.review[review]] : []), ...(unreadBy ? [states.unread(unreadBy)] : [])];
}

/** The class that gives a state its colour. */
export const tone = ({ public: live, pending }: Standing): string =>
  pending === 'planned' ? 'scheduled' : !live ? 'draft' : pending === 'changes' ? 'changed' : 'published';

/** Whether there is something to publish. */
export const waits = ({ public: live, pending }: Standing): boolean => !live || pending !== 'none';
