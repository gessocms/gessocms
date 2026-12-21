import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';

export const WEBHOOK_EVENTS = [
  { id: 'page.published', label: 'Page published' },
  { id: 'page.unpublished', label: 'Page unpublished' },
  { id: 'form.submitted', label: 'Form submitted' },
  { id: 'content.updated', label: 'Content updated' },
] as const;

export type WebhookEvent = (typeof WEBHOOK_EVENTS)[number]['id'];

export interface Webhook {
  id: string;
  url: string;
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
}

function isEvent(v: unknown): v is string {
  return typeof v === 'string' && WEBHOOK_EVENTS.some((event) => event.id === v);
}

export function isWebhook(v: unknown): v is Webhook {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.url !== 'string') return false;
  if (!Array.isArray(v.events) || !v.events.every((e) => typeof e === 'string')) return false;
  if (typeof v.enabled !== 'boolean') return false;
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
  return true;
}

export function eventLabel(id: string): string {
  if (id === 'webhook.test') return 'Test ping';
  return WEBHOOK_EVENTS.find((event) => event.id === id)?.label ?? id;
}

export function deliveryLabel(status: string): string {
  if (status === 'success') return 'Delivered';
  if (status === 'pending') return 'Pending';
  return 'Failed';
}

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) return new Error(body.message);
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
  body: { url: string; events: string[]; enabled?: boolean },
  cookie = document.cookie,
  post: typeof fetch = fetch,
): Promise<Webhook> {
  const events = body.events.filter(isEvent);
  const data: unknown = await send('', { method: 'POST', body: JSON.stringify({ ...body, events }) }, cookie, post);
  if (!isWebhook(data)) throw new Error('Unexpected response from the server.');
  return data;
}

export async function patchWebhook(
  id: string,
  body: { url?: string; events?: string[]; enabled?: boolean; rotateSecret?: boolean },
  cookie = document.cookie,
  post: typeof fetch = fetch,
): Promise<Webhook> {
  const payload: Record<string, unknown> = {};
  if (body.url !== undefined) payload.url = body.url;
  if (body.events) payload.events = body.events.filter(isEvent);
  if (body.enabled !== undefined) payload.enabled = body.enabled;
  if (body.rotateSecret) payload.rotateSecret = true;
  const data: unknown = await send('/' + encodeURIComponent(id), { method: 'PATCH', body: JSON.stringify(payload) }, cookie, post);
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
