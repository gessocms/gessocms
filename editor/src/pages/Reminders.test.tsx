// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Reminders, type Open } from './Reminders';

const host = document.createElement('div');
const home = { id: 'h', title: 'Casa Lume', slug: '' };
const open: Open = {
  links: [{ page: { id: 'p', title: 'Prices', slug: 'prices' }, on: home, says: 'See the prices', prices: true }],
  ours: [{ page: home, texts: 12, pictures: 4 }],
  around: [{ text: 'Thank you.', what: 'text', pageId: null, nodeId: null, holds: false }],
  lists: [{ id: 'b', title: 'Posts', slug: 'blog' }],
};
let sent: unknown;

beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish', 'manageAppearance'];
  document.body.append(host);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'PUT') sent = JSON.parse(init.body as string);
    return Response.json(url.endsWith('/menu') ? { revision: 3, links: [{ label: 'Contact', href: '/contact/' }] } : open);
  });
});
afterEach(() => {
  render(null, host);
  localStorage.clear();
  vi.unstubAllGlobals();
});

const show = async (list?: string) => {
  await act(() => render(<Reminders siteId="s" list={list} />, host));
  await vi.waitFor(() => expect(host.querySelector('.home-ask')).not.toBeNull());
};
const lines = () => [...host.querySelectorAll('.home-ask p')].map((line) => line.textContent);
const click = (text: string) => act(async () => [...host.querySelectorAll('button')].find((one) => one.textContent === text)!.click());

it('says what is open on a site that visitors see', async () => {
  await show();
  expect(lines()).toEqual([
    '“Prices” is not online yet. “See the prices” on “Casa Lume” leads there.',
    '“Posts” is not in the menu, so visitors do not find it.',
    'Visitors still read our words: 12 texts and 4 pictures on “Casa Lume”.',
    'On every page it says: “Thank you.”',
  ]);
  const first = host.querySelector('.home-ask')!;
  expect(first.querySelector('a')!.textContent).toBe('Put in your prices');
  expect(first.querySelector('button'), 'visitors press it until it is solved').toBeNull();
});

it('puts the list into the menu with one button, and hides what somebody has read', async () => {
  await show('blog');
  expect(lines()).toHaveLength(1);
  await click('Put it in the menu');
  await vi.waitFor(() => expect(host.textContent).toBe(''));
  expect(sent).toEqual({ revision: 3, links: [{ label: 'Contact', href: '/contact/' }, { label: 'Posts', href: '/blog/' }] });

  render(null, host);
  await show();
  await click('Don’t remind me');
  expect(lines()).toHaveLength(3);
  render(null, host);
  await show();
  expect(lines().join()).not.toContain('Posts');
});
