// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Job, PageBeside } from './api';
import { Compare } from './Compare';
import { Pages } from './Pages';

const page = (id: string, part: Partial<PageBeside> = {}): PageBeside =>
  ({ id, kind: 'page', title: id, old: `https://old.example/${id}/`, path: `/${id}/`, missing: [], broken: 0, changed: 0, ...part });
const settle = () => act(async () => { await new Promise((done) => setTimeout(done)); });
let box: HTMLElement;
let asked: unknown[];

function server(...answers: [number, unknown][]) {
  asked = [];
  vi.stubGlobal('fetch', vi.fn((_url: string, init?: RequestInit) => {
    asked.push(JSON.parse(String(init!.body)));
    const [status, body] = answers.length > 1 ? answers.shift()! : answers[0]!;
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  }));
}
const weight = { bytes: 2048, files: 2, unknown: 0 };
const fine = { weight, old: { url: 'https://old.example/a/', lines: [{ text: 'Fresh bread', is_missing: false }, { text: 'Since 1901', is_missing: true }], missing: 1, weight: { bytes: 5 * 1024 * 1024, files: 40, unknown: 3 } } };

beforeEach(() => {
  box = document.body.appendChild(document.createElement('div'));
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});
const open = async (pages: PageBeside[], go = vi.fn()) => {
  await act(() => render(<Compare job="j1" pages={pages} at={0} go={go} close={vi.fn()} />, box));
  await settle();
  return go;
};

it('marks what the old page says and the new one does not', async () => {
  server([200, fine]);
  const go = await open([page('a'), page('b')]);
  expect(asked).toEqual([{ id: 'a' }]);
  expect([...box.querySelectorAll('mark')].map((m) => m.firstChild!.textContent)).toEqual(['Since 1901']);
  expect(box.textContent).toContain('1 line is missing on the new page');
  expect(box.textContent).toContain('5 MB in 40 files without 3 files that did not come');
  expect(box.querySelector('iframe')!.getAttribute('src')).toBe('/api/editor/pages/a/preview');
  expect(box.querySelector('iframe')!.getAttribute('sandbox')).toBe('');
  const next = [...box.querySelectorAll('button')].find((b) => b.textContent === 'Next page')!;
  await act(() => next.click());
  expect(go).toHaveBeenCalledWith(1);
});

it('falls back to what the export knows when the old site does not answer', async () => {
  const gone = { weight, old: { url: '', problem: 'The old page did not come.', lines: [], missing: 0, weight: null } };
  server([200, gone], [200, fine]);
  await open([page('a', { missing: ['Since 1901'] })]);
  expect(box.querySelector('[role=alert]')!.textContent).toContain('did not come');
  expect(box.querySelectorAll('mark')).toHaveLength(1);
  await act(() => [...box.querySelectorAll('button')].find((b) => b.textContent === 'Try again')!.click());
  await settle();
  expect(asked).toHaveLength(2);
  expect(box.querySelector('[role=alert]')).toBeNull();
});

it('lists the pages with something missing first', async () => {
  const pages = [page('fine'), page('short', { missing: ['One', 'Two'], broken: 1 })];
  const job = { id: 'j1', next: { minutes: 42 } } as unknown as Job;
  await act(() => render(<Pages job={job} pages={pages} />, box));
  expect([...box.querySelectorAll('li a')].map((a) => a.textContent)).toEqual(['short', 'fine']);
  expect(box.textContent).toContain('2 lines are missing · 1 link leads to nothing on this site');
  expect(box.textContent).toContain('1 page has lines or links that did not make it');
  expect(box.textContent).toContain('about 42 minutes');
});
