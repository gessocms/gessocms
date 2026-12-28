// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Languages } from './Languages';

const host = document.createElement('div');
beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  document.body.append(host);
  const row = (id: string, own: object | null) => ({ kind: 'page', id, title: 'About', path: '/about/', own, texts: 3, missing: 0, outdated: 0, state: own ? 'done' : 'none' });
  vi.stubGlobal('fetch', async (path: string) => Response.json(
    /\/sites$/.test(path) ? { sites: [{ id: 's', lang: 'en', languages: [{ lang: 'en', name: 'English' }, { lang: 'pt', name: 'Português', folder: 'pt' }] }] }
      : path.includes('/collections') ? { collections: [] }
      : path.includes('/menu/') ? { revision: 1, original: { links: [], button: null, footer: 'Hello' }, own: {}, links: [], button: null }
      : path.endsWith('/drafts') ? { pages: [] }
      : path.includes('/languages/') ? { rows: [row('a', { id: 'q', title: 'Sobre', path: '/pt/sobre/', live: true }), row('b', null)], next: null }
      : { forms: [] }));
});
afterEach(() => {
  render(null, host);
  history.replaceState(null, '', '/');
  vi.unstubAllGlobals();
});
const show = async (at: string) => {
  history.replaceState(null, '', at);
  await act(async () => render(<Languages siteId="s" />, host));
};

it('names a button by the word that is on it, and writes addresses as the other lists do', async () => {
  await show('/?tab=Languages');
  await vi.waitFor(() => expect(host.querySelectorAll('.rows li')).toHaveLength(2));
  const buttons = [...host.querySelectorAll('.rows .g-button')];
  for (const button of buttons) expect(button.getAttribute('aria-label')!.startsWith(button.textContent!), button.outerHTML).toBe(true);
  expect(buttons.map((button) => button.textContent)).toEqual(['Open', 'Translate']);
  expect([...host.querySelectorAll('.rows p')].map((line) => line.textContent)).toEqual(['/pt/sobre', '/about']);
  expect(host.textContent).toContain('A translation starts as a draft.');
});

it('does not speak of drafts where the words go online at once', async () => {
  await show('/?tab=Languages&of=menu');
  await vi.waitFor(() => expect(host.textContent).toContain('Footer text'));
  expect(host.textContent).not.toContain('starts as a draft');
  expect(host.textContent).toContain('Visitors see them as soon as you publish them here.');
});

it('leads from a site with one language to where others are added', async () => {
  globalThis.__gesso!.permissions = ['manageSettings'];
  vi.stubGlobal('fetch', async (path: string) => Response.json(/\/sites$/.test(path) ? { sites: [{ id: 's', lang: 'en', languages: [{ lang: 'en', name: 'English' }] }] } : { collections: [] }));
  await show('/?tab=Languages');
  await vi.waitFor(() => expect(host.querySelector('.g-button')).toBeTruthy());
  expect(host.querySelector('.g-button')!.getAttribute('href')).toBe('?tab=Site%20settings&part=languages');
});
