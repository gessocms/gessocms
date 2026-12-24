// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Start } from './Start';
import { leftName, placeUrl, stillMadeUp, type Left, type StartState } from './startLogic';

Element.prototype.scrollIntoView ??= () => {};
vi.mock('./Thumbnail', () => ({ Thumbnail: () => null }));

const left = (what: Left['what'], text: string): Left => ({ what, text, pageId: 'c', nodeId: 'n' });
const PHONE = left('phone', '0555 0100');
const page = (id: string, title: string, slug: string, ...rest: Left[]) => ({ id, title, slug, left: rest, leads: [] as string[] });
const START: StartState = {
  online: false,
  facts: [{ what: 'phone', text: PHONE.text }],
  pages: [page('h', 'Home', '', PHONE), page('p', 'Prices', 'prices', left('price', '$8'), left('price', '$9')), page('a', 'About', 'about')],
  map: true,
  more: false,
  exampleItems: 0,
  filled: null,
};
const FILLED: StartState = { ...START, facts: [], filled: { id: 'f', places: 2 }, pages: [page('h', 'Home', ''), START.pages[1], START.pages[2]] };

let asked: [string, unknown][] = [];
let refuse: Record<string, unknown> | undefined;
const host = document.createElement('div');
const changed = vi.fn();

beforeEach(async () => {
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  asked = [];
  refuse = undefined;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url.replace('/api/editor', '')}`, init?.body ? JSON.parse(init.body as string) : undefined]);
    if (refuse && init?.method === 'POST') return Response.json(refuse, { status: 422 });
    return Response.json(url.endsWith('/undo') ? { ...START, kept: 0 } : init?.method === 'POST' ? FILLED : START);
  });
  document.body.append(host);
  await act(() => render(<Start siteId="s" url={null} changed={changed} />, host));
  await vi.waitFor(() => expect(host.querySelector('ul')).not.toBeNull());
  asked = [];
});
afterEach(() => {
  render(null, host);
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent!.trim() === text)!;
const click = (el: HTMLElement) => act(async () => el.click());
const type = (text: string) => act(() => {
  const input = host.querySelector<HTMLInputElement>('form input')!;
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
const ticked = () => [...host.querySelectorAll<HTMLInputElement>('[type=checkbox]')].map((box) => box.checked);

it('ticks no page with something made up, and says what it is', async () => {
  expect(ticked()).toEqual([false, false, true]);
  expect(host.textContent).toContain('Still from the example: 2 prices');
  expect(host.textContent).toContain('Visitors find nothing at the web address');
  // The fact that is typed will not be made up any more.
  await type('0912 345');
  expect(ticked()).toEqual([true, false, true]);
  expect(button('Put 2 pages online')).toBeTruthy();
  expect(host.textContent).toContain('You can add Prices later.');
});

it('names the pages that a button leads to and nobody can open yet', async () => {
  render(null, host);
  const [first, ...others] = START.pages;
  vi.stubGlobal('fetch', async () => Response.json({ ...START, facts: [], pages: [{ ...first, left: [], leads: ['p', 'a'] }, ...others] }));
  await act(() => render(<Start siteId="s" url={null} changed={changed} />, host));
  await vi.waitFor(() => expect(host.querySelector('ul')).not.toBeNull());
  expect(host.querySelector('.start-go')!.textContent).toContain('lead to Prices, which visitors cannot open yet.');
  await click(host.querySelectorAll<HTMLInputElement>('[type=checkbox]')[1]);
  expect(host.querySelector('.start-go')!.textContent).not.toContain('Prices');
});

it('puts the facts in, and takes them back in one step', async () => {
  await type(' 0912 345 ');
  await click(button('Put them in'));
  await vi.waitFor(() => expect(host.textContent).toContain('stand in 2 places now'));
  expect(asked[0]).toEqual(['POST /sites/s/start/facts', { facts: [{ what: 'phone', was: '0555 0100', now: '0912 345' }], map: false }]);
  await click(button('Undo'));
  await vi.waitFor(() => expect(host.querySelector('form input')).not.toBeNull());
  expect(asked[1]).toEqual(['POST /sites/s/start/undo', { id: 'f' }]);
});

it('publishes the ticked pages together, with a page that somebody ticked anyway', async () => {
  await type('0912 345');
  await click(host.querySelectorAll<HTMLInputElement>('[type=checkbox]')[1]);
  await click(button('Put 3 pages online'));
  await vi.waitFor(() => expect(changed).toHaveBeenCalled());
  // Whoever goes on without the first button does not lose what they typed.
  expect(asked.map(([what]) => what)).toEqual(['POST /sites/s/start/facts', 'POST /pages/h/publish']);
  expect(asked[1][1]).toEqual({ with: ['p', 'a'] });
});

it('names the page that cannot go online, and the fact that was refused', async () => {
  refuse = { error: 'with', message: '“About” cannot be published yet.', id: 'a' };
  await click(button('Put 1 page online'));
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')).not.toBeNull());
  expect(host.querySelector('[role=alert] a')!.getAttribute('href')).toBe('?page=a');
  expect(changed).not.toHaveBeenCalled();

  refuse = { error: 'validation', message: 'Write a phone number.', field: 'facts.0' };
  await type('nothing');
  await click(button('Put them in'));
  await vi.waitFor(() => expect(host.querySelector('form [role=alert]')).not.toBeNull());
  expect(host.querySelector('form input')!.getAttribute('aria-invalid')).toBe('true');
});

it('leads to every place that is still from the example', async () => {
  const links = [...host.querySelectorAll<HTMLAnchorElement>('.start-pages details')[1].querySelectorAll('a')];
  expect(links.map((a) => [a.textContent, a.getAttribute('href')])).toEqual([['$8', '?page=c&block=n'], ['$9', '?page=c&block=n']]);

  expect(placeUrl(PHONE)).toBe('?page=c&block=n');
  expect(placeUrl({ ...PHONE, nodeId: null })).toBe('?page=c&google=1');
  expect(placeUrl({ ...PHONE, pageId: null })).toBe('?tab=Navigation');
  expect(stillMadeUp([PHONE, left('claim', 'a'), left('price', 'b'), left('text', 'd'), left('price', 'c'), left('picture', 'e')])).toBe('the phone number, 2 prices, 2 texts, 1 picture');
  expect(leftName(left('picture', 'A shop'))).toBe('Picture: A shop');
});

it('asks before visitors get a map from Google', async () => {
  render(null, host);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([url, init?.body ? JSON.parse(init.body as string) : undefined]);
    return Response.json({ ...START, facts: [{ what: 'address', text: '12 Garden Street' }] });
  });
  await act(() => render(<Start siteId="s" url={null} changed={changed} />, host));
  await vi.waitFor(() => expect(host.querySelector('form input')).not.toBeNull());
  expect(host.querySelector('.start-map')).toBeNull();
  await type('3 Mill Lane');
  const box = host.querySelector<HTMLInputElement>('.start-map input')!;
  expect(box.checked).toBe(false);
  await click(box);
  await click(button('Put them in'));
  expect(asked.at(-1)![1]).toMatchObject({ map: true });
});
