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
  // On a phone it stays in its place until there is something to publish.
  const still = () => host.querySelector<HTMLElement>('.ap-save')!.dataset.still;
  expect(still()).toBe('true');
  await publish();
  expect(still()).toBeUndefined();
  await vi.waitFor(() => expect(status()).toBe('Published. Visitors see it now.'));
});

it('says where a link leads once somebody is done typing it', async () => {
  const asked: string[] = [];
  const doc = { revision: 1, links: [{ label: 'Prices', href: '/prices' }, { label: 'About', href: '/about' }], theme: null, look: 1 };
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.includes('/addresses')) asked.push(url.split('?at=')[1]);
    return Response.json(url.endsWith('/appearance') ? doc : { live: ['about'], drafts: ['soon'] });
  });
  await act(() => render(<Appearance tab="Navigation" siteId="s" writer />, host));
  const hints = () => [...host.querySelectorAll('.ap-hint')].map((hint) => hint.textContent);
  await vi.waitFor(() => expect(hints()).toEqual(['No page has the address /prices, so visitors who follow this link find nothing.']));
  const goal = [...host.querySelectorAll('input')].find((input) => input.value === '/prices')!;
  await act(() => goal.focus());
  for (const text of ['/so', '/soon']) {
    goal.value = text;
    await act(() => void goal.dispatchEvent(new Event('input', { bubbles: true })));
  }
  expect(hints()).toEqual([]);
  await act(() => goal.blur());
  await vi.waitFor(() => expect(hints()).toHaveLength(1));
  expect(hints()[0]).toContain('/soon is a draft');
  expect(asked).toEqual(['prices,about', 'soon']);
});

it('asks once more where links lead when the line is back', async () => {
  let asked = 0, away = true;
  const doc = { revision: 1, links: [{ label: 'Prices', href: '/prices' }], theme: null, look: 1 };
  vi.stubGlobal('fetch', async (url: string) => {
    if (!url.includes('/addresses')) return Response.json(doc);
    asked++;
    if (away) throw new TypeError('Failed to fetch');
    return Response.json({ live: [], drafts: [] });
  });
  await act(() => render(<Appearance tab="Navigation" siteId="s" writer />, host));
  await vi.waitFor(() => expect(asked).toBe(1));
  const tell = (to: EventTarget, what: string) => act(async () => void to.dispatchEvent(new Event(what)));
  const hints = () => host.querySelectorAll('.ap-hint').length;
  // It is still away: one try for each time that somebody comes back, and none by itself.
  await tell(document, 'visibilitychange');
  await new Promise((done) => setTimeout(done, 50));
  expect([asked, hints()]).toEqual([2, 0]);
  away = false;
  await tell(window, 'online');
  await vi.waitFor(() => expect(hints()).toBe(1));
  // Now it is known, and nobody has to ask any more.
  await tell(window, 'online');
  await tell(document, 'visibilitychange');
  expect(asked).toBe(3);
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

it('shows the picture of the browser tab itself, and keeps code folded away', async () => {
  const favicon = `/media/${'cd'.repeat(32)}.png`;
  globalThis.__gesso!.permissions = ['publish', 'manageAppearance', 'manageSettings'];
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  let doc: object = { revision: 1, links: [], theme: null, look: 1, favicon };
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/appearance') ? doc : {}));
  const show = async () => {
    await act(() => render(<Appearance tab="Themes" siteId="s" writer />, host));
    await vi.waitFor(() => expect([...host.querySelectorAll('[role=tab]')].some((tab) => tab.textContent === 'Icon and web font')).toBe(true));
    await act(async () => [...host.querySelectorAll<HTMLElement>('[role=tab]')].find((tab) => tab.textContent === 'Icon and web font')!.click());
  };
  await show();
  expect(host.querySelector('.ap-tab-picture img')!.getAttribute('src')).toBe(favicon);
  expect([...host.querySelectorAll('input')].some((input) => input.value === favicon)).toBe(false);
  expect(host.textContent).not.toMatch(/favicon|stylesheet|HTML/i);
  expect(host.querySelector('textarea')!.closest('details')!.open).toBe(false);
  // What is in use already stays in sight.
  act(() => render(null, host));
  doc = { ...doc, head_html: '<meta name="a" content="b">' };
  await show();
  expect(host.querySelector('textarea')!.closest('details')!.open).toBe(true);
});
