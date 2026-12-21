import { describe, expect, it, vi } from 'vitest';
import {
  createWebhook,
  deliveryLabel,
  eventLabel,
  isDelivery,
  isWebhook,
  listDeliveries,
  listWebhooks,
  patchWebhook,
  testWebhook,
  WEBHOOK_EVENTS,
} from './webhooksApi';

const hook = {
  id: 'w1',
  url: 'https://hooks.example/gesso',
  events: ['page.published'],
  enabled: true,
  createdAt: 1,
  updatedAt: 2,
};

const delivery = {
  id: 'd1',
  event: 'webhook.test',
  status: 'success',
  responseCode: 200,
  error: null,
  attempts: 1,
  createdAt: 3,
  completedAt: 4,
};

describe('webhook shapes', () => {
  it('accepts what the server sends', () => {
    expect(isWebhook(hook)).toBe(true);
    expect(isWebhook({ ...hook, secret: 's' })).toBe(true);
    expect(isDelivery(delivery)).toBe(true);
  });

  it('rejects bad payloads', () => {
    expect(isWebhook({ ...hook, events: 'page.published' })).toBe(false);
    expect(isWebhook({ ...hook, enabled: 'yes' })).toBe(false);
    expect(isDelivery({ ...delivery, responseCode: '200' })).toBe(false);
  });

  it('labels known events and statuses', () => {
    expect(WEBHOOK_EVENTS.map((e) => e.id)).toContain('form.submitted');
    expect(eventLabel('page.published')).toBe('Page published');
    expect(eventLabel('webhook.test')).toBe('Test ping');
    expect(eventLabel('mystery')).toBe('mystery');
    expect(deliveryLabel('success')).toBe('Delivered');
    expect(deliveryLabel('failed')).toBe('Failed');
  });
});

describe('webhook client', () => {
  it('lists and creates with CSRF', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: RequestInfo | URL, init?: RequestInit) => {
        if (!init?.method || init.method === 'GET') {
          return new Response(JSON.stringify({ webhooks: [hook] }));
        }
        expect(init.method).toBe('POST');
        expect((init.headers as Record<string, string>)['x-csrf-token']).toBe('tok');
        return new Response(JSON.stringify({ ...hook, secret: 'shown-once' }), { status: 201 });
      }),
    );
    expect(await listWebhooks('gesso_csrf=tok')).toEqual([hook]);
    const created = await createWebhook({ url: hook.url, events: ['page.published', 'nope'] }, 'gesso_csrf=tok');
    expect(created.secret).toBe('shown-once');
    vi.unstubAllGlobals();
  });

  it('patches enabled, lists deliveries, and sends a test ping', async () => {
    const calls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        calls.push((init?.method ?? 'GET') + ' ' + url);
        if (url.endsWith('/test')) return new Response(JSON.stringify(delivery));
        if (url.endsWith('/deliveries')) return new Response(JSON.stringify({ deliveries: [delivery] }));
        return new Response(JSON.stringify({ ...hook, enabled: false }));
      }),
    );
    vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' });
    expect((await patchWebhook('w1', { enabled: false })).enabled).toBe(false);
    expect(await listDeliveries('w1')).toEqual([delivery]);
    expect((await testWebhook('w1')).event).toBe('webhook.test');
    expect(calls.some((c) => c.startsWith('POST ') && c.endsWith('/test'))).toBe(true);
    vi.unstubAllGlobals();
  });
});
