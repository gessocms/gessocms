// @vitest-environment jsdom
import { render, type ComponentChild } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Field } from '../collections/model';
import { Notices } from '../ui/notice';
import { Changes } from './Changes';
import type { Change, Overview, Row } from './model';
import { byName, clock } from './say';
import { Parts } from './Parts';
import { Services } from './Services';
import { TableDialog } from './HeadOffice';

vi.mock('../state/role', async (real) => ({ ...(await real<object>()), can: () => true }));

const row = (n: number): Row => ({ id: 'l' + n, name: 'Shop ' + n, address: '', town: '', path: null, groups: [], state: 'live', own: 0, added: 0, pages: 0 });
const all: Overview = {
  on: true, head: true, collection: { id: 'c', name: 'Shops', singular_name: 'Shop', template: 'layout' },
  fields: [{ id: 'f', key: 'phone', name: 'Phone', type: 'text', required: false, help: '', options: {} } as unknown as Field],
  rules: { ask: true, own_services: false, own_pages: true, own_prices: true }, lists: [], groups: [], rows: [row(10), row(1), row(2)], own_in: {}, requests: 0, trial: null,
};
let box: HTMLElement;
let sent: [string, unknown][];
let answer: (to: string, method: string) => Response | object | undefined;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  HTMLElement.prototype.showPopover ??= () => {};
  sent = [];
  box = document.body.appendChild(document.createElement('div'));
  vi.stubGlobal('fetch', async (url: string, { method = 'GET', body }: RequestInit = {}) => {
    const to = url.replace(/.*\/(sites\/s\/locations|api\/editor)/, '');
    if (method !== 'GET') sent.push([`${method} ${to}`, body ? JSON.parse(String(body)) : undefined]);
    const found = answer(to, method) ?? {};
    return found instanceof Response ? found : Response.json(found);
  });
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const show = (what: ComponentChild) => act(() => render(what, box));
const button = (label: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === label);
const press = async (label: string) => {
  await vi.waitFor(() => expect(button(label)?.disabled).toBe(false));
  await act(() => button(label)!.click());
};
const props = { siteId: 's', all, reload: () => {} };
const entry = (id: string) => ({ id, title: id, kind: 'services', collection: 'x', owner: null, where: { how: 'all' }, live: true, price: '' });
const cell = (label: string) => document.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;

it('publishes ticks only when somebody says so, all that are alike at once', async () => {
  answer = (to) => (to === '/services' ? { entries: [entry('repair'), entry('wash')], offers: {} } : to === '/requests' ? { requests: [] } : {});
  await show(<Services {...props} />);
  await vi.waitFor(() => expect(cell('repair at Shop 1')).toBeTruthy());
  // Shop 2 stands before Shop 10.
  expect([...document.querySelectorAll('tbody th')].map((one) => one.textContent!.trim())).toEqual(['Shop 1', 'Shop 2', 'Shop 10']);
  for (const label of ['repair at Shop 1', 'wash at Shop 1', 'repair at Shop 2']) await act(() => cell(label).click());
  expect(sent).toEqual([]);
  expect(box.textContent).toContain('3 boxes changed. Visitors do not see them yet.');
  await act(() => cell('repair at Shop 2').click());
  expect(box.textContent).toContain('2 boxes changed.');
  await press('Undo');
  expect(cell('repair at Shop 1').checked).toBe(true);
  for (const label of ['repair at Shop 1', 'wash at Shop 1']) await act(() => cell(label).click());
  await press('Save and publish');
  await vi.waitFor(() => expect(sent).toEqual([['PUT /services', { locations: ['l1'], entries: ['repair', 'wash'], offered: false }]]));
  await vi.waitFor(() => expect(button('Save and publish')).toBeUndefined());
});

it('says that an approval for a later day is not online yet', async () => {
  const ask = { id: 'q', location: 'Shop 1', location_id: 'l1', title: 'repair', offered: true, reason: '', from_day: '2999-02-01', status: 'open', asked_name: null, asked_at: 1, answer: '' };
  answer = (to, method) => (to === '/services' ? { entries: [entry('repair')], offers: {} } : to === '/requests' && method === 'GET' ? { requests: [ask] } : {});
  await show(<><Services {...props} /><Notices /></>);
  await press('Approve');
  await vi.waitFor(() => expect(document.body.textContent).toContain('Approved. Visitors see it from Feb 1, 2999.'));
});

it('lists what changes say, and offers what still helps', async () => {
  const change = (id: string, state: Change['state'], more: object = {}): object => ({
    id, title: id, act: { does: 'field', field: 'phone', value: '+1 555 ' + id, mode: 'keep' }, where: { how: 'all' }, few: null, from: null, until: null, state,
    live: 0, of: 3, reach: 3, own: 0, by: null, at: 1, ...more,
  });
  const section = { act: { does: 'section', section: { id: 'x', kind: 'notice', title: 'Closed on Monday' } } };
  const changes = [change('old', 'ended'), change('gone', 'back'), change('soon', 'planned', { from: '2999-01-31T09:00' }), change('lost', 'hidden', section)];
  answer = (to) => (to === '/changes' ? { changes } : to === '/services' ? { entries: [], offers: {} } : to === '/added' ? { places: [] } : {});
  await show(<Changes {...props} />);
  await vi.waitFor(() => expect(document.querySelectorAll('.loc-changes > li')).toHaveLength(4));
  const [old, gone, soon, lost] = [...document.querySelectorAll('.loc-changes > li')];
  const does = (card: Element) => [...card.querySelectorAll('button')].map((one) => one.textContent);
  expect(does(old!)).toEqual(['Use it again']);
  expect(does(gone!)).toEqual(['Use it again']);
  expect(does(soon!)).toEqual(['Edit', 'Take it back']);
  expect(soon!.textContent).toContain('from Jan 31, 2999, 9:00');
  expect(soon!.textContent).toContain('Phone: +1 555 soon');
  expect(lost!.textContent).toContain('Not visible');
  expect(lost!.textContent).toContain('Closed on Monday');
  expect(lost!.textContent).not.toContain('Online at');
  // The same once more is a change of its own.
  await act(() => old!.querySelector('button')!.click());
  const input = await vi.waitFor(() => [...document.querySelectorAll<HTMLInputElement>('dialog input')].find((one) => one.value === '+1 555 old')!);
  expect(input).toBeTruthy();
});

it('shows whose words a trial of the layout puts online', async () => {
  const checks = { seen: 'token', findings: [], drafts: [], waiting: [{ name: 'Bob', agent: false, edits: 2, at: 1 }] };
  answer = (to, method) => (to === '/changes' ? { changes: [] } : to.endsWith('/pages/layout/checks') || to === '/pages/layout/checks' ? checks : method === 'PUT' ? {} : {});
  await show(<Changes {...props} />);
  await press('Try the new layout at a few');
  await vi.waitFor(() => expect(document.querySelector('dialog')!.textContent).toContain('changes by Bob'));
  await act(() => document.querySelector<HTMLInputElement>('dialog input[type=checkbox]')!.click());
  await press('Publish at 1 location');
  await vi.waitFor(() => expect(sent).toEqual([['PUT /trial', { few: ['l1'], seen: 'token' }]]));
});

it('sorts names with numbers, and writes a time as people do', () => {
  expect(byName([row(10), row(2), row(1)]).map(({ name }) => name)).toEqual(['Shop 1', 'Shop 2', 'Shop 10']);
  expect(clock('2999-01-31T09:00')).toMatch(/Jan 31, 2999, 9:00/);
});

it('names at a location only the changes that count there now', async () => {
  answer = () => ({
    id: 'l1', name: 'Shop 1', path: null, free: [], places: [], offered: [], own: [], lists: [], rules: all.rules, may: { edit: true, publish: true, delete: true },
    changes: [{ id: 'a', title: 'New price', counts: true }, { id: 'b', title: 'Easter hours', counts: false }],
  });
  await show(<Parts siteId="s" item="l1" value={undefined} onChange={() => {}} disabled={false} />);
  await vi.waitFor(() => expect(box.querySelector('.loc-note')).toBeTruthy());
  expect(box.querySelector('.loc-note')!.textContent).toContain('New price');
  expect(box.textContent).not.toContain('Easter hours');
});

it('lets people say what a column is, and tells which lines have the same problem', async () => {
  const choices = [{ key: 'web_address', name: null }, { key: 'name', name: 'Name' }, { key: 'town', name: 'Town' }, { key: 'mon', name: null }];
  const read = (key: string | null) => [{ column: 'Outlet', key, name: null, example: 'Harbour' }, { column: 'Town', key: 'town', name: 'Town', example: 'Salem' }];
  const none = { choices, rows: 40, new: 0, changed: 0, problems: [], problem_count: 0, unknown: [], written: [] };
  answer = () => {
    const { columns } = sent.at(-1)![1] as { columns: Record<string, string> };
    if (!columns.Outlet) return { ...none, read: read(null), nameless: true, unknown: ['Outlet'] };
    return { ...none, read: read('name'), nameless: false, new: 9, problems: [{ row: 3, rows: [3, 4], count: 31, field: 'web_address', message: 'Twice.' }], problem_count: 31 };
  };
  await show(<TableDialog siteId="s" close={() => {}} done={() => {}} />);
  const file = document.querySelector<HTMLInputElement>('input[type=file]')!;
  Object.defineProperty(file, 'files', { value: [{ text: async () => 'Outlet,Town\nHarbour,Salem\n' }] });
  await act(() => void file.dispatchEvent(new Event('change', { bubbles: true })));
  await vi.waitFor(() => expect(box.textContent).toContain('Choose above which column has the names of the locations.'));
  const what = document.querySelector<HTMLSelectElement>('[aria-label="What “Outlet” is"]')!;
  expect(what.closest('details')!.open).toBe(true);
  expect([...what.options].map(({ text }) => text)).toEqual(['Leave out', 'Web address', 'Name', 'Town', 'Monday']);
  await act(() => { what.value = 'name'; what.dispatchEvent(new Event('change', { bubbles: true })); });
  await vi.waitFor(() => expect(box.textContent).toContain('Lines 3, 4 …, Web address: Twice.'));
  expect(sent.at(-1)).toEqual(['POST /table', { csv: 'Outlet,Town\nHarbour,Salem\n', apply: false, columns: { Outlet: 'name' } }]);
  expect(button('Save as drafts')!.disabled).toBe(true);
  // Town is the name now: the other column gives it up.
  const town = document.querySelector<HTMLSelectElement>('[aria-label="What “Town” is"]')!;
  await act(() => { town.value = 'name'; town.dispatchEvent(new Event('change', { bubbles: true })); });
  await vi.waitFor(() => expect(sent.at(-1)![1]).toMatchObject({ columns: { Outlet: '', Town: 'name' } }));
});
