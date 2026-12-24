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

it('names the address of the editor only when there is nothing older to put back', async () => {
  await act(() => tell({ what: 'online', subject: subject(), done }));
  expect(host.querySelector('.editor-address')).toBeNull();
  await act(() => tell({ what: 'online', subject: subject(), done: { ...done, canPutBack: false } }));
  expect(host.querySelector('.editor-address')).not.toBeNull();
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
