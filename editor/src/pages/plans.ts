import { request } from '../api/request';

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

/** Why a stopped plan does nothing, for the time as people read it. Without a reason somebody edited the draft. */
export const stopped = ({ reason }: Pick<Plan, 'reason'>, time: string) =>
  reason ? `It did not go live ${time} as planned: ${reason}.` : `It was edited, so it will not go live ${time} as planned.`;

/** The same time again, for the draft as it is now. */
export async function keepTime(kind: 'page' | 'item', id: string, plan: Plan): Promise<Plan> {
  const path = `/${kind}s/${encodeURIComponent(id)}`;
  const { revision } = await request<{ revision: string }>(path + '/approval');
  const kept = await request<Plan>(path + '/schedule', { method: 'POST', body: { revision, publish_at: plan.publish_at } });
  return { ...kept, reason: null };
}

/** A moment as an input for local time takes it. */
export function localInput(at: string): string {
  const time = new Date(at);
  time.setMinutes(time.getMinutes() - time.getTimezoneOffset());
  return Number.isNaN(time.getTime()) ? '' : time.toISOString().slice(0, 16);
}

/** Tomorrow morning, a time to begin with. */
export function tomorrow(now = new Date()): string {
  return localInput(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 9).toISOString());
}
