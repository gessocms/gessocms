// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Draft, Links, PreviewLink } from './api';
import { PreviewLinks } from './Links';
import { ShareDialog } from './ShareDialog';
import { WORDS } from './words';

const link: PreviewLink = {
  id: 'l1', whole: false, password: true, comments: true, by: 'Ann', createdAt: Date.now(), expiresAt: Date.now() + 86_400_000,
  works: true, mayWithdraw: true, note: null, talks: 0, mayDeleteTalks: true,
};
const draft: Draft = { kind: 'item', id: 'i1', siteId: 's1', noun: 'post', save: async () => {} };
const URL_ONCE = 'https://studio.test/_preview/secret/';

let box: HTMLElement;
let sent: { path: string; method: string; body: unknown }[];
let given: Links;
let down = false;
let front: string | undefined;
let ended = false;
let refuse: { message: string; field: string } | undefined;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  sent = [];
  refuse = undefined;
  down = false;
  front = undefined;
  ended = false;
  given = { links: [link], hasPage: true, maySite: false };
  vi.stubGlobal('fetch', async (path: string, { method = 'GET', body }: RequestInit) => {
    sent.push({ path, method, body: body && JSON.parse(String(body)) });
    if (method === 'DELETE' && ended) return Response.json({ error: 'not_found', message: 'gone' }, { status: 404 });
    if (method === 'DELETE') return new Response(null, { status: 204 });
    if (down) return Response.json({ message: 'The server is busy.' }, { status: 503 });
    if (method === 'GET') return Response.json(given);
    if (refuse) return Response.json({ error: 'validation', ...refuse }, { status: 422 });
    return Response.json({ ...link, id: 'l2', url: URL_ONCE, front }, { status: 201 });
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

it('also leads to the front end that the site has', async () => {
  front = 'https://www.example.com/preview?token=secret&path=blog%2Fbread';
  await open();
  await submit();
  const fields = [...box.querySelectorAll<HTMLInputElement>('.share-ready input')];
  expect(fields.map((field) => [field.ariaLabel ?? field.getAttribute('aria-label'), field.value])).toEqual([
    [WORDS.front, front], [WORDS.here, URL_ONCE],
  ]);
});

it('saves first, then makes the link that was asked for and shows it once', async () => {
  const save = vi.fn(async () => expect(made()).toEqual([]));
  await open({ save });
  const password = box.querySelector<HTMLInputElement>('.share-pair input')!;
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
  const password = box.querySelector('.share-pair input')!;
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
  expect(box.textContent).toContain('Link withdrawn.');
});

it('takes a link off the list that somebody else has withdrawn', async () => {
  ended = true;
  given.links = [{ ...link, talks: 2 }];
  await open();
  await press(button(WORDS.withdraw));
  await act(() => box.querySelector<HTMLInputElement>('.share-sure input')!.click());
  await press([...box.querySelectorAll<HTMLElement>('.share-sure button')].at(-1)!);
  expect(box.querySelector('li')).toBeNull();
  expect(box.querySelector('[role=alert]')).toBeNull();
  expect(box.textContent).toContain('This link was already withdrawn. Comments that are left');
});

it('tells links apart by their note, their time and which is new', async () => {
  given.links = [{ ...link, note: 'Anna' }, { ...link, id: 'l4', by: 'Ann', createdAt: Date.now() - 3_600_000 }];
  await open();
  const note = box.querySelector<HTMLInputElement>('.share-line input')!;
  await act(() => { note.value = ' Studio Nord '; note.dispatchEvent(new Event('input', { bubbles: true })); });
  await submit();
  expect(made()[0].body).toEqual({ days: 7, comments: false, note: 'Studio Nord' });
  const rows = [...box.querySelectorAll('li')];
  expect(rows.map((row) => row.textContent!.includes(WORDS.fresh))).toEqual([true, false, false]);
  expect(rows[1].querySelector('bdi')?.textContent).toBe('Anna');
  const names = rows.map((row) => row.querySelector('button')!.getAttribute('aria-label')!);
  expect(names[1]).toContain('for Anna');
  expect(names[2]).not.toBe(names[0]);
});

it('deletes what guests wrote with a link only when that is asked for', async () => {
  given.links = [{ ...link, talks: 3 }, { ...link, id: 'l5', talks: 1, mayDeleteTalks: false }];
  await open();
  const start = (row: number) => press(box.querySelectorAll('li')[row].querySelector('button')!);
  await start(1);
  expect(box.querySelector('.share-sure input')).toBeNull();
  expect(box.querySelector('.share-sure')?.textContent).toContain(WORDS.stay);
  await press(button(WORDS.keep));
  await start(0);
  const along = box.querySelector<HTMLInputElement>('.share-sure input')!;
  expect(along.checked).toBe(false);
  expect(box.querySelector('.share-sure')?.textContent).toContain('3 conversations');
  await act(() => along.click());
  await press([...box.querySelectorAll<HTMLElement>('.share-sure button')].at(-1)!);
  expect(sent.at(-1)).toMatchObject({ method: 'DELETE', path: '/api/editor/preview-links/l1?comments=true' });
  expect(box.textContent).toContain('its comments deleted');
});

describe('every link of a site', () => {
  const show = async () => {
    await act(() => render(<PreviewLinks siteId="s 1" />, box));
    await settle();
  };

  it('names the draft of each and says when it leads nowhere', async () => {
    given.links = [
      { ...link, about: { type: 'item', id: 'i1', title: 'Dog days' } },
      { ...link, id: 'l2', about: { type: 'page', id: 'p1', title: 'Old' }, hidden: true },
      { ...link, id: 'l3', whole: true, by: null },
    ];
    await show();
    expect(sent[0].path).toBe('/api/editor/sites/s%201/preview-links');
    const [post, gone, whole] = box.querySelectorAll('li');
    expect(post.querySelector('a')!.getAttribute('href')).toBe('?item=i1');
    expect(gone.querySelector('a')).toBeNull();
    expect(gone.textContent).toContain('Shows nothing');
    expect(whole.textContent).toContain(WORDS.wholeSite);
    await press(whole.querySelector('button')!);
    await press([...box.querySelectorAll<HTMLElement>('.share-sure button')].at(-1)!);
    expect(sent.at(-1)).toMatchObject({ method: 'DELETE', path: '/api/editor/preview-links/l3' });
    expect(box.querySelectorAll('li')).toHaveLength(2);
  });

  it('says when there is none, and lets a failed list be loaded again', async () => {
    down = true;
    await show();
    expect(box.querySelector('[role=alert]')?.textContent).toContain('Couldn’t load the links.');
    down = false;
    given.links = [];
    await press(button('Try again'));
    expect(box.textContent).toContain(WORDS.none);
  });
});

it('shows the form in the demo, says why it is off, and sends nothing', async () => {
  given = { links: [], hasPage: true, maySite: false, demo: 'Links are switched off here.' };
  await open();
  expect(box.textContent).toContain('Links are switched off here.');
  expect(button(WORDS.make).getAttribute('aria-disabled')).toBe('true');
  await submit();
  expect(made()).toEqual([]);
});
