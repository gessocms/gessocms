// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Choices, Job, Plan } from './api';
import { Review } from './Review';

const choices: Choices = {
  collections: {}, fields: {}, on_conflict: 'rename', pages: true, redirects: true, layouts: true,
  start_page: false, known: 'skip', menu: true, schedule: true, publish: 'as_before', skip_hosts: [], people: {},
  kinds: {}, names: {}, public: [], look: false, forms: true, decisions: {},
};
const totals = (total: number) => ({ total, public: total, renamed: 0, reused: 0, known: 0, skipped: 0 });
const plan: Plan = {
  site: { title: 'Harbour', description: '', url: null },
  counts: { items: 2, pages: 1, published: 3 },
  choices,
  collections: [{
    source: 'posts', name: 'Posts', singular: 'Post', is_silent: false, kind: 'posts', target: { new: 'posts' }, route: 'blog', counts: totals(2), missing_required: [],
    samples: [{ title: 'Oak', address: '/blog/oak/', status: 'published', action: 'create' }],
    fields: [{ source: 'title', name: 'Title', kind: 'text', filled: 2, target: { new: { key: 'title' } }, sample: 'Oak', options: [], kinds: ['text'], misfits: 0, can_date: false }],
  }],
  site_collections: [{ key: 'news', name: 'News', route: null, fields: [] }],
  pages: { counts: totals(1), list: [] },
  lists: [{ collection: 'posts', path: 'blog', place: 'new' }],
  menu: { can: false, reason: null, is_first: false, name: null, links: [], left_out: [] },
  look: { can: false, reason: null, colours: [], fonts: [], sizes: 0 }, forms: { total: 0, list: [], reason: null }, decisions: { total: 0, list: [] },
  known: null, aside: { total: 0, list: [] }, scheduled: 0,
  home: null, can_start: false, front: false, site_front: null,
  conflicts: { total: 0, list: [] }, redirects: { total: 0, list: [] }, feeds_wait: 0, lost: { total: 0, list: [] },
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
  expect(box.textContent).toContain('21 items and pages of this export came in with the import of');
  expect(box.textContent).toContain('3 comments by visitors');
  expect(box.textContent).toContain('and a list of Posts at /blog/');
  expect(box.textContent).toContain('makes room for what was public at the same address: /about/');
  expect(box.querySelector('.import-menu ul')!.textContent).toBe('About');
  expect(box.textContent).toContain('Shop leads nowhere on this site');
  await pick('Import them once more');
  await pick('Set up a header');
  await pick('Publish 2 items later');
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

it('lets a person say what a spreadsheet leaves open', async () => {
  const [posts] = plan.collections;
  const field = { ...posts!.fields[0]!, options: [], misfits: 0, can_date: false };
  const sheet = {
    ...plan, pages: { counts: { ...totals(1), public: 0 }, list: [] },
    collections: [
      { ...posts!, source: 'rows', name: 'Rows', singular: 'Row', is_silent: true, kind: 'other' as const, counts: { ...totals(3), public: 0 }, fields: [
        { ...field, source: 'day', name: 'Day', kind: 'date', kinds: ['date', 'text'], can_date: true, target: 'published' as const },
        { ...field, source: 'price', name: 'Price', kind: 'text', kinds: ['text', 'number'], misfits: 1, target: { new: { key: 'price' } } },
      ] },
      // Tags are always public.
      { ...posts!, source: 'tags', name: 'Tags', kind: 'terms' as const, counts: totals(2) },
    ],
  };
  server(sheet);
  await show();
  expect(box.textContent).toContain('The file does not say what was public');
  expect(box.textContent).toContain('1 value does not fit there and is left out');
  const select = (name: string) => box.querySelector<HTMLSelectElement>(`select[aria-label="${name}"]`);
  expect(select('Where Day goes')!.value).toBe('published');
  expect(select('Where Price goes')!.querySelector('[value=published]')).toBeNull();
  expect(select('Type of Day')).toBeNull();
  const set = (control: HTMLSelectElement | HTMLInputElement, value: string) => act(() => {
    control.value = value;
    control.dispatchEvent(new Event('input', { bubbles: true }));
    control.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await set(select('Type of Price')!, 'number');
  await pick('items of Rows were public');
  await set([...box.querySelectorAll('label')].find((l) => l.textContent === 'Name of one item')!.querySelector('input')!, 'Stool');
  await sent[0]!.answer(200, { ...sheet, choices: sent[0]!.body });
  expect(sent[1]!.body).toMatchObject({
    kinds: { rows: { price: 'number' } }, public: ['rows'], names: { rows: { name: '', singular: 'Stool' } },
  });
});

it('says why everything becomes a draft', async () => {
  server({ ...plan, publish: { allowed: false, reason: 'approval' } });
  await show();
  expect(box.textContent).toContain('asks for approval');
  expect(box.querySelector('input[name=import-publish]')).toBeNull();
});

it('shows the look, the forms and what is different at one location, and asks about each', async () => {
  const one = (id: string, place_name: string, what: string, kind: 'service' | 'price', own = '', common = '') =>
    ({ id, place_name, what, kind, own, common, answer: 'own' as const });
  server({
    ...plan,
    look: { can: true, reason: null, colours: ['#0a5', '#fff'], fonts: ['Lora'], sizes: 3 },
    forms: { total: 1, reason: null, list: [{ title: 'Order bread', fields: 4, uses: 2 }] },
    decisions: { total: 3, list: [
      one('d1', 'Denver', 'Braces', 'service'), one('d2', 'Tucson', 'Braces', 'service'), one('d3', 'Seattle', 'Cleaning', 'price', '$140', '$120'),
    ] },
  });
  await show();
  expect(box.querySelectorAll('.import-look li')).toHaveLength(2);
  expect(box.textContent).toContain('Fonts: Lora.');
  expect(box.textContent).toContain('4 questions · 2 places');
  expect(box.textContent).toContain('3 things are different at one location');
  const groups = [...box.querySelectorAll('details')].map((d) => d.querySelector('summary')!.textContent);
  expect(groups).toContain('Braces is not offered (2)');
  expect(box.textContent).toContain('$140The others: $120');
  await pick('Take over the colors');
  await pick('Make 1 form here');
  await sent[0]!.answer(200, { ...plan, choices: sent[0]!.body });
  expect(sent[1]!.body).toMatchObject({ look: true, forms: false });
});

it('answers one question about a location, or all of them', async () => {
  const decisions = { total: 2, list: ['d1', 'd2'].map((id) => ({ id, place_name: id, what: 'Braces', kind: 'service' as const, own: '', common: '', answer: 'own' as const })) };
  server({ ...plan, decisions });
  await show();
  const button = (name: string) => [...box.querySelectorAll('button')].find((b) => b.textContent === name)!;
  expect(button('Keep all as they are').disabled).toBe(true);
  await act(() => button('All like the others').click());
  expect(sent[0]!.body.decisions).toEqual({ d1: 'common', d2: 'common' });
  await sent[0]!.answer(200, { ...plan, decisions, choices: sent[0]!.body });
  const select = box.querySelector<HTMLSelectElement>('.import-decisions select')!;
  await act(() => { select.value = 'own'; select.dispatchEvent(new Event('change', { bubbles: true })); });
  expect(sent[1]!.body.decisions).toEqual({ d1: 'own', d2: 'common' });
});

it('names the categories that go online too, and the feeds that wait', async () => {
  const [posts] = plan.collections;
  server({
    ...plan, feeds_wait: 4, redirects: { total: 9, list: [{ from: '/feed', to: 'blog/feed.xml' }, { from: '/?p=4', to: 'blog/oak' }] },
    collections: [posts, { ...posts, source: 'category', name: 'Categories', kind: 'terms', target: { new: 'categories' }, counts: totals(2) }],
  });
  await show();
  expect(box.textContent).toContain('5 items and pages go online when the import is done.');
  expect(box.textContent).toContain('The number includes 2 pages for categories, tags and authors.');
  expect(box.textContent).toContain('4 of them are for feeds. They work once your site has its web address.');
  expect([...box.querySelectorAll('.import-list small')].map((to) => to.textContent)).toEqual(expect.arrayContaining(['→ /blog/feed.xml', '→ /blog/oak/']));
});
