// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { JobRow } from './api';
import { Imports } from './Imports';

const row = (part: Partial<JobRow>): JobRow => ({
  id: 'j1', source: 'photo.png', format: null, state: 'failed', is_undo: false, is_feed: false, problem: 'No export.',
  by: null, created_at: 0, started_at: null, finished_at: null, ...part,
});
let box: HTMLElement;
const settle = () => act(async () => { await new Promise((done) => setTimeout(done)); });

beforeEach(() => {
  vi.stubGlobal('__gesso', { permissions: ['edit', 'manageSchema'] });
  box = document.body.appendChild(document.createElement('div'));
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

it('deletes a file from the list, without opening it', async () => {
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn((url: string, init?: RequestInit) => {
    calls.push(`${init?.method ?? 'GET'} ${url}`);
    if (init?.method === 'DELETE') return Promise.resolve(new Response(null, { status: 204 }));
    return Promise.resolve(new Response(JSON.stringify({ imports: [row({}), row({ id: 'j2', source: 'oak.xml', state: 'running', started_at: 1 })] })));
  }));
  await act(() => render(<Imports siteId="s1" />, box));
  await settle();
  const remove = () => [...box.querySelectorAll<HTMLButtonElement>('.import-jobs button')];
  // What is at work has to be stopped first.
  expect(remove().map((b) => b.getAttribute('aria-label'))).toEqual(['Delete photo.png']);
  await act(() => remove()[0]!.click());
  expect(calls.some((call) => call.startsWith('DELETE'))).toBe(false);
  await act(() => [...document.querySelectorAll('button')].find((b) => b.textContent === 'Throw away')!.click());
  await settle();
  expect(calls).toContain('DELETE /api/editor/imports/j1');
  expect(box.querySelector('.import-jobs')!.textContent).not.toContain('photo.png');
  expect(box.querySelector('.import-jobs')!.textContent).toContain('oak.xml');
});

it('takes nothing in the demo, and says so', async () => {
  const show = async (more: object) => {
    vi.stubGlobal('fetch', async () => new Response(JSON.stringify({ imports: [], ...more })));
    await act(() => render(<Imports siteId="s1" />, box));
    await settle();
  };
  await show({});
  expect(box.querySelector('[placeholder$="/feed/"]')).not.toBeNull();
  render(null, box);
  await show({ demo: 'Imports are switched off in the demo.' });
  expect(box.textContent).toContain('Imports are switched off in the demo.');
  expect(box.querySelector('[placeholder$="/feed/"]')).toBeNull();
  expect(box.querySelector('input[type=file]')).toBeNull();
});
