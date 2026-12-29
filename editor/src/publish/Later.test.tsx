// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { NEW } from '../state/standing';
import { Later, LaterDialog } from './Later';

const ask = vi.hoisted(() => vi.fn());
vi.mock('../pages/ApprovalDialog', () => ({ askForApproval: ask }));
const host = document.createElement('div');
let asked: [string, unknown][] = [];
let end: object | null = null;
let open: object[] = [];
const settle = () => act(async () => { for (let i = 0; i < 6; i++) await new Promise((done) => setTimeout(done)); });
const press = async (name: string) => {
  await act(() => [...host.querySelectorAll('button')].find((el) => el.textContent === name)!.click());
  await settle();
};
const type = (field: HTMLInputElement, value: string) => act(() => {
  field.value = value;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
});
const show = async (more: object = {}) => {
  await act(() => render(<Later kind="page" id="p" siteId="s" standing={{ ...NEW, public: true, pending: 'none', ...more }} flush={async () => {}} changed={() => {}} />, host));
  await settle();
};

beforeEach(() => {
  Element.prototype.scrollIntoView ??= () => {};
  document.body.append(host);
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  asked = [];
  end = null;
  open = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) : undefined;
    if (init?.method && init.method !== 'GET') asked.push([`${init.method} ${url}`, body]);
    if (url.endsWith('/sites')) return Response.json({ sites: [{ timeZone: 'UTC' }] });
    if (url.includes('/end')) {
      if (init?.method === 'POST') end = { endAt: body.endAt, status: 'pending', reason: null, by: 'Ana', you: true };
      if (init?.method === 'DELETE') return new Response(null, { status: 204 });
      return Response.json(end);
    }
    if (url.endsWith('/checks')) return Response.json({ standing: { ...NEW, public: true, pending: 'none' }, release: null });
    if (url.endsWith('/releases') && init?.method === 'POST') return Response.json({ id: 'r', name: body.name });
    if (url.endsWith('/releases')) return Response.json({ releases: open, canEdit: true });
    return Response.json({});
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('sets a day to go offline, and names the one it knew when that is taken back', async () => {
  await show();
  await type(host.querySelector<HTMLInputElement>('input[type=datetime-local]')!, '2099-05-04T18:00');
  await press('Take it offline then');
  const [, body] = asked[0]!;
  expect(body).toMatchObject({ known: null });
  expect(Date.parse((body as { endAt: string }).endAt)).toBe(Date.UTC(2099, 4, 4, 18));
  expect(host.querySelector('[role=status]')!.textContent).toContain('Goes offline');
  await press('Leave it online');
  expect(asked[1]![0]).toMatch(/^DELETE \/api\/editor\/pages\/p\/end\?known=2099-05-04/);
  expect(host.textContent).not.toContain('Leave it online');
});

it('sends no day that is over', async () => {
  await show();
  await type(host.querySelector<HTMLInputElement>('input[type=datetime-local]')!, '2020-05-04T18:00');
  await press('Take it offline then');
  expect(asked).toEqual([]);
  expect(host.textContent).toContain('Choose a time that is still to come.');
});

it('puts a draft into a new release, and what is only online there to go offline', async () => {
  await show({ public: false, pending: 'draft' });
  await type(host.querySelector<HTMLInputElement>('input[maxlength="100"]')!, 'Autumn');
  await press('Put it in');
  expect(asked).toEqual([['POST /api/editor/sites/s/releases', { name: 'Autumn' }], ['POST /api/editor/releases/r/entries', { drafts: ['p'] }]]);
  expect(host.querySelector('a[href="?release=r"]')!.textContent).toBe('Autumn');

  render(null, host);
  asked = [];
  open = [{ id: 'r2', name: 'Winter', state: 'open', review: 'none', publishAt: null, entries: 0 }];
  await show();
  await press('Put it in');
  expect(asked).toEqual([['POST /api/editor/releases/r2/entries', { change: { kind: 'unpublish', id: 'p' } }]]);
});

it('lets whoever only writes ask for the day, with the same change that would be made', async () => {
  globalThis.__gesso!.permissions = ['edit'];
  await show();
  await type(host.querySelector<HTMLInputElement>('input[type=datetime-local]')!, '2099-05-04T18:00');
  await press('Take it offline then');
  await vi.waitFor(() => expect(ask).toHaveBeenCalled());
  expect(asked).toEqual([]);
  const { sent, ...change } = ask.mock.calls[0][0];
  expect(change).toEqual({ siteId: 's', kind: 'page.end', targetId: 'p', change: { endAt: '2099-05-04T18:00:00Z', known: null } });
  // It says that it is on its way, though nothing is planned yet.
  await act(() => sent());
  expect(host.textContent).toContain('Sent for review: goes offline');
});

it('gives an end, or a place in a release, to something that has nothing to publish', async () => {
  // As a browser does it: the first button gets the focus.
  HTMLDialogElement.prototype.showModal = function () { this.open = true; this.querySelector('button')!.focus(); };
  HTMLDialogElement.prototype.close = () => {};
  const changed = vi.fn();
  await act(() => render(<LaterDialog kind="item" id="p" siteId="s" title="Easter opening hours" flush={async () => {}} changed={changed} close={() => {}} />, host));
  await settle();
  await vi.waitFor(() => expect(host.textContent).not.toContain('Loading'));
  expect(host.querySelector('dialog')!.getAttribute('aria-label')).toBe('End date and release');
  expect(host.textContent).toContain('Easter opening hours');
  expect(host.textContent).toContain('It is online. The release can take it offline.');
  expect(document.activeElement).toBe(host.querySelector('input[type=datetime-local]'));
  await type(host.querySelector<HTMLInputElement>('input[type=datetime-local]')!, '2099-05-04T18:00');
  await press('Take it offline then');
  expect(asked[0]![0]).toBe('POST /api/editor/items/p/end');
  expect(changed).toHaveBeenCalled();
});
