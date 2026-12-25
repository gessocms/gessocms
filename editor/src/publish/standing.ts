import type { Standing } from '../state/types';
import { plannedDay, plannedText } from './siteZone';
import { t } from '../words';

export type { Standing } from '../state/types';

const REVIEW = {
  in_review: t('publish.states.review.in_review'),
  changes_requested: t('publish.states.review.changes_requested'),
  approved: t('publish.states.review.approved'),
};

/** The one sentence that every screen shows. */
export function stateLine({ public: live, pending, goesLiveAt, olderPlan }: Standing): string {
  const when = goesLiveAt ? plannedText(goesLiveAt) : '';
  const later = olderPlan ? `, ${t('publish.states.withoutLater')}` : '';
  if (!live) return pending === 'planned' ? t('publish.states.planned', { when }) + later : t('publish.states.draft');
  if (pending === 'planned') return `${t('publish.states.live')}. ${t('publish.states.changesPlanned', { when })}${later}`;
  return pending === 'changes' ? `${t('publish.states.live')}. ${t('publish.states.changes')}` : t('publish.states.live');
}

/** The same where there is little room: that it is live goes without saying when its changes wait, and a plan has its day. */
export const shortState = (standing: Standing): string =>
  standing.pending === 'planned' && standing.goesLiveAt ? t('publish.states.plannedDay', { day: plannedDay(standing.goesLiveAt) })
    : standing.public && standing.pending === 'changes' ? t('publish.states.changes') : stateLine(standing);

/** What stands beside the sentence, never instead of it. */
export function besideIt({ review, unreadBy, endsAt, releaseId }: Standing): string[] {
  return [...(review ? [REVIEW[review]] : []), ...(unreadBy ? [t('publish.states.unread', { agent: unreadBy })] : []), ...(endsAt ? [t('publish.standing.offline_from', { endsAt: plannedDay(endsAt) })] : []), ...(releaseId ? [t('publish.standing.in_a_release')] : [])];
}

/** The class that gives a state its colour. */
export const tone = ({ public: live, pending }: Standing): string =>
  pending === 'planned' ? 'scheduled' : !live ? 'draft' : pending === 'changes' ? 'changed' : 'published';

/** Whether there is something to publish. */
export const waits = ({ public: live, pending }: Standing): boolean => !live || pending !== 'none';
