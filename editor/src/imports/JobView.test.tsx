// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Job, Progress } from './api';
import { JobView } from './JobView';
import { DESK } from '../pages/deskChanged';

const page: Progress = { step: 'page', total: 1, pending: 0, done: 1, reused: 0, skipped: 0, failed: 0, undone: 0, to_publish: 0, published: 0 };
const nothing = { run: false, cancel: false, resume: false, skip_missing: false, fetch_again: false, publish: false, undo: false, delete: false };
const job = (part: Partial<Job>): Job => ({
  id: 'j1', source: 'oak.xml', format: 'WordPress', state: 'done', is_undo: false, is_feed: false, problem: null,
  created_at: 0, started_at: 1, by: 'Ada', progress: [page], can: nothing, ...part,
} as Job);
const report = { site: '', site_url: null, menu: null, drafts_because: null, notes: [], lost: [], links: { updated: 0, broken: 0, list: [] }, comments: { total: 0, approved: 0 }, menus: [], unused_files: 0 };
const entry = { seq: 1, step: 'page', title: 'About', source: 'about', outcome: 'done', live: false, detail: '/about/ was taken.', id: 'p1', collection_id: null };

let box: HTMLElement;
let calls: string[];
let bodies: unknown[];
const settle = () => act(async () => { await new Promise((done) => setTimeout(done)); });
const button = (name: string, from: ParentNode = document) =>
  [...from.querySelectorAll('button')].find((b) => b.textContent === name);

async function show(now: Job, answers: Record<string, [number, unknown]> = {}) {
  calls = [];
  bodies = [];
  vi.stubGlobal('fetch', vi.fn((url: string, init?: RequestInit) => {
    const call = `${init?.method ?? 'GET'} ${url.replace('/api/editor/imports/j1', '').replace(/\?.*/, '')}`;
    calls.push(call);
    if (typeof init?.body === 'string') bodies.push(JSON.parse(init.body));
    const [status, body] = answers[call] ?? (call.endsWith('/report') ? [200, report]
      : call.endsWith('/entries') ? [200, { total: 1, next: null, entries: [entry] }] : [200, now]);
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  }));
  await act(() => render(<JobView id="j1" siteId="s1" />, box));
  await settle();
  // The report is asked for once the job is known.
  await settle();
}

beforeEach(() => {
  vi.stubGlobal('__gesso', { permissions: ['edit', 'manageSchema', 'delete'] });
  box = document.body.appendChild(document.createElement('div'));
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

it('names what stands in the way of taking an import back', async () => {
  await show(job({ can: { ...nothing, undo: true } }), {
    'POST /undo': [409, {
      error: 'undo_blocked', message: 'People have worked with this import since.', total: 3,
      blockers: [{ reason: 'edited', kind: 'page', id: 'p1', title: 'About', trashed: true }],
    }],
  });
  await act(() => button('Take this import back…')!.click());
  expect(calls).not.toContain('POST /undo');
  await act(() => button('Take it back')!.click());
  await settle();
  const text = document.querySelector('dialog, [role=dialog]')!.textContent;
  expect(text).toContain('People have worked with this import since.');
  expect(text).toContain('changed since the import, in the trash');
  expect(text).toContain('And 2 more.');
  expect(document.querySelector('dialog a, [role=dialog] a')!.getAttribute('href')).toBe('?page=p1');
});

it('says what head office said about it since', async () => {
  await show(job({ can: { ...nothing, undo: true } }), {
    'POST /undo': [409, {
      error: 'undo_blocked', message: 'People have worked with this import since.', total: 3,
      blockers: [{ reason: 'said', kind: 'change', id: 'c1', title: 'Easter hours' }, { reason: 'offered', kind: 'item', id: 'i1', title: 'Repair' }, { reason: 'rules', kind: 'collection', id: 'k1', title: 'Services' }],
    }],
  });
  await act(() => button('Take this import back…')!.click());
  await act(() => button('Take it back')!.click());
  await settle();
  const dialog = document.querySelector('dialog, [role=dialog]')!;
  expect(dialog.textContent).not.toContain('undefined');
  expect(dialog.textContent).toContain('is used by a change for many locations');
  expect([...dialog.querySelectorAll('a')].map((one) => [one.textContent, one.getAttribute('href')])).toEqual([
    ['Easter hours', '?tab=Locations&view=changes'], ['Repair', '?item=i1'], ['Services', '?tab=Locations'],
  ]);
});

it('asks for the same again when somebody goes on with taking it back', async () => {
  const stopped = job({ state: 'cancelled', is_undo: true, can: { ...nothing, resume: true } });
  await show(stopped, {
    'POST /resume': [409, {
      error: 'undo_blocked', message: 'People have worked with this import since.', total: 2,
      blockers: [
        { reason: 'published', kind: 'item', id: 'i1', title: 'Oak', trashed: false },
        { reason: 'discussed', kind: 'item', id: 'i2', title: 'Elm', trashed: false },
      ],
    }],
  });
  await act(() => button('Go on')!.click());
  await settle();
  const text = document.querySelector('dialog, [role=dialog]')!.textContent;
  expect(text).toContain('published or scheduled by hand');
  expect(text).toContain('has comments or a review');

  await show(stopped, { 'POST /resume': [409, { error: 'approval_required', message: 'This needs approval.' }] });
  await act(() => button('Go on')!.click());
  await vi.waitFor(() => expect(document.querySelector('.approval-dialog')?.textContent).toContain('Approval required'));
  await act(() => document.querySelector<HTMLElement>('.approval-dialog button')!.click());
});

it('does not ask an old site for what was in the export', async () => {
  vi.stubGlobal('__gesso', { permissions: ['edit'] });
  const next = { needs_address: false, drafts: 0, needs_approval: false, planned: 0, has_menu: true, hidden: [] };
  const file: Progress = { ...page, step: 'file', done: 0, failed: 3, away: 1, total: 3 };
  await show(job({ progress: [page, file], can: { ...nothing, fetch_again: true }, next }), { 'GET /report': [200, report] });
  const rows = [...box.querySelectorAll('.import-next li')].map((row) => row.textContent);
  expect(rows.find((row) => row?.includes('2 files of the export did not come in'))).not.toMatch(/old site|Try again/);
  expect(rows.find((row) => row?.includes('1 file is missing'))).toContain('Try again');
});

it('lists what is left to do, each with its button', async () => {
  vi.stubGlobal('__gesso', { permissions: ['edit', 'publish', 'manageSchema', 'manageSettings', 'delete'] });
  const file: Progress = { ...page, step: 'file', done: 0, failed: 2, away: 2, total: 2 };
  const now = job({
    progress: [page, file], can: { ...nothing, fetch_again: true, publish: true },
    next: { needs_address: true, drafts: 4, needs_approval: false, planned: 1, has_menu: false, hidden: [] },
  });
  const running = job({ state: 'running', progress: [page, { ...file, failed: 0, pending: 2 }] });
  await show(now, { 'GET /report': [200, { ...report, site_url: 'http://marsh.example/' }], 'POST /files': [200, running] });
  const next = box.querySelector('.import-next')!;
  expect(next.querySelector<HTMLInputElement>('input')!.value).toBe('https://marsh.example');
  expect(next.textContent).toContain('2 files are missing');
  expect(next.textContent).toContain('4 items and pages were public or planned at the old site');
  expect(next.textContent).toContain('1 item goes online by itself');
  expect(next.textContent).toContain('Add a menu');
  expect(button('Publish all 4', next)).toBeTruthy();
  await act(() => button('Try again', next)!.click());
  await settle();
  expect(calls).toContain('POST /files');
  expect(box.querySelector('.import-now')!.textContent).toContain('Pictures and files');
});

it('names the entries that came without a title', async () => {
  const items: Progress = { ...page, step: 'item', total: 9, done: 9, published: 8 };
  const place = { kind: 'item', id: 'i4', title: 'Item line 4' };
  const note = { kind: 'visibility', name: 'untitled', detail: 'The file has no title for it.', count: 1, items: [place] };
  await show(job({ progress: [items] }), { 'GET /report': [200, { ...report, notes: [note] }] });
  expect(box.querySelector('.settings-card')!.textContent).toContain('1 item has no title in the file and came in as a draft: Item line 4.');
  expect(box.querySelector('.import-notes h3')!.textContent).toBe('Without a title');
  expect(box.querySelector('.import-notes a')!.getAttribute('href')).toBe('?item=i4');
});

it('says what visitors do not find yet, and publishes it', async () => {
  vi.stubGlobal('__gesso', { permissions: ['edit', 'publish', 'manageSchema'] });
  const items: Progress = { ...page, step: 'item', total: 9, done: 9, published: 9 };
  const file: Progress = { ...page, step: 'file', done: 0, failed: 22, total: 22 };
  const next = { needs_address: false, drafts: 0, needs_approval: false, planned: 0, has_menu: true, hidden: [{ id: 'b1', title: 'Blog', path: 'blog' }] };
  const publish = 'POST /api/editor/pages/b1/publish';
  const checks = { seen: '1.0.0.0', path: '/blog/', findings: [], drafts: [], waiting: [] };
  await show(job({ progress: [file, items], next }), { 'GET /api/editor/pages/b1/checks': [200, checks], [publish]: [200, { publishedAt: 1, changed: true }] });
  expect(box.textContent).toContain('Visitors do not find everything yet');
  // Many missing files are one line until somebody opens it.
  expect([...box.querySelectorAll('.import-fold')].map((fold) => [fold.querySelector('summary')!.textContent, (fold as HTMLDetailsElement).open]))
    .toEqual([['Pictures and files: 22', false]]);
  const step = box.querySelector('.import-next')!;
  expect(step.textContent).toContain('Publish the page /blog/');
  expect(step.querySelector('a')!.getAttribute('href')).toBe('?page=b1');
  const asked = calls.filter((call) => call === 'GET ').length;
  await act(() => button('Publish it', step)!.click());
  await settle();
  expect(calls).toContain(publish);
  expect(bodies.at(-1)).toEqual({ seen: '1.0.0.0' });
  expect(calls.filter((call) => call === 'GET ').length).toBe(asked + 1);
});

it('asks about the drafts that a page leads on to', async () => {
  vi.stubGlobal('__gesso', { permissions: ['edit', 'publish', 'manageSchema'] });
  const items: Progress = { ...page, step: 'item', total: 9, done: 9, published: 9 };
  const next = { needs_address: false, drafts: 0, needs_approval: false, planned: 0, has_menu: true, hidden: [{ id: 'h1', title: 'Home', path: '' }] };
  const blog = { id: 'b1', seen: 'b1.1', title: 'Blog', kind: 'page', path: '/blog/', suggested: true, ready: true, findings: [] };
  const other = { id: 'p9', title: 'Prices', kind: 'page', path: '/prices/', suggested: false, ready: true, findings: [] };
  const publish = 'POST /api/editor/pages/h1/publish';
  await show(job({ progress: [items], next }), {
    'GET /api/editor/pages/h1/checks': [200, { seen: '1.0.0.0', path: '/', findings: [], drafts: [blog, other], waiting: [{ name: 'Ben', agent: false, edits: 2, at: 1 }] }],
    [publish]: [200, { publishedAt: 1, changed: true }],
  });
  await act(() => button('Publish it', box)!.click());
  await settle();
  expect(calls).not.toContain(publish);
  const dialog = document.querySelector('dialog')!;
  expect(dialog.textContent).toContain('Publish the start page?');
  expect(dialog.textContent).toContain('Also goes online: changes by Ben.');
  expect([...dialog.querySelectorAll('input')].map((input) => input.checked)).toEqual([true, false]);
  await act(() => button('Publish', dialog)!.click());
  await settle();
  expect(calls).toContain(publish);
  expect(bodies.at(-1)).toEqual({ seen: '1.0.0.0', with: [{ id: 'b1', seen: 'b1.1' }] });
});

it('says who can do the rest', async () => {
  await show(job({ next: { needs_address: true, drafts: 1, needs_approval: true, planned: 0, has_menu: true, hidden: [] } }));
  const next = box.querySelector('.import-next')!;
  expect(next.querySelector('input, button')).toBeNull();
  expect(next.textContent).toContain('Ask an owner to add it');
  expect(next.textContent).toContain('send them for review');
});

it('offers to go on, and links to nothing that is not made yet', async () => {
  await show(job({ state: 'cancelled', can: { ...nothing, resume: true, skip_missing: true, undo: true } }));
  expect(button('Go on')).toBeTruthy();
  expect(button('Go on without the missing files')).toBeTruthy();
  expect(box.textContent).toContain('You stopped this import.');
  expect(box.textContent).not.toContain('Worth a look');
  render(null, box);
  await show(job({ state: 'done' }));
  expect(box.textContent).toContain('Worth a look');
  expect(button('Go on')).toBeUndefined();
});

it('does not offer to start an import whose file is gone', async () => {
  const review = job({ state: 'review', started_at: null, can: { ...nothing, delete: true } });
  await show(review);
  expect(box.querySelector('[role=alert]')!.textContent).toContain('choose the file again');
  expect(button('Start the import')).toBeUndefined();
  expect(button('Throw this file away')).toBeDefined();
  expect(calls).not.toContain('GET /plan');
});

it('has the menu read again what there is, once an import ends', async () => {
  const asks = vi.fn();
  addEventListener(DESK, asks);
  const answers: Record<string, [number, unknown]> = { 'GET ': [200, job({ state: 'running' })] };
  await show(job({}), answers);
  expect(box.querySelector('.import-steps')).not.toBeNull();
  expect(asks).not.toHaveBeenCalled();
  answers['GET '] = [200, job({})];
  // It asks once a second how far the server is.
  await vi.waitFor(() => expect(asks).toHaveBeenCalled(), { timeout: 3000 });
  removeEventListener(DESK, asks);
});

it('says that everything is here only when no list below names a difference', async () => {
  const headline = async (part: object) => {
    await show(job({}), { 'GET /report': [200, { ...report, ...part }] });
    const said = box.querySelector('h2')!.textContent;
    render(null, box);
    return said;
  };
  expect(await headline({})).toBe('Everything is here');
  for (const part of [
    { lost: [{ what: 'Plugin blocks', count: 1, pages: [] }] },
    { notes: [{ kind: 'x', count: 1, items: [{ title: 'About', detail: '' }] }] },
    { links: { updated: 0, broken: 1, list: [{ page: 'About', url: '/gone' }] } },
    { comments: { total: 2, approved: 2 } },
    { unused_files: 1 },
  ]) expect(await headline(part), JSON.stringify(part)).not.toContain('Everything is here');
});
