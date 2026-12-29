// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { RequestError } from '../api/request';
import { NEW } from '../state/standing';
import { begin } from './begin';
import { goesAtOnce, isUnseen, olderText, openIn, sorted, type Checks, type Finding, type NamedDraft } from './checks';
import { Live } from '../pages/Live';
import { effect, PublishPanel, type PanelProps } from './Panel';
import type { Done, Subject } from './subject';
import * as went from './went';

const ask = vi.hoisted(() => vi.fn());
vi.mock('../pages/ApprovalDialog', () => ({ askForApproval: ask }));

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
Element.prototype.scrollIntoView ??= () => {};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const LIVE = { ...NEW, public: true, pending: 'changes' as const };
const finding = (code: string, level: Finding['level'], more: Partial<Finding> = {}): Finding => ({ code, level, title: code, message: 'About ' + code + '.', ...more });
const checks = (findings: Finding[] = [], drafts: NamedDraft[] = [], more: Partial<Checks> = {}): Checks => ({
  seen: '1.0.0.0',
  path: '/blog/soup/', url: null, live: null, findings, drafts, standing: NEW, waiting: [], review: false, menu: null, atOnce: false, ...more,
});
const ada: NamedDraft = { id: 'ada', seen: 'ada1', title: 'Ada', kind: 'item', collection: 'Authors', suggested: true, ready: true, findings: [] };
const design: NamedDraft = { id: 'd', seen: 'd1', title: 'Post page', kind: 'template', suggested: true, ready: true, findings: [] };
const home: NamedDraft = { id: 'h', seen: 'h1', title: 'North Studio', kind: 'page', path: '/', suggested: true, ready: true, findings: [] };
const pulled: NamedDraft = { id: 'p', seen: 'p1', title: 'Old news', kind: 'page', path: '/news/', suggested: false, ready: true, findings: [] };

const done: Done = { staticExport: 'ok', error: null, path: '/blog/soup/', url: null, version: 'v2', canPutBack: true };
const publish = vi.fn(async () => done), reveal = vi.fn(), close = vi.fn(), google = vi.fn();
const subject: Subject = { kind: 'item', id: 'i', one: 'post', name: 'Soup', flush: async () => {}, refresh: async () => {}, publish };
const approval = { status: 'unenrolled', revision: 'r', note: '', submitted_by: null, reviewed_by: null, required: false, can_submit: true, can_approve: false, can_request_changes: false, can_bypass: false, can_withdraw: false, conflict: null, history: [] };
let asked: [string, unknown][] = [];
let answer: Checks;
let plan: unknown = null;
let end: (init?: RequestInit) => Response = () => Response.json(null);
let host = document.createElement('div');

beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  asked = [];
  plan = null;
  end = () => Response.json(null);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url}`, init?.body ? JSON.parse(init.body as string) : undefined]);
    if (url.includes('/end')) return end(init);
    if (url.endsWith('/releases')) return Response.json({ releases: [], canEdit: true });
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
  await vi.waitFor(() => expect(host.querySelector('.panel-foot')).not.toBeNull());
}
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text)!;
const click = (el: HTMLElement) => act(async () => el.click());
const rows = () => [...host.querySelectorAll('.panel-findings li')].map((li) => li.querySelector('strong')?.textContent);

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
  expect(publish).toHaveBeenCalledWith({ seen: '1.0.0.0' });
  expect(look).not.toHaveBeenCalled();
  const said = tell.mock.calls[0]![0]!;
  expect(said).toMatchObject({ what: 'online', older: '1 older problem on this page', done });
  said.look!();
  expect(look).toHaveBeenCalledWith(answer);
});

it('names the shared parts that visitors still see as they were, and leads there', async () => {
  const part = (id: string, title: string): NamedDraft => ({ id, seen: id + '1', title, kind: 'part', public: true, suggested: false, ready: true, findings: [] });
  const drafts = [part('a', 'Hours'), part('b', 'Address'), pulled];
  const card = async () => {
    await act(() => render(<Live />, host));
    return [...host.querySelectorAll('.live-card p')].find((p) => p.textContent!.startsWith('Visitors do not see'));
  };
  document.body.append(host);
  answer = checks([], drafts, { standing: LIVE, atOnce: true });
  expect(await begin(subject, vi.fn())).toBeNull();
  const said = (await card())!;
  expect(said.textContent).toBe('Visitors do not see the changes in these shared parts yet: Hours, Address');
  expect([...said.querySelectorAll('a')].map((a) => a.getAttribute('href'))).toEqual(['?page=a#design', '?page=b#design']);
  render(null, host);

  // From the panel only what was left out.
  await show(checks([], drafts, { standing: LIVE }));
  await click([...host.querySelectorAll('label')].find((l) => l.textContent!.startsWith('Hours'))!.querySelector('input')!);
  await click(button('Publish'));
  expect((await card())!.textContent).toBe('Visitors do not see the changes in this shared part yet: Address');
  answer = checks([], [], { standing: LIVE, atOnce: true });
  await act(async () => { await begin(subject, vi.fn()); });
  expect(await card()).toBeUndefined();
});

it('says after a shared part went online whether anybody sees it', () => {
  const part = (pages: number, everywhere = false) => checks([], [{ ...ada, id: 'front', kind: 'page' }], { shownOn: { pages, everywhere } });
  expect(isUnseen(checks())).toBe(false);
  expect(isUnseen(part(0))).toBe(true);
  expect(isUnseen(part(0), new Set(['front']))).toBe(false);
  expect(isUnseen(part(2))).toBe(false);
  expect(isUnseen(part(0, true))).toBe(false);
});

it('says in one sentence what will happen', () => {
  expect(effect(checks())).toBe('Visitors will find it at /blog/soup/.');
  expect(effect(checks([], [], { url: 'https://anas.pt/blog/soup/', standing: LIVE }))).toBe('Visitors will see the new version at anas.pt/blog/soup/.');
  expect(effect(checks([], [], { url: 'https://anas.pt/blog/soup/' }), '7 May 2027, 09:00')).toBe('From 7 May 2027, 09:00 on, visitors find it at anas.pt/blog/soup/.');
  expect(effect(checks([], [], { path: null }))).toContain('no page of its own');
  expect(effect(checks([], [], { path: null, lays: 'Courses' }))).toContain('each of your courses');
});

it('names what somebody else wrote, and shows it', async () => {
  await show(checks([], [], { standing: LIVE, waiting: [
    { name: 'Ana', agent: false, edits: 3, at: 1 }, { name: 'Claude', agent: true, edits: 1, at: 2 },
  ] }));
  expect(host.querySelector('.panel-others')!.textContent).toBe('Also goes online: changes by Ana, changes by Claude that nobody has kept. See it');
  expect(host.textContent).not.toContain('All of it');
  await click(button('See it'));
  expect(host.textContent).toContain('All of it');
});

it('publishes the drafts that stay chosen, and the place in the menu', async () => {
  await show(checks([finding('reference_draft', 'warn', { fields: ['author'], drafts: ['ada'] })], [ada, design], { menu: false }));
  expect(host.textContent).not.toContain('About reference_draft');
  const menu = host.querySelector<HTMLInputElement>('.panel-menu input')!;
  expect(menu.checked).toBe(false);
  await click(menu);
  await click(host.querySelectorAll<HTMLElement>('.named-drafts input')[1]!);
  const tell = vi.spyOn(went, 'tell');
  // The canvas reads the menu again.
  const heard = vi.fn();
  addEventListener('gesso:went', heard, { once: true });
  await click(button('Publish'));
  expect(tell.mock.lastCall![0]).toMatchObject({ what: 'online', menu: true });
  expect(heard).toHaveBeenCalled();
  expect(publish).toHaveBeenCalledWith({ seen: '1.0.0.0', also: [{ id: 'ada', seen: 'ada1' }], menu: true }, undefined);
  expect(close).toHaveBeenCalled();
});

it('leads to the other languages with the first translation, unless somebody says no', async () => {
  await show(checks([], [], { languages: false }));
  const links = host.querySelector<HTMLInputElement>('.panel-menu input')!;
  expect(host.textContent).toContain('Links to the other languages');
  expect(links.checked).toBe(true);
  await click(button('Publish'));
  expect(publish).toHaveBeenLastCalledWith({ seen: '1.0.0.0', also: [], languages: true }, undefined);
  render(null, host);
  await show(checks([], [], { languages: false }));
  await click(host.querySelector<HTMLInputElement>('.panel-menu input')!);
  await click(button('Publish'));
  expect(publish).toHaveBeenLastCalledWith({ seen: '1.0.0.0', also: [] }, undefined);
});

it('never chooses what an agent wrote, and says so', async () => {
  await show(checks([], [{ ...ada, unreadBy: 'Claude' }, home]));
  expect([...host.querySelectorAll('.named-drafts label')].map((l) => [l.textContent, l.querySelector('input')!.checked])).toEqual([
    ['AdaAuthors, made by Claude, not read yet', false], ['North StudioHome page', true],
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

it('ends a change that keeps an old price right there, and looks again', async () => {
  const price = finding('local_price', 'warn', { changes: [{ id: 'c1', title: 'Winter price' }] });
  await show(checks([price]), { mend: { site: 's', has: () => false, reveal } });
  answer = checks();
  expect(host.querySelector('.panel-places a')!.getAttribute('href')).toBe('?tab=Locations&view=changes');
  await click(button('Take “Winter price” back now'));
  expect(asked.map(([call]) => call)).toContain('DELETE /api/editor/sites/s/locations/changes/c1');
  await vi.waitFor(() => expect(rows()).toEqual([]));
});

it('says once that a list waits for its entries, and names no link that comes from it', () => {
  const list = finding('list_drafts', 'warn', { drafts: ['a', 'b'] });
  const links = ['a', 'c'].map((id) => finding('link_draft', 'warn', { drafts: [id] }));
  expect(sorted({ findings: [list, ...links] }, undefined, () => false).look).toEqual([list, links[1]]);
  expect(sorted({ findings: [list, ...links] }, undefined, () => true).look).toHaveLength(3);
});

it('writes a heading once above what belongs to it', async () => {
  await show(checks(['one', 'two'].map((code) => finding(code, 'warn', { title: 'Lists' }))));
  expect([...host.querySelectorAll('.panel-findings strong')].map((el) => el.textContent)).toEqual(['Lists']);
});

it('keeps what asks for nothing in one closed line', async () => {
  const found = [finding('alt', 'warn', { known: true }), finding('description', 'note')];
  await show(checks(found));
  const closed = [...host.querySelectorAll<HTMLDetailsElement>('.panel-older')].map((line) => [line.open, line.querySelector('summary')!.textContent]);
  expect(closed).toContainEqual([false, '1 older problem on this page · 1 thing to know']);
  expect(host.querySelector('.panel-foot .panel-passed')!.textContent!.trim()).toBe('No new problems found');
  expect(sorted({ findings: found }).look).toEqual([]);
});

it('plans a day on the clocks of the site', async () => {
  await show(checks([], [ada]), { start: 'day' });
  const input = host.querySelector<HTMLInputElement>('.panel-day input')!;
  expect(input.closest('label')!.textContent).toContain('Lisbon time');
  // Whoever came to choose a day is there at once.
  expect(document.activeElement).toBe(input);
  await act(() => {
    input.value = '2099-05-07T09:00';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  expect(button('Publish')).toBeUndefined();
  await click(button('Schedule'));
  // Summer time in Lisbon.
  expect(asked.at(-1)).toEqual(['POST /api/editor/items/i/schedule', { publish_at: '2099-05-07T08:00:00Z', revision: 'r', seen: '1.0.0.0', with: [{ id: 'ada', seen: 'ada1' }] }]);
  expect(publish).not.toHaveBeenCalled();
});

it('brings the day into sight and leaves the keyboard where somebody chooses', async () => {
  const into = vi.fn();
  Element.prototype.scrollIntoView = into;
  await show(checks());
  const choice = host.querySelectorAll<HTMLInputElement>('.panel-choice input')[1]!;
  choice.focus();
  expect(into).not.toHaveBeenCalled();
  await click(choice);
  expect(into.mock.contexts).toEqual([host.querySelector('.panel-day')]);
  expect(document.activeElement).toBe(choice);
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
  await show(checks([finding('list_drafts', 'warn', { drafts: ['s'] })], [pulled, home, design, sample]));
  expect([...host.querySelectorAll('.named-drafts label')].map((l) => [l.textContent, l.querySelector('input')!.checked])).toEqual([
    ['North StudioHome page', true], ['Post pageLayout of these pages', true], ['Learning to pruneJournal, still from the example', true], ['Old newsPage at /news/', false],
  ]);
  expect(host.textContent).not.toContain('About list_drafts');
  await click(button('Leave all out'));
  await click(button('Publish'));
  expect(publish).toHaveBeenCalledWith({ seen: '1.0.0.0', also: [], menu: undefined }, undefined);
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
  expect(under()).toEqual([['About reference_draft.', 'About image_alt.'], []]);
  const boxes = host.querySelectorAll<HTMLInputElement>('.named-drafts input');
  expect(document.getElementById(boxes[0]!.getAttribute('aria-describedby')!)!.textContent).toContain('About image_alt.');
  // The one it points at goes out too, and brings what is open in itself.
  await click(boxes[1]!);
  expect(under()).toEqual([['About image_alt.'], ['About link_missing.']]);
});

it.each(['sample_address', 'sample_fact'])('leaves a page with a %s of the starter to somebody, and says why', async (code) => {
  const about = { ...home, ready: false, findings: [finding(code, 'warn'), finding('description', 'note')] };
  await show(checks([], [about]));
  expect(host.querySelector<HTMLInputElement>('.named-drafts input')!.checked).toBe(false);
  expect(host.querySelector('.named-drafts li')!.textContent).toBe(`About ${code}.`);
  await click(button('Publish'));
  // It is asked about once more when it is ready.
  expect(goesAtOnce(checks([], [about], { atOnce: true }))).toBe(true);
  expect(goesAtOnce(checks([], [{ ...about, ready: true, findings: [] }], { atOnce: true }))).toBe(false);
});

it('leads to every text and picture that is still from the example', async () => {
  const samples = [{ text: 'Flowers for you', what: 'text', at: 'title' }, { text: 'Ten roses', what: 'picture', at: 'image' }, { text: 'A flower shop', what: 'text' }];
  await show(checks([finding('sample_fact', 'warn', { fields: ['title', 'image'], samples })]));
  const list = [...host.querySelectorAll<HTMLElement>('.panel-samples li button')];
  expect(list.map((one) => one.textContent)).toEqual(['Flowers for you', 'Picture: Ten roses', 'For Google: A flower shop']);
  await click(list[1]);
  expect(close).toHaveBeenCalled();
  await vi.waitFor(() => expect(reveal).toHaveBeenCalledWith(expect.objectContaining({ fields: ['image'] })));
});

it('does not publish with a draft that the server would refuse', async () => {
  await show(checks([], [{ ...ada, ready: false, findings: [finding('required', 'stop', { fields: ['title'] })] }]));
  expect(host.querySelector('.named-drafts li')!.textContent).toBe('About required.');
  expect(button('Publish').disabled).toBe(false);
  await click(host.querySelector<HTMLElement>('.named-drafts input')!);
  expect(button('Publish').disabled).toBe(true);
});

it('lets an owner publish what changed after a review that the site does not ask for', async () => {
  const before = { ...approval };
  Object.assign(approval, { status: 'draft', can_bypass: true, can_withdraw: true });
  try {
    await show(checks());
    expect(host.querySelector('.editorial-review summary')!.textContent).toBe('Changed after its review');
    expect(button('Send for review')).toBeDefined();
    // One way to publish, and not three.
    expect([...host.querySelectorAll('button, summary')].filter((one) => one.textContent!.includes('Publish')).map((one) => one.textContent)).toEqual(['Publish']);
    await click(button('Publish'));
    await vi.waitFor(() => expect(publish).toHaveBeenCalled());
    expect(asked).toContainEqual(['POST /api/editor/items/i/approval', { action: 'withdraw', revision: 'r' }]);
  } finally {
    Object.assign(approval, before);
  }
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
  await vi.waitFor(() => expect(asked).toContainEqual(['POST /api/editor/items/i/schedule', { revision: 'r', seen: '1.0.0.0', publish_at: '2099-05-07T07:00:00Z' }]));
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

it('says what a page leads to while that stays offline', async () => {
  await show(checks([finding('link_draft', 'warn', { drafts: ['h'] }), finding('link_draft', 'warn', { message: 'It links to Old news.', drafts: ['p'] })], [home, pulled]));
  expect(host.querySelector('.panel-findings')!.textContent).toContain('It links to Old news.');
  expect(rows()).toHaveLength(1);
  await click(host.querySelector<HTMLElement>('.named-drafts input')!);
  expect(rows()).toHaveLength(2);
  expect(host.querySelector('.panel-passed')!.textContent).not.toContain('No new problems found');
});

it('names whose text goes along, and what waits for a review', async () => {
  await show(checks([], [
    { ...ada, public: true, ready: false, waiting: [{ name: 'Ben', agent: false, edits: 2, at: 1 }], review: true },
  ]));
  expect(host.querySelector('.named-drafts small')!.textContent).toBe('Authors, visitors see an older version, with changes by Ben, waits for a review');
  expect(host.querySelector<HTMLInputElement>('.named-drafts input')!.checked).toBe(false);
});

it('looks again when something moved, and does not keep what is new', async () => {
  await show(checks([], [ada, home]));
  answer = checks([], [{ ...ada, seen: 'ada2', waiting: [{ name: 'Ben', agent: false, edits: 1, at: 1 }], ready: false }, home], {
    seen: '2.0.0.0', waiting: [{ name: 'Ben', agent: false, edits: 1, at: 1 }],
  });
  publish.mockRejectedValueOnce(new RequestError('Ben changed “Soup”.', 409, 'moved', '', { id: 'i' }));
  await click(button('Publish'));
  await vi.waitFor(() => expect(host.textContent).toContain('changes by Ben'));
  expect(host.textContent).toContain('Ben changed “Soup”.');
  expect(host.textContent).toContain('All of it');
  expect(close).not.toHaveBeenCalled();
  await click(button('Publish'));
  expect(publish).toHaveBeenLastCalledWith({ seen: '2.0.0.0', also: [{ id: 'h', seen: 'h1' }], menu: undefined }, undefined);
});

it('opens the panel when somebody was faster than the button', async () => {
  answer = checks([], [], { standing: LIVE, atOnce: true });
  publish.mockRejectedValueOnce(new RequestError('Ben changed “Soup”.', 409, 'moved', '', { id: 'i' }));
  expect(await begin(subject, vi.fn())).toBeUndefined();
});

it('says who planned it, what goes online then, and that publishing now ends it', async () => {
  plan = { publish_at: '2099-05-07T07:00:00Z', status: 'pending', reason: null, by: 'Ben', you: false, current: false };
  await show(checks());
  expect(host.querySelector('.panel-when')!.textContent).toContain('It goes online as it was when Ben planned it, without what changed since.');
  expect(host.querySelector('.panel-when')!.textContent).not.toContain('ends that plan');
  await click(host.querySelectorAll<HTMLElement>('.panel-when input[type=radio]')[0]!);
  expect(host.querySelector('.panel-when')!.textContent).toContain('Publishing now ends that plan.');
});

it('puts the version of now in the place of an older one, at the time that was planned', async () => {
  plan = { publish_at: '2099-05-07T07:00:00Z', status: 'pending', reason: null, by: null, you: true, current: false };
  await show(checks([], [], { seen: '7.0.0.0' }));
  await click(button('Use this version at the planned time'));
  await vi.waitFor(() => expect(asked).toContainEqual(['POST /api/editor/items/i/schedule', { revision: 'r', seen: '7.0.0.0', publish_at: '2099-05-07T07:00:00Z' }]));
});

it('names what it does to an approved draft, and offers no way around a review that is over', async () => {
  const real = fetch;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => url.endsWith('/approval')
    ? Response.json({ ...approval, status: 'approved', submitted_by: 'Ana', reviewed_by: 'Bo', can_submit: false, can_withdraw: true }) : real(url, init));
  await show(checks([], [], { seen: '1.0.0.9' }));
  expect(host.textContent).not.toContain('Publish without a review');
  await click(button('Withdraw the approval'));
  expect(host.textContent).toContain('can go online without an approval from then on');
});

it('publishes what is there after a step of the review', async () => {
  const waiting = { ...approval, status: 'in_review', submitted_by: 'Ana', can_submit: false, can_withdraw: true };
  let now: object = waiting;
  const real = fetch;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (!url.endsWith('/approval')) return real(url, init);
    if (init?.method === 'POST') [now, answer] = [approval, checks([], [], { seen: '1.0.0.0' })];
    return Response.json(now);
  });
  await show(checks([], [], { seen: '1.0.0.9', review: true }));
  await click(button('Publish without a review'));
  await click(button('Yes, do that'));
  await vi.waitFor(() => expect(asked.filter(([to]) => to.endsWith('/checks'))).toHaveLength(1));
  await vi.waitFor(() => expect(host.querySelector('.panel-foot .g-button--primary')).not.toBeNull());
  await click(host.querySelector('.panel-foot .g-button--primary')!);
  expect(publish).toHaveBeenCalledWith(expect.objectContaining({ seen: '1.0.0.0' }), undefined);
});

it('shows the first post to visitors through the menu, unless somebody says no', async () => {
  const blog: NamedDraft = { ...home, id: 'blog', seen: 'b1', title: 'Posts', path: '/blog/' };
  const list = { id: 'blog', title: 'Posts', online: false };
  const tell = vi.spyOn(went, 'tell');
  const tick = () => host.querySelector<HTMLInputElement>('.panel-menu input');
  await show(checks([], [blog], { menu: false, list }));
  expect([tick()!.checked, host.querySelector('.panel-menu span')!.firstChild!.textContent]).toEqual([true, 'Show “Posts” in the menu']);
  // A list that stays a draft has no place there.
  const along = host.querySelector<HTMLElement>('.named-drafts input')!;
  await click(along);
  expect(tick()).toBeNull();
  await click(along);
  await click(button('Publish'));
  expect(publish).toHaveBeenCalledWith({ seen: '1.0.0.0', also: [{ id: 'blog', seen: 'b1' }], menu: true }, undefined);
  expect(tell.mock.lastCall![0]).toMatchObject({ what: 'online', menu: true, list: 'Posts' });

  render(null, host);
  publish.mockClear();
  await show(checks([], [], { menu: false, list: { ...list, online: true } }));
  await click(tick()!);
  await click(button('Publish'));
  expect(publish).toHaveBeenCalledWith({ seen: '1.0.0.0', also: [], menu: undefined }, undefined);
  expect(tell.mock.lastCall![0]).toMatchObject({ what: 'online', menu: false, list: 'Posts' });
});

it('calls the words of the example ours, and no older problem', () => {
  const ours = finding('sample_fact', 'warn', { known: true, message: 'Still our suggestions: 2 texts.', samples: [] });
  expect(olderText([ours])).toBe('Still our suggestions: 2 texts');
  expect(olderText([finding('alt', 'warn'), ours])).toBe('Still our suggestions: 2 texts · 1 older problem on this page');
  expect(olderText([])).toBe('');
});

it('says nothing about a live page that visitors have read already', () => {
  const live = { ...home, public: true, findings: [finding('sample_fact', 'warn', { known: true }), finding('alt', 'warn')] };
  expect(openIn(live, new Set(['h'])).map(({ code }) => code)).toEqual(['alt']);
  expect(openIn({ ...live, ready: false }, new Set())).toEqual([]);
});

const typeEnd = async (value: string) => {
  const more = [...host.querySelectorAll('details')].find((one) => one.textContent!.startsWith('End date'))!;
  await act(async () => { more.open = true; more.dispatchEvent(new Event('toggle')); });
  await vi.waitFor(() => expect(more.querySelector('input[type=datetime-local]')).not.toBeNull());
  const field = more.querySelector<HTMLInputElement>('input[type=datetime-local]')!;
  await act(async () => {
    field.value = value;
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  return field;
};
const taken = () => asked.filter(([what]) => what.startsWith('POST')).map(([what]) => what);
const ended = () => Response.json({ endAt: '2099-05-04T17:00:00Z', status: 'pending', reason: null, by: 'Ana', you: true });

it('takes an end date along that is typed and not saved', async () => {
  // Something that is online gets it first, so that nothing happens when it is refused.
  end = (init) => (init?.method === 'POST' ? ended() : Response.json(null));
  publish.mockImplementationOnce(async () => { asked.push(['POST publish', undefined]); return done; });
  await show(checks([], [], { standing: LIVE }));
  await typeEnd('2099-05-04T18:00');
  await click(button('Publish'));
  await vi.waitFor(() => expect(close).toHaveBeenCalled());
  expect(taken()).toEqual(['POST /api/editor/items/i/end', 'POST publish']);
  expect(asked.find(([what]) => what === 'POST /api/editor/items/i/end')![1]).toEqual({ endAt: '2099-05-04T17:00:00Z', known: null });
});

it('stops at an end date that is refused', async () => {
  end = (init) => (init?.method === 'POST' ? Response.json({ error: 'field', field: 'endAt', message: 'Not this day.' }, { status: 422 }) : Response.json(null));
  await show(checks([], [], { standing: LIVE }));
  await typeEnd('2099-05-04T18:00');
  await click(button('Publish'));
  await vi.waitFor(() => expect(host.textContent).toContain('Not this day.'));
  expect(publish).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it('gives a draft its end once visitors can see it, and stays open while that is missing', async () => {
  let works = false;
  end = (init) => (init?.method !== 'POST' ? Response.json(null) : works ? ended() : Response.json({ error: 'field', field: 'endAt', message: 'Not this day.' }, { status: 422 }));
  publish.mockImplementation(async () => { asked.push(['POST publish', undefined]); return done; });
  await show(checks());
  // A day that is over is refused before anything goes online.
  const field = await typeEnd('2020-05-04T18:00');
  await click(button('Publish'));
  expect(host.textContent).toContain('Choose a time that is still to come.');
  expect(taken()).toEqual([]);
  expect(document.activeElement).toBe(field);

  await typeEnd('2099-05-04T18:00');
  await click(button('Publish'));
  await vi.waitFor(() => expect(host.textContent).toContain('Not this day.'));
  expect(taken()).toEqual(['POST publish', 'POST /api/editor/items/i/end']);
  expect(close).not.toHaveBeenCalled();
  publish.mockReset();
  publish.mockImplementation(async () => done);
  works = true;
});

it('names the release that a draft belongs to, and asks before it goes online without the rest', async () => {
  const release = { id: 'r', name: 'Easter campaign', publishAt: '2099-05-07T07:00:00Z' };
  plan = { publish_at: '2099-05-07T07:00:00Z', status: 'pending', reason: null, with: [{ id: 'x', title: 'Shop' }], current: true };
  await show(checks([], [], { release, standing: { ...NEW, pending: 'planned', goesLiveAt: release.publishAt } }), { start: 'day' });
  expect(host.textContent).toContain('This belongs to the release Easter campaign, planned for');
  expect(host.querySelector('a[href="?release=r"]')).not.toBeNull();
  // Nothing that the server refuses.
  for (const name of ['Schedule', 'Take it off the schedule', 'Take all 2 off the schedule']) expect(button(name), name).toBeUndefined();
  await click(button('Publish'));
  expect(publish).not.toHaveBeenCalled();
  expect(host.textContent).toContain('Publish it without the rest?');
  await click(button('Publish only this'));
  expect(publish).toHaveBeenCalledTimes(1);
});

it('proposes an end after the day on which it goes online', async () => {
  const release = { id: 'r', name: 'Easter', publishAt: '2099-05-07T07:00:00Z' };
  await show(checks([], [], { release }));
  await act(async () => { const more = [...host.querySelectorAll('details')].find((one) => one.textContent!.startsWith('End date'))!; more.open = true; more.dispatchEvent(new Event('toggle')); });
  await vi.waitFor(() => expect(host.querySelector('details input[type=datetime-local]')).not.toBeNull());
  expect(host.querySelector<HTMLInputElement>('details input[type=datetime-local]')!.value).toBe('2099-05-08T08:00');
});

it('promises no release to somebody who is not offered one', async () => {
  const title = () => [...host.querySelectorAll('.panel-older > summary')].map((el) => el.textContent);
  await show(checks());
  expect(title()).toContain('End date and release');
  render(null, host);
  globalThis.__gesso!.places = [{ kind: 'folder' }];
  try {
    await show(checks());
    expect(title()).toContain('End date');
    expect(title()).not.toContain('End date and release');
  } finally {
    delete globalThis.__gesso!.places;
  }
});

it('lets head office approve the place in the menu, for a draft that is approved already', async () => {
  subject.siteId = 's';
  await show(checks([], [], { menu: false }));
  await click(host.querySelector('.panel-menu input')!);
  publish.mockRejectedValueOnce(new RequestError('This change needs approval before it goes live.', 409, 'approval_required'));
  await click(button('Publish'));
  await vi.waitFor(() => expect(ask).toHaveBeenCalled());
  expect(ask.mock.calls[0][0]).toMatchObject({ kind: 'pages.publish', targetId: 'i', change: { ids: ['i'], menu: true } });
  delete subject.siteId;
});
