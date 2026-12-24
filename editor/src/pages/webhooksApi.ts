import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';

/** What the server can send, in the order it is offered. */
export const EVENT_GROUPS: readonly { title: string; events: readonly (readonly [id: string, label: string])[] }[] = [
  {
    title: 'Pages',
    events: [
      ['page.published', 'Page published'],
      ['page.unpublished', 'Page unpublished'],
      ['page.trashed', 'Page moved to trash'],
      ['page.restored', 'Page restored'],
      ['page.deleted', 'Page permanently deleted'],
    ],
  },
  {
    title: 'Content and design',
    events: [
      ['content.updated', 'Content updated'],
      ['item.created', 'Collection item created'],
      ['item.updated', 'Collection item updated'],
      ['item.published', 'Collection item published'],
      ['item.unpublished', 'Collection item unpublished'],
      ['item.trashed', 'Collection item moved to trash'],
      ['item.restored', 'Collection item restored'],
      ['item.deleted', 'Collection item permanently deleted'],
      ['appearance.updated', 'Appearance updated'],
    ],
  },
  { title: 'Forms', events: [['form.submitted', 'Form submitted']] },
  {
    title: 'Reviews and comments',
    events: [
      ['review.submitted', 'Review requested'],
      ['review.approved', 'Review approved'],
      ['review.changes_requested', 'Changes requested'],
      ['review.declined', 'Review declined'],
      ['review.withdrawn', 'Review withdrawn'],
      ['comment.created', 'Comment added'],
      ['comment.resolved', 'Comment resolved'],
      ['comment.reopened', 'Comment reopened'],
    ],
  },
  {
    title: 'Schedules',
    events: [
      ['schedule.created', 'Page or item scheduled'],
      ['schedule.cancelled', 'Schedule cancelled'],
      ['schedule.stale', 'Schedule stopped'],
      ['schedule.failed', 'Scheduled publishing failed'],
    ],
  },
];

export const WEBHOOK_EVENTS = EVENT_GROUPS.flatMap((group) => group.events.map(([id, label]) => ({ id, label })));

/** What the body of a request looks like. */
export const FORMATS = [
  ['gesso', 'JSON for programs'],
  ['slack', 'A message for Slack'],
  ['discord', 'A message for Discord'],
] as const;
export type Format = (typeof FORMATS)[number][0];

export const formatLabel = (format: Format) => FORMATS.find(([id]) => id === format)?.[1] ?? format;

/** What the receiver at an address of a known service takes. */
export function formatFor(url: string): Format | undefined {
  if (!URL.canParse(url.trim())) return;
  const { hostname, pathname } = new URL(url.trim());
  if (hostname === 'hooks.slack.com') return 'slack';
  if (/(^|\.)discord(app)?\.com$/.test(hostname) && pathname.startsWith('/api/')) {
    return pathname.endsWith('/slack') ? 'slack' : 'discord';
  }
}

export const usualFormat = (url: string): Format => formatFor(url) ?? 'gesso';

export interface Webhook {
  id: string;
  url: string;
  format: Format;
  events: string[];
  enabled: boolean;
  createdAt: number;
  updatedAt: number;
  secret?: string;
}

export interface Delivery {
  id: string;
  event: string;
  status: string;
  responseCode: number | null;
  error: string | null;
  attempts: number;
  createdAt: number;
  completedAt: number | null;
  /** When a waiting delivery is tried next. */
  nextAttemptAt: number | null;
  canRedeliver: boolean;
  /** Set on a delivery that repeats an earlier one. */
  redeliveryOf: string | null;
}

export interface DeliveryDetail extends Delivery {
  /** The body as sent, or null when it is no longer kept. */
  payload: unknown;
}

export function isWebhook(v: unknown): v is Webhook {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.url !== 'string') return false;
  if (!Array.isArray(v.events) || !v.events.every((e) => typeof e === 'string')) return false;
  if (typeof v.enabled !== 'boolean' || !FORMATS.some(([id]) => id === v.format)) return false;
  if (typeof v.createdAt !== 'number' || typeof v.updatedAt !== 'number') return false;
  if (v.secret !== undefined && typeof v.secret !== 'string') return false;
  return true;
}

export function isDelivery(v: unknown): v is Delivery {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.event !== 'string') return false;
  if (typeof v.status !== 'string' || typeof v.attempts !== 'number' || typeof v.createdAt !== 'number') return false;
  if (v.responseCode !== null && typeof v.responseCode !== 'number') return false;
  if (v.error !== null && typeof v.error !== 'string') return false;
  if (v.completedAt !== null && typeof v.completedAt !== 'number') return false;
  if (v.nextAttemptAt !== null && typeof v.nextAttemptAt !== 'number') return false;
  if (typeof v.canRedeliver !== 'boolean') return false;
  if (v.redeliveryOf !== null && typeof v.redeliveryOf !== 'string') return false;
  return true;
}

export function eventLabel(id: string): string {
  if (id === 'webhook.test') return 'Test ping';
  return WEBHOOK_EVENTS.find((event) => event.id === id)?.label ?? id;
}

export function deliveryLabel(delivery: Pick<Delivery, 'status' | 'attempts'>): string {
  if (delivery.status === 'success') return 'Delivered';
  if (delivery.status === 'pending') return delivery.attempts > 0 ? 'Will retry' : 'Pending';
  return 'Failed';
}

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) {
    return Object.assign(new Error(body.message), { field: body.field });
  }
  if (res.status === 401) return new Error('Sign in again to continue.');
  if (res.status === 403) return new Error('Only owners can manage webhooks.');
  return new Error('Couldn’t complete that request. Try again.');
}

function headers(cookie: string): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

async function send(path: string, init?: RequestInit, cookie = document.cookie, post: typeof fetch = fetch): Promise<unknown> {
  const res = await post('/api/editor/webhooks' + path, {
    ...init,
    headers: { ...headers(cookie), ...init?.headers },
  });
  if (res.status === 204) return null;
  if (!res.ok) throw await failure(res);
  return res.json();
}

export async function listWebhooks(cookie = document.cookie, get: typeof fetch = fetch): Promise<Webhook[]> {
  const data: unknown = await send('', { method: 'GET' }, cookie, get);
  if (!isRecord(data) || !Array.isArray(data.webhooks) || !data.webhooks.every(isWebhook)) {
    throw new Error('Unexpected response from the server.');
  }
  return data.webhooks;
}

export async function createWebhook(
  body: { url: string; events: string[]; format?: Format; enabled?: boolean },
  cookie = document.cookie,
  post: typeof fetch = fetch,
): Promise<Webhook> {
  const data: unknown = await send('', { method: 'POST', body: JSON.stringify(body) }, cookie, post);
  if (!isWebhook(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function patchWebhook(
  id: string,
  body: { url?: string; events?: string[]; format?: Format; enabled?: boolean; rotateSecret?: boolean },
  cookie = document.cookie,
  post: typeof fetch = fetch,
): Promise<Webhook> {
  const data: unknown = await send('/' + encodeURIComponent(id), { method: 'PATCH', body: JSON.stringify(body) }, cookie, post);
  if (!isWebhook(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function deleteWebhook(id: string, cookie = document.cookie, post: typeof fetch = fetch): Promise<void> {
  await send('/' + encodeURIComponent(id), { method: 'DELETE' }, cookie, post);
}

export async function listDeliveries(
  id: string,
  cookie = document.cookie,
  get: typeof fetch = fetch,
): Promise<Delivery[]> {
  const data: unknown = await send('/' + encodeURIComponent(id) + '/deliveries', { method: 'GET' }, cookie, get);
  if (!isRecord(data) || !Array.isArray(data.deliveries) || !data.deliveries.every(isDelivery)) {
    throw new Error('Unexpected response from the server.');
  }
  return data.deliveries;
}

export async function testWebhook(id: string, cookie = document.cookie, post: typeof fetch = fetch): Promise<Delivery> {
  const data: unknown = await send('/' + encodeURIComponent(id) + '/test', { method: 'POST', body: '{}' }, cookie, post);
  if (!isDelivery(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function getDelivery(id: string, delivery: string): Promise<DeliveryDetail> {
  const data: unknown = await send('/' + encodeURIComponent(id) + '/deliveries/' + encodeURIComponent(delivery));
  if (!isDelivery(data) || !('payload' in data)) throw new Error('Unexpected response from the server.');
  return data as DeliveryDetail;
}

/** Queue the same body again. It gets an id of its own. */
export async function redeliver(id: string, delivery: string): Promise<Delivery> {
  const path = '/' + encodeURIComponent(id) + '/deliveries/' + encodeURIComponent(delivery) + '/redeliver';
  const data: unknown = await send(path, { method: 'POST', body: '{}' });
  if (!isDelivery(data)) throw new Error('Unexpected response from the server.');
  return data;
}
