// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { BellPanel } from './Bell';
import type { Desk } from './desk';
import { Home } from './Home';
import { SideMenu } from './SideMenu';

const host = document.createElement('div');
const desk = (unread: number): Desk => ({ waiting: [], more: 0, seen: { at: '', guests: 0 }, comments: 0, messages: { forms: 1, unread }, url: 'http://localhost/', homeWaits: false });
const state = (unread: number) => ({ desk: desk(unread), failed: false, reload: () => {} });

beforeEach(() => {
  document.body.append(host);
  HTMLElement.prototype.showPopover ??= () => {};
  vi.stubGlobal('fetch', async () => Response.json({ drafts: [], next: [], sites: [], enabled: false, days: [] }));
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('says that visitors have written, on Home and in the bell', async () => {
  const home = (unread: number) => act(async () => render(<Home siteId="s" collections={[]} state={state(unread)} asked={null} newPage={() => {}} />, host));
  await home(0);
  expect(host.textContent).not.toContain('new message');
  await home(2);
  const first = host.querySelector('.home section')!;
  expect(first.textContent).toContain('2 new messages');
  expect([...first.querySelectorAll('a')].at(-1)!.textContent).toBe('Read them');
  expect([...first.querySelectorAll('a')].at(-1)!.getAttribute('href')).toBe('?tab=Forms');

  render(null, host);
  await act(() => render(<BellPanel siteId="s" {...state(1)} close={() => {}} />, host));
  expect(host.textContent).toContain('One new message');
  expect(host.textContent).not.toContain('Nothing is waiting for you.');
});

it('does not call it waiting when something is only told', async () => {
  const about = { id: 'n', pageId: 'p', itemId: null, threadId: null, reviewId: null, title: 'Prices', by: null, note: '', at: 1, guest: false, count: 0 };
  const show = (kinds: string[]) => act(async () => render(
    <Home siteId="s" collections={[]} asked={null} newPage={() => {}} state={{ ...state(0), desk: { ...desk(0), waiting: kinds.map((kind) => ({ ...about, kind })) } }} />, host));
  await show(['schedule_published']);
  expect(host.textContent).not.toContain('waiting for you');
  expect(host.querySelector('.home section h2')!.textContent).toBe('What happened');
  await show(['schedule_published', 'schedule_failed']);
  expect(host.textContent).toContain('One thing is waiting for you.');
  expect(host.querySelector('.home section h2')!.textContent).toBe('Waiting for you');
  // What is counted is what stands below it. The rest has a heading of its own.
  const section = host.querySelector('.home section')!;
  expect([...section.querySelectorAll('ul')].map((list) => list.children.length)).toEqual([1, 1]);
  expect(section.querySelector('ul + h3 + ul')!.textContent).toContain('Went online as planned');
  expect(section.querySelector('h3')!.textContent).toBe('What happened');
});

it('has a dot on the way to the messages on a phone', async () => {
  const menu = (unread: number) => act(() => render(<SideMenu entries={[]} open="Overview" site="Rosa" name="Ann" unread={unread} />, host));
  await menu(0);
  expect(host.querySelector('.foot-bar .nav-dot')).toBeNull();
  await menu(2);
  expect(host.querySelector('.foot-bar .nav-dot')!.textContent).toBe('2 new messages');
});
