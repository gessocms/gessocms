/** What a plan does, in words. */
import type { ApprovalState } from '../pages/Approval';
import type { Plan } from '../pages/plans';
import { isMoved, type Planned } from './checks';
import { plannedText } from './siteZone';
import { t } from '../words';

/** Said before something that would end a plan. */
export function endsPlan({ publishAt, by, you }: Planned): string {
  const when = plannedText(publishAt, true);
  return you || !by ? t('publish.ends.own', { when }) : t('publish.ends.by', { who: by, when });
}

/** The server refused, because somebody planned it in the meantime. */
export function plannedMeanwhile(cause: unknown): Planned | undefined {
  if (!isMoved(cause) || typeof cause.body.plan !== 'string') return undefined;
  return { publishAt: cause.body.plan, by: typeof cause.body.by === 'string' ? cause.body.by : null, you: false, current: true };
}

/** What goes online on that day: a plan keeps the text it was made for, and only follows whoever made it. */
export function follows({ current, by, you }: Plan, { required, status }: ApprovalState): string {
  return [
    current === false && (you || !by ? t('publish.when.older') : t('publish.when.olderBy', { who: by })),
    status !== 'approved' && (required || status !== 'unenrolled') && t('publish.when.ifApproved'),
    current !== false && you !== false && t('publish.when.until'),
  ].filter(Boolean).join(' ');
}
