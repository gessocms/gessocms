// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Draft, Links, PreviewLink } from './api';
import { ShareDialog } from './ShareDialog';
import { WORDS } from './words';

const link: PreviewLink = {
  id: 'l1', whole: false, password: true, comments: true, by: 'Ann', createdAt: Date.now(), expiresAt: Date.now() + 86_400_000,
  works: true, mayWithdraw: true,
};
const draft: Draft = { kind: 'item', id: 'i1', siteId: 's1', noun: 'post', save: async () => {} };
const URL_ONCE = 'https://studio.test/_preview/secret/';

let box: HTMLElement;
let sent: { path: string; method: string; body: unknown }[];
let given: Links;
let refuse: { message: string; field: string } | undefined;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  sent = [];
  refuse = undefined;
  given = { links: [link], hasPage: true, maySite: false };
  vi.stubGlobal('fetch', async (path: string, { method = 'GET', body }: RequestInit) => {
    sent.push({ path, method, body: body && JSON.parse(String(body)) });
    if (method === 'DELETE') return new Response(null, { status: 204 });
    if (method === 'GET') return Response.json(given);
    if (refuse) return Response.json({ error: 'validation', ...refuse }, { status: 422 });
    return Response.json({ ...link, id: 'l2', url: URL_ONCE }, { status: 201 });
  });
  box = document.body.appendChild(document.createElement('div'));
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

const settle = () => act(() => new Promise<void>((done) => setTimeout(done)));
const open = async (props: Partial<Draft> = {}, close = () => {}) => {
  await act(() => render(<ShareDialog draft={{ ...draft, ...props }} close={close} />, box));
  await settle();
};
const button = (text: string) => [...box.querySelectorAll('button')].find((b) => b.textContent === text)!;
const press = async (target: HTMLElement) => {
  await act(() => target.click());
  await settle();
};
const submit = async () => {
  await act(() => { box.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  await settle();
};
const made = () => sent.filter(({ method }) => method === 'POST');

it('saves first, then makes the link that was asked for and shows it once', async () => {
  const save = vi.fn(async () => expect(made()).toEqual([]));
  await open({ save });
  const password = box.querySelector<HTMLInputElement>('input[type=text]')!;
  await act(() => { password.value = 'long enough'; password.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(() => box.querySelector<HTMLInputElement>('input[type=checkbox]')!.click());
  await submit();
  expect(save).toHaveBeenCalledOnce();
  expect(made()).toEqual([
    { path: '/api/editor/items/i1/preview-links', method: 'POST', body: { days: 7, comments: true, password: 'long enough' } },
  ]);
  expect(box.querySelector<HTMLInputElement>('input[readonly]')!.value).toBe(URL_ONCE);
  expect(box.querySelectorAll('li')).toHaveLength(2);
});

it('asks before it closes over a link that nobody copied', async () => {
  const close = vi.fn();
  const ask = vi.fn(() => false);
  vi.stubGlobal('confirm', ask);
  await open({}, close);
  await submit();
  await press(box.querySelector<HTMLElement>('[aria-label="Close dialog"]')!);
  expect(ask).toHaveBeenCalledOnce();
  expect(close).not.toHaveBeenCalled();
  vi.stubGlobal('navigator', { clipboard: { writeText: async () => {} } });
  await press(button(WORDS.copy));
  await press(box.querySelector<HTMLElement>('[aria-label="Close dialog"]')!);
  expect(ask).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledOnce();
});

it('makes no link while the last edits are not saved', async () => {
  await open({ save: () => Promise.reject(new Error('offline')) });
  await submit();
  expect(made()).toEqual([]);
  expect(box.querySelector('[role=alert]')?.textContent).toBe(WORDS.notSaved);
});

it('shows a refusal at its field', async () => {
  refuse = { message: 'Use a password of 8 to 200 characters.', field: 'password' };
  await open();
  await submit();
  const password = box.querySelector('input[type=text]')!;
  expect(password.getAttribute('aria-invalid')).toBe('true');
  expect(box.textContent).toContain(refuse.message);
});

it('offers the whole site only to those who may share it', async () => {
  await open();
  expect(box.querySelector('input[type=radio]')).toBeNull();
  render(null, box);
  given = { ...given, maySite: true };
  await open();
  await act(() => box.querySelectorAll<HTMLInputElement>('input[type=radio]')[1].click());
  await submit();
  expect(made()[0].path).toBe('/api/editor/sites/s1/preview-links');
});

it('says when there is nothing to show', async () => {
  given = { links: [], hasPage: false, maySite: false };
  await open();
  expect(box.querySelector('form')).toBeNull();
  expect(box.textContent).toContain('This post has no page of its own');
});

it('withdraws a link after asking', async () => {
  given.links = [link, { ...link, id: 'l3', works: false, expiresAt: 1, mayWithdraw: false }];
  await open();
  expect(box.textContent).toContain('Ran out on');
  const withdraw = [...box.querySelectorAll('button')].filter((b) => b.textContent === WORDS.withdraw);
  expect(withdraw).toHaveLength(1);
  await press(withdraw[0]);
  expect(sent.some(({ method }) => method === 'DELETE')).toBe(false);
  await press(button(WORDS.withdraw));
  expect(sent.at(-1)).toMatchObject({ method: 'DELETE', path: '/api/editor/preview-links/l1' });
  expect(box.querySelectorAll('li')).toHaveLength(1);
  expect(box.textContent).toContain(WORDS.withdrawn);
});
