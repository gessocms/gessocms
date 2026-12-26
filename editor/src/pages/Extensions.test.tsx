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
