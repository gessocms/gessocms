import { request } from '../api/request';
import { toLocal } from '../collections/zones';
import { t } from '../words';

/** When a page or an item goes live by itself, or why it did not. */
export interface Plan {
  publish_at: string;
  status: 'pending' | 'failed' | 'stale' | 'published';
  /** Why it did not go out. */
  reason: string | null;
  /** What the same person planned for the same moment. */
  with?: { id: string; title: string }[];
  /** Who planned it, while it waits. */
  by?: string | null;
  you?: boolean;
  /** What it puts online is what the draft says now, and not an older text. */
  current?: boolean;
}

export const isAhead = (plan: Plan, now = Date.now()) => Date.parse(plan.publish_at) > now;

/** Why a stopped plan does nothing, for the time as people read it. Without a reason somebody edited the draft. */
export const stopped = ({ reason }: Pick<Plan, 'reason'>, when: string) =>
  reason ? t('publish.when.stoppedFor', { when, reason }) : t('publish.when.edited', { when });

/** The same time again, for the draft as it was shown. */
export async function keepTime(kind: 'page' | 'item', id: string, plan: Plan, seen: string): Promise<Plan> {
  const path = `/${kind}s/${encodeURIComponent(id)}`;
  const { revision } = await request<{ revision: string }>(path + '/approval');
  const kept = await request<Plan>(path + '/schedule', { method: 'POST', body: { revision, seen, publish_at: plan.publish_at } });
  return { ...kept, reason: null };
}

/** The day after something else happens, at the same time of day. */
export const dayAfter = (at: string, zone: string): string => toLocal(new Date(Date.parse(at) + 86_400_000).toISOString(), zone);

/** Tomorrow at nine on the clocks of a zone, a time to begin with. */
export function tomorrowIn(zone: string, now = Date.now()): string {
  const [year, month, day] = toLocal(new Date(now).toISOString(), zone).slice(0, 10).split('-').map(Number);
  return new Date(Date.UTC(year!, month! - 1, day! + 1, 9)).toISOString().slice(0, 16);
}
