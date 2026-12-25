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
