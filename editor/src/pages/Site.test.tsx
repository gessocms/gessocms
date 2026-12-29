// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { PageList } from './PageList';
import * as screen from './Site';

const host = document.createElement('div');
let sent: unknown[] = [];
beforeEach(() => {
  sent = [];
  globalThis.__gesso!.permissions = ['edit', 'publish', 'manageSettings'];
  document.body.append(host);
});
afterEach(() => {
  render(null, host);
  delete globalThis.__gesso!.places;
  vi.unstubAllGlobals();
});
const button = (name: string) => [...host.querySelectorAll('button')].find((one) => one.textContent === name)!;

it('asks before pages of the site become pages of a new language', async () => {
  const site = { id: 's', name: 'Studio', publicUrl: null, effectiveUrl: null, lang: 'en', search: false, timeZone: 'UTC', languages: [{ lang: 'en', name: 'English', folder: '' }] };
  vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
    if (init?.method !== 'PATCH') return Response.json(path.endsWith('/sites') ? { sites: [site] } : {});
    const body = JSON.parse(init.body as string);
    sent.push(body);
    return body.pagesChangeLanguage
      ? Response.json({ ...site, languages: [...site.languages, { lang: 'it', name: 'Italiano', folder: 'it' }] })
      : Response.json({ error: 'pages_change_language', language: 'Italiano', count: 1, pages: [{ title: 'IT services', path: '/it/' }], message: '' }, { status: 409 });
  });
  await act(() => render(<screen.OtherLanguages site={site as never} saved={() => {}} />, host));
  const select = host.querySelector('select')!;
  await act(() => { select.value = 'it'; select.dispatchEvent(new Event('change', { bubbles: true })); });
  await act(async () => button('Add').click());
  await vi.waitFor(() => expect(host.textContent).toContain('One page is there already: “IT services” at /it/. It will count as a page in Italiano.'));
  await act(async () => button('Leave the languages as they are').click());
  expect(host.textContent).not.toContain('IT services');
  expect(sent).toEqual([{ languages: ['it'] }]);
  await act(async () => button('Add').click());
  await vi.waitFor(() => expect(button('Yes, that is right')).toBeTruthy());
  await act(async () => button('Yes, that is right').click());
  await vi.waitFor(() => expect(sent.at(-1)).toEqual({ languages: ['it'], pagesChangeLanguage: true }));
});

it('begins with the other languages for whoever came to add one', async () => {
  const site = { id: 's', name: 'Studio', lang: 'en', search: false, timeZone: 'UTC', languages: [{ lang: 'en', name: 'English', folder: '' }] };
  history.replaceState(null, '', '?tab=Site%20settings');
  await act(() => render(<screen.OtherLanguages site={site as never} saved={() => {}} />, host));
  expect(document.activeElement).toBe(document.body);
  render(null, host);
  history.replaceState(null, '', '?tab=Site%20settings&part=languages');
  await act(() => render(<screen.OtherLanguages site={site as never} saved={() => {}} />, host));
  expect(document.activeElement).toBe(host.querySelector('select'));
  // A page that is loaded again starts at its top.
  expect(location.search).toBe('?tab=Site%20settings');
});

it('does not tell somebody with a part of the site that there are no pages', async () => {
  vi.stubGlobal('fetch', async () => Response.json({ pages: [], more: false }));
  globalThis.__gesso!.places = [{ kind: 'collection' }];
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(host.textContent).toContain('No page is in your part of the site.'));
  expect(host.textContent).not.toContain('No pages yet.');
  render(null, host);
  delete globalThis.__gesso!.places;
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(host.textContent).toContain('No pages yet.'));
});
