// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { BellPanel } from './Bell';
import type { Desk, Waiting } from './desk';

const at = '2026-12-24T09:00:00.000Z';
const row = (id: string, more: Partial<Waiting> = {}): Waiting => ({
  id, kind: 'comment', pageId: id, itemId: null, collectionId: null, threadId: 't', reviewId: null,
  title: 'Plan', by: 'Cleo', note: '', at: Date.parse(at), guest: true, count: 1, ...more,
} as Waiting);
const desk = (more: Partial<Desk>): Desk => ({
  waiting: [], more: 0, seen: { at, guests: 12 }, comments: 0, messages: { forms: 0, unread: 0 }, url: null, homeWaits: false, ...more,
});
const reload = vi.fn();
let box: HTMLElement;
let posted: string[];
let status: number;
let inbox: object;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  HTMLElement.prototype.showPopover ??= () => {};
  posted = [];
  status = 204;
  reload.mockClear();
  vi.stubGlobal('fetch', async (url: string, { method }: RequestInit = {}) => {
    if (method !== 'POST') return Response.json(inbox);
    posted.push(url);
    return new Response(null, { status });
  });
  box = document.body.appendChild(document.createElement('div'));
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const open = (shown: Desk) => act(() => render(<BellPanel siteId="s" desk={shown} failed={false} reload={reload} close={() => {}} />, box));
const press = async (label: string) => {
  const button = [...box.querySelectorAll('button')].find((one) => one.textContent === label)!;
  await act(() => button.click());
};

it('says how much it leaves out', async () => {
  await open(desk({ waiting: [row('a', { count: 3 })], more: 6 }));
  expect(box.textContent).toContain('3 new comments by guests, the last by Cleo');
  expect(box.querySelector('bdi')!.textContent).toBe('Cleo');
  expect(box.textContent).toContain('6 more follow as you read these.');
});

it('reads no more than it shows', async () => {
  await open(desk({ waiting: [row('a'), row('b')] }));
  expect(box.textContent).not.toContain('more follow');
  await press('Mark as read');
  await press('Mark all as read');
  const seen = '?at=2026-12-24T09%3A00%3A00.000Z&guests=12';
  expect(posted).toEqual(['/api/editor/notifications/a/read' + seen, '/api/editor/notifications/read-all' + seen]);
  await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(2));
});

it('shows the words of a comment and the way to it, and one button to read one entry', async () => {
  await open(desk({ waiting: [row('a', { note: 'Is 18 euros right?' })] }));
  expect(box.querySelector('.row-note')!.textContent).toBe('“Is 18 euros right?”');
  const answer = [...box.querySelectorAll('li a')].at(-1)!;
  expect([answer.textContent, answer.getAttribute('href')]).toEqual(['Answer', '?page=a&comment=t']);
  expect(box.textContent).not.toContain('Mark all as read');
  await open(desk({ waiting: [row('a', { kind: 'schedule_published', threadId: null, guest: false, by: null, note: 'It was set for 25 Dec 2026, 1:57 Berlin time.' })] }));
  expect(box.querySelector('.row-note')!.textContent, 'nobody said it').toBe('It was set for 25 Dec 2026, 1:57 Berlin time.');
});

it('says when something could not be marked as read', async () => {
  status = 500;
  await open(desk({ waiting: [row('a')] }));
  await press('Mark as read');
  await vi.waitFor(() => expect(box.querySelector('[role=alert]')?.textContent).toContain('Couldn’t mark this as read'));
  expect(reload).not.toHaveBeenCalled();
});

it('offers to read news only, not what has to be done', async () => {
  await open(desk({ waiting: [row('a', { kind: 'review', guest: false, count: 0 })] }));
  expect(box.textContent).not.toContain('Mark all as read');
});

it('keeps a way to every open comment', async () => {
  const comment = { id: 't1', pageId: 'p', itemId: null, pageTitle: 'Prices', body: 'Is this right?', authorName: 'Gus', guest: true, createdAt: at };
  inbox = { comments: [comment, { ...comment, id: 't2', authorName: null, guest: false }], reviews: [], requests: [] };
  await open(desk({ comments: 2 }));
  expect(box.textContent).toContain('Nothing is waiting for you.');
  await press('Open comments (2)');
  await vi.waitFor(() => expect(box.querySelectorAll('li')).toHaveLength(2));
  expect(box.querySelector('li')!.textContent).toMatch(/PricesGus \(guest\) · .*Is this right\?/);
  expect(box.querySelectorAll('li')[1].textContent).toContain('Former member');
  expect(box.querySelector('li a')!.getAttribute('href')).toBe('?page=p&comment=t1');
});
