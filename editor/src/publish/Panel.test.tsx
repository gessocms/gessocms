// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { NEW } from '../state/standing';
import { begin } from './begin';
import { goesAtOnce, sorted, type Checks, type Finding, type NamedDraft } from './checks';
import { effect, PublishPanel, type PanelProps } from './Panel';
import type { Done, Subject } from './subject';
import * as went from './went';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const LIVE = { ...NEW, public: true, pending: 'changes' as const };
const finding = (code: string, level: Finding['level'], more: Partial<Finding> = {}): Finding => ({ code, level, title: code, message: 'About ' + code + '.', ...more });
const checks = (findings: Finding[] = [], drafts: NamedDraft[] = [], more: Partial<Checks> = {}): Checks => ({
  path: '/blog/soup/', url: null, live: null, findings, drafts, standing: NEW, waiting: [], review: false, menu: null, atOnce: false, ...more,
});
const ada: NamedDraft = { id: 'ada', title: 'Ada', kind: 'item', collection: 'Authors', suggested: true, ready: true, findings: [] };
const design: NamedDraft = { id: 'd', title: 'Post page', kind: 'template', suggested: true, ready: true, findings: [] };
const home: NamedDraft = { id: 'h', title: 'North Studio', kind: 'page', path: '/', suggested: true, ready: true, findings: [] };
const pulled: NamedDraft = { id: 'p', title: 'Old news', kind: 'page', path: '/news/', suggested: false, ready: true, findings: [] };

const done: Done = { staticExport: 'ok', error: null, path: '/blog/soup/', url: null, version: 'v2', canPutBack: true };
const publish = vi.fn(async () => done), reveal = vi.fn(), close = vi.fn(), google = vi.fn();
const subject: Subject = { kind: 'item', id: 'i', one: 'post', name: 'Soup', flush: async () => {}, refresh: async () => {}, publish };
const approval = { status: 'unenrolled', revision: 'r', note: '', submitted_by: null, reviewed_by: null, required: false, can_submit: true, can_approve: false, can_request_changes: false, can_bypass: false, can_withdraw: false, conflict: null, history: [] };
let asked: [string, unknown][] = [];
let answer: Checks;
let plan: unknown = null;
let host = document.createElement('div');

beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  asked = [];
  plan = null;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url}`, init?.body ? JSON.parse(init.body as string) : undefined]);
    const body = url.endsWith('/approval') ? approval : url.endsWith('/checks') ? answer
      : url.endsWith('/schedule') ? (init?.method === 'POST' ? { publish_at: '2099-05-07T07:00:00Z', status: 'pending', reason: null } : plan)
      : { sites: [{ timeZone: 'Europe/Lisbon' }] };
    return Response.json(body);
  });
});
afterEach(() => {
  render(null, host);
  host.remove();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
  went.tell(undefined);
});

async function show(found: Checks, more: Partial<PanelProps> = {}) {
  answer = found;
  document.body.append(host);
  await act(() => render(
    <PublishPanel subject={subject} mend={{ has: (f) => !!f.fields, reveal, google }} known={found} changes={() => <p>All of it</p>} close={close} {...more} />, host));
  await vi.waitFor(() => expect(host.querySelector('footer')).not.toBeNull());
}
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text)!;
const click = (el: HTMLElement) => act(async () => el.click());
const rows = () => [...host.querySelectorAll('.panel-findings li')].map((li) => li.querySelector('strong')!.textContent);

it('asks only when there is something to decide', () => {
  expect(goesAtOnce(checks([], [], { atOnce: true }))).toBe(true);
  expect(goesAtOnce(checks())).toBe(false);
  expect(goesAtOnce(checks([], [ada], { atOnce: true }))).toBe(false);
});

it('publishes at once, and mentions what visitors saw before', async () => {
  const look = vi.fn();
  answer = checks([finding('alt', 'warn', { known: true }), finding('noindex', 'note', { known: true })], [], { standing: LIVE, atOnce: true });
  const tell = vi.spyOn(went, 'tell');
  expect(await begin(subject, look)).toBeNull();
  expect(publish).toHaveBeenCalledWith({});
  expect(look).not.toHaveBeenCalled();
  const said = tell.mock.calls[0]![0]!;
  expect(said).toMatchObject({ what: 'online', older: 1, done });
  said.look!();
  expect(look).toHaveBeenCalledWith(answer);
});

it('says in one sentence what will happen', () => {
  expect(effect({}, checks())).toBe('Visitors will find it at /blog/soup/.');
  expect(effect({}, checks([], [], { url: 'https://anas.pt/blog/soup/', standing: LIVE }))).toBe('Visitors will see the new version at anas.pt/blog/soup/.');
  expect(effect({}, checks([], [], { url: 'https://anas.pt/blog/soup/' }), '7 May 2027, 09:00')).toBe('From 7 May 2027, 09:00 on, visitors find it at anas.pt/blog/soup/.');
  expect(effect({}, checks([], [], { path: null }))).toContain('no page of its own');
  expect(effect({ lays: 'posts' }, checks())).toContain('each of your posts');
});

it('names what somebody else wrote, and shows it', async () => {
  await show(checks([], [], { standing: LIVE, waiting: [
    { name: 'Ana', agent: false, edits: 3, at: 1 }, { name: 'Claude', agent: true, edits: 1, at: 2 },
  ] }));
  expect(host.querySelector('.panel-others')!.textContent).toBe('Also goes online: 3 changes by Ana, 1 change by Claude that nobody has kept. See it');
  expect(host.textContent).not.toContain('All of it');
  await click(button('See it'));
  expect(host.textContent).toContain('All of it');
});

it('publishes the drafts that stay chosen, and the place in the menu', async () => {
  await show(checks([finding('reference_draft', 'warn', { fields: ['author'] })], [ada, design], { menu: false }));
  expect(host.textContent).not.toContain('About reference_draft');
  const menu = host.querySelector<HTMLInputElement>('.panel-menu input')!;
  expect(menu.checked).toBe(false);
  await click(menu);
  await click(host.querySelectorAll<HTMLElement>('.named-drafts input')[1]!);
  await click(button('Publish'));
  expect(publish).toHaveBeenCalledWith({ also: ['ada'], menu: true }, undefined);
  expect(close).toHaveBeenCalled();
});

it('never chooses what an agent wrote, and says so', async () => {
  await show(checks([], [{ ...ada, unreadBy: 'Claude' }, home]));
  expect([...host.querySelectorAll('.named-drafts label')].map((l) => [l.textContent, l.querySelector('input')!.checked])).toEqual([
    ['AdaAuthors, made by Claude, not read yet', false], ['North StudioFront page', true],
  ]);
});

it('does not publish what the server would refuse, and leads to the place', async () => {
  await show(checks([finding('required', 'stop', { fields: ['title'] }), finding('image_alt', 'warn')]));
  expect(rows()).toEqual(['required', 'image_alt']);
  expect(button('Publish').disabled).toBe(true);
  await click(button('Go there'));
  expect(close).toHaveBeenCalled();
  await vi.waitFor(() => expect(reveal).toHaveBeenCalledWith(expect.objectContaining({ code: 'required' })));
});

it('says what a picture shows right where it is missing, and looks again', async () => {
  const save = vi.fn(async () => { answer = checks(); });
  await show(checks([finding('alt', 'warn')]), { mend: { has: () => true, reveal, picture: () => ({ src: '/media/x.jpg', save }) } });
  const input = host.querySelector<HTMLInputElement>('.panel-describe input')!;
  expect(input.labels![0]!.textContent).toBe('What does it show?');
  await act(() => {
    input.value = 'A cup';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await act(async () => void host.querySelector('.panel-describe')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })));
  expect(save).toHaveBeenCalledWith('A cup');
  await vi.waitFor(() => expect(rows()).toEqual([]));
});

it('keeps what asks for nothing in one closed line', async () => {
  const found = [finding('alt', 'warn', { known: true }), finding('description', 'note')];
  await show(checks(found));
  const passed = host.querySelector<HTMLDetailsElement>('.panel-passed')!;
  expect([passed.open, passed.querySelector('summary')!.textContent]).toEqual([false, 'Everything is fine · 1 older problem on this page · 1 thing to know']);
  expect(sorted({ findings: found, drafts: [] }).look).toEqual([]);
});

it('plans a day on the clocks of the site', async () => {
  await show(checks([], [ada]), { start: 'day' });
  const input = host.querySelector<HTMLInputElement>('.panel-day input')!;
  expect(input.closest('label')!.textContent).toContain('Lisbon time');
  await act(() => {
    input.value = '2099-05-07T09:00';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  expect(button('Publish')).toBeUndefined();
  await click(button('Schedule'));
  // Summer time in Lisbon.
  expect(asked.at(-1)).toEqual(['POST /api/editor/items/i/schedule', { publish_at: '2099-05-07T08:00:00Z', revision: 'r', with: ['ada'] }]);
  expect(publish).not.toHaveBeenCalled();
});

it('does not plan what is over', async () => {
  await show(checks(), { start: 'day' });
  const input = host.querySelector<HTMLInputElement>('.panel-day input')!;
  await act(() => {
    input.value = '2001-05-07T09:00';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await click(button('Schedule'));
  expect(host.textContent).toContain('Choose a time that is still to come.');
  expect(asked.some(([what]) => what.startsWith('POST'))).toBe(false);
});

it('names what visitors would miss, and leaves what somebody took off the site to them', async () => {
  const sample = { ...ada, id: 's', title: 'Learning to prune', collection: 'Journal', sample: true };
  await show(checks([finding('list_drafts', 'warn')], [pulled, home, design, sample]));
  expect([...host.querySelectorAll('.named-drafts label')].map((l) => [l.textContent, l.querySelector('input')!.checked])).toEqual([
    ['North StudioFront page', true], ['Post pageDesign of these pages', true], ['Learning to pruneJournal, sample text', true], ['Old newsPage at /news/', false],
  ]);
  expect(host.textContent).not.toContain('About list_drafts');
  await click(button('Leave all out'));
  await click(button('Publish'));
  expect(publish).toHaveBeenCalledWith({ also: [], menu: undefined }, undefined);
});

it('does not ask again about what was left out', async () => {
  await show(checks([], [home, ada]));
  await click(host.querySelector<HTMLElement>('.named-drafts input')!);
  await click(button('Publish'));
  const clear = { atOnce: true };
  expect(goesAtOnce(checks([], [home], clear))).toBe(true);
  expect(goesAtOnce(checks([], [home, ada], clear))).toBe(false);
  // The server says so when the text itself needs a look.
  expect(goesAtOnce(checks([finding('alt', 'warn')], [home]))).toBe(false);
  expect(goesAtOnce(checks([], [pulled], clear))).toBe(true);
});

it('says under each ticked draft what its own check says', async () => {
  await show(checks([], [
    { ...ada, findings: [finding('reference_draft', 'warn', { drafts: ['p'] }), finding('image_alt', 'warn'), finding('description', 'note'), finding('noindex', 'note')] },
    { ...pulled, findings: [finding('link_missing', 'warn')] },
  ]));
  const under = () => [...host.querySelectorAll('.named-drafts > div > div')].map((row) => [...row.querySelectorAll('li')].map((li) => li.textContent));
  expect(under()).toEqual([['About reference_draft.', 'About image_alt.', 'About description. About noindex.'], []]);
  const boxes = host.querySelectorAll<HTMLInputElement>('.named-drafts input');
  expect(document.getElementById(boxes[0]!.getAttribute('aria-describedby')!)!.textContent).toContain('About image_alt.');
  // The one it points at goes out too, and brings what is open in itself.
  await click(boxes[1]!);
  expect(under()).toEqual([['About image_alt.', 'About description. About noindex.'], ['About link_missing.']]);
});

it('leaves a page with contact data of the starter to somebody, and says why', async () => {
  const about = { ...home, ready: false, findings: [finding('sample_address', 'warn'), finding('description', 'note')] };
  await show(checks([], [about]));
  expect(host.querySelector<HTMLInputElement>('.named-drafts input')!.checked).toBe(false);
  expect(host.querySelector('.named-drafts li')!.textContent).toBe('About sample_address.');
  await click(button('Publish'));
  // It is asked about once more when it is ready.
  expect(goesAtOnce(checks([], [about], { atOnce: true }))).toBe(true);
  expect(goesAtOnce(checks([], [{ ...about, ready: true, findings: [] }], { atOnce: true }))).toBe(false);
});

it('does not publish with a draft that the server would refuse', async () => {
  await show(checks([], [{ ...ada, ready: false, findings: [finding('required', 'stop', { fields: ['title'] })] }]));
  expect(host.querySelector('.named-drafts li')!.textContent).toBe('About required.');
  expect(button('Publish').disabled).toBe(false);
  await click(host.querySelector<HTMLElement>('.named-drafts input')!);
  expect(button('Publish').disabled).toBe(true);
});

it('shows somebody who may not publish what there is, without the buttons', async () => {
  globalThis.__gesso!.permissions = ['edit'];
  await show(checks([finding('image_alt', 'warn')], [ada], { menu: false }));
  expect(button('Publish')).toBeUndefined();
  expect(host.querySelector('.panel-when, .panel-menu, .named-drafts')).toBeNull();
  expect(button('Send for review')).toBeDefined();
  expect(rows()).toEqual(['image_alt']);
});

it('tells about a plan that did not work out, and keeps its time', async () => {
  plan = { publish_at: '2099-05-07T07:00:00Z', status: 'stale', reason: null };
  await show(checks());
  expect(host.querySelector('.panel-when')!.textContent).toContain('It did not go online as planned. ');
  await click(button('Keep the time'));
  await vi.waitFor(() => expect(asked).toContainEqual(['POST /api/editor/items/i/schedule', { revision: 'r', publish_at: '2099-05-07T07:00:00Z' }]));
});

it('does not cut the list of other drafts: the dialog around it scrolls', async () => {
  // @ts-expect-error The editor does not depend on the types of Node.
  const { readFileSync } = await import('node:fs');
  const css: string = readFileSync('src/publish/alsoDrafts.css', 'utf8');
  expect(css).toContain('.named-drafts');
  expect(css).not.toMatch(/max-height|overflow:\s*(auto|scroll)/);
});

it('schedules a post whose publication date is still to come, and says so', async () => {
  const due = '2099-05-07T07:00:00Z';
  const planned: Done = { ...done, standing: { ...NEW, pending: 'planned', goesLiveAt: due } };
  const dated: Subject = { ...subject, due, publish: vi.fn(async () => planned) };
  await show(checks(), { subject: dated });
  expect(host.querySelector('.panel-when')!.textContent).toContain('Its publication date is');
  expect(host.querySelector('input[type=radio]')).toBeNull();
  const said = vi.spyOn(went, 'tell');
  await click(button('Schedule'));
  await vi.waitFor(() => expect(said).toHaveBeenCalledWith({ what: 'planned', subject: dated, at: due }));
  expect(said).toHaveBeenCalledTimes(1);

  // Also when there was nothing to decide.
  answer = checks([], [], { standing: LIVE, atOnce: true });
  expect(await begin(dated, vi.fn())).toBeNull();
  expect(said).toHaveBeenLastCalledWith({ what: 'planned', subject: dated, at: due });
});
