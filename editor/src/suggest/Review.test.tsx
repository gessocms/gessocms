// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Review } from './Review';
import type { Doc, Suggestion } from './model';

const standing = { public: true, pending: 'none', goesLiveAt: null, review: null, unreadBy: null } as const;
const doc = (id: string, more: Partial<Doc> = {}): Doc => ({
  id, kind: 'page', title: id, address: '/' + id, status: 'proposed', draft: false, since: null, clashes: [], rest: true, edited: true, revision: 3, parts: [], problems: [], standing, changes: 1, still: false, others: [], approval: false, ...more,
});
const clash = { node: 'h', field: 'text', gone: false, old: 'old', suggested: 'by the app', current: 'by Ana' };
const suggestion = (more: Partial<Suggestion> = {}): Suggestion => ({
  id: 'ch_1', app: 'Claude', note: 'New prices', state: 'open', yours: true, seen: 'v1', docs: [doc('prices'), doc('contact', { clashes: [clash], since: 'Ana', rest: false })],
  outside: [{ what: 'picture', url: 'https://pics.test/a.png?w=draft', of: 'prices' }], replies: [], can: { decide: true, publish: true, reply: true, undo: false, reopen: false },
  createdAt: Date.now(), updatedAt: Date.now(), expiresAt: Date.now() + 1e9, ...more,
} as Suggestion);

let answer: () => Response;
/** What publishing would say about a page, by its id. */
let checks: Record<string, object> = {};
let asked: [string, unknown][] = [];
const host = document.createElement('div');
const page = (text: string) => ({ title: 'x', slug: 'x', metadata: {}, root: { id: 'p', kind: 'page', props: {}, children: [{ id: 'h', kind: 'heading', props: { text }, children: [] }] } });
const settle = () => act(async () => { for (let i = 0; i < 5; i++) await new Promise((done) => setTimeout(done)); });
const names = () => [...host.querySelectorAll('button')].map((el) => el.getAttribute('aria-label') ?? el.textContent);
const press = async (name: string) => {
  await act(() => [...host.querySelectorAll('button')].find((el) => el.textContent === name)!.click());
  await settle();
};
const show = async (first: Suggestion) => {
  answer = () => Response.json(first);
  await act(() => render(<Review siteId="s" id="ch_1" collections={[]} />, host));
  await settle();
};

beforeEach(() => {
  document.body.append(host);
  globalThis.__gesso!.permissions = ['edit', 'publish', 'comment'];
  asked = [];
  checks = {};
  // Every card is in sight.
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private seen: (entries: { isIntersecting: boolean }[]) => void) {}
    observe() { this.seen([{ isIntersecting: true }]); }
    disconnect() {}
  });
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url}`, init?.body ? JSON.parse(init.body as string) : undefined]);
    const of = /\/of\/(\w+)\/checks/.exec(url)?.[1];
    if (of) return Response.json({ seen: 's', findings: [], drafts: [], standing, waiting: [], review: false, atOnce: true, ...checks[of] });
    if (url.includes('/of/')) return Response.json({ before: page('€4'), after: page('€5'), fields: null, refs: [], media: [], revision: 3 });
    return answer();
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('says who asked and where it leads before anything else, and asks nobody for the picture', async () => {
  await show(suggestion());
  await vi.waitFor(() => expect(host.textContent).toContain('With the suggestion'));
  const text = host.textContent!;
  expect(host.querySelector('h1')!.textContent).toBe('New prices');
  const order = ['Suggested by Claude', 'You asked for this in Claude.', 'Nothing has changed on your site yet.', 'https://pics.test/a.png?w=draft', '/prices', 'Now', 'With the suggestion'].map((part) => text.indexOf(part));
  expect(order.every((at, i) => at >= 0 && at > (order[i - 1] ?? -1))).toBe(true);
  expect(host.querySelector('img, iframe')).toBeNull();
  expect(asked.every(([url]) => url.startsWith('GET /api/editor/sites/s/changes/ch_1'))).toBe(true);
});

it('leaves the text of a person alone when all of it is kept', async () => {
  await show(suggestion());
  expect(host.textContent).toContain('Ana changed this after Claude had read it.');
  await press('Keep all');
  expect(asked.find(([url]) => url.startsWith('POST'))).toEqual(['POST /api/editor/sites/s/changes/ch_1/keep', { seen: 'v1', only: ['prices'], clashes: {} }]);
  await press('Use the text of Claude here');
  expect(asked.filter(([url]) => url.startsWith('POST')).at(-1)![1]).toEqual({ seen: 'v1', only: ['contact'], clashes: { contact: { replace: 3 } } });
});

it('shows what is there now when it moved, and keeps nothing', async () => {
  await show(suggestion());
  const next = suggestion({ seen: 'v2', note: 'Newer prices' });
  let first = true;
  answer = () => {
    if (!first) return Response.json(next);
    first = false;
    return Response.json({ error: 'moved', message: 'Claude changed this since.' }, { status: 409 });
  };
  await press('Keep all');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('Claude changed this since.');
  expect(host.querySelector('h1')!.textContent).toBe('Newer prices');
});

it('offers no decision to whoever may not decide, or once it has expired', async () => {
  await show(suggestion({ can: { decide: false, publish: false, reply: true, undo: false, reopen: false } }));
  expect(names().filter((name) => /Keep|Discard|Use the text/.test(name ?? ''))).toEqual([]);
  expect(names()).toContain('Reply to Claude');
  render(null, host);
  await show(suggestion({ state: 'expired', docs: [doc('prices', { status: 'undone' })], outside: [], can: { decide: false, publish: false, reply: false, undo: false, reopen: false } }));
  expect(host.textContent).toContain('This has expired');
  expect(names().filter((name) => /Keep|Discard|Reply/.test(name ?? ''))).toEqual([]);
});

it('says when it is gone, with a way to try again', async () => {
  answer = () => Response.json({ error: 'not_found', message: 'Not found.' }, { status: 404 });
  await act(() => render(<Review siteId="s" id="ch_1" collections={[]} />, host));
  await settle();
  expect(host.querySelector('[role=alert]')).not.toBeNull();
  expect(names()).toContain('Try again');
});

it('says that the menu is online at once, and that somebody lacks the right for the look', async () => {
  const menu = { kind: 'menu', name: '', before: [{ label: 'Home', to: '/' }], after: [{ label: 'Home', to: '/' }, { label: 'Shop', to: '/shop' }] };
  await show(suggestion({ docs: [doc('site', { kind: 'site', edited: false, parts: [menu], atOnce: 'online' })], outside: [] }));
  expect(host.textContent).toContain('Visitors see this as soon as you keep it.');
  expect(host.querySelector('ins')!.textContent).toContain('Shop');
  render(null, host);
  await show(suggestion({ docs: [doc('site', { kind: 'site', edited: false, parts: [menu], atOnce: 'online', lacks: 'design' })], outside: [] }));
  expect(host.textContent).toContain('Only people who may change the design can keep this.');
  expect(names().filter((name) => name?.startsWith('Keep'))).toEqual([]);
  expect(names()).toContain('Discard');
});

it('asks which title stays when a person wrote another one', async () => {
  const title = { kind: 'field', name: 'title', before: 'Prices', after: 'Our prices', now: 'All prices' };
  await show(suggestion({ docs: [doc('prices', { edited: false, parts: [title], since: 'Ana', rest: false })], outside: [] }));
  expect(host.textContent).toContain('All prices');
  await press('Use the text of Claude here');
  expect(asked.filter(([url]) => url.startsWith('POST')).at(-1)![1]).toEqual({ seen: 'v1', only: ['prices'], clashes: { prices: { replace: 3 } } });
});

it('sends back what was on screen when it is discarded, and brings it back', async () => {
  await show(suggestion({ docs: [doc('prices')], outside: [] }));
  answer = () => Response.json(suggestion({ state: 'discarded', outside: [], docs: [doc('prices', { status: 'undone' })], can: { decide: false, publish: true, reply: false, undo: false, reopen: true } }));
  await press('Discard');
  expect(asked.filter(([url]) => url.startsWith('POST'))).toEqual([['POST /api/editor/sites/s/changes/ch_1/discard', { seen: 'v1' }]]);
  expect(host.textContent).toContain('This was discarded or taken back. You can bring it back.');
  answer = () => Response.json(suggestion({ docs: [doc('prices')], outside: [] }));
  await press('Bring it back');
  expect(asked.filter(([url]) => url.startsWith('POST')).at(-1)).toEqual(['POST /api/editor/sites/s/changes/ch_1/reopen', {}]);
  expect(names()).toContain('Keep');
});

it('says how much it changes, and what of the same person would go online with it', async () => {
  const others = [{ name: 'Ana', you: true, edits: 2, at: Date.now() - 300_000 }];
  await show(suggestion({ docs: [doc('prices', { changes: 12, others })], outside: [] }));
  expect(host.textContent).toContain('12 changes on 1 page.');
  await vi.waitFor(() => expect(host.textContent).toContain('Goes online too: what you changed yourself, 5 min ago.'));
  expect(names()).toContain('Keep and publish');
  render(null, host);
  // A colleague's text needs somebody who has looked at it.
  await show(suggestion({ docs: [doc('prices', { others: [{ ...others[0]!, name: 'Ben', you: false }] })], outside: [] }));
  expect(host.textContent).toContain('This stays a draft when you keep it: changes by Ben');
  expect(names()).not.toContain('Keep and publish');
});

it('names the menu on the button that puts it online at once', async () => {
  const menu = { kind: 'menu', name: '', before: [], after: [] };
  await show(suggestion({ docs: [doc('site', { kind: 'site', edited: false, parts: [menu], atOnce: 'online', standing: undefined }), doc('prices')], outside: [] }));
  expect(names()).toContain('Keep all, the menu goes online');
  expect(host.textContent).toContain('As soon as you keep all, the menu goes online. The pages stay drafts until you publish them.');
});

it('leads to a new page before and after somebody keeps it', async () => {
  const fresh = doc('jobs', { draft: true, standing: { ...standing, public: false } });
  await show(suggestion({ docs: [fresh], outside: [] }));
  expect(host.querySelector('h2 a')!.getAttribute('href')).toBe('?page=jobs');
  expect(host.textContent).toContain('its own Publish button');
  answer = () => Response.json(suggestion({ state: 'kept', outside: [], docs: [{ ...fresh, status: 'kept' }], can: { decide: false, publish: true, reply: false, undo: false, reopen: false } }));
  await press('Keep');
  const links = [...host.querySelectorAll('.review-does a')].map((link) => [link.textContent, link.getAttribute('href')]);
  expect(links).toEqual([['Open the draft', '?page=jobs'], ['Publish…', '?page=jobs&review=1']]);
  expect(host.textContent).toContain('This stays as a draft.');
});

it('does not say that something is gone while visitors read it', async () => {
  const can = { decide: false, publish: true, reply: false, undo: true, reopen: false };
  const confirm = vi.fn();
  vi.stubGlobal('confirm', confirm);
  await show(suggestion({ state: 'published', outside: [], docs: [doc('prices', { status: 'kept' })], can }));
  expect(names()).toContain('Take it back and publish');
  answer = () => Response.json(suggestion({ state: 'published', outside: [], can: { ...can, undo: false }, docs: [doc('prices', { status: 'undone', still: true, standing: { ...standing, pending: 'changes' } })] }));
  await press('Take it back');
  expect(confirm).not.toHaveBeenCalled();
  // One sentence at the top, and it is about the draft: nothing is back for visitors.
  expect(host.textContent).not.toContain('What was there before is back.');
  expect(host.textContent!.split('This was taken back in the draft.')).toHaveLength(2);
  expect(host.textContent).toContain('Taken back in the draft');
  expect(host.textContent).toContain('Visitors still read it');
  expect(host.textContent).not.toContain('Not kept');
  expect(host.querySelector('.review-does a')!.getAttribute('href')).toBe('?page=prices&review=1');
});

it('says what is in the way when something that was taken back stays online', async () => {
  const can = { decide: false, publish: true, reply: false, undo: true, reopen: false };
  const still = suggestion({ state: 'published', outside: [], can: { ...can, undo: false }, docs: [doc('prices', { status: 'undone', still: true, standing: { ...standing, pending: 'changes' } })] });
  await show(suggestion({ state: 'published', outside: [], docs: [doc('prices', { status: 'kept' })], can }));
  const asks = globalThis.fetch;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => url.endsWith('/pages/prices/checks')
    ? Response.json({ seen: 's', findings: [], drafts: [], standing, waiting: [], review: true, atOnce: false }) : asks(url, init));
  answer = () => Response.json(still);
  await press('Take it back and publish');
  expect(host.textContent).toContain('Taken back, but visitors still read it: Somebody else has to approve it first.');
  expect(host.textContent).not.toContain('Kept, but');
  expect(host.textContent).not.toContain('Visitors still read it, until');
});

it('names every other site, however many addresses one of them has', async () => {
  const many = Array.from({ length: 200 }, (_, at) => ({ what: 'link', url: `https://a.test/${at}`, of: 'prices' }) as const);
  await show(suggestion({ docs: [doc('prices')], outside: [...many, { what: 'link', url: 'https://z.test/last', of: 'prices' }] }));
  expect(host.querySelector('.review-outside summary')!.textContent).toBe('a.test 200 addresses');
  expect(host.querySelectorAll('.review-outside details code')).toHaveLength(201);
  expect(host.querySelector('.review-outside > ul > li:last-child code')!.textContent).toBe('https://z.test/last');
});

const posts = () => asked.filter(([url]) => url.startsWith('POST')).map(([url, body]) => [url.split('/').at(-1), body]);
const pressed = async (name: string) => {
  const button = [...host.querySelectorAll<HTMLElement>('button')].find((el) => el.getAttribute('aria-label') === name)!;
  button.focus();
  await act(() => button.click());
  await settle();
};

it('discards one change of a page and leaves the rest to decide about', async () => {
  const title = { kind: 'field', name: 'title', before: 'Prices', after: 'Our prices' };
  const both = doc('prices', { parts: [title], places: { h: 'h', 'field:title': 'field:title' } });
  await show(suggestion({ docs: [both], outside: [] }));
  await vi.waitFor(() => expect(names().filter((name) => name?.startsWith('Discard'))).toEqual(['Discard', 'Discard: Page title', 'Discard: Heading']));
  answer = () => Response.json(suggestion({ seen: 'v2', docs: [{ ...both, parts: [], places: { h: 'h' } }, { ...both, status: 'undone', edited: false }], outside: [] }));
  await pressed('Discard: Page title');
  expect(posts()).toEqual([['discard', { seen: 'v1', only: ['prices'], places: ['field:title'] }]]);
  // What is left is one thing, which the buttons of the page are about.
  expect(names().filter((name) => name?.startsWith('Discard'))).toEqual(['Discard: prices']);
  expect(host.querySelectorAll('.review-doc')).toHaveLength(2);
});

it('goes on at the next open page, and leaves what was kept to read and to take back', async () => {
  const [a, b, c] = [doc('home'), doc('prices'), doc('contact')];
  await show(suggestion({ docs: [a, b, c], outside: [] }));
  answer = () => Response.json(suggestion({ docs: [a, { ...b, status: 'kept', undo: true }, c], outside: [] }));
  await pressed('Keep: prices');
  await vi.waitFor(() => expect(document.activeElement === host.querySelectorAll('.review-doc')[2]).toBe(true));
  expect(asked.map(([url]) => url)).toContain('GET /api/editor/sites/s/changes/ch_1/of/prices?status=kept');
  await vi.waitFor(() => expect(host.querySelectorAll('.review-doc')[1]!.querySelector('ins')?.textContent).toContain('5'));
  // The last open page keeps buttons that say what they are about.
  answer = () => Response.json(suggestion({ docs: [{ ...a, status: 'undone' }, { ...b, status: 'kept', undo: true }, c], outside: [], can: { decide: true, publish: true, reply: true, undo: true, reopen: true } }));
  await pressed('Discard: home');
  expect(names()).toEqual(expect.arrayContaining(['Bring it back: home', 'Take it back: prices', 'Discard: contact', 'Keep: contact']));
  expect(names()).not.toContain('Discard');
});

it('takes one page back, and puts it back as it was', async () => {
  const [a, b] = [doc('home', { status: 'kept', undo: true }), doc('prices', { status: 'kept', undo: true })];
  const can = { decide: false, publish: false, reply: false, undo: true, reopen: false };
  await show(suggestion({ state: 'kept', docs: [a, b], outside: [], can }));
  answer = () => Response.json(suggestion({ state: 'partly_kept', docs: [a, { ...b, status: 'undone', undo: false }], outside: [], can: { ...can, reopen: true } }));
  await pressed('Take it back: prices');
  expect(posts()).toEqual([['undo', { only: ['prices'] }]]);
  answer = () => Response.json(suggestion({ seen: 'v2', docs: [a, doc('prices')], outside: [] }));
  await press('Undo');
  expect(posts().slice(1)).toEqual([['reopen', { only: ['prices'] }], ['keep', { seen: 'v2', only: ['prices'], clashes: {} }]]);
});

it('says on each page and on the button what goes online, before anybody presses', async () => {
  const others = [{ name: 'Ana', you: true, edits: 2, at: Date.now() - 300_000 }];
  checks.contact = { atOnce: false, findings: [{ code: 'same_elsewhere', level: 'warn', title: '', message: 'It is still on “Home”.' }] };
  await show(suggestion({ docs: [doc('prices', { others }), doc('contact', { others })], outside: [] }));
  await vi.waitFor(() => expect(names()).toContain('Keep all, 1 of 2 go online'));
  const [first, second] = [...host.querySelectorAll('.review-doc')].map((card) => card.textContent!);
  expect(first).toContain('This goes online when you keep and publish.');
  expect(first).toContain('Goes online too: what you changed yourself');
  expect(second).toContain('This stays a draft when you keep it: It is still on “Home”.');
  expect(second).not.toContain('Goes online too');
  render(null, host);
  // None of them: there is nothing to promise.
  checks.prices = checks.contact;
  await show(suggestion({ docs: [doc('prices'), doc('contact')], outside: [] }));
  await vi.waitFor(() => expect(names().filter((name) => name?.startsWith('Keep'))).toEqual(['Keep all', 'Keep: prices', 'Keep: contact']));
});

it('offers only to discard what is for a page in the trash, and says what is too large', async () => {
  await show(suggestion({ docs: [doc('prices', { trashed: true, edited: false, changes: 1 })], outside: [] }));
  expect(host.textContent).toContain('This is in the trash.');
  expect(names().filter((name) => /Keep|Discard/.test(name ?? ''))).toEqual(['Discard']);
  expect(host.querySelector('h2 a')).toBeNull();
  render(null, host);
  await show(suggestion({ docs: [doc('prices', { lacks: 'room' })], outside: [] }));
  expect(host.textContent).toContain('larger than Gesso can save');
  expect(names().filter((name) => /Keep/.test(name ?? ''))).toEqual([]);
});

it('lets the person who suggested a text take it back, and nobody answer an app that is none', async () => {
  await show(suggestion({ app: 'Rea', byPerson: true, can: { decide: false, withdraw: true, publish: false, reply: false, undo: false, reopen: false } }));
  expect(host.textContent).toContain('Suggested by Rea');
  expect(host.querySelector('.row-mark--ai')).toBeNull();
  expect(names()).not.toContain('Keep');
  answer = () => Response.json(suggestion({ app: 'Rea', byPerson: true, state: 'discarded', can: { decide: false, publish: false, reply: false, undo: false, reopen: false } }));
  await press('Take it back');
  expect(asked.some(([what]) => what.startsWith('POST ') && what.endsWith('/changes/ch_1/discard'))).toBe(true);
});
