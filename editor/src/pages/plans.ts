import { request } from '../api/request';

/** When a page or an item goes live by itself, or why it did not. */
export interface Plan {
  publish_at: string;
  status: 'pending' | 'failed' | 'stale' | 'published';
  /** Why it did not go out. */
  reason: string | null;
}

export const isAhead = (plan: Plan, now = Date.now()) => Date.parse(plan.publish_at) > now;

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
  if (Number.isNaN(time.getTime())) return '';
  const two = (n: number) => String(n).padStart(2, '0');
  const day = [String(time.getFullYear()).padStart(4, '0'), two(time.getMonth() + 1), two(time.getDate())].join('-');
  return `${day}T${two(time.getHours())}:${two(time.getMinutes())}`;
}
