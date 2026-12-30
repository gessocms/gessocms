// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { Seo } from './Seo';

vi.mock('./Metadata', () => ({ Metadata: ({ onSaved }: { onSaved: () => void }) => <button class="saved" onClick={onSaved} /> }));

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => { render(null, host); vi.unstubAllGlobals(); held = undefined; });

const page = (n: number) => ({ id: `p${n}`, slug: `page-${n}`, title: n === 7 ? '' : `Page ${n}`, double: n === 8 });
/** Reviews wait for this. */
let held: Promise<void> | undefined;
/** The server for a site with so many pages, of which the seventh has no title. */
function serve(count: number) {
  const asked: string[] = [];
  const all = Array.from({ length: count }, (_, n) => page(n));
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.includes('/pages/')) return Response.json({ root: { id: 'r', kind: 'heading', props: { level: 1, text: 'Hello' }, children: [] } });
    asked.push(url.split('?')[1]!);
    const query = new URL(url, 'http://x').searchParams, q = query.get('q')?.toLowerCase();
    if (q === 'broken') return new Response('', { status: 503 });
    if (q) return Response.json({ pages: all.filter(({ title }) => title.toLowerCase().includes(q)).slice(0, 50), more: q === 'page' });
    await held;
    const mend = all.slice(7, 9);
    return Response.json({ count, pages: count > 200 ? [] : all, mend, mend_count: count > 200 ? 300 : mend.length, page: all.find(({ id }) => id === query.get('page')) ?? null });
  });
  return asked;
}
const open = () => act(() => render(<Seo siteId="s" writer />, host));
const button = (name: string) => [...host.querySelectorAll('button')].find((each) => each.textContent === name);
const failing = () => [...host.querySelectorAll('.seo-checks li')].filter((li) => !li.querySelector('.is-passed')).map((li) => li.querySelector('strong')!.textContent);

it('opens with one question, and lists the pages of a small site', async () => {
  const asked = serve(12);
  await open();
  await vi.waitFor(() => expect(host.querySelectorAll('option')).toHaveLength(13));
  expect(asked).toEqual(['review=true&page=']);
  expect(button('Untitled · /page-7')).toBeTruthy();
  await act(() => {
    const select = host.querySelector('select')!;
    select.value = 'p8';
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await vi.waitFor(() => expect(failing()).toEqual(['Unique title']));
  await vi.waitFor(() => expect(host.querySelector('.saved')).not.toBeNull());
  await act(() => host.querySelector<HTMLElement>('.saved')!.click());
  await vi.waitFor(() => expect(host.querySelector('select')!.value).toBe('p8'));
  expect(asked).toEqual(['review=true&page=', 'review=true&page=p8']);
});

it('searches the pages of a large site instead of loading them', async () => {
  const asked = serve(2003);
  await open();
  await vi.waitFor(() => expect(button('Untitled · /page-7')).toBeTruthy());
  expect(host.textContent).toContain('The first 2 of 300.');
  expect(host.querySelector('select')).toBeNull();
  const type = (text: string) => act(() => {
    const input = host.querySelector<HTMLInputElement>('input[type=search]')!;
    input.value = text;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await type('page');
  expect(host.querySelector('.seo-empty'), 'it says that it is looking').not.toBeNull();
  expect(host.textContent).toContain('Loading pages…');
  await vi.waitFor(() => expect(host.textContent).toContain('There are more pages.'));
  asked.pop();
  await type('page 19');
  await type('page 1999');
  await vi.waitFor(() => expect(button('Page 1999 · /page-1999')).toBeTruthy());
  expect(asked).toEqual(['review=true&page=', 'review=true&q=page+1999']);
  await act(() => button('Page 1999 · /page-1999')!.click());
  expect(document.activeElement).toBe(host.querySelector('input[type=search]'));
  await vi.waitFor(() => expect(host.querySelectorAll('.seo-checks li')).toHaveLength(5));
  expect(failing()).toEqual([]);
  expect(host.querySelector('.seo-panel > strong')!.textContent).toBe('Page 1999 · /page-1999');
  await type('zebra');
  await vi.waitFor(() => expect(host.querySelector('[role=status]')!.textContent).toBe('Nothing matches “zebra”.'));
  await type('broken');
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')).not.toBeNull());
});

it('keeps the page that somebody picks while the pages are checked again', async () => {
  const asked = serve(2003);
  const pick = async (n: number) => {
    await act(() => {
      const input = host.querySelector<HTMLInputElement>('input[type=search]')!;
      input.value = `page ${n}`;
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await vi.waitFor(() => expect(button(`Page ${n} · /page-${n}`)).toBeTruthy());
    await act(() => button(`Page ${n} · /page-${n}`)!.click());
  };
  const chosen = () => host.querySelector('.seo-panel > strong')?.textContent;
  await open();
  await vi.waitFor(() => expect(button('Untitled · /page-7')).toBeTruthy());
  await pick(1998);
  await vi.waitFor(() => expect(host.querySelectorAll('.seo-checks li')).toHaveLength(5));
  let answer = () => {};
  held = new Promise((done) => (answer = done));
  await act(() => button('Recheck page')!.click());
  expect(asked.at(-1)).toBe('review=true&page=p1998');
  await pick(1999);
  expect(chosen()).toBe('Page 1999 · /page-1999');
  answer();
  await vi.waitFor(() => expect(button('Recheck page')!.disabled).toBe(false));
  await vi.waitFor(() => expect(host.querySelectorAll('.seo-checks li')).toHaveLength(5));
  expect(chosen()).toBe('Page 1999 · /page-1999');
});
