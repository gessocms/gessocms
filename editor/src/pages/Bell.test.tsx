// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { NotificationCenter } from './Inbox';

const at = '2026-12-24T09:00:00.000Z';
const notice = (id: string, more: object = {}) => ({
  id, kind: 'comment', pageId: id, pageTitle: 'Plan', threadId: 't', reviewId: null, detail: '',
  actorName: 'Cleo', guest: true, count: 1, createdAt: at, readAt: null, ...more,
});
let box: HTMLElement;
let posted: string[];
let answer: object;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  posted = [];
  vi.stubGlobal('fetch', async (url: string, { method }: RequestInit = {}) => {
    if (method !== 'POST') return Response.json(answer);
    posted.push(url);
    return new Response(null, { status: 204 });
  });
  box = document.body.appendChild(document.createElement('div'));
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const open = async () => {
  await act(() => render(<NotificationCenter />, box));
  await vi.waitFor(() => expect(box.querySelector('li')).toBeTruthy());
};
const press = async (label: string) => {
  const button = () => [...box.querySelectorAll('button')].find((b) => b.textContent === label && !b.disabled);
  await vi.waitFor(() => expect(button()).toBeTruthy());
  await act(() => button()!.click());
};

it('says how much it leaves out', async () => {
  answer = { unreadCount: 7, notifications: [notice('a', { count: 3 }), notice('b', { readAt: at })], seen: { at, guests: 12 } };
  await open();
  expect(box.querySelector('.notification-bell')!.getAttribute('aria-label')).toBe('Notifications, 7 unread');
  expect(box.textContent).toContain('3 new comments by guests, the last by Cleo');
  expect(box.textContent).toContain('6 more unread follow');
  expect(box.querySelector('a[href="?tab=Inbox"]')).toBeTruthy();
});

it('reads no more than it shows', async () => {
  answer = { unreadCount: 1, notifications: [notice('a')], seen: { at, guests: 12 } };
  await open();
  expect(box.textContent).not.toContain('more unread');
  await press('Mark as read');
  await press('Mark all as read');
  const seen = '?at=2026-12-24T09:00:00.000Z&guests=12';
  expect(posted).toEqual(['/api/editor/notifications/a/read' + seen, '/api/editor/notifications/read-all' + seen]);
});
