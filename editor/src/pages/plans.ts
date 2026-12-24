import { request } from '../api/request';
import { toLocal } from '../collections/zones';

/** When a page or an item goes live by itself, or why it did not. */
export interface Plan {
  publish_at: string;
  status: 'pending' | 'failed' | 'stale' | 'published';
  /** Why it did not go out. */
  reason: string | null;
  /** What the same person planned for the same moment. */
  with?: { id: string; title: string }[];
}

export const isAhead = (plan: Plan, now = Date.now()) => Date.parse(plan.publish_at) > now;

/** The same time again, for the draft as it is now. */
export async function keepTime(kind: 'page' | 'item', id: string, plan: Plan): Promise<Plan> {
  const path = `/${kind}s/${encodeURIComponent(id)}`;
  const { revision } = await request<{ revision: string }>(path + '/approval');
  const kept = await request<Plan>(path + '/schedule', { method: 'POST', body: { revision, publish_at: plan.publish_at } });
  return { ...kept, reason: null };
}

/** Tomorrow at nine on the clocks of a zone, a time to begin with. */
export function tomorrowIn(zone: string, now = Date.now()): string {
  const [year, month, day] = toLocal(new Date(now).toISOString(), zone).slice(0, 10).split('-').map(Number);
  return new Date(Date.UTC(year!, month! - 1, day! + 1, 9)).toISOString().slice(0, 16);
}
