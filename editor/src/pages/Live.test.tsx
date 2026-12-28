// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import type { Done, Subject } from '../publish/subject';
import { tell } from '../publish/went';
import { Live } from './Live';

const done: Done = { staticExport: 'ok', error: null, path: '/prices', url: null, version: 'v2', canPutBack: true };
const subject = (more: Partial<Subject> = {}): Subject => ({
  kind: 'page', id: 'p', one: 'page', name: 'Prices', flush: async () => {}, refresh: async () => {}, publish: async () => done, ...more,
});
let host: HTMLElement;
let phone = false;
const button = (name: string) => [...host.querySelectorAll<HTMLElement>('button, a')].find((each) => each.textContent === name);

beforeEach(async () => {
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/put-back') ? { ...done, canPutBack: false } : { state: 'ok', deploy: null }));
  vi.stubGlobal('matchMedia', () => ({ matches: phone }));
  host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Live />, host));
});
afterEach(async () => {
  await act(() => { tell(undefined); render(null, host); });
  host.remove();
  phone = false;
  vi.unstubAllGlobals();
});

it('offers what is live for the draft once an old version is online again', async () => {
  const backToLive = vi.fn(async () => {});
  await act(() => tell({ what: 'online', subject: subject({ backToLive }), done }));
  expect(button('Back to what is live')).toBeUndefined();
  await act(async () => button('Put the old version back online')!.click());
  await vi.waitFor(() => expect(host.textContent).toContain('The old version is online again.'));
  await act(async () => button('Back to what is live')!.click());
  expect(backToLive).toHaveBeenCalledOnce();
});

it('names our words that are left, and no address of the editor', async () => {
  const look = vi.fn();
  await act(() => tell({ what: 'online', subject: subject(), done: { ...done, canPutBack: false }, older: 'Still our suggestions: 2 texts', look }));
  expect(host.textContent).not.toContain('/editor/');
  await act(async () => button('Still our suggestions: 2 texts')!.click());
  expect(look).toHaveBeenCalledOnce();
});

it('says that the list of a first post is in the menu', async () => {
  const item = subject({ kind: 'item', one: 'post' });
  await act(() => tell({ what: 'online', subject: item, done, menu: true, list: 'Posts' }));
  expect(host.textContent).toContain('Published, and “Posts” is in the menu.');
  await act(() => tell({ what: 'online', subject: item, done, list: 'Posts' }));
  expect(button('Put “Posts” in the menu')).toBeDefined();
});

it('leaves when a menu opens on a phone, and stays beside it on a desk', async () => {
  const menu = document.body.appendChild(document.createElement('button'));
  menu.setAttribute('aria-expanded', 'false');
  for (const small of [false, true]) {
    phone = small;
    await act(() => tell({ what: 'online', subject: subject(), done }));
    await act(async () => menu.click());
    expect(!!host.querySelector('.live-card')).toBe(!small);
  }
  menu.remove();
});

it('says that a page opens only on this computer, and how others get to see it', async () => {
  await act(() => tell({ what: 'online', subject: subject(), done: { ...done, onlyHere: true } }));
  expect(host.textContent).toContain('So far it opens only on this computer.');
  expect(host.textContent).not.toContain('Search engines and feeds need');
  expect((button('Put your site on the internet') as HTMLAnchorElement).href).toBe('https://docs.gessocms.com/run/internet/');
});

it('says once what visitors see while a publish that failed is tried again and again', async () => {
  const hint = 'Your changes are saved. Some pages are new already, the others still show the previous version. Gesso tries again by itself.';
  let finishedAt = 2;
  vi.stubGlobal('fetch', async () => Response.json({ state: 'failed', error: 'The disk of the server is full.', failedSince: 1, finishedAt, hint, deploy: null }));
  const again = async () => act(() => { render(null, host); render(<Live />, host); });
  await again();
  await vi.waitFor(() => expect(host.querySelector('[role=alert] p')?.textContent).toBe('The disk of the server is full. ' + hint));
  await act(async () => host.querySelector<HTMLElement>('[aria-label]')!.click());
  expect(host.querySelector('[role=alert]')).toBeNull();
  // Another try failed. It is still the same trouble.
  finishedAt = 3;
  await again();
  await act(async () => { await new Promise((next) => setTimeout(next, 20)); });
  expect(host.querySelector('[role=alert]')).toBeNull();
  sessionStorage.clear();
});

it('opens the page where it is, and copies the address that visitors will use', async () => {
  const writeText = vi.fn(async (_text: string) => {});
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
  const url = 'https://www.oak.example/prices';
  await act(() => tell({ what: 'online', subject: subject(), done: { ...done, url, open: '/prices' } } as never));
  await vi.waitFor(() => expect(button('View')).toBeTruthy());
  expect(button('View')!.getAttribute('href')).toBe(location.origin + '/prices');
  await act(async () => host.querySelector<HTMLElement>('.live-copy')!.click());
  expect(writeText).toHaveBeenCalledWith(url);
  await act(() => tell({ what: 'online', subject: subject(), done: { ...done, url, open: url } } as never));
  await vi.waitFor(() => expect(button('View')!.getAttribute('href')).toBe(url));
});
