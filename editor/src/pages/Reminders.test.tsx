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
  menu: [{ page: { id: 'c', title: 'Courses', slug: 'courses' }, prices: false }],
  ours: [{ page: home, facts: [], texts: 12, pictures: 4 }],
  around: [{ text: 'Thank you.', what: 'text', pageId: null, nodeId: null, holds: false }],
  lists: [{ id: 'b', title: 'Posts', slug: 'blog' }],
};
let sent: unknown;

beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish', 'manageAppearance'];
  document.body.append(host);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'PUT') sent = JSON.parse(init.body as string);
    return Response.json(url.endsWith('/appearance') ? { revision: 3, links: [{ label: 'Contact', href: '/contact/' }] } : open);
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
    '“Courses” is not online yet. Your menu leads there, and visitors do not see that entry until then.',
    '“Posts” is not in the menu, so visitors do not find it.',
    'Visitors still read our words: 12 texts and 4 pictures on “Casa Lume”.',
    'On every page it says: “Thank you.”',
  ]);
  const first = host.querySelector('.home-ask')!;
  expect(first.querySelector('a')!.textContent).toBe('Put in your prices');
  expect(first.querySelector('button'), 'visitors press it until it is solved').toBeNull();
});

/** Words can be right as they are. A number that nobody answers cannot. */
it('names made-up details by themselves, and leaves no way to hide them', async () => {
  const fact = (what: 'phone' | 'hours' | 'price' | 'mail', text: string, pageId: string | null = 'h') => ({ what, text, pageId, nodeId: pageId && 'n', holds: true });
  const { links, ours, around, lists } = open;
  Object.assign(open, {
    links: [], menu: [], lists: [],
    ours: [
      { page: home, facts: [fact('phone', '0555 0100'), fact('hours', 'Every day')], texts: 2, pictures: 0 },
      { page: { id: 'p', title: 'Prices', slug: 'prices' }, facts: [fact('price', '$8'), fact('price', '$9')], texts: 0, pictures: 0 },
    ],
    around: [fact('mail', 'hello@example.com', null)],
  });
  await show();
  Object.assign(open, { links, ours, around, lists });
  expect(lines()).toEqual([
    'Visitors read details that we made up: the phone number on “Casa Lume”.',
    'Visitors still read what our example says: the opening hours on “Casa Lume” and 2 prices on “Prices”. Is that right for you?',
    'Visitors still read our words: 2 texts on “Casa Lume”.',
    'On every page it says: “hello@example.com”',
  ]);
  const hides = [...host.querySelectorAll('.home-ask')].map((line) => !!line.querySelector('button'));
  expect(hides).toEqual([false, true, true, false]);
  const own = host.querySelector('.home-ask a')!;
  expect([own.textContent, own.getAttribute('href')]).toEqual(['Put in your own', '?page=h&block=n']);
});

/** An owner whose price is the one of the example has nothing to put in. */
it('believes that a price is right, and asks again when another one of ours turns up', async () => {
  const { links, ours, around, lists } = open;
  const price = (text: string) => ({ what: 'price' as const, text, pageId: 'p', nodeId: 'n', holds: true });
  const prices = { id: 'p', title: 'Prices', slug: 'prices' };
  const visit = async (facts: Open['ours'][number]['facts']) => {
    render(null, host);
    Object.assign(open, { links: [], lists, around: [], ours: [{ page: prices, facts, texts: 0, pictures: 0 }] });
    await show();
    Object.assign(open, { links, ours, around, lists });
    return lines().join();
  };
  expect(await visit([price('€18')])).toContain('1 price on “Prices”. Is that right for you?');
  await click('That is right');
  expect(lines().join()).not.toContain('price');
  expect(await visit([price('€18')])).not.toContain('price');
  expect(await visit([price('€18'), price('€34')])).toContain('1 price on “Prices”');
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

it('names a list that visitors find empty although something is written', async () => {
  Object.assign(open, { empty: [{ id: 'shops', name: 'Shops', count: 3 }] });
  await show();
  expect(lines()).toContain('Visitors find nothing under “Shops”. 3 entries are not online yet.');
  expect([...host.querySelectorAll('a')].map((one) => one.getAttribute('href'))).toContain('?collection=shops');
  Object.assign(open, { empty: undefined });
});
