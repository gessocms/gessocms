// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { LinkPicker } from './LinkPicker';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => { render(null, host); vi.unstubAllGlobals(); });

const PDF = {
  id: 'f', kind: 'document', mime: 'application/pdf', bytes: 2048, name: 'Price list.pdf', alt: '', width: 0, height: 0, durationMs: null,
  src: `/media/${'a'.repeat(64)}.pdf`, variants: [], captions: [], createdAt: 1,
};
/** A site with two pages, a draft and an item without a page, and one file in the library. */
const serve = (wait: (url: string) => Promise<void> = async () => {}) => vi.stubGlobal('fetch', async (url: string) => {
  await wait(url);
  const q = new URL(url, 'http://x').searchParams.get('q') ?? '';
  const has = (title: string) => title.toLowerCase().includes(q);
  return Response.json(
    url.includes('/find') ? { items: [{ id: 'i', title: 'Tides', path: '/blog/tides/', state: 'draft' }, { id: 'n', title: 'Tidy', path: null, state: 'published' }].filter((item) => has(item.title)) }
      : url.includes('/media') ? { items: [PDF].filter((file) => has(file.name)), next: null, limits: { image: 1, video: 1, audio: 1, document: 1 } }
      : url.includes('/pages') ? { pages: [['h', 'Start', ''], ['a', 'About us', 'about']].map(([id, title, slug]) => ({ id, title, slug, site_id: 's', updated_at: 1 })), next_after: null }
      : { sites: [{ id: 's', name: 'Site', domain: 'x', created_at: 1 }] },
  );
});
const press = (key: string) => act(() => void document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
const type = (text: string) => act(() => {
  const input = host.querySelector('input')!;
  input.value = text;
  input.dispatchEvent(new InputEvent('input', { bubbles: true }));
});
const links = () => [...host.querySelectorAll('li button')].map((b) => b.textContent);

it('finds a page by name with the keyboard, or leaves room for another address', async () => {
  serve();
  const pick = vi.fn(), other = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} onType={other} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('li button')).toHaveLength(3));
  expect(host.querySelector('li')!.textContent).toBe('Start (home page)/');
  await press('ArrowDown');
  await press('ArrowDown');
  await press('ArrowDown');
  await press('ArrowDown');
  expect(document.activeElement!.textContent).toBe('Tides (draft)/blog/tides/');
  await press('ArrowUp');
  act(() => (document.activeElement as HTMLElement).click());
  expect(pick).toHaveBeenCalledWith({ href: '/about', label: 'About us' });
  act(() => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Type an address')!.click());
  expect(other).toHaveBeenCalled();
});

it('finds the files of the library too, and says so only when nothing at all matches', async () => {
  serve();
  const pick = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} />, host));
  await vi.waitFor(() => expect(links()).toHaveLength(3));
  await type('price');
  await vi.waitFor(() => expect(links()).toEqual(['Price list.pdfPDF']));
  expect(host.textContent).not.toContain('Nothing matches');
  await press('Enter');
  expect(pick).toHaveBeenCalledWith({ href: PDF.src, label: 'Price list.pdf' });
  await type('zebra');
  await vi.waitFor(() => expect(host.querySelector('[role=status]')?.textContent).toBe('Nothing matches “zebra”.'));
  await press('Enter');
  expect(pick).toHaveBeenCalledTimes(1);
});

it('starts with the words that were typed as an address', async () => {
  serve();
  await act(() => render(<LinkPicker words="about" onPick={() => {}} onClose={() => {}} />, host));
  await vi.waitFor(() => expect(links()).toEqual(['About us/about']));
  expect(host.querySelector('input')!.value).toBe('about');
});

it('takes the first match with Enter, and never one of an earlier word', async () => {
  let release = () => {};
  serve((url) => (url.includes('find?q=tid') ? new Promise((go) => (release = go)) : Promise.resolve()));
  const pick = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} />, host));
  await vi.waitFor(() => expect(links()).toHaveLength(3));
  await press('Enter');
  expect(pick, 'nothing was asked for').not.toHaveBeenCalled();
  await type('us');
  expect(host.querySelector('.is-first')!.textContent).toBe('About us/about');
  await press('Enter');
  expect(pick).toHaveBeenLastCalledWith({ href: '/about', label: 'About us' });

  await type('price');
  await vi.waitFor(() => expect(links()).toEqual(['Price list.pdfPDF']));
  pick.mockClear();
  await type('tid');
  await press('Enter');
  expect(pick, 'the list still shows the answer to “price”').not.toHaveBeenCalled();
  await act(() => new Promise((go) => setTimeout(go, 200)));
  await act(async () => release());
  await vi.waitFor(() => expect(pick).toHaveBeenCalledWith({ href: '/blog/tides/', label: 'Tides' }));
});

it('asks the server for the words on a site with more pages than one list', async () => {
  const pages = Array.from({ length: 2003 }, (_, n) => ({ id: `p${n}`, title: `Page ${n}`, slug: `page-${n}`, site_id: 's', updated_at: 1 }));
  let asked: string[] = [], broken = false;
  vi.stubGlobal('fetch', async (url: string) => {
    if (!url.includes('/pages')) return Response.json(url.endsWith('/sites') ? { sites: [{ id: 's' }] } : { items: [] });
    asked.push(url.split('?')[1]!);
    if (broken) return new Response('', { status: 503 });
    const q = new URL(url, 'http://x').searchParams.get('q');
    return Response.json(q ? { pages: pages.filter(({ title }) => title.toLowerCase().includes(q)).slice(0, 200), next_after: null, more: q === 'page' } : { pages: pages.slice(0, 200), next_after: 'page-199' });
  });
  const pick = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} />, host));
  await vi.waitFor(() => expect(links()).toHaveLength(200));
  expect(asked).toEqual(['limit=200']);
  const more = 'There are more pages. Keep typing to find them.';
  expect(host.textContent).toContain(more);
  await type('page');
  await vi.waitFor(() => expect(asked).toHaveLength(2));
  await vi.waitFor(() => expect(links()).toHaveLength(200));
  expect(host.textContent, 'the list ends early and says so').toContain(more);
  asked = [];
  await type('page 19');
  await type('page 1999');
  await press('Enter');
  await vi.waitFor(() => expect(pick).toHaveBeenCalledWith({ href: '/page-1999', label: 'Page 1999' }));
  expect(asked, 'one question when somebody stops typing').toEqual(['limit=200&q=page+1999']);
  expect(host.textContent).not.toContain(more);
  broken = true;
  await type('page 1500');
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')?.textContent).toContain('Try again'));
  broken = false;
  await act(() => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Try again')!.click());
  await vi.waitFor(() => expect(links()).toEqual(['Page 1500/page-1500']));
  expect(host.querySelector('[role=alert]')).toBeNull();
});

it('says that it is looking, and shows no answer to an earlier word', async () => {
  const waiting = new Map<string, (pages: object[]) => void>();
  const row = (title: string) => ({ id: title, title, slug: title.toLowerCase(), site_id: 's', updated_at: 1 });
  vi.stubGlobal('fetch', async (url: string) => {
    if (!url.includes('/pages')) return Response.json(url.endsWith('/sites') ? { sites: [{ id: 's' }] } : { items: [] });
    const q = new URL(url, 'http://x').searchParams.get('q');
    if (!q) return Response.json({ pages: [row('Home')], next_after: 'home' });
    return Response.json({ pages: await new Promise((go) => waiting.set(q, go)), next_after: null });
  });
  const pick = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} />, host));
  await vi.waitFor(() => expect(links()).toHaveLength(1));
  const says = () => [...host.querySelectorAll('[role=status]')].map((each) => each.textContent);
  await type('ta');
  expect(says()).toEqual(['Loading pages…']);
  await vi.waitFor(() => expect(waiting.has('ta')).toBe(true));
  await type('tab');
  await press('Enter');
  await vi.waitFor(() => expect(waiting.has('tab')).toBe(true));
  await act(async () => waiting.get('tab')!([row('Tables')]));
  await vi.waitFor(() => expect(pick).toHaveBeenCalledWith({ href: '/tables', label: 'Tables' }));
  await act(async () => waiting.get('ta')!([row('Tablets'), row('Tango')]));
  await act(() => new Promise((go) => setTimeout(go, 20)));
  expect(links()).toEqual(['Tables/tables']);
  expect(says()).toEqual([]);

  // 300 bytes: the server gets as many whole letters as it takes, and the rest is compared here.
  const long = 'ü'.repeat(150);
  await type(long);
  await vi.waitFor(() => expect(waiting.has('ü'.repeat(128))).toBe(true));
  await act(async () => waiting.get('ü'.repeat(128))!([row(long), row('ü'.repeat(140))]));
  await vi.waitFor(() => expect(links()).toEqual([`${long}/${long}`]));
  expect(host.querySelector('[role=alert]')).toBeNull();
});
