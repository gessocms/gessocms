// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { Findings } from './ItemPanels';

const show = async (status: number, body: unknown) => {
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } }));
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Findings id="i" revision={3} />, host));
  await vi.waitFor(() => expect(host.textContent).not.toContain('Checking'));
  return host;
};

it('says what a visitor would notice, and leaves what stops it to the fields', async () => {
  const host = await show(200, {
    path: '/blog/soup/',
    findings: [
      { code: 'required', level: 'stop', title: 'Title', message: 'This is needed.' },
      { code: 'link_missing', level: 'warn', title: 'Links', message: '/gone/ leads nowhere.' },
    ],
  });
  expect([...host.querySelectorAll('li')].map((li) => li.textContent)).toEqual(['Links /gone/ leads nowhere.']);
  expect(host.querySelector('a')!.getAttribute('href')).toBe('/api/editor/items/i/preview');
});

it('leads to the menu for a link that is not in the item', async () => {
  const message = 'The menu, header or footer of the site links to missing pages (/x/).';
  const host = await show(200, { path: null, findings: [{ code: 'site_links', level: 'note', title: 'Site menu', message }] });
  expect(host.querySelector('li a')!.getAttribute('href')).toBe('?tab=Navigation');
});

it('says so when the page could not be checked', async () => {
  expect((await show(500, { error: 'internal', message: 'no' })).textContent).toBe('Couldn’t check the finished page.');
});
