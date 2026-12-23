// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Choices, Job, Plan } from './api';
import { Review } from './Review';

const choices: Choices = {
  collections: {}, fields: {}, on_conflict: 'rename', pages: true, redirects: true, layouts: true,
  start_page: false, known: 'skip', menu: true, schedule: true, publish: 'as_before', skip_hosts: [], people: {},
};
const totals = (total: number) => ({ total, public: total, renamed: 0, reused: 0, known: 0, skipped: 0 });
const plan: Plan = {
  site: { title: 'Harbour', description: '', url: null },
  counts: { items: 2, pages: 1, published: 3 },
  choices,
  collections: [{
    source: 'posts', name: 'Posts', kind: 'posts', target: { new: 'posts' }, route: 'blog', counts: totals(2), missing_required: [],
    samples: [{ title: 'Oak', address: '/blog/oak/', status: 'published', action: 'create' }],
    fields: [{ source: 'title', name: 'Title', kind: 'text', filled: 2, target: { new: { key: 'title' } }, sample: 'Oak', options: [] }],
  }],
  site_collections: [{ key: 'news', name: 'News', route: null, fields: [] }],
  pages: { counts: totals(1), list: [] },
  lists: [{ collection: 'posts', path: 'blog', place: 'new' }],
  menu: { can: false, reason: null, is_first: false, name: null, links: [], left_out: [] },
  known: null, aside: { total: 0, list: [] }, scheduled: 0,
  home: null, can_start: false, front: false, site_front: null,
  conflicts: { total: 0, list: [] }, redirects: { total: 0, list: [] }, lost: { total: 0, list: [] },
  links: { updated: 0, broken: 0, list: [] },
  files: { total: 0, download: 0, unused: 0, hosts: [] },
  people: [], members: [], menus: [], comments: { total: 0, approved: 0 }, notes: [],
  publish: { allowed: true, reason: null }, problems: [],
};
const job = { id: 'j1', state: 'review' } as Job;

let box: HTMLElement;
let sent: { body: Choices; answer: (status: number, body: unknown) => Promise<void> }[];
const settle = () => act(async () => { await new Promise((done) => setTimeout(done)); });

/** Answers the plan at once. Changes wait until the test answers them. */
function server(first: Plan = plan) {
  sent = [];
  vi.stubGlobal('fetch', vi.fn((_url: string, init?: RequestInit) => {
    if (init?.method !== 'PUT') return Promise.resolve(new Response(JSON.stringify(first)));
    return new Promise<Response>((resolve) => sent.push({
      body: JSON.parse(String(init.body)) as Choices,
      answer: async (status, body) => { resolve(new Response(JSON.stringify(body), { status })); await settle(); },
    }));
  }));
}
async function show(started = vi.fn()) {
  await act(() => render(<Review job={job} started={started} />, box));
  await settle();
}
const start = () => [...box.querySelectorAll('button')].find((b) => b.textContent === 'Start the import')!;
const pick = (name: string) => act(() => [...box.querySelectorAll('label')].find((l) => l.textContent!.includes(name))!.querySelector('input')!.click());

beforeEach(() => { box = document.body.appendChild(document.createElement('div')); });
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

it('shows what was found and where it goes', async () => {
  server();
  await show();
  expect(box.textContent).toContain('2 posts and 1 page');
  expect(box.querySelector<HTMLSelectElement>('.import-collection select')!.value).toBe('new');
  expect(start().disabled).toBe(false);
});

it('sends one change at a time, ends with the last one, and waits with the start', async () => {
  server();
  await show();
  await pick('as drafts');
  await pick('Import 1 page');
  await pick('Import 1 page');
  await pick('Make a layout');
  expect(sent).toHaveLength(1);
  expect(sent[0]!.body.publish).toBe('drafts');
  expect(start().disabled).toBe(true);
  await sent[0]!.answer(200, { ...plan, choices: sent[0]!.body });
  // Those in between never reach the server.
  expect(sent).toHaveLength(2);
  expect(sent[1]!.body).toMatchObject({ publish: 'drafts', pages: true, layouts: false });
  expect(start().disabled).toBe(true);
  await sent[1]!.answer(200, { ...plan, choices: sent[1]!.body });
  expect(start().disabled).toBe(false);
});

it('goes back to what the server has when a change is refused', async () => {
  server();
  await show();
  await pick('as drafts');
  await sent[0]!.answer(409, { message: 'This import has started already.' });
  expect(box.querySelector('[role=alert]')!.textContent).toBe('This import has started already.');
  expect(box.querySelector<HTMLInputElement>('input[name=import-publish]:checked')!.closest('label')!.textContent).toContain('Publish what was public');
});

it('cannot start what the site has no room for', async () => {
  server({ ...plan, problems: ['With these choices there is nothing to import.'] });
  await show();
  expect(start().disabled).toBe(true);
  expect(box.querySelector('.import-start [role=alert]')!.textContent).toContain('nothing to import');
});

it('asks about what is here already, the menu and planned entries', async () => {
  server({
    ...plan, known: { entries: 21, at: Date.UTC(2026, 11, 20, 12) }, scheduled: 2, comments: { total: 3, approved: 3 },
    aside: { total: 1, list: ['about'] },
    menu: { can: true, reason: null, is_first: true, name: 'Main', links: [{ label: 'About', href: '/about/', depth: 0 }], left_out: ['Shop'] },
  });
  await show();
  expect(box.textContent).toContain('21 entries and pages of this export came in with the import of');
  expect(box.textContent).toContain('3 comments by visitors');
  expect(box.textContent).toContain('and a list of Posts at /blog/');
  expect(box.textContent).toContain('makes room for what was public at the same address: /about/');
  expect(box.querySelector('.import-menu ul')!.textContent).toBe('About');
  expect(box.textContent).toContain('Shop leads nowhere on this site');
  await pick('Import them once more');
  await pick('Set up a header');
  await pick('Publish 2 entries later');
  await sent[0]!.answer(200, { ...plan, choices: sent[0]!.body });
  expect(sent[1]!.body).toMatchObject({ known: 'copy', menu: false, schedule: false });
});

it('leaves the menu alone where people approve what goes online', async () => {
  const menu = { can: false, reason: 'approval' as const, is_first: false, name: 'Main', links: [{ label: 'About', href: '/about/', depth: 0 }], left_out: [] };
  server({ ...plan, menu });
  await show();
  expect(box.textContent).toContain('the import does not touch its menu');
  expect(box.querySelector('.import-menu')).toBeNull();
});

it('says why everything becomes a draft', async () => {
  server({ ...plan, publish: { allowed: false, reason: 'approval' } });
  await show();
  expect(box.textContent).toContain('asks for approval');
  expect(box.querySelector('input[name=import-publish]')).toBeNull();
});
