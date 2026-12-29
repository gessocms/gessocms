// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { Extensions } from './Extensions';
import type { ExtensionsApi } from './extensionsApi';
import type { ExtensionItem } from './marketplace';

const item = (id: string, name: string, properties = {}): ExtensionItem => ({
  id, name, version: '1.0.0', category: 'content', summary: name, author: 'Gesso', verified: true, permissions: ['render:html'],
  configSchema: { type: 'object', properties }, defaultConfig: {}, installed: false, enabled: false, config: {},
});

it('leads from installing an add-on to its screen, without settings that it does not have', async () => {
  globalThis.__gesso!.permissions = ['manageSettings'];
  const all = [item('locations', 'Locations'), item('reading-time', 'Reading time', { wordsPerMinute: { type: 'integer', title: 'WPM' } })];
  const api = {
    listSites: async () => [{ id: 's' }],
    list: async () => ({ canConfigure: true, integrations: [], extensions: all }),
    install: async (_site: string, id: string) => ({ ...all.find((one) => one.id === id)!, installed: true, enabled: true }),
  } as unknown as ExtensionsApi;
  const host = document.body.appendChild(document.createElement('div'));
  const menu = vi.fn();
  addEventListener('gesso:desk', menu);
  await act(() => render(<Extensions tab="discover" siteId="s" writer api={api} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('article')).toHaveLength(2));
  const card = (name: string) => [...host.querySelectorAll('article')].find((one) => one.textContent!.includes(name))!;
  expect(host.textContent).not.toContain('render:html');
  // What it is for stands there in words, and not as the server writes it.
  expect(card('Reading time').querySelector('.ext-meta')!.textContent).toContain('Content');
  for (const name of ['Locations', 'Reading time']) {
    await act(async () => [...card(name).querySelectorAll('button')].find((one) => one.textContent === 'Install')!.click());
    await vi.waitFor(() => expect(card(name).textContent).not.toContain('Install'));
  }
  expect(menu).toHaveBeenCalledTimes(2);
  expect(card('Locations').querySelector('a')!.getAttribute('href')).toBe('?tab=Locations');
  expect(card('Locations').textContent).not.toContain('Configure');
  expect(card('Reading time').textContent).toContain('Configure');
  removeEventListener('gesso:desk', menu);
  render(null, host);
});

it('says of each address of the content API what it belongs to, and shows an answer beside it', async () => {
  const api = {
    list: async () => ({
      canConfigure: true, extensions: [], integrations: [
        { id: 'rest', name: 'REST API', summary: 'Read-only', path: '/api/v1' }, { id: 'graphql', name: 'GraphQL', summary: 'Query', path: '/graphql' },
      ],
    }),
  } as unknown as ExtensionsApi;
  const asked: string[] = [];
  vi.stubGlobal('fetch', async (path: string) => {
    if (path.endsWith('/sites')) return Response.json({ sites: [{ id: 's', name: 'Studio', search: false }] });
    asked.push(path);
    return Response.json({ pages: ['one'] });
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Extensions tab="Integrations" siteId="s" writer api={api} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('article')).toHaveLength(3));
  for (const card of host.querySelectorAll('article')) expect(card.querySelector('h2')).not.toBeNull();
  expect(host.textContent).not.toContain('seo:meta');
  const names = [...host.querySelectorAll('button')].map((one) => one.getAttribute('aria-label'));
  expect(names).toEqual(['Test endpoint /api/v1/pages', 'Test endpoint /api/v1/collections', 'Test endpoint /graphql']);
  await act(async () => host.querySelectorAll('button')[1]!.click());
  await vi.waitFor(() => expect(host.querySelector('pre')?.parentElement!.querySelector('code')!.textContent).toContain('/api/v1/collections'));
  expect(asked).toEqual(['/api/v1/collections']);
  render(null, host);
  vi.unstubAllGlobals();
});

it('offers the search file beside the other ways for programs, and says when it is online', async () => {
  globalThis.__gesso!.permissions = ['manageSettings'];
  const site = { id: 's', name: 'Studio', search: false };
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (_path: string, init?: RequestInit) => {
    if (init?.method !== 'PATCH') return Response.json({ sites: [site] });
    const change = JSON.parse(init.body as string);
    sent.push(change);
    return Response.json({ ...site, ...change });
  });
  const api = { list: async () => ({ canConfigure: true, extensions: [], integrations: [] }) } as unknown as ExtensionsApi;
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Extensions tab="Integrations" siteId="s" writer api={api} />, host));
  await vi.waitFor(() => expect(host.querySelector('input[type=checkbox]')).not.toBeNull());
  const box = host.querySelector<HTMLInputElement>('input[type=checkbox]')!;
  expect(box.closest('label')!.textContent).toContain('Publish a search file');
  await act(async () => box.click());
  await vi.waitFor(() => expect(host.textContent).toContain('The search file is online.'));
  expect([sent, box.checked]).toEqual([[{ search: true }], true]);
  render(null, host);
  vi.unstubAllGlobals();
});
