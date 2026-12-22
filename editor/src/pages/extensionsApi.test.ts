import { describe, expect, it, vi } from 'vitest';
import { createHttpExtensions, markUninstalled, replaceItem } from './extensionsApi';
import { bypassHeader, needsApproval } from './approvals';
import type { ExtensionItem } from './marketplace';

const sample: ExtensionItem = {
  id: 'home-link',
  name: 'Home link',
  version: '1.0.0',
  category: 'content',
  summary: 'Add a Home link',
  author: 'Gesso',
  verified: true,
  permissions: ['render:html'],
  configSchema: { type: 'object', properties: {} },
  defaultConfig: { label: 'Home', href: '/' },
  installed: true,
  enabled: true,
  config: { label: 'Home', href: '/' },
};

const catalog = {
  extensions: [sample],
  integrations: [{ id: 'rest', name: 'REST API', summary: 'pages', path: '/api/v1' }],
  canConfigure: true,
};

describe('extensions api client', () => {
  it('lists a catalog and installs with CSRF', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.endsWith('/sites')) {
          return new Response(JSON.stringify({ sites: [{ id: 's1' }] }));
        }
        if (url.endsWith('/extensions') && !init?.method) {
          return new Response(JSON.stringify(catalog));
        }
        if (url.endsWith('/install')) {
          expect(init?.method).toBe('POST');
          expect((init?.headers as Record<string, string>)['x-csrf-token']).toBeDefined();
          return new Response(JSON.stringify(sample), { status: 201 });
        }
        return new Response('nope', { status: 404 });
      }),
    );
    vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' });
    const api = createHttpExtensions();
    expect(await api.listSites()).toEqual([{ id: 's1' }]);
    const listed = await api.list('s1');
    expect(listed.extensions[0]?.id).toBe('home-link');
    const installed = await api.install('s1', 'home-link');
    expect(installed.installed).toBe(true);
    vi.unstubAllGlobals();
  });

  it('names a needed approval and sends the reason of an owner', async () => {
    const calls: RequestInit[] = [];
    vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' });
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_: string, init: RequestInit) => {
        calls.push(init);
        return new Response(JSON.stringify({ error: 'approval_required', message: 'Approval is needed.' }), { status: 409 });
      }),
    );
    const refusal = await createHttpExtensions().enable('s1', 'home-link', true, bypassHeader('Typo')).catch((e) => e);
    expect(needsApproval(refusal)).toBe(true);
    expect(calls[0]?.headers).toMatchObject({ 'x-csrf-token': 'tok', 'x-gesso-approval-bypass': 'Typo' });
    vi.unstubAllGlobals();
  });

  it('surfaces field errors from 422', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify({ error: 'validation', message: 'too small', field: 'wordsPerMinute' }), { status: 422 })),
    );
    vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' });
    const api = createHttpExtensions();
    await expect(api.saveConfig('s1', 'reading-time', { wordsPerMinute: 1 })).rejects.toMatchObject({
      status: 422,
      field: 'wordsPerMinute',
      message: 'too small',
    });
    vi.unstubAllGlobals();
  });

  it('patches local catalog rows', () => {
    const off = { ...sample, enabled: false };
    expect(replaceItem([sample], off)[0]?.enabled).toBe(false);
    expect(markUninstalled([sample], 'home-link')[0]?.installed).toBe(false);
  });
});
