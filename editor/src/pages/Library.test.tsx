// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import '../state';
import { go } from '../ui/route';
import { Dashboard } from './Dashboard';

const host = document.createElement('div');
afterEach(() => {
  render(null, host);
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const desk = { url: '/', homeWaits: false, comments: 0, waiting: [], more: 0, seen: { at: '', guests: 0 }, messages: { forms: 0, unread: 0 } };
async function open(answers: Record<string, unknown>) {
  globalThis.__gesso!.permissions = ['edit'];
  vi.stubGlobal('scrollTo', () => {});
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  vi.spyOn(console, 'error').mockImplementation(() => {});
  vi.stubGlobal('fetch', async (url: string) => Response.json(answers[url.replace('/api/editor', '')] ?? {}));
  history.replaceState(null, '', '/editor/');
  document.body.append(host);
  await act(() => render(<Dashboard />, host));
}
const problem = () => host.querySelector('main .load-problem')?.textContent;

it('goes on to the next screen after one that broke, and draws it in the same place', async () => {
  await open({
    '/sites': { sites: [{ id: 's', name: 'Rosa' }] }, '/sites/s/desk': desk, '/sites/s/collections': { collections: [] },
    '/dashboard/pages?status=all&offset=0': { pages: [], counts: {} },
    // Not the answer of Home.
    '/sites/s/home': { drafts: 'none' },
  });
  await vi.waitFor(() => expect(problem()).toContain('This screen did not open.'));
  expect(host.querySelector('nav')).not.toBeNull();
  await act(() => void go('?tab=Pages'));
  await vi.waitFor(() => expect(host.querySelector('main h1')!.textContent).toBe('Pages'));
  expect(host.querySelectorAll('main')).toHaveLength(1);
  expect(host.querySelectorAll('main h1')).toHaveLength(1);
});

it('says so when what stands around every screen breaks', async () => {
  await open({ '/sites': { sites: [{ id: 's', name: 'Rosa' }] }, '/sites/s/desk': { url: '/' }, '/sites/s/collections': { collections: [] } });
  await vi.waitFor(() => expect(problem()).toContain('Home did not open.'));
  expect(host.querySelectorAll('main')).toHaveLength(1);
});
