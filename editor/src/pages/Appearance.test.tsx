// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Appearance } from './Appearance';

const host = document.createElement('div');
const status = () => host.querySelector('.ap-save [role=status]')!.textContent;

beforeEach(() => {
  document.body.append(host);
  globalThis.__gesso!.permissions = ['publish', 'manageAppearance'];
});
afterEach(() => {
  act(() => render(null, host));
  vi.unstubAllGlobals();
});

async function open(tab: string, offline: boolean) {
  const doc = { revision: 1, links: [{ label: 'Prices', href: '/prices' }], theme: null, look: 1 };
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => Response.json(
    url.endsWith('/appearance') ? { ...doc, ...(!init?.method && { offline }) } : url.includes('/pages') ? { pages: [] } : {}));
  await act(() => render(<Appearance tab={tab} siteId="s" writer />, host));
  await vi.waitFor(() => expect(host.querySelector('input')).not.toBeNull());
}
async function publish() {
  const name = [...host.querySelectorAll('input')].find((input) => input.value === 'Prices')!;
  name.value = 'Our prices';
  await act(() => void name.dispatchEvent(new Event('input', { bubbles: true })));
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Publish changes')!.click());
}

it('does not claim that visitors see a site that is not online', async () => {
  await open('Navigation', true);
  expect(status()).toBe('');
  await publish();
  await vi.waitFor(() => expect(status()).toBe('Ready. Visitors see it once your site is online.'));
  // The button is off now, and the keyboard would start at the top of the screen.
  expect(document.activeElement).toBe(host.querySelector('.ap-save [role=status]'));
});

it('says that visitors see it once the site is online', async () => {
  await open('Navigation', false);
  expect(status()).toBe('Visitors see it like this');
  await publish();
  await vi.waitFor(() => expect(status()).toBe('Published. Visitors see it now.'));
});

it('puts a logo in the header, and the name back in its place', async () => {
  const logo = `/media/${'ab'.repeat(32)}.svg`;
  const doc = { revision: 1, links: [], theme: null, look: 1, header: { show: true, center: false, line: false, logo } };
  const sent: { header?: object }[] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'PUT') sent.push(JSON.parse(init.body as string));
    return Response.json(url.endsWith('/appearance') ? doc : url.includes('/pages') ? { pages: [] } : {});
  });
  await act(() => render(<Appearance tab="Navigation" siteId="s" writer />, host));
  await vi.waitFor(() => expect(host.querySelector('.ap-logo img')?.getAttribute('src')).toBe(logo));
  const press = (name: string) => act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === name)!.click());
  await press('Remove the logo');
  expect(host.querySelector('.ap-logo')!.textContent).toContain('Choose a logo');
  await press('Publish changes');
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(sent[0].header).toEqual({ show: true, center: false, line: false });
});
