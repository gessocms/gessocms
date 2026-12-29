// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { AiPanel } from './AiPanel';

let box: HTMLElement;
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const show = async (key: object) => {
  vi.stubGlobal('__gesso', { permissions: ['edit'], useDoc: (pick: (s: object) => unknown) => pick({ page: null, selection: [] }) });
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(key)));
  box = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<AiPanel settingsOnly />, box));
  await act(async () => { await new Promise((done) => setTimeout(done)); });
};

it('says in the demo that there is no AI, and asks for no key', async () => {
  await show({ configured: false, demo: 'The demo has no AI.' });
  expect(box.textContent).toBe('The demo has no AI.');
  expect(box.querySelector('input, select, textarea, button')).toBeNull();
});

it('asks for a key everywhere else', async () => {
  await show({ configured: false });
  expect(box.querySelector('form.ai-setup')).not.toBeNull();
});

it('says in the settings what the key is for, that it costs, and what works without one', async () => {
  await show({ configured: false });
  expect(box.textContent).toContain('This key is only for you.');
  const [line] = box.querySelectorAll('form.ai-setup p');
  expect(line!.textContent).toMatch(/With a key.*charges you for each request/);
  expect(line!.querySelector('a')!.getAttribute('href')).toBe('?tab=AI%20apps');
});

it('asks before publishing whether the suggestion on the canvas goes along', async () => {
  const root = { id: 'root', kind: 'page', props: {}, children: [{ id: 'h', kind: 'heading', props: { text: 'Long words' }, children: [] }] };
  const kept: string[] = [];
  const host: Record<string, unknown> = {
    permissions: ['edit'], store: { applyKept: () => {} }, applyPatch: () => root, setPreview: () => {}, clearPreview: () => {}, saveError: () => undefined, flushPersist: async () => {},
    enqueuePersist: (work: (seen: object) => unknown) => work({}), useDoc: (pick: (s: object) => unknown) => pick({ page: { id: 'p', siteId: 's', root }, selection: null }),
  };
  vi.stubGlobal('__gesso', host);
  HTMLDialogElement.prototype.showModal ??= () => {};
  HTMLDialogElement.prototype.close ??= () => {};
  const done = { done: { change: { id: 'ch_1', patch: [{ op: 'set', id: 'h', prop: 'text', value: 'Short' }] } } };
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url.endsWith('/keep')) kept.push(url);
    return init?.method === 'POST' && !url.endsWith('/keep') ? new Response(JSON.stringify(done) + '\n') : Response.json(url.endsWith('/key') ? { configured: true } : {});
  });
  box = document.body.appendChild(document.createElement('div'));
  const settle = async () => { await act(async () => { await new Promise((next) => setTimeout(next, 5)); }); };
  await act(async () => render(<AiPanel />, box));
  await settle();
  expect(host.undecided).toBeUndefined();
  const field = box.querySelector('textarea')!;
  await act(async () => { field.value = 'Shorter'; field.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(async () => { box.querySelector('form.ai-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  await settle();
  const press = async (label: string) => {
    const answer = (host.undecided as () => Promise<boolean>)();
    await settle();
    [...document.querySelectorAll('dialog button')].find((one) => (one.getAttribute('aria-label') ?? one.textContent) === label)!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await settle();
    return answer;
  };
  expect(await press('Close dialog')).toBe(false);
  expect(await press('Publish without it')).toBe(true);
  expect(kept).toEqual([]);
  expect(await press('Keep and publish')).toBe(true);
  expect(kept).toEqual(['/api/editor/sites/s/pages/p/changes/ch_1/keep']);
  expect(host.undecided).toBeUndefined();
});

it('lists every change, also one that the model does not mention, and puts the focus back where somebody asks', async () => {
  const text = (id: string, words: string) => ({ id, kind: 'text', props: { text: words }, children: [] });
  const row = (id: string, name: string, price: string) => ({ id, kind: 'container', props: {}, children: [text(id + '1', name), text(id + '2', price)] });
  const table = (price: string) => ({ id: 't', kind: 'table', props: { head: true }, children: [row('a', 'Dish', 'Price'), row('b', 'Shoulder of lamb', price)] });
  const page = (title: string, price: string) => ({ id: 'root', kind: 'page', props: {}, children: [{ id: 'h', kind: 'heading', props: { text: title }, children: [] }, table(price)] });
  const shown: [{ children: unknown[] }, string[]][] = [];
  vi.stubGlobal('__gesso', {
    permissions: ['edit'], store: {}, applyPatch: () => page('Welcome in', '€82'), setPreview: (...args: never) => shown.push(args), clearPreview: () => {}, saveError: () => undefined, flushPersist: async () => {},
    useDoc: (pick: (s: object) => unknown) => pick(state),
  });
  const state = { page: { id: 'p', siteId: 's', root: page('Menu', '€28') }, selection: null };
  const patch = [{ op: 'set', id: 'h', prop: 'text', value: 'Welcome in' }, { op: 'set', id: 'b2', prop: 'text', value: '€82' }];
  const done = { done: { note: 'I made the heading friendlier.', change: { id: 'ch_1', patch } } };
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => init?.method === 'POST' && !url.endsWith('/undo') ? new Response(JSON.stringify(done) + '\n') : Response.json(url.endsWith('/key') ? { configured: true } : {}));
  box = document.body.appendChild(document.createElement('div'));
  const settle = async () => { await act(async () => { await new Promise((next) => setTimeout(next, 5)); }); };
  await act(async () => render(<AiPanel />, box));
  await settle();
  const field = box.querySelector('textarea')!;
  await act(async () => { field.value = 'Friendlier'; field.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(async () => { box.querySelector('form.ai-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  // The list loads with the first suggestion. Nobody keeps what they could not see yet.
  await settle();
  await vi.waitFor(() => expect(box.querySelector('.change-rows')).toBeTruthy(), { timeout: 5000 });
  await settle();
  const rows = [...box.querySelectorAll('.change-rows > li')].map((one) => one.textContent);
  expect(rows).toHaveLength(2);
  expect(rows[1]).toContain('Shoulder of lamb · Price');
  expect(rows[1]).toContain('€28');
  expect(rows[1]).toContain('€82');
  // Before the button that keeps it, for whoever cannot see the page behind the panel.
  const [list, keep] = [box.querySelector('.change-rows')!, box.querySelector('.ai-actions button')!];
  expect(list.compareDocumentPosition(keep) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await vi.waitFor(() => expect(shown).not.toEqual([]));
  const [root, marks] = shown.at(-1)!;
  expect(JSON.stringify(root)).toContain('\uE001');
  expect(marks).toEqual(expect.arrayContaining(['h', 'b2']));
  const drop = [...box.querySelectorAll<HTMLElement>('.ai-actions button')].at(-1)!;
  drop.focus();
  await act(async () => drop.click());
  await vi.waitFor(() => expect(document.activeElement === box.querySelector('textarea')).toBe(true));
});
